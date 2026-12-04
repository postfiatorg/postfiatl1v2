// SPDX-License-Identifier: MIT OR Apache-2.0
pragma solidity ^0.8.24;

import {PFTLReceiptFinalityVerifierV2} from "../src/PFTLReceiptFinalityVerifierV2.sol";
import {PFTLReceiptFinalityVerifierV2Test} from "./PFTLReceiptFinalityVerifierV2.t.sol";

interface VmIssue373 {
    struct Log {
        bytes32[] topics;
        bytes data;
        address emitter;
    }
    function recordLogs() external;
    function getRecordedLogs() external returns (Log[] memory);
}

/// Issue #373, reported by goodalexander using a hand-written Lean model.
/// These tests execute the actual legacy contract with the existing synthetic
/// SP1 mock. They do not prove guest soundness or exercise deployed B24.
contract PFTLReceiptFinalityVerifierV2Issue373Test is PFTLReceiptFinalityVerifierV2Test {
    function testIssue373OlderAnchorReceiptAcceptedWithoutAdvancingTip() public {
        _advanceTo(60);
        _acceptWithoutMovingTip(_olderReceipt(ANCHOR));
    }

    function testIssue373HistoricalNonAnchorReceiptAcceptedWithoutAdvancingTip() public {
        _advanceTo(60);
        bytes32 historical = verifier.pinnedTipCommitment();
        _advanceTo(70);
        _acceptWithoutMovingTip(_olderReceipt(historical));
        require(verifier.canonicalCheckpointHeight(historical) == 60, "historical height changed");
    }

    function testIssue373OlderPriorCannotOverwriteCanonicalTarget() public {
        _advanceTo(60);
        PFTLReceiptFinalityVerifierV2.ReceiptPublicValues memory v = _olderReceipt(ANCHOR);
        v.resultingCheckpointCommitment = ANCHOR;
        _acceptWithoutMovingTip(v);
        require(verifier.canonicalCheckpointHeight(ANCHOR) == ANCHOR_HEIGHT, "anchor height changed");
    }

    function testIssue373CurrentPriorReceiptStillAdvancesFreshCheckpoint() public {
        _advanceTo(60);
        PFTLReceiptFinalityVerifierV2.ReceiptPublicValues memory v = _olderReceipt(verifier.pinnedTipCommitment());
        require(verifier.canonicalCheckpointHeight(v.resultingCheckpointCommitment) == 0, "target not fresh");
        require(verifier.verifyAndAccept(abi.encode(v), hex"0102") == v.receiptIdentifier, "wrong receipt");
        require(verifier.pinnedTipCommitment() == v.resultingCheckpointCommitment, "tip did not advance");
        require(verifier.pinnedTipHeight() == v.finalizedHeight, "tip height not advanced");
        require(
            verifier.canonicalCheckpointHeight(v.resultingCheckpointCommitment) == v.finalizedHeight,
            "new checkpoint not canonical"
        );
    }

    function testIssue373UnknownPriorStillRejectedWithoutConsumption() public {
        _advanceTo(60);
        PFTLReceiptFinalityVerifierV2.ReceiptPublicValues memory v = _olderReceipt(bytes32(uint256(9999)));
        vm.expectRevert(
            abi.encodeWithSelector(
                PFTLReceiptFinalityVerifierV2.UnknownPriorCheckpoint.selector, v.priorCheckpointCommitment
            )
        );
        verifier.verifyAndAccept(abi.encode(v), hex"0102");
        _assertUnconsumed(v);
    }

    function testIssue373OlderPriorStillRequiresValidProof() public {
        _advanceTo(60);
        PFTLReceiptFinalityVerifierV2.ReceiptPublicValues memory v = _olderReceipt(ANCHOR);
        vm.expectRevert(abi.encodeWithSignature("Error(string)", "bad mock proof"));
        verifier.verifyAndAccept(abi.encode(v), hex"ffff");
        _assertUnconsumed(v);
    }

    function testIssue373AcceptedOlderReceiptAndProofCannotReplay() public {
        _advanceTo(60);
        PFTLReceiptFinalityVerifierV2.ReceiptPublicValues memory v = _olderReceipt(ANCHOR);
        verifier.verifyAndAccept(abi.encode(v), hex"0102");
        vm.expectRevert(
            abi.encodeWithSelector(PFTLReceiptFinalityVerifierV2.ReceiptAlreadyConsumed.selector, v.receiptIdentifier)
        );
        verifier.verifyAndAccept(abi.encode(v), hex"0102");
        v.receiptIdentifier = bytes32(uint256(9998));
        vm.expectRevert(
            abi.encodeWithSelector(PFTLReceiptFinalityVerifierV2.ProofAlreadyConsumed.selector, v.proofNullifier)
        );
        verifier.verifyAndAccept(abi.encode(v), hex"0102");
        require(!verifier.consumedReceiptIdentifier(v.receiptIdentifier), "new receipt consumed on rejection");
    }

    function testIssue373ExplicitCheckpointAdvanceStillRejectsOlderPrior() public {
        _advanceTo(60);
        PFTLReceiptFinalityVerifierV2.CheckpointPublicValues memory c = _checkpoint(80);
        vm.expectRevert(abi.encodeWithSelector(PFTLReceiptFinalityVerifierV2.UnknownPriorCheckpoint.selector, ANCHOR));
        verifier.advanceCheckpoint(abi.encode(c), hex"0102");
        require(verifier.pinnedTipHeight() == 60, "explicit advance moved tip");
        require(!verifier.consumedProofNullifier(c.proofNullifier), "rejected checkpoint consumed proof");
    }

    function _advanceTo(uint64 height) internal {
        PFTLReceiptFinalityVerifierV2.CheckpointPublicValues memory c = _checkpoint(height);
        c.priorCheckpointCommitment = verifier.pinnedTipCommitment();
        verifier.advanceCheckpoint(abi.encode(c), hex"0102");
    }

    function _olderReceipt(bytes32 prior)
        internal
        view
        returns (PFTLReceiptFinalityVerifierV2.ReceiptPublicValues memory v)
    {
        v = _values();
        v.priorCheckpointCommitment = prior;
        v.finalizedHeight = 80;
        v.sourceHeight = 79;
    }

    function _acceptWithoutMovingTip(PFTLReceiptFinalityVerifierV2.ReceiptPublicValues memory v) internal {
        bytes32 tip = verifier.pinnedTipCommitment();
        uint64 height = verifier.pinnedTipHeight();
        uint64 targetHeight = verifier.canonicalCheckpointHeight(v.resultingCheckpointCommitment);
        VmIssue373 recorder = VmIssue373(address(vm));
        recorder.recordLogs();
        require(verifier.verifyAndAccept(abi.encode(v), hex"0102") == v.receiptIdentifier, "receipt not accepted");
        require(verifier.consumedReceiptIdentifier(v.receiptIdentifier), "receipt not consumed");
        require(verifier.consumedProofNullifier(v.proofNullifier), "proof not consumed");
        require(verifier.pinnedTipCommitment() == tip, "older-prior receipt changed pinned tip");
        require(verifier.pinnedTipHeight() == height, "older-prior receipt changed pinned height");
        require(
            verifier.canonicalCheckpointHeight(v.resultingCheckpointCommitment) == targetHeight,
            "older-prior receipt changed canonical map"
        );
        VmIssue373.Log[] memory logs = recorder.getRecordedLogs();
        require(logs.length == 1 && logs[0].emitter == address(verifier), "unexpected verifier event count");
        require(
            logs[0].topics[0] == keccak256("ReceiptAccepted(bytes32,bytes32,bytes32,address,uint256,uint64)"),
            "receipt event missing or checkpoint advanced"
        );
    }

    function _assertUnconsumed(PFTLReceiptFinalityVerifierV2.ReceiptPublicValues memory v) internal view {
        require(!verifier.consumedReceiptIdentifier(v.receiptIdentifier), "rejected receipt consumed");
        require(!verifier.consumedProofNullifier(v.proofNullifier), "rejected proof consumed");
        require(verifier.pinnedTipHeight() == 60, "rejection changed tip");
    }
}
