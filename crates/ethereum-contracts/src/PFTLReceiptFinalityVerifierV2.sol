// SPDX-License-Identifier: MIT OR Apache-2.0
pragma solidity ^0.8.24;

import {PFTLUniswapPrimaryMarketV2, IPFTLReceiptCancellationContext} from "./PFTLUniswapPrimaryMarketV2.sol";

interface IPFTLReceiptSP1VerifierV2 {
    function VERIFIER_HASH() external view returns (bytes32);
    function verifyProof(bytes32 programVKey, bytes calldata publicValues, bytes calldata proofBytes) external view;
}

/// @notice Proof-native, ownerless verifier for PFTL primary-mint receipts.
///
/// The SP1 guest authenticates finality and receipt inclusion. Each segment
/// starts with the committee and epoch stored for its parent checkpoint.
/// Receipt consumption and the controller mint or cancellation share one transaction.
contract PFTLReceiptFinalityVerifierV2 is IPFTLReceiptCancellationContext {
    struct Config {
        IPFTLReceiptSP1VerifierV2 sp1Verifier;
        bytes32 sp1VerifierRuntimeCodeHash;
        bytes4 sp1ProofSelector;
        bytes32 baseRouteConfigCommitment;
        bytes32 initialAuthority;
        bytes32 pftlChainIdHash;
        bytes32 pftlGenesisHashCommitment;
        uint32 pftlProtocolVersion;
        bytes32 routeIdCommitment;
        bytes32 nativeNavAssetIdCommitment;
        bytes32 settlementAssetIdCommitment;
        uint256 destinationChainId;
        address controller;
        address wrappedToken;
        bytes32 wrappedTokenRuntimeCodeHash;
        uint256 maxProofBytes;
        uint256 maxPublicValuesBytes;
        /// Ancestry anchor. Every accepted proof must prove a chain rooted here.
        bytes32 ancestryAnchorCommitment;
        uint64 ancestryAnchorHeight;
    }

    /// The V1 static tuple prefix followed by the V2 segment and domain words.
    struct ReceiptPublicValues {
        uint32 proofProgramVersion;
        bytes32 pftlChainIdHash;
        bytes32 pftlGenesisHashCommitment;
        uint32 pftlProtocolVersion;
        bytes32 committeeRootCommitment;
        bytes32 committeeTransitionCommitment;
        bytes32 finalizedBlockCommitment;
        bytes32 finalizedStateRootCommitment;
        uint64 routeEpoch;
        bytes32 policyHashCommitment;
        bytes32 routeIdCommitment;
        bytes32 routeTrustClass;
        bytes32 routeConfigDigestCommitment;
        bytes32 nativeNavAssetIdCommitment;
        bytes32 settlementAssetIdCommitment;
        uint64 pricingNavEpoch;
        bytes32 pricingReservePacketHashCommitment;
        bytes32 sourceWalletCommitment;
        bytes32 sourceReceiptRootCommitment;
        bytes32 sourceReceiptHashCommitment;
        bytes32 acceptedReceiptCode;
        bytes32 packetDigest;
        uint256 destinationChainId;
        address controller;
        address wrappedToken;
        address recipient;
        uint256 mintAmountAtoms;
        uint256 settlementValueAtoms;
        bytes32 packetNonce;
        uint64 deadline;
        uint64 sourceHeight;
        bytes32 priorCheckpointCommitment;
        bytes32 resultingCheckpointCommitment;
        uint64 finalizedHeight;
        bytes32 proofNullifier;
        bytes32 ancestrySegmentCommitment;
        bytes32 receiptIdentifier;
        bytes32 startingAuthority;
        bytes32 resultingAuthority;
        uint64 priorHeight;
        bytes32 baseRouteConfigCommitment;
    }

    struct CheckpointPublicValues {
        uint32 proofProgramVersion;
        bytes32 pftlChainIdHash;
        bytes32 pftlGenesisHashCommitment;
        uint32 pftlProtocolVersion;
        bytes32 priorCheckpointCommitment;
        bytes32 resultingCheckpointCommitment;
        uint64 finalizedHeight;
        bytes32 proofNullifier;
        bytes32 ancestrySegmentCommitment;
        bytes32 startingAuthority;
        bytes32 resultingAuthority;
        uint64 priorHeight;
    }

    error ZeroAddress(bytes32 field);
    error ZeroValue(bytes32 field);
    error WrongBinding(bytes32 field);
    error ProofTooLarge(uint256 actual, uint256 maximum);
    error PublicValuesTooLarge(uint256 actual, uint256 maximum);
    error NonCanonicalPublicValues();
    /// Ancestry failures are their own error class so they cannot be read as ordering.
    error WrongAuthority(bytes32 claimed, bytes32 pinned);
    error AbsentAncestrySegment();
    error UnknownPriorCheckpoint(bytes32 checkpoint);
    error StaleCheckpoint(uint64 actual, uint64 pinnedTip);
    error ProofAlreadyConsumed(bytes32 nullifier);
    error ReceiptAlreadyConsumed(bytes32 receiptIdentifier);

    event ReceiptAccepted(
        bytes32 indexed receiptIdentifier,
        bytes32 indexed packetDigest,
        bytes32 indexed proofNullifier,
        address recipient,
        uint256 mintAmountAtoms,
        uint64 finalizedHeight
    );
    event ReceiptCancelled(
        bytes32 indexed receiptIdentifier, bytes32 indexed packetDigest, bytes32 indexed proofNullifier
    );
    event CheckpointAdvanced(
        bytes32 indexed priorCheckpointCommitment, bytes32 indexed resultingCheckpointCommitment, uint64 finalizedHeight
    );

    bytes32 public constant TRUST_CLASS_TRUSTLESS_FINALITY = keccak256("TRUSTLESS_FINALITY");
    bytes32 public constant ACCEPTED_EXPORT_RECEIPT_CODE = keccak256("export_debit");

    IPFTLReceiptSP1VerifierV2 public immutable sp1Verifier;
    bytes32 public constant programVKey = 0x00eb578a039cbaa6131137971d0e6c8cc70e5fc1ccf5c0ef3dc6c1ea45d872a0;
    bytes32 public immutable sp1RuntimeCodeHash;
    bytes4 public immutable sp1ProofSelector;
    bytes32 public immutable baseRouteConfigCommitment;
    mapping(bytes32 => bytes32) public checkpointAuthority;
    bytes32 private activeReceipt;
    bytes32 private activeSenderCommitment;
    bool private activeCancellation;
    bytes32 public immutable pftlChainIdHash;
    bytes32 public immutable pftlGenesisHashCommitment;
    uint32 public immutable pftlProtocolVersion;
    bytes32 public immutable routeIdCommitment;
    bytes32 public immutable nativeNavAssetIdCommitment;
    bytes32 public immutable settlementAssetIdCommitment;
    uint256 public immutable destinationChainId;
    address public immutable controller;
    address public immutable wrappedToken;
    bytes32 public immutable wrappedTokenRuntimeCodeHash;
    uint256 public immutable maxProofBytes;
    uint256 public immutable maxPublicValuesBytes;
    /// Immutable ancestry anchor. No function can change these.
    bytes32 public immutable ancestryAnchorCommitment;
    uint64 public immutable ancestryAnchorHeight;

    /// The single stored tip. Ordering is judged against this and nothing else.
    bytes32 public pinnedTipCommitment;
    uint64 public pinnedTipHeight;
    /// Height at which a checkpoint first advanced the canonical tip.
    mapping(bytes32 => uint64) public canonicalCheckpointHeight;
    mapping(bytes32 => bool) public consumedProofNullifier;
    mapping(bytes32 => bool) public consumedReceiptIdentifier;

    constructor(Config memory config) {
        if (address(config.sp1Verifier).code.length == 0) revert ZeroAddress("sp1_verifier");
        if (config.controller == address(0)) revert ZeroAddress("controller");
        if (config.wrappedToken == address(0)) revert ZeroAddress("wrapped_token");
        if (
            config.baseRouteConfigCommitment == bytes32(0) || config.initialAuthority == bytes32(0)
                || config.pftlChainIdHash == bytes32(0) || config.pftlGenesisHashCommitment == bytes32(0)
                || config.pftlProtocolVersion == 0 || config.routeIdCommitment == bytes32(0)
                || config.nativeNavAssetIdCommitment == bytes32(0) || config.settlementAssetIdCommitment == bytes32(0)
                || config.destinationChainId == 0 || config.wrappedTokenRuntimeCodeHash == bytes32(0)
                || config.ancestryAnchorCommitment == bytes32(0) || config.ancestryAnchorHeight == 0
        ) revert ZeroValue("constructor");
        if (config.destinationChainId != block.chainid) revert WrongBinding("destination_chain_id");
        if (config.wrappedToken.codehash != config.wrappedTokenRuntimeCodeHash) {
            revert WrongBinding("wrapped_token_code_hash");
        }

        // SP1 v6.3.1 encodes a selector, three public-input words and eight proof words.
        if (config.maxProofBytes < 356 || config.maxPublicValuesBytes < 1312) revert WrongBinding("size_limits");
        if (address(config.sp1Verifier).codehash != config.sp1VerifierRuntimeCodeHash) revert WrongBinding("sp1_code");
        if (config.sp1ProofSelector == 0 || bytes4(config.sp1Verifier.VERIFIER_HASH()) != config.sp1ProofSelector) {
            revert WrongBinding("sp1_selector");
        }
        (bool acceptsEmpty,) = address(config.sp1Verifier)
            .staticcall(abi.encodeCall(IPFTLReceiptSP1VerifierV2.verifyProof, (programVKey, bytes(""), bytes(""))));
        if (acceptsEmpty) revert WrongBinding("sp1_empty_proof");

        sp1ProofSelector = config.sp1ProofSelector;
        sp1Verifier = config.sp1Verifier;
        sp1RuntimeCodeHash = config.sp1VerifierRuntimeCodeHash;
        baseRouteConfigCommitment = config.baseRouteConfigCommitment;
        checkpointAuthority[config.ancestryAnchorCommitment] = config.initialAuthority;
        pftlChainIdHash = config.pftlChainIdHash;
        pftlGenesisHashCommitment = config.pftlGenesisHashCommitment;
        pftlProtocolVersion = config.pftlProtocolVersion;
        routeIdCommitment = config.routeIdCommitment;
        nativeNavAssetIdCommitment = config.nativeNavAssetIdCommitment;
        settlementAssetIdCommitment = config.settlementAssetIdCommitment;
        destinationChainId = config.destinationChainId;
        controller = config.controller;
        wrappedToken = config.wrappedToken;
        wrappedTokenRuntimeCodeHash = config.wrappedTokenRuntimeCodeHash;
        maxProofBytes = config.maxProofBytes;
        maxPublicValuesBytes = config.maxPublicValuesBytes;
        ancestryAnchorCommitment = config.ancestryAnchorCommitment;
        ancestryAnchorHeight = config.ancestryAnchorHeight;

        pinnedTipCommitment = config.ancestryAnchorCommitment;
        pinnedTipHeight = config.ancestryAnchorHeight;
        canonicalCheckpointHeight[config.ancestryAnchorCommitment] = config.ancestryAnchorHeight;
    }

    function routeTrustClass() external pure returns (bytes32) {
        return TRUST_CLASS_TRUSTLESS_FINALITY;
    }

    /// Verify and consume one export while the controller mints its packet.
    function verifyAndMint(
        bytes calldata publicValues,
        bytes calldata proofBytes,
        PFTLUniswapPrimaryMarketV2.MintPacket calldata packet
    ) external returns (bytes32 receiptIdentifier) {
        return _consumeReceipt(publicValues, proofBytes, packet, false);
    }

    /// Verify the same export while the controller emits the expired-packet refund event.
    function verifyAndCancelExpired(
        bytes calldata publicValues,
        bytes calldata proofBytes,
        PFTLUniswapPrimaryMarketV2.MintPacket calldata packet
    ) external returns (bytes32 receiptIdentifier) {
        return _consumeReceipt(publicValues, proofBytes, packet, true);
    }

    function _consumeReceipt(
        bytes calldata publicValues,
        bytes calldata proofBytes,
        PFTLUniswapPrimaryMarketV2.MintPacket calldata packet,
        bool cancel
    ) private returns (bytes32 receiptIdentifier) {
        if (activeReceipt != bytes32(0)) {
            revert WrongBinding("receipt_in_progress");
        }
        _verifyProof(publicValues, proofBytes);
        ReceiptPublicValues memory decoded = abi.decode(publicValues, (ReceiptPublicValues));
        if (keccak256(publicValues) != keccak256(abi.encode(decoded))) revert NonCanonicalPublicValues();
        _requireReceiptBindings(decoded);
        _requireAncestry(
            decoded.priorCheckpointCommitment,
            decoded.priorHeight,
            decoded.finalizedHeight,
            decoded.ancestrySegmentCommitment,
            decoded.startingAuthority,
            decoded.resultingAuthority
        );
        if (consumedReceiptIdentifier[decoded.receiptIdentifier]) {
            revert ReceiptAlreadyConsumed(decoded.receiptIdentifier);
        }
        if (consumedProofNullifier[decoded.proofNullifier]) {
            revert ProofAlreadyConsumed(decoded.proofNullifier);
        }

        consumedProofNullifier[decoded.proofNullifier] = true;
        consumedReceiptIdentifier[decoded.receiptIdentifier] = true;
        _advanceTipIfStrictlyGreater(
            decoded.priorCheckpointCommitment,
            decoded.resultingCheckpointCommitment,
            decoded.finalizedHeight,
            decoded.resultingAuthority
        );

        activeReceipt = keccak256(
            abi.encode(
                decoded.sourceReceiptRootCommitment,
                decoded.sourceReceiptHashCommitment,
                decoded.routeConfigDigestCommitment,
                decoded.packetDigest
            )
        );
        PFTLUniswapPrimaryMarketV2 market = PFTLUniswapPrimaryMarketV2(controller);
        if (cancel) {
            activeSenderCommitment = decoded.sourceWalletCommitment;
            activeCancellation = true;
        }
        bytes32 digest = cancel ? market.cancelExpiredPacket(packet) : market.consumeMintOnly(packet);
        if (digest != decoded.packetDigest) revert WrongBinding("packet_digest");
        delete activeReceipt;
        delete activeSenderCommitment;
        delete activeCancellation;
        receiptIdentifier = decoded.receiptIdentifier;
        if (cancel) {
            emit ReceiptCancelled(receiptIdentifier, decoded.packetDigest, decoded.proofNullifier);
            return receiptIdentifier;
        }
        emit ReceiptAccepted(
            receiptIdentifier,
            decoded.packetDigest,
            decoded.proofNullifier,
            decoded.recipient,
            decoded.mintAmountAtoms,
            decoded.finalizedHeight
        );
    }

    function activeCancellationContext(bytes32 receiptKey) external view returns (bytes32 routeId, bytes32 sender) {
        if (msg.sender != controller || !activeCancellation || activeReceipt == bytes32(0)
            || activeReceipt != receiptKey || activeSenderCommitment == bytes32(0)) {
            revert WrongBinding("cancel_context");
        }
        return (routeIdCommitment, activeSenderCommitment);
    }

    function isReceiptAccepted(
        bytes calldata root,
        bytes calldata receiptHash,
        bytes calldata routeDigest,
        bytes32 trustClass,
        bytes32 packetDigest
    ) external view returns (bool) {
        return msg.sender == controller && activeReceipt != bytes32(0) && trustClass == TRUST_CLASS_TRUSTLESS_FINALITY
            && activeReceipt
                == keccak256(abi.encode(keccak256(root), keccak256(receiptHash), keccak256(routeDigest), packetDigest));
    }

    /// @notice Advance the stored tip. Requires ancestry AND a strictly greater height.
    function advanceCheckpoint(bytes calldata publicValues, bytes calldata proofBytes) external {
        _verifyProof(publicValues, proofBytes);
        CheckpointPublicValues memory decoded = abi.decode(publicValues, (CheckpointPublicValues));
        if (keccak256(publicValues) != keccak256(abi.encode(decoded))) revert NonCanonicalPublicValues();
        if (
            decoded.proofProgramVersion != 2 || decoded.pftlChainIdHash != pftlChainIdHash
                || decoded.pftlGenesisHashCommitment != pftlGenesisHashCommitment
                || decoded.pftlProtocolVersion != pftlProtocolVersion
                || decoded.resultingCheckpointCommitment == bytes32(0) || decoded.proofNullifier == bytes32(0)
        ) revert WrongBinding("checkpoint");

        _requireAncestry(
            decoded.priorCheckpointCommitment,
            decoded.priorHeight,
            decoded.finalizedHeight,
            decoded.ancestrySegmentCommitment,
            decoded.startingAuthority,
            decoded.resultingAuthority
        );
        if (decoded.priorCheckpointCommitment != pinnedTipCommitment) {
            revert UnknownPriorCheckpoint(decoded.priorCheckpointCommitment);
        }
        if (consumedProofNullifier[decoded.proofNullifier]) {
            revert ProofAlreadyConsumed(decoded.proofNullifier);
        }

        consumedProofNullifier[decoded.proofNullifier] = true;
        _recordCheckpoint(
            decoded.priorCheckpointCommitment,
            decoded.resultingCheckpointCommitment,
            decoded.finalizedHeight,
            decoded.resultingAuthority
        );
    }

    function isReceiptConsumed(bytes32 receiptIdentifier) external view returns (bool) {
        return consumedReceiptIdentifier[receiptIdentifier];
    }

    function _requireAncestry(
        bytes32 prior,
        uint64 height,
        uint64 finalizedHeight,
        bytes32 segment,
        bytes32 starting,
        bytes32 resulting
    ) private view {
        if (segment == bytes32(0)) revert AbsentAncestrySegment();
        bytes32 trusted = checkpointAuthority[prior];
        if (trusted == bytes32(0) || canonicalCheckpointHeight[prior] != height) revert UnknownPriorCheckpoint(prior);
        if (finalizedHeight <= height) revert StaleCheckpoint(finalizedHeight, height);
        if (starting != trusted) revert WrongAuthority(starting, trusted);
        if (resulting == bytes32(0)) revert ZeroValue("resulting_authority");
    }

    function _advanceTipIfStrictlyGreater(bytes32 prior, bytes32 resulting, uint64 finalizedHeight, bytes32 authority)
        private
    {
        // Multiple receipts can share an already canonical block. An old
        // committee or fork may never introduce a new child of a retired tip.
        if (canonicalCheckpointHeight[resulting] != 0) {
            if (canonicalCheckpointHeight[resulting] != finalizedHeight || checkpointAuthority[resulting] != authority)
            {
                revert WrongBinding("recorded_checkpoint");
            }
            return;
        }
        if (prior != pinnedTipCommitment) revert UnknownPriorCheckpoint(prior);
        _recordCheckpoint(prior, resulting, finalizedHeight, authority);
    }

    function _recordCheckpoint(bytes32 prior, bytes32 resulting, uint64 finalizedHeight, bytes32 authority) private {
        if (canonicalCheckpointHeight[resulting] != 0) revert WrongBinding("recorded_checkpoint");
        if (finalizedHeight <= pinnedTipHeight) revert StaleCheckpoint(finalizedHeight, pinnedTipHeight);
        checkpointAuthority[resulting] = authority;
        pinnedTipCommitment = resulting;
        pinnedTipHeight = finalizedHeight;
        canonicalCheckpointHeight[resulting] = finalizedHeight;
        emit CheckpointAdvanced(prior, resulting, finalizedHeight);
    }

    function _requireReceiptBindings(ReceiptPublicValues memory decoded) private view {
        if (
            decoded.proofProgramVersion != 2 || decoded.pftlChainIdHash != pftlChainIdHash
                || decoded.pftlGenesisHashCommitment != pftlGenesisHashCommitment
                || decoded.pftlProtocolVersion != pftlProtocolVersion || decoded.routeIdCommitment != routeIdCommitment
                || decoded.nativeNavAssetIdCommitment != nativeNavAssetIdCommitment
                || decoded.settlementAssetIdCommitment != settlementAssetIdCommitment
                || decoded.routeTrustClass != TRUST_CLASS_TRUSTLESS_FINALITY
                || decoded.acceptedReceiptCode != ACCEPTED_EXPORT_RECEIPT_CODE
                || decoded.destinationChainId != destinationChainId || decoded.destinationChainId != block.chainid
                || decoded.controller != controller || decoded.wrappedToken != wrappedToken
                || decoded.packetDigest == bytes32(0) || decoded.recipient == address(0) || decoded.mintAmountAtoms == 0
                || decoded.settlementValueAtoms == 0 || decoded.packetNonce == bytes32(0) || decoded.deadline == 0
                || decoded.sourceHeight == 0 || decoded.resultingCheckpointCommitment == bytes32(0)
                || decoded.proofNullifier == bytes32(0) || decoded.receiptIdentifier == bytes32(0)
        ) revert WrongBinding("receipt");
        if (
            decoded.routeConfigDigestCommitment == bytes32(0)
                || decoded.baseRouteConfigCommitment != baseRouteConfigCommitment
                || decoded.committeeRootCommitment == bytes32(0) || decoded.committeeTransitionCommitment == bytes32(0)
                || decoded.finalizedBlockCommitment != decoded.resultingCheckpointCommitment
                || decoded.finalizedStateRootCommitment == bytes32(0) || decoded.pricingNavEpoch == 0
                || decoded.pricingReservePacketHashCommitment == bytes32(0)
                || decoded.sourceWalletCommitment == bytes32(0) || decoded.sourceReceiptRootCommitment == bytes32(0)
                || decoded.sourceReceiptHashCommitment == bytes32(0)
        ) revert WrongBinding("receipt_commitments");
        if (controller.code.length == 0) revert WrongBinding("controller_code");
        if (wrappedToken.codehash != wrappedTokenRuntimeCodeHash) revert WrongBinding("wrapped_token_code_hash");
    }

    function _verifyProof(bytes calldata publicValues, bytes calldata proofBytes) private view {
        if (proofBytes.length == 0 || proofBytes.length > maxProofBytes) {
            revert ProofTooLarge(proofBytes.length, maxProofBytes);
        }
        if (publicValues.length == 0 || publicValues.length > maxPublicValuesBytes) {
            revert PublicValuesTooLarge(publicValues.length, maxPublicValuesBytes);
        }
        if (address(sp1Verifier).codehash != sp1RuntimeCodeHash) revert WrongBinding("sp1_code");
        if (proofBytes.length < 4 || bytes4(proofBytes[:4]) != sp1ProofSelector) revert WrongBinding("sp1_selector");
        sp1Verifier.verifyProof(programVKey, publicValues, proofBytes);
    }
}
