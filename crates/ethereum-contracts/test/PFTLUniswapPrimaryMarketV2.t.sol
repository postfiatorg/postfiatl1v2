// SPDX-License-Identifier: MIT OR Apache-2.0
pragma solidity ^0.8.24;

import {CancellationLogs} from "./P0SupplyControlledDeployment.t.sol";

import {
    IA666WrappedToken,
    IPFTLReceiptFinalityVerifierV1,
    PFTLUniswapPrimaryMarketV2
} from "../src/PFTLUniswapPrimaryMarketV2.sol";

interface VmV2 {
    function expectEmit(bool, bool, bool, bool, address) external;
    function expectRevert(bytes4 selector) external;
    function expectRevert(bytes calldata revertData) external;
    function prank(address sender) external;
    function roll(uint256 height) external;
    function warp(uint256 timestamp) external;
}

contract MockA666Token is IA666WrappedToken {
    uint8 public constant decimals = 6;
    mapping(address => uint256) public balanceOf;
    uint256 public totalSupply;

    function mint(address to, uint256 amount) external {
        balanceOf[to] += amount;
        totalSupply += amount;
    }

    function burnFromBridge(address from, uint256 amount) external {
        balanceOf[from] -= amount;
        totalSupply -= amount;
    }
}

contract MockReceiptFinalityVerifier is IPFTLReceiptFinalityVerifierV1 {
    bytes32 internal constant TRUSTLESS = keccak256("TRUSTLESS_FINALITY");
    mapping(bytes32 => bool) public accepted;

    function routeTrustClass() external pure returns (bytes32) {
        return TRUSTLESS;
    }

    function activeCancellationContext(bytes32) external pure returns (bytes32, bytes32) {
        return (keccak256("route"), keccak256("sender"));
    }

    function setAccepted(bytes32 packetDigest, bool value) external {
        accepted[packetDigest] = value;
    }

    function isReceiptAccepted(
        bytes calldata,
        bytes calldata,
        bytes calldata,
        bytes32 routeTrustClass_,
        bytes32 packetDigest
    ) external view returns (bool) {
        return routeTrustClass_ == TRUSTLESS && accepted[packetDigest];
    }
}

contract PFTLUniswapPrimaryMarketV2Test {
    VmV2 internal constant vm = VmV2(address(uint160(uint256(keccak256("hevm cheat code")))));

    MockA666Token internal token;
    MockReceiptFinalityVerifier internal verifier;
    PFTLUniswapPrimaryMarketV2 internal controller;

    bytes internal routeDigest = bytes.concat(bytes32(uint256(1)), bytes16(uint128(2)));
    bytes internal settlementId = bytes.concat(bytes32(uint256(3)), bytes16(uint128(4)));
    bytes internal nativeId = bytes.concat(bytes32(uint256(5)), bytes16(uint128(6)));
    bytes internal reserveHash = bytes.concat(bytes32(uint256(7)), bytes16(uint128(8)));


    function runtimePin() external view returns (address, bytes32) {
        return (address(controller), address(controller).codehash);
    }

    function _invalidField(PFTLUniswapPrimaryMarketV2.MintPacket memory p, bytes32 field) private {
        verifier.setAccepted(controller.packetDigest(p), true);
        bytes memory reason = abi.encodeWithSelector(PFTLUniswapPrimaryMarketV2.CancelFieldInvalid.selector, field);
        vm.expectRevert(reason);
        controller.cancelExpiredPacket(p);
        vm.expectRevert(reason);
        controller.consumeMintOnly(p);
    }

    function testFirstUint64Overflow() public {
        testFuzzCancellationFieldOrder(0);
    }

    function testFuzzCancellationFieldOrder(uint64 excess) public {
        PFTLUniswapPrimaryMarketV2.MintPacket memory p = _packet(bytes32(uint256(88)));
        uint256 bad = (uint256(1) << 64) + excess;
        p.deadline = 0;
        p.settlementValueAtoms = bad;
        p.mintAmountAtoms = bad;
        vm.roll(bad);
        vm.warp(bad);
        _invalidField(p, "timestamp");
        vm.warp(1000);
        _invalidField(p, "block_number");
        vm.roll(0);
        _invalidField(p, "block_number");
        vm.roll(type(uint64).max);
        _invalidField(p, "mint_amount");
        p.mintAmountAtoms = 0;
        _invalidField(p, "mint_amount");
        p.mintAmountAtoms = 10;
        _invalidField(p, "settlement_value");
        p.settlementValueAtoms = 0;
        _invalidField(p, "settlement_value");
        p.settlementValueAtoms = 100;
        _invalidField(p, "deadline");
        p.deadline = 1500;
        p.mintAmountAtoms = type(uint64).max;
        verifier.setAccepted(controller.packetDigest(p), true);
        vm.warp(type(uint64).max);
        try controller.cancelExpiredPacket(p) { revert("cap bypass"); }
        catch (bytes memory reason) { require(bytes4(reason) == PFTLUniswapPrimaryMarketV2.PacketNotionalCapExceeded.selector); }
    }

    function setUp() public {
        token = new MockA666Token();
        verifier = new MockReceiptFinalityVerifier();
        controller = new PFTLUniswapPrimaryMarketV2(
            token,
            verifier,
            PFTLUniswapPrimaryMarketV2.Config({
                destinationChainId: block.chainid,
                settlementAssetId: settlementId,
                nativeNavAssetId: nativeId,
                uniswapPoolId: bytes32(uint256(10)),
                routeSupplyCapAtoms: 2_000_000e6,
                packetNotionalCapAtoms: 250_000e6,
                governance: address(this)
            })
        );
        require(controller.mintPaused(), "controller must deploy paused");
        controller.setMintPaused(false);
    }

    function testPermissionlessMintConsumesProofOnce() public {
        PFTLUniswapPrimaryMarketV2.MintPacket memory packet = _packet(bytes32(uint256(11)));
        bytes32 digest = controller.packetDigest(packet);
        verifier.setAccepted(digest, true);

        address relayer = address(0xB0B);
        vm.prank(relayer);
        controller.consumeMintOnly(packet);

        require(token.balanceOf(packet.ethereumRecipient) == 250_000e6, "recipient mint");
        require(controller.outstandingMintedAtoms() == 250_000e6, "outstanding");
        vm.expectRevert(
            abi.encodeWithSelector(PFTLUniswapPrimaryMarketV2.PacketReplay.selector, digest)
        );
        controller.consumeMintOnly(packet);
    }

    function testProofValidatedPolicyEpochCanRotateWithoutControllerRedeploy() public {
        PFTLUniswapPrimaryMarketV2.MintPacket memory packet = _packet(bytes32(uint256(21)));
        packet.routeConfigDigest = _filled(0x42);
        packet.pricingReservePacketHash = _filled(0x43);
        packet.policyHashCommitment = bytes32(uint256(44));
        packet.routeEpoch = 2;
        packet.pricingNavEpoch = 13;
        bytes32 digest = controller.packetDigest(packet);
        verifier.setAccepted(digest, true);

        controller.consumeMintOnly(packet);

        require(token.balanceOf(packet.ethereumRecipient) == 250_000e6, "rotated recipient mint");
    }

    function testConstructorRejectsNonCanonicalA666Caps() public {
        vm.expectRevert(
            abi.encodeWithSelector(
                PFTLUniswapPrimaryMarketV2.PacketBindingMismatch.selector,
                bytes32("a666_launch_parameters")
            )
        );
        new PFTLUniswapPrimaryMarketV2(
            token,
            verifier,
            PFTLUniswapPrimaryMarketV2.Config({
                destinationChainId: block.chainid,
                settlementAssetId: settlementId,
                nativeNavAssetId: nativeId,
                uniswapPoolId: bytes32(uint256(10)),
                routeSupplyCapAtoms: 2_000_000e6 + 1,
                packetNotionalCapAtoms: 250_000e6,
                governance: address(this)
            })
        );
    }

    function testUnprovenAndOversizedPacketsFailClosed() public {
        PFTLUniswapPrimaryMarketV2.MintPacket memory packet = _packet(bytes32(uint256(12)));
        bytes32 digest = controller.packetDigest(packet);
        vm.expectRevert(
            abi.encodeWithSelector(PFTLUniswapPrimaryMarketV2.ReceiptNotAccepted.selector, digest)
        );
        controller.consumeMintOnly(packet);

        packet.mintAmountAtoms = 250_000e6 + 1;
        vm.expectRevert(
            abi.encodeWithSelector(
                PFTLUniswapPrimaryMarketV2.PacketNotionalCapExceeded.selector,
                250_000e6 + 1,
                250_000e6
            )
        );
        controller.consumeMintOnly(packet);
    }

    function testLaunchControllerHasNoMintAndSwapEntryPoint() public {
        (bool ok,) = address(controller).call(
            abi.encodeWithSignature("consumeMintAndSwap(bytes,bytes)", bytes("packet"), bytes("swap"))
        );
        require(!ok, "mint-and-swap must be absent");
    }

    function testGovernancePauseBlocksMintButNotReturnBurn() public {
        PFTLUniswapPrimaryMarketV2.MintPacket memory packet = _packet(bytes32(uint256(31)));
        bytes32 digest = controller.packetDigest(packet);
        verifier.setAccepted(digest, true);
        controller.consumeMintOnly(packet);
        controller.setMintPaused(true);
        vm.expectRevert(PFTLUniswapPrimaryMarketV2.MintingPaused.selector);
        controller.consumeMintOnly(_packet(bytes32(uint256(32))));

        vm.prank(packet.ethereumRecipient);
        controller.burnForPftlReturn(
            100e6,
            "bob-pftl",
            nativeId,
            bytes32(uint256(33))
        );
        require(controller.outstandingMintedAtoms() == 249_900e6, "return burn blocked");
    }

    function testExpiredPacketCancellationSharesTheMintReplayFence() public {
        PFTLUniswapPrimaryMarketV2.MintPacket memory packet = _packet(bytes32(uint256(34)));
        packet.deadline = 500;
        packet.sourceReceiptRoot = _filled(0x01);
        packet.sourceReceiptHash = _filled(0x02);
        bytes32 digest = controller.packetDigest(packet);
        verifier.setAccepted(digest, true);

        vm.warp(packet.deadline);
        vm.expectRevert(
            abi.encodeWithSelector(
                PFTLUniswapPrimaryMarketV2.CancellationBeforeDeadline.selector,
                packet.deadline,
                packet.deadline
            )
        );
        controller.cancelExpiredPacket(packet);

        controller.setMintPaused(true);
        vm.warp(uint256(packet.deadline) + 1);
        vm.expectEmit(true, true, true, true, address(controller));
        emit PFTLUniswapPrimaryMarketV2.PacketCancelledV2(
            digest, keccak256(abi.encode("postfiat.pftl_uniswap.source_packet.v1", packet.sourcePacketHash)),
            keccak256("route"), 0xfa184c36d4c02bb02950bd9b1549d928512430d73cd6d664ad4a1c151725bc7b,
            keccak256("sender"), packet.ethereumRecipient, keccak256(packet.nativeNavAssetId),
            keccak256(packet.settlementAssetId), uint64(packet.mintAmountAtoms),
            uint64(packet.settlementValueAtoms), 500, 501, uint64(block.number)
        );
        CancellationLogs.start();
        require(controller.cancelExpiredPacket(packet) == digest, "cancel digest");
        CancellationLogs.check(address(controller), digest, keccak256("route"),
            0xfa184c36d4c02bb02950bd9b1549d928512430d73cd6d664ad4a1c151725bc7b);
        require(controller.totalMintedAtoms() == 0 && token.totalSupply() == 0, "mint on cancellation");
        controller.setMintPaused(false);
        vm.expectRevert(abi.encodeWithSelector(PFTLUniswapPrimaryMarketV2.DeadlineExpired.selector,
            packet.deadline + 1, packet.deadline));
        controller.consumeMintOnly(packet);
        bytes32 sourcePacketCommitment =
            keccak256(abi.encode("postfiat.pftl_uniswap.source_packet.v1", packet.sourcePacketHash));
        bytes32 sourceReceiptCommitment = keccak256(
            abi.encode(
                "postfiat.pftl_uniswap.source_receipt.v1",
                packet.sourceReceiptRoot,
                packet.sourceReceiptHash
            )
        );
        require(controller.consumedPacket(digest), "packet fence");
        require(controller.consumedSourcePacket(sourcePacketCommitment), "source packet fence");
        require(controller.consumedSourceReceipt(sourceReceiptCommitment), "source receipt fence");
        vm.expectRevert(
            abi.encodeWithSelector(PFTLUniswapPrimaryMarketV2.PacketReplay.selector, digest)
        );
        controller.cancelExpiredPacket(packet);

        PFTLUniswapPrimaryMarketV2.MintPacket memory consumed = _packet(bytes32(uint256(36)));
        consumed.sourcePacketHash = _filled(0x37);
        consumed.sourceReceiptHash = _filled(0x38);
        consumed.sourceReceiptRoot = _filled(0x39);
        bytes32 consumedDigest = controller.packetDigest(consumed);
        verifier.setAccepted(consumedDigest, true);
        controller.setMintPaused(false);
        controller.consumeMintOnly(consumed);
        vm.warp(uint256(consumed.deadline) + 1);
        vm.expectRevert(
            abi.encodeWithSelector(
                PFTLUniswapPrimaryMarketV2.PacketReplay.selector,
                consumedDigest
            )
        );
        controller.cancelExpiredPacket(consumed);
    }

    function testExpiredPacketCancellationRequiresFinalizedSourceReceipt() public {
        PFTLUniswapPrimaryMarketV2.MintPacket memory packet = _packet(bytes32(uint256(35)));
        bytes32 digest = controller.packetDigest(packet);
        vm.warp(uint256(packet.deadline) + 1);
        vm.expectRevert(
            abi.encodeWithSelector(PFTLUniswapPrimaryMarketV2.ReceiptNotAccepted.selector, digest)
        );
        controller.cancelExpiredPacket(packet);
    }

    function testPacketDigestMatchesRustVectorAndExcludesReceiptFields() public view {
        PFTLUniswapPrimaryMarketV2.MintPacket memory packet =
            PFTLUniswapPrimaryMarketV2.MintPacket({
                routeConfigDigest: _filled(0x11),
                sourcePacketHash: _filled(0x22),
                reservationId: _filled(0xaa),
                sourceReceiptHash: _filled(0x33),
                sourceReceiptRoot: _filled(0x44),
                settlementAssetId: _filled(0x55),
                nativeNavAssetId: _filled(0x66),
                pricingReservePacketHash: _filled(0x77),
                policyHashCommitment: bytes32(uint256(type(uint256).max / 0xff * 0x88)),
                routeEpoch: 7,
                pricingNavEpoch: 9,
                deadline: 1_800_000_000,
                nonce: bytes32(uint256(type(uint256).max / 0xff * 0x99)),
                destinationChainId: 1,
                destinationController: 0x1111111111111111111111111111111111111111,
                wrappedToken: 0x2222222222222222222222222222222222222222,
                ethereumRecipient: 0x3333333333333333333333333333333333333333,
                mintAmountAtoms: 250_000e6,
                settlementValueAtoms: 251_250e6
            });
        bytes32 expected =
            hex"a8bfc40472aed2c1cc514509249c8d0477962a41f262545dd53e24550d8c67c3";
        require(controller.packetDigest(packet) == expected, "Rust/Solidity digest mismatch");
        packet.sourceReceiptHash = _filled(0xaa);
        packet.sourceReceiptRoot = _filled(0xbb);
        require(controller.packetDigest(packet) == expected, "receipt must bind outside digest");
        packet.reservationId = _filled(0xab);
        require(controller.packetDigest(packet) != expected, "reservation must bind inside digest");
    }

    function _packet(bytes32 nonce)
        private
        view
        returns (PFTLUniswapPrimaryMarketV2.MintPacket memory packet)
    {
        packet = PFTLUniswapPrimaryMarketV2.MintPacket({
            routeConfigDigest: routeDigest,
            sourcePacketHash: bytes.concat(bytes32(uint256(13)), bytes16(uint128(14))),
            reservationId: bytes.concat(bytes32(uint256(19)), bytes16(uint128(20))),
            sourceReceiptHash: bytes.concat(bytes32(uint256(15)), bytes16(uint128(16))),
            sourceReceiptRoot: bytes.concat(bytes32(uint256(17)), bytes16(uint128(18))),
            settlementAssetId: settlementId,
            nativeNavAssetId: nativeId,
            pricingReservePacketHash: reserveHash,
            policyHashCommitment: bytes32(uint256(9)),
            routeEpoch: 1,
            pricingNavEpoch: 12,
            deadline: uint64(block.timestamp + 1 hours),
            nonce: nonce,
            destinationChainId: block.chainid,
            destinationController: address(controller),
            wrappedToken: address(token),
            ethereumRecipient: address(0xA666),
            mintAmountAtoms: 250_000e6,
            settlementValueAtoms: 251_250e6
        });
    }

    function _filled(bytes1 value) private pure returns (bytes memory output) {
        output = new bytes(48);
        for (uint256 i = 0; i < output.length; i++) output[i] = value;
    }
}
