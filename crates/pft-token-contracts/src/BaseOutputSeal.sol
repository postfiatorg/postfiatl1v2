// SPDX-License-Identifier: MIT OR Apache-2.0
pragma solidity 0.8.24;

interface IGame {
    function rootClaim() external view returns (bytes32);
    function createdAt() external view returns (uint64);
    function resolvedAt() external view returns (uint64);
    function l2BlockNumber() external view returns (uint256);
    function status() external view returns (uint8);
}

interface IAnchorRegistry {
    function isGameClaimValid(IGame game) external view returns (bool);
}

/// Deploy on Ethereum against the Base AnchorStateRegistry for single-chain
/// output-root games. A permissionless caller cannot choose the registry.
contract BaseOutputSeal {
    IAnchorRegistry public immutable registry;
    uint64 public immutable baseChain;
    event OutputSealed(
        bytes32 indexed output, uint64 chain, uint64 height, uint64 created, uint64 resolved, uint64 observed
    );

    constructor(IAnchorRegistry registry_, uint64 chain) {
        require(address(registry_).code.length > 0);
        require((block.chainid == 1 && chain == 8453) || (block.chainid == 11155111 && chain == 84532));
        registry = registry_;
        baseChain = chain;
    }

    function record(IGame game) external {
        // The registry checks registration, respect, retirement, blacklist,
        // resolution and the post-resolution finality delay.
        require(registry.isGameClaimValid(game) && game.status() == 2, "invalid game");
        uint64 created = game.createdAt();
        uint64 resolved = game.resolvedAt();
        require(created > 0 && created <= resolved && resolved <= block.timestamp);
        require(block.timestamp >= uint256(created) + 7 days, "challenge period");
        uint256 height = game.l2BlockNumber();
        require(height <= type(uint64).max && game.rootClaim() != bytes32(0));
        emit OutputSealed(game.rootClaim(), baseChain, uint64(height), created, resolved, uint64(block.timestamp));
    }
}
