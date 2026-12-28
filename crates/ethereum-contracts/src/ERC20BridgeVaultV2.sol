// SPDX-License-Identifier: MIT OR Apache-2.0
pragma solidity ^0.8.24;

interface IERC20BridgeTokenV2 {
    function balanceOf(address account) external view returns (uint256);
    function transfer(address to, uint256 amount) external returns (bool);
    function transferFrom(address from, address to, uint256 amount) external returns (bool);
}

interface IPFTLFinalityVerifierV1 {
    function verifyAndConsume(bytes calldata publicValues, bytes calldata proofBytes)
        external
        returns (
            address recipient,
            uint256 amount,
            bytes32 withdrawalIdCommitment,
            bytes32 burnTxIdCommitment,
            bytes32 packetDigest
        );
}

interface IArcDepositRejectionVerifierV1 {
    function verifyDepositRejection(bytes calldata publicValues, bytes calldata proof)
        external view returns (bytes32 routeBinding, bytes32 depositId);
}

interface IArbSysPfUsdcV1 {
    function sendTxToL1(address destination, bytes calldata data) external payable returns (uint256);
}

interface IPfUsdcIngressAnchorV1 {
    function recordDepositV1(
        bytes32 depositId,
        address depositor,
        bytes32 pftlRecipientHash,
        string calldata pftlRecipient,
        uint256 amount,
        bytes32 nonce,
        bytes32 routeBinding,
        uint256 sourceChainId,
        address vault,
        address token
    ) external;
}

/// @notice Proof-native pfUSDC vault. No signer committee or challenge window
///         participates in a Tier-4 withdrawal.
contract ERC20BridgeVaultV2 {
    error NotOwner();
    error ZeroAddress(bytes32 field);
    error VaultPaused();
    error InvalidAmount();
    error DepositNotRefundable(bytes32 depositId);

    struct RefundableDeposit {
        address depositor;
        bool refunded;
        uint256 amount;
        bytes32 routeBinding;
    }
    event DepositAccumulated(bytes32 indexed depositId, uint256 expiresAt, bytes32 accumulator);
    event RejectedDepositRefunded(bytes32 indexed depositId, address indexed depositor, uint256 amount);
    error RecipientTextEmpty();
    error RecipientTextTooLong(uint256 length);
    error RouteBindingRequired();
    error IngressCommitmentFailed();
    error DuplicateDeposit(bytes32 depositId);
    error WithdrawalAlreadyConsumed(bytes32 withdrawalIdCommitment);
    error BurnAlreadyConsumed(bytes32 burnTxIdCommitment);
    error TokenTransferFailed();
    error TokenTransferFromFailed();
    error UnexpectedTokenBalanceDelta(uint256 expected, uint256 actual);

    event OwnershipTransferred(address indexed previousOwner, address indexed newOwner);
    event PausedSet(bool paused);
    event ERC20BridgeDepositedV2(
        bytes32 indexed depositId,
        address indexed depositor,
        bytes32 indexed pftlRecipientHash,
        string pftlRecipient,
        uint256 amount,
        bytes32 nonce,
        bytes32 routeBinding,
        uint256 sourceChainId,
        address vault,
        address token
    );
    event ProofNativeWithdrawal(
        bytes32 indexed withdrawalIdCommitment,
        bytes32 indexed burnTxIdCommitment,
        bytes32 indexed packetDigest,
        address recipient,
        uint256 amount
    );
    event Tier4IngressCommitment(bytes32 indexed depositId, uint256 indexed outputIndex, address indexed anchor);

    uint256 public constant DEPOSIT_WINDOW = 7 days;
    uint256 public constant MAX_PFTL_RECIPIENT_BYTES = 256;

    IERC20BridgeTokenV2 public immutable token;
    IArbSysPfUsdcV1 public immutable arbSys;
    address public immutable ingressAnchor;
    bool public immutable directIngress;
    IPFTLFinalityVerifierV1 public finalityVerifier;
    bytes32 public immutable tokenRuntimeCodeHash;
    address public owner;
    bool public paused;
    uint256 private reentrancyLock;

    mapping(bytes32 => bool) public depositSeen;
    mapping(bytes32 => bool) public consumedWithdrawalIdCommitment;
    mapping(bytes32 => bool) public consumedBurnTxIdCommitment;

    // The token is immutable for the lifetime of every deposit in this map.
    mapping(bytes32 => RefundableDeposit) public refundableDeposits;
    mapping(bytes32 => uint256) public depositExpiresAt;
    bytes32 public depositAccumulator;

    modifier onlyOwner() {
        if (msg.sender != owner) revert NotOwner();
        _;
    }

    modifier nonReentrant() {
        if (reentrancyLock != 0) revert("reentrant");
        reentrancyLock = 1;
        _;
        reentrancyLock = 0;
    }

    constructor(
        IERC20BridgeTokenV2 token_,
        IPFTLFinalityVerifierV1 finalityVerifier_,
        bytes32 tokenRuntimeCodeHash_,
        IArbSysPfUsdcV1 arbSys_,
        address ingressAnchor_,
        address initialOwner
    ) {
        if (address(token_) == address(0)) revert ZeroAddress("token");
        if (address(finalityVerifier_) == address(0)) revert ZeroAddress("finality_verifier");
        if (ingressAnchor_ == address(0)) revert ZeroAddress("ingress_anchor");
        if (initialOwner == address(0)) revert ZeroAddress("owner");
        if (tokenRuntimeCodeHash_ == bytes32(0) || address(token_).codehash != tokenRuntimeCodeHash_) {
            revert ZeroAddress("token_code_hash");
        }
        token = token_;
        arbSys = arbSys_;
        ingressAnchor = ingressAnchor_;
        directIngress = address(arbSys_) == address(0);
        finalityVerifier = finalityVerifier_;
        tokenRuntimeCodeHash = tokenRuntimeCodeHash_;
        owner = initialOwner;
        emit OwnershipTransferred(address(0), initialOwner);
    }

    function transferOwnership(address newOwner) external onlyOwner {
        if (newOwner == address(0)) revert ZeroAddress("owner");
        emit OwnershipTransferred(owner, newOwner);
        owner = newOwner;
    }

    function setPaused(bool paused_) external onlyOwner {
        paused = paused_;
        emit PausedSet(paused_);
    }

    function depositV2(uint256 amount, string calldata pftlRecipient, bytes32 nonce, bytes32 routeBinding)
        external
        nonReentrant
        returns (bytes32 depositId)
    {
        if (paused) revert VaultPaused();
        if (amount == 0 || (directIngress && amount > type(uint64).max)) revert InvalidAmount();
        bytes calldata recipientBytes = bytes(pftlRecipient);
        if (recipientBytes.length == 0) revert RecipientTextEmpty();
        if (recipientBytes.length > MAX_PFTL_RECIPIENT_BYTES) revert RecipientTextTooLong(recipientBytes.length);
        if (routeBinding == bytes32(0)) revert RouteBindingRequired();
        bytes32 recipientHash = keccak256(recipientBytes);
        depositId = keccak256(
            abi.encode(
                "postfiat.erc20_bridge.deposit.v2",
                block.chainid,
                address(this),
                address(token),
                msg.sender,
                amount,
                recipientHash,
                nonce,
                routeBinding
            )
        );
        if (depositSeen[depositId]) revert DuplicateDeposit(depositId);
        depositSeen[depositId] = true;
        if (directIngress) {
            refundableDeposits[depositId] = RefundableDeposit(msg.sender, false, amount, routeBinding);
        }
        uint256 beforeBalance = token.balanceOf(address(this));
        if (!token.transferFrom(msg.sender, address(this), amount)) revert TokenTransferFromFailed();
        uint256 received = token.balanceOf(address(this)) - beforeBalance;
        if (received != amount) revert UnexpectedTokenBalanceDelta(amount, received);
        _emitDeposit(depositId, recipientHash, pftlRecipient, amount, nonce, routeBinding);
        _commitDeposit(depositId, recipientHash, pftlRecipient, amount, nonce, routeBinding);
        if (directIngress) {
            uint256 expiry = block.timestamp + DEPOSIT_WINDOW;
            depositExpiresAt[depositId] = expiry;
            depositAccumulator = keccak256(abi.encode("PFTL-ARC-DEPOSITS-V1", depositAccumulator, depositId, expiry));
            emit DepositAccumulated(depositId, expiry, depositAccumulator);
        }
    }

    function _commitDeposit(
        bytes32 depositId,
        bytes32 recipientHash,
        string calldata pftlRecipient,
        uint256 amount,
        bytes32 nonce,
        bytes32 routeBinding
    ) private {
        bytes memory commitment = abi.encodeCall(
            IPfUsdcIngressAnchorV1.recordDepositV1,
            (
                depositId,
                msg.sender,
                recipientHash,
                pftlRecipient,
                amount,
                nonce,
                routeBinding,
                block.chainid,
                address(this),
                address(token)
            )
        );
        uint256 outputIndex = 0;
        if (directIngress) {
            (bool accepted,) = ingressAnchor.call(commitment);
            if (!accepted) revert IngressCommitmentFailed();
        } else {
            try arbSys.sendTxToL1(ingressAnchor, commitment) returns (uint256 index) {
                outputIndex = index;
            } catch {
                revert IngressCommitmentFailed();
            }
        }
        emit Tier4IngressCommitment(depositId, outputIndex, ingressAnchor);
    }

    function withdrawWithProof(bytes calldata publicValues, bytes calldata proofBytes)
        external
        nonReentrant
        returns (bytes32 withdrawalIdCommitment)
    {
        if (paused) revert VaultPaused();
        (
            address recipient,
            uint256 amount,
            bytes32 withdrawalCommitment,
            bytes32 burnCommitment,
            bytes32 packetDigest
        ) = finalityVerifier.verifyAndConsume(publicValues, proofBytes);
        if (amount == 0 || recipient == address(0)) revert InvalidAmount();
        if (consumedWithdrawalIdCommitment[withdrawalCommitment]) {
            revert WithdrawalAlreadyConsumed(withdrawalCommitment);
        }
        if (consumedBurnTxIdCommitment[burnCommitment]) revert BurnAlreadyConsumed(burnCommitment);
        consumedWithdrawalIdCommitment[withdrawalCommitment] = true;
        consumedBurnTxIdCommitment[burnCommitment] = true;

        _payExact(recipient, amount);
        emit ProofNativeWithdrawal(withdrawalCommitment, burnCommitment, packetDigest, recipient, amount);
        return withdrawalCommitment;
    }

    function refundRejectedDeposit(bytes calldata publicValues, bytes calldata proof) external nonReentrant {
        _refund(publicValues, proof, false);
    }

    /// A timeout requires a finalized, permanent PFTL exclusion. An absence
    /// at one checkpoint cannot rule out a later claim.
    function refundExpiredDeposit(bytes calldata publicValues, bytes calldata proof) external nonReentrant {
        _refund(publicValues, proof, true);
    }

    function _refund(bytes calldata publicValues, bytes calldata proof, bool timeout) private {
        (bytes32 route, bytes32 id) = IArcDepositRejectionVerifierV1(address(finalityVerifier))
            .verifyDepositRejection(publicValues, proof);
        RefundableDeposit storage deposit = refundableDeposits[id];
        if (deposit.depositor == address(0) || deposit.refunded) revert DepositNotRefundable(id);
        bytes32 expectedRoute = deposit.routeBinding;
        if (timeout) {
            uint256 expiry = depositExpiresAt[id];
            if (expiry == 0 || block.timestamp < expiry) revert DepositNotRefundable(id);
            expectedRoute = keccak256(abi.encodePacked("PFTL-ARC-TIMEOUT-V1", bytes1(0), expectedRoute));
        }
        if (expectedRoute != route) revert DepositNotRefundable(id);
        deposit.refunded = true;
        _payExact(deposit.depositor, deposit.amount);
        emit RejectedDepositRefunded(id, deposit.depositor, deposit.amount);
    }

    function _payExact(address recipient, uint256 amount) private {
        uint256 vaultBefore = token.balanceOf(address(this));
        uint256 recipientBefore = token.balanceOf(recipient);
        if (!token.transfer(recipient, amount)) revert TokenTransferFailed();
        uint256 vaultDelta = vaultBefore - token.balanceOf(address(this));
        uint256 recipientDelta = token.balanceOf(recipient) - recipientBefore;
        if (vaultDelta != amount) revert UnexpectedTokenBalanceDelta(amount, vaultDelta);
        if (recipientDelta != amount) revert UnexpectedTokenBalanceDelta(amount, recipientDelta);
    }

    function _emitDeposit(
        bytes32 depositId,
        bytes32 recipientHash,
        string calldata pftlRecipient,
        uint256 amount,
        bytes32 nonce,
        bytes32 routeBinding
    ) private {
        emit ERC20BridgeDepositedV2(
            depositId,
            msg.sender,
            recipientHash,
            pftlRecipient,
            amount,
            nonce,
            routeBinding,
            block.chainid,
            address(this),
            address(token)
        );
    }
}
