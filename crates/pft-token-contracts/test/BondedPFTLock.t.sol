// SPDX-License-Identifier: MIT OR Apache-2.0
pragma solidity 0.8.24;
import "../src/BondedPFTLock.sol";
import "../src/BaseOutputSeal.sol";
import "../src/PFTToken.sol";

interface VmBond {
    function warp(uint256) external;
    function prank(address) external;
    function chainId(uint256) external;
    function expectRevert() external;
}

contract BondedPFTLockTest is IPFTLFinalityVerifierV1, IGame, IAnchorRegistry {
    VmBond constant vm = VmBond(address(uint160(uint256(keccak256("hevm cheat code")))));
    PFTToken t;
    BondedPFTLock vault;
    address constant GUARD = address(99);
    bool valid = true;

    function setUp() public {
        t = new PFTToken("Test", "T", 10000, address(this));
        vault = new BondedPFTLock(t, this, address(this), GUARD, 500);
        t.approve(address(vault), 10000);
    }

    function testPermissionlessTimeoutSlashesAndPauses() public {
        vm.expectRevert();
        vault.lock(100, "alice");
        vault.postBond(200);
        vault.lock(100, "alice");
        vault.lock(100, "bob");
        vm.expectRevert();
        vault.withdrawFreeBond(1);
        vm.expectRevert();
        vault.refund(0);
        vm.warp(block.timestamp + 1 days);
        vm.expectRevert();
        vault.commit(0, "alice");
        vm.prank(address(42));
        vault.refund(0);
        require(vault.paused() && vault.slashed() == 100 && vault.bond() == 100 && vault.nextNonce() == 0);
        vm.expectRevert();
        vault.refund(0);
        vault.refund(1);
        require(t.balanceOf(address(this)) == 9800 && vault.bond() == 0 && vault.backing() == 0);
    }

    function testFinalizationExcludesRefundAndFreezeIsIndependent() public {
        vault.postBond(300);
        vault.lock(100, "alice");
        vm.expectRevert();
        vault.commit(0, "bob");
        vault.commit(0, "alice");
        (address holder, uint64 paid, bytes32 recipient) = vault.lockRecord(0);
        require(holder == address(this) && paid == 100 && recipient == keccak256("alice"));
        vm.warp(block.timestamp + 1 days);
        vm.expectRevert();
        vault.refund(0);
        vault.release("", "");
        vm.expectRevert();
        vault.release("", "");
        vm.expectRevert();
        vault.freezeExports();
        vm.prank(GUARD);
        vault.freezeExports();
        vault.lock(100, "bob");
        vault.commit(1, "bob");
        require(!vault.paused() && vault.exportsFrozen() && vault.backing() == 150);
        vm.expectRevert();
        vault.release("", "");
    }

    function verifyAndConsume(bytes calldata, bytes calldata)
        external
        pure
        returns (address, uint256, bytes32, bytes32, bytes32)
    {
        return (address(42), 50, bytes32(uint256(1)), bytes32(uint256(2)), bytes32(uint256(3)));
    }

    function rootClaim() external pure returns (bytes32) {
        return bytes32(uint256(1));
    }

    function l2BlockNumber() external pure returns (uint256) {
        return 500;
    }

    function createdAt() external pure returns (uint64) {
        return 1;
    }

    function resolvedAt() external pure returns (uint64) {
        return 100;
    }

    function status() external pure returns (uint8) {
        return 2;
    }

    function isGameClaimValid(IGame) external view returns (bool) {
        return valid;
    }

    function testOnlyMatureAndValidGames() public {
        vm.chainId(1);
        BaseOutputSeal registry = new BaseOutputSeal(this, 8453);
        vm.warp(7 days);
        vm.expectRevert();
        registry.record(this);
        vm.warp(7 days + 1);
        valid = false;
        vm.expectRevert();
        registry.record(this);
        valid = true;
        registry.record(this);
    }
}
