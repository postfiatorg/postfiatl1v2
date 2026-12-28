// SPDX-License-Identifier: MIT OR Apache-2.0
pragma solidity ^0.8.24;

import {ArcUsdcPullProbe} from "../src/ArcUsdcPullProbe.sol";

contract MockArcUsdc {
    string public constant name = "USDC";
    string public constant symbol = "USDC";
    uint8 public constant decimals = 6;

    mapping(address => uint256) public balanceOf;
    mapping(address => mapping(address => uint256)) public allowance;

    event Transfer(address indexed from, address indexed to, uint256 value);
    event Approval(address indexed owner, address indexed spender, uint256 value);

    function mint(address recipient, uint256 amount) external {
        balanceOf[recipient] += amount;
        emit Transfer(address(0), recipient, amount);
    }

    function approve(address spender, uint256 amount) external returns (bool) {
        allowance[msg.sender][spender] = amount;
        emit Approval(msg.sender, spender, amount);
        return true;
    }

    function transferFrom(address from, address to, uint256 amount) external returns (bool) {
        uint256 available = allowance[from][msg.sender];
        require(available >= amount, "allowance");
        require(balanceOf[from] >= amount, "balance");
        allowance[from][msg.sender] = available - amount;
        balanceOf[from] -= amount;
        balanceOf[to] += amount;
        emit Transfer(from, to, amount);
        return true;
    }
}

contract ShortDeliveryUsdc {
    uint8 public constant decimals = 6;
    mapping(address => uint256) public balanceOf;

    constructor(uint256 supply) {
        balanceOf[msg.sender] = supply;
    }

    function transferFrom(address from, address to, uint256 amount) external returns (bool) {
        balanceOf[from] -= amount;
        balanceOf[to] += amount - 1; // Burn one unit as a transfer fee.
        return true;
    }
}

interface VmArcUsdcPullProbe {
    function expectRevert(bytes calldata revertData) external;
    function expectEmit(bool checkTopic1, bool checkTopic2, bool checkTopic3, bool checkData, address emitter) external;
}

contract ArcUsdcPullProbeTest {
    VmArcUsdcPullProbe private constant vm =
        VmArcUsdcPullProbe(address(uint160(uint256(keccak256("hevm cheat code")))));

    ArcUsdcPullProbe private probe;
    MockArcUsdc private token;

    function setUp() public {
        probe = new ArcUsdcPullProbe();
        token = new MockArcUsdc();
        token.mint(address(this), 1_000_000);
    }

    function testApproveAndVaultStylePullOneUsdc() public {
        require(token.approve(address(probe), 1_000_000), "approve failed");
        probe.pull(address(token), 1_000_000);

        require(token.balanceOf(address(probe)) == 1_000_000, "probe balance mismatch");
        require(token.balanceOf(address(this)) == 0, "sender balance mismatch");
        require(token.allowance(address(this), address(probe)) == 0, "allowance not consumed");
    }

    function testFuzzSequentialPullAccounting(uint256 firstSeed, uint256 secondSeed) public {
        uint256 sourceBefore = token.balanceOf(address(this));
        uint256 recipientBefore = token.balanceOf(address(probe));

        // Leave at least one unit for the second pull, then use at most the remainder.
        uint256 firstAmount = 1 + firstSeed % (sourceBefore - 1);
        uint256 secondAmount = 1 + secondSeed % (sourceBefore - firstAmount);
        require(token.approve(address(probe), sourceBefore), "approve failed");

        probe.pull(address(token), firstAmount);
        require(token.balanceOf(address(this)) == sourceBefore - firstAmount, "source mismatch after first pull");
        require(token.balanceOf(address(probe)) == recipientBefore + firstAmount, "recipient mismatch after first pull");

        probe.pull(address(token), secondAmount);
        uint256 totalPulled = firstAmount + secondAmount;
        uint256 sourceAfter = token.balanceOf(address(this));
        uint256 recipientAfter = token.balanceOf(address(probe));
        require(sourceAfter == sourceBefore - totalPulled, "source mismatch after second pull");
        require(recipientAfter == recipientBefore + totalPulled, "recipient mismatch after second pull");
        require(sourceAfter + recipientAfter == sourceBefore + recipientBefore, "combined balance changed");
    }

    function testPullWithExactAllowanceSucceedsAndConsumesAllowance() public {
        uint256 amount = 400_000;
        require(token.approve(address(probe), amount), "approve failed");
        require(token.allowance(address(this), address(probe)) == amount, "allowance not exact");

        vm.expectEmit(true, true, false, true, address(probe));
        emit ArcUsdcPullProbe.Pulled(address(token), address(this), amount);
        probe.pull(address(token), amount);

        require(token.balanceOf(address(this)) == 600_000, "sender balance mismatch");
        require(token.balanceOf(address(probe)) == amount, "probe balance mismatch");
        require(token.allowance(address(this), address(probe)) == 0, "allowance not consumed");
    }

    function testEdgeFeeOnTransferRejected() public {
        uint256 amount = 1_000_000;
        ShortDeliveryUsdc shortToken = new ShortDeliveryUsdc(amount);

        vm.expectRevert(abi.encodeWithSelector(ArcUsdcPullProbe.BalanceDeltaMismatch.selector, amount, amount - 1));
        probe.pull(address(shortToken), amount);

        require(shortToken.balanceOf(address(this)) == amount, "sender debit persisted");
        require(shortToken.balanceOf(address(probe)) == 0, "short credit persisted");
    }

    function testPullRejectsWithoutAllowance() public {
        (bool ok,) = address(probe).call(abi.encodeCall(ArcUsdcPullProbe.pull, (address(token), 1_000_000)));
        require(!ok, "unapproved pull unexpectedly succeeded");
    }

    function testInsufficientAllowanceRevertsWithoutChangingBalancesOrAllowance() public {
        uint256 amount = 1_000_000;
        require(token.approve(address(probe), amount - 1), "approve failed");
        uint256 senderBefore = token.balanceOf(address(this));
        uint256 recipientBefore = token.balanceOf(address(probe));
        uint256 allowanceBefore = token.allowance(address(this), address(probe));

        (bool ok, bytes memory reason) =
            address(probe).call(abi.encodeCall(ArcUsdcPullProbe.pull, (address(token), amount)));

        require(!ok, "insufficient-allowance pull unexpectedly succeeded");
        require(
            keccak256(reason) == keccak256(abi.encodeWithSignature("Error(string)", "allowance")), "wrong revert reason"
        );
        require(token.balanceOf(address(this)) == senderBefore, "sender balance changed");
        require(token.balanceOf(address(probe)) == recipientBefore, "recipient balance changed");
        require(token.allowance(address(this), address(probe)) == allowanceBefore, "allowance changed");
    }
}
