// SPDX-License-Identifier: MIT OR Apache-2.0
pragma solidity ^0.8.24;

import {IPFTLFinalityVerifierV1} from "../src/ERC20BridgeVaultV2.sol";
import {WETHBridgeVaultL1} from "../src/WETHBridgeVaultL1.sol";
import {WETHVaultMockToken} from "./WETHBridgeVaultL1.t.sol";

// Supplies two distinct accepted withdrawals. This test exercises accounting, not finality proofs.
contract WETHReuseFinality is IPFTLFinalityVerifierV1 {
    function verifyAndConsume(bytes calldata publicValues, bytes calldata)
        external
        pure
        returns (address, uint256, bytes32, bytes32, bytes32)
    {
        (address recipient, uint256 atoms, uint256 cycle) = abi.decode(publicValues, (address, uint256, uint256));
        return (
            recipient,
            atoms,
            keccak256(abi.encode("withdrawal", cycle)),
            keccak256(abi.encode("burn", cycle)),
            keccak256(publicValues)
        );
    }
}

contract WETHBridgeVaultL1ReuseTest {
    address private constant RECIPIENT = address(0xBEEF);
    bytes32 private constant ROUTE = keccak256("ethereum-mainnet-weth-v1-route-binding");
    WETHVaultMockToken private token;
    WETHBridgeVaultL1 private vault;

    function setUp() public {
        token = new WETHVaultMockToken();
        vault = new WETHBridgeVaultL1(token, new WETHReuseFinality(), address(token).codehash, address(this));
    }

    function testSecondDepositAndFullExitReconcileAfterZero() public {
        // One pfETH atom backs 1,000,000,000 WETH wei. Fund both deposits once.
        token.mint(address(this), 20_000_000_000);
        _assertBalances(0, 0, 20_000_000_000, 0);

        _deposit(7, 7_000_000_000, 1);
        _assertBalances(7, 7_000_000_000, 13_000_000_000, 0);
        vault.withdrawWithProof(abi.encode(RECIPIENT, uint256(7), uint256(1)), bytes(""));
        _assertBalances(0, 0, 13_000_000_000, 7_000_000_000);

        _deposit(13, 13_000_000_000, 2);
        _assertBalances(13, 13_000_000_000, 0, 7_000_000_000);
        vault.withdrawWithProof(abi.encode(RECIPIENT, uint256(13), uint256(2)), bytes(""));
        _assertBalances(0, 0, 0, 20_000_000_000);
    }

    function _deposit(uint256 atoms, uint256 wethWei, uint256 nonce) private {
        require(token.approve(address(vault), wethWei), "approval failed");
        vault.depositV2(atoms, "pf1pfethholder", bytes32(nonce), ROUTE);
    }

    function _assertBalances(uint256 atoms, uint256 vaultWei, uint256 depositorWei, uint256 recipientWei) private view {
        require(vault.totalObligations() == atoms, "pfETH obligations");
        require(token.balanceOf(address(vault)) == vaultWei, "vault WETH");
        require(token.balanceOf(address(this)) == depositorWei, "depositor WETH");
        require(token.balanceOf(RECIPIENT) == recipientWei, "recipient WETH");
    }
}
