// SPDX-License-Identifier: MIT OR Apache-2.0
pragma solidity 0.8.24;

import {IERC20} from "@openzeppelin/contracts/token/ERC20/IERC20.sol";
import {SafeERC20} from "@openzeppelin/contracts/token/ERC20/utils/SafeERC20.sol";
import {ReentrancyGuard} from "@openzeppelin/contracts/utils/ReentrancyGuard.sol";
import {IPFTLFinalityVerifierV1, IPFTLockV1} from "./PFTLockV1.sol";

/// Isolate refundable deposits. Only commit() creates a transfer into backing
/// and a Locked receipt. Pending IDs are never bridge nonces.
contract PendingPFT {
    using SafeERC20 for IERC20;
    address immutable vault = msg.sender;

    function pay(IERC20 token, address to, uint64 amount) external {
        require(msg.sender == vault);
        token.safeTransfer(to, amount);
    }
}

/// New lane only. The immutable operator is the bonded intake committee's
/// execution account. The independent guardian can freeze only Base payouts.
contract BondedPFTLock is ReentrancyGuard {
    using SafeERC20 for IERC20;

    struct Deposit {
        address holder;
        uint64 amount;
        uint64 deadline;
        bytes32 recipient;
    }
    IERC20 public immutable token;
    bytes32 public immutable tokenHash;
    IPFTLFinalityVerifierV1 public immutable finalityVerifier;
    address public immutable operator;
    address public immutable guardian;
    uint64 public immutable maxLockAmount;
    PendingPFT public immutable pending = new PendingPFT();
    uint256 public bond;
    uint256 public reserved;
    uint256 public slashed;
    uint256 public backing;
    uint64 public nextId;
    uint64 public nextNonce;
    bool public paused;
    bool public exportsFrozen;

    struct Record {
        address holder;
        uint64 amount;
        bytes32 recipient;
    }
    mapping(uint64 => Record) public lockRecord;
    mapping(uint64 => Deposit) public deposits;
    mapping(bytes32 => bool) public withdrawals;
    mapping(bytes32 => bool) public burns;
    event Requested(uint64 indexed id, address indexed depositor, bytes recipient, uint64 deadline, uint64 amount);
    event TimedOut(uint64 indexed id, uint64 slash);
    event Committed(uint64 indexed id, uint64 indexed nonce);

    constructor(IERC20 t, IPFTLFinalityVerifierV1 verifier, address committee, address freezeGuardian, uint64 maximum) {
        require(address(t).code.length != 0 && address(verifier).code.length != 0 && maximum >= 10);
        require(committee != address(0) && freezeGuardian != address(0) && committee != freezeGuardian);
        token = t;
        tokenHash = address(t).codehash;
        finalityVerifier = verifier;
        operator = committee;
        guardian = freezeGuardian;
        maxLockAmount = maximum;
    }

    modifier intact() {
        require(address(token).codehash == tokenHash);
        _;
    }

    function postBond(uint256 amount) external nonReentrant intact {
        require(msg.sender == operator && amount > 0);
        uint256 beforeBalance = token.balanceOf(address(this));
        token.safeTransferFrom(operator, address(this), amount);
        require(token.balanceOf(address(this)) == beforeBalance + amount);
        bond += amount;
    }

    function withdrawFreeBond(uint256 amount) external nonReentrant intact {
        require(msg.sender == operator && amount <= bond - reserved);
        bond -= amount;
        token.safeTransfer(operator, amount);
    }

    function lock(uint64 amount, bytes calldata recipient) external nonReentrant intact returns (uint64 id) {
        require(!paused && amount >= 10 && amount <= maxLockAmount && amount <= bond - reserved);
        require(recipient.length > 0 && recipient.length <= 256);
        id = nextId++;
        uint64 deadline = uint64(block.timestamp) + 1 days;
        deposits[id] = Deposit(msg.sender, amount, deadline, keccak256(recipient));
        reserved += amount;
        uint256 beforeBalance = token.balanceOf(address(pending));
        token.safeTransferFrom(msg.sender, address(pending), amount);
        require(token.balanceOf(address(pending)) == beforeBalance + amount);
        emit Requested(id, msg.sender, recipient, deadline, amount);
    }

    function commit(uint64 id, bytes calldata recipient) external nonReentrant intact {
        Deposit memory d = deposits[id];
        require(msg.sender == operator && !paused && d.amount != 0 && block.timestamp < d.deadline);
        require(keccak256(recipient) == d.recipient);
        delete deposits[id];
        reserved -= d.amount;
        backing += d.amount;
        uint64 nonce = nextNonce++;
        uint256 beforeBalance = token.balanceOf(address(this));
        pending.pay(token, address(this), d.amount);
        require(token.balanceOf(address(this)) == beforeBalance + d.amount);
        lockRecord[nonce] = Record(d.holder, d.amount, d.recipient);
        emit Committed(id, nonce);
        emit IPFTLockV1.Locked(nonce, address(pending), d.recipient, recipient, d.amount);
    }

    // The slash stays permanently outside backing and withdrawable bond.
    // Neither the caller nor the operator can redirect a refund.
    function refund(uint64 id) external nonReentrant intact {
        Deposit memory d = deposits[id];
        require(d.amount != 0 && block.timestamp >= d.deadline);
        delete deposits[id];
        reserved -= d.amount;
        bond -= d.amount;
        slashed += d.amount;
        paused = true;
        uint256 beforeBalance = token.balanceOf(d.holder);
        pending.pay(token, d.holder, d.amount);
        require(token.balanceOf(d.holder) == beforeBalance + d.amount);
        emit TimedOut(id, d.amount);
    }

    function freezeExports() external {
        require(msg.sender == guardian);
        exportsFrozen = true;
    }

    function release(bytes calldata values, bytes calldata proof)
        external
        nonReentrant
        intact
        returns (bytes32 withdrawal)
    {
        require(!exportsFrozen);
        (address to, uint256 amount, bytes32 w, bytes32 b, bytes32 digest) =
            finalityVerifier.verifyAndConsume(values, proof);
        require(to != address(0) && amount > 0 && amount <= backing && !withdrawals[w] && !burns[b]);
        withdrawals[w] = true;
        burns[b] = true;
        backing -= amount;
        uint256 beforeBalance = token.balanceOf(to);
        uint256 vaultBefore = token.balanceOf(address(this));
        token.safeTransfer(to, amount);
        require(token.balanceOf(to) == beforeBalance + amount && token.balanceOf(address(this)) + amount == vaultBefore);
        emit IPFTLockV1.Released(w, b, digest, to, amount);
        return w;
    }
}
