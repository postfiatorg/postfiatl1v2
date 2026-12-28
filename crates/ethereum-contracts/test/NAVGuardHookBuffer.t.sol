// SPDX-License-Identifier: MIT OR Apache-2.0
pragma solidity ^0.8.24;

import {NAVGuardHook} from "../src/NAVGuardHook.sol";

interface BufferVm {
    struct Log {
        bytes32[] topics;
        bytes data;
        address emitter;
    }

    function warp(uint256 timestamp) external;
    function roll(uint256 blockNumber) external;
    function recordLogs() external;
    function getRecordedLogs() external returns (Log[] memory);
}

contract NAVGuardHookBufferTest {
    BufferVm private constant vm = BufferVm(address(uint160(uint256(keccak256("hevm cheat code")))));
    uint256 private constant SWAP_CAPACITY = 2;
    uint256 private constant DEPTH_CAPACITY = 3;
    uint64 private constant PAIRS = 5;
    bytes32 private constant POOL = bytes32(uint256(42));
    bytes32 private constant CONFIG = bytes32(uint256(105));
    bytes32 private constant STATE = bytes32(uint256(789));
    bytes32 private constant CHECKPOINT =
        keccak256("ObservationCheckpoint(bytes32,uint256,uint256,uint256,bytes32,bytes32,bytes32)");

    NAVGuardHook private hook;

    struct History {
        NAVGuardHook.SwapObservation[PAIRS] swaps;
        NAVGuardHook.DepthObservation[PAIRS] depths;
    }

    function setUp() public {
        hook = new NAVGuardHook(address(this), address(this), SWAP_CAPACITY, DEPTH_CAPACITY, 2 * PAIRS, 300);
        hook.registerPool(POOL, CONFIG);
        vm.warp(1_000);
        hook.updatePFTLState(POOL, STATE);
    }

    function testLatestObservationsAndSequencesAfterBothBuffersWrap() public {
        History memory expected = _interleaveObservations();

        // The indices are the public ring slots; the history is indexed by chronological position.
        _assertSwap(hook.swapObservationAt(POOL, 0), expected.swaps[4]);
        _assertSwap(hook.swapObservationAt(POOL, 1), expected.swaps[3]);
        _assertDepth(hook.depthObservationAt(POOL, 0), expected.depths[3]);
        _assertDepth(hook.depthObservationAt(POOL, 1), expected.depths[4]);
        _assertDepth(hook.depthObservationAt(POOL, 2), expected.depths[2]);
        require(hook.swapObservationAt(POOL, SWAP_CAPACITY).sequence == 0, "swap wrote past capacity");
        require(hook.depthObservationAt(POOL, DEPTH_CAPACITY).sequence == 0, "depth wrote past capacity");
    }

    function testCheckpointRootsIncludeEvictedObservations() public {
        vm.recordLogs();
        History memory expected = _interleaveObservations();
        BufferVm.Log[] memory logs = vm.getRecordedLogs();

        require(hook.swapObservationAt(POOL, 0).sequence == 5, "oldest swap slot was not overwritten");
        require(hook.depthObservationAt(POOL, 0).sequence == 4, "oldest depth slot was not overwritten");
        (bytes32 fullSwap, bytes32 fullDepth) = _foldHistory(expected, 0, 0);
        (bytes32 ringSwap, bytes32 ringDepth) = _foldHistory(expected, PAIRS - SWAP_CAPACITY, PAIRS - DEPTH_CAPACITY);

        uint256 checkpoints;
        for (uint256 i; i < logs.length; ++i) {
            BufferVm.Log memory entry = logs[i];
            if (entry.emitter != address(hook) || entry.topics.length == 0 || entry.topics[0] != CHECKPOINT) continue;
            ++checkpoints;
            require(entry.topics.length == 3 && entry.topics[1] == POOL, "checkpoint pool");
            require(entry.topics[2] == bytes32(uint256(1)), "checkpoint index");
            (uint256 swaps, uint256 depths, bytes32 swapRoot, bytes32 depthRoot, bytes32 state) =
                abi.decode(entry.data, (uint256, uint256, bytes32, bytes32, bytes32));
            require(swaps == PAIRS && depths == PAIRS && state == STATE, "checkpoint totals or state");
            require(swapRoot == fullSwap && swapRoot != ringSwap, "checkpoint lost swap history");
            require(depthRoot == fullDepth && depthRoot != ringDepth, "checkpoint lost depth history");
        }
        require(checkpoints == 1, "expected one automatic checkpoint after both evictions");
    }

    // Keep an append-only model driven by the inputs and fixture clock, never by hook readback.
    function _interleaveObservations() private returns (History memory expected) {
        uint128 liquidity = 1_000;
        for (uint64 i; i < PAIRS; ++i) {
            bool added = i % 2 == 0;
            uint128 delta = 20 + i;
            liquidity = added ? liquidity + delta : liquidity - delta;
            expected.depths[i] = _recordDepth(i + 1, added, delta, liquidity);
            if (i > 0) _assertSwap(hook.latestSwapObservation(POOL), expected.swaps[i - 1]);
            expected.swaps[i] = _recordSwap(i + 1, liquidity);
            _assertDepth(hook.latestDepthObservation(POOL), expected.depths[i]);
        }
    }

    function _recordSwap(uint64 sequence, uint128 liquidity)
        private
        returns (NAVGuardHook.SwapObservation memory model)
    {
        uint64 previous = sequence == 1 ? 0 : hook.latestSwapObservation(POOL).sequence;
        (uint64 timestamp, uint64 height) = _setClock(2 * sequence);
        bool direction = sequence % 2 == 0;
        int256 amount0 = int256(uint256(sequence)) * (direction ? int256(-7) : int256(7));
        int256 amount1 = -2 * amount0;
        NAVGuardHook.SwapObservationInput memory input = NAVGuardHook.SwapObservationInput({
            pool_id: POOL,
            price_usd_e8: 475e6 + sequence * 1e5,
            zero_for_one: direction,
            volume_usd_e8: 10e8 * sequence,
            fee_bps: 30 + uint32(sequence),
            liquidity: liquidity,
            amount0_delta: amount0,
            amount1_delta: amount1
        });
        model = NAVGuardHook.SwapObservation({
            timestamp: timestamp,
            block_number: height,
            sequence: sequence,
            pool_id: POOL,
            price_usd_e8: input.price_usd_e8,
            zero_for_one: direction,
            volume_usd_e8: input.volume_usd_e8,
            fee_bps: input.fee_bps,
            liquidity: liquidity,
            amount0_delta: amount0,
            amount1_delta: amount1,
            pftl_state_hash: STATE,
            observation_hash: bytes32(0)
        });
        model.observation_hash = _swapLeaf(model);
        hook.afterSwap(input);
        NAVGuardHook.SwapObservation memory latest = hook.latestSwapObservation(POOL);
        require(latest.sequence > previous, "swap sequence did not increase");
        _assertSwap(latest, model);
    }

    function _recordDepth(uint64 sequence, bool added, uint128 delta, uint128 liquidity)
        private
        returns (NAVGuardHook.DepthObservation memory model)
    {
        uint64 previous = sequence == 1 ? 0 : hook.latestDepthObservation(POOL).sequence;
        (uint64 timestamp, uint64 height) = _setClock(2 * sequence - 1);
        uint256 depth = uint256(liquidity) * 1e8;
        NAVGuardHook.DepthObservationInput memory input =
            NAVGuardHook.DepthObservationInput(POOL, delta, liquidity, depth);
        bytes32 leaf = keccak256(
            abi.encode(
                "navguard.depth.v1",
                POOL,
                CONFIG,
                sequence,
                block.chainid,
                height,
                timestamp,
                added,
                delta,
                liquidity,
                depth,
                STATE
            )
        );
        model = NAVGuardHook.DepthObservation(
            timestamp, height, sequence, POOL, added, delta, liquidity, depth, STATE, leaf
        );
        if (added) hook.afterAddLiquidity(input);
        else hook.afterRemoveLiquidity(input);
        NAVGuardHook.DepthObservation memory latest = hook.latestDepthObservation(POOL);
        require(latest.sequence > previous, "depth sequence did not increase");
        _assertDepth(latest, model);
    }

    function _setClock(uint64 step) private returns (uint64 timestamp, uint64 height) {
        timestamp = 1_000 + 3 * step;
        height = 100 + 2 * step;
        vm.warp(timestamp);
        vm.roll(height);
    }

    // Rebuild the public observation digests from the payload and domain, not the hook's hashes.
    function _swapLeaf(NAVGuardHook.SwapObservation memory model) private view returns (bytes32) {
        return keccak256(
            abi.encode(
                "navguard.swap.v1",
                model.pool_id,
                CONFIG,
                model.sequence,
                block.chainid,
                model.block_number,
                model.timestamp,
                model.price_usd_e8,
                model.zero_for_one,
                model.volume_usd_e8,
                model.fee_bps,
                model.liquidity,
                model.amount0_delta,
                model.amount1_delta,
                model.pftl_state_hash
            )
        );
    }

    function _foldHistory(History memory expected, uint256 swapStart, uint256 depthStart)
        private
        pure
        returns (bytes32 swapRoot, bytes32 depthRoot)
    {
        for (uint256 i = swapStart; i < PAIRS; ++i) {
            swapRoot = keccak256(abi.encode(swapRoot, expected.swaps[i].observation_hash));
        }
        for (uint256 i = depthStart; i < PAIRS; ++i) {
            depthRoot = keccak256(abi.encode(depthRoot, expected.depths[i].observation_hash));
        }
    }

    function _assertSwap(NAVGuardHook.SwapObservation memory actual, NAVGuardHook.SwapObservation memory expected)
        private
        pure
    {
        require(keccak256(abi.encode(actual)) == keccak256(abi.encode(expected)), "swap observation mismatch");
    }

    function _assertDepth(NAVGuardHook.DepthObservation memory actual, NAVGuardHook.DepthObservation memory expected)
        private
        pure
    {
        require(keccak256(abi.encode(actual)) == keccak256(abi.encode(expected)), "depth observation mismatch");
    }
}
