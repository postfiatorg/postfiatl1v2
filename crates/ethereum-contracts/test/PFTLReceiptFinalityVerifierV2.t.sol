// SPDX-License-Identifier: MIT OR Apache-2.0
pragma solidity ^0.8.24;

import {
    IPFTLReceiptSP1VerifierV2,
    PFTLReceiptFinalityVerifierV2 as Verifier
} from "../src/PFTLReceiptFinalityVerifierV2.sol";
import {
    IA666WrappedToken,
    IPFTLReceiptFinalityVerifierV1,
    PFTLUniswapPrimaryMarketV2 as Market
} from "../src/PFTLUniswapPrimaryMarketV2.sol";

import {MockReceiptFinalityVerifier} from "./PFTLUniswapPrimaryMarketV2.t.sol";

interface VmExport {
    function readFile(string calldata path) external view returns (string memory);
    function parseJsonBytes32(string calldata json, string calldata key) external pure returns (bytes32);
    function etch(address target, bytes calldata runtime) external;
    function readFileBinary(string calldata path) external view returns (bytes memory);
    function expectRevert(bytes calldata reason) external;
    function computeCreateAddress(address deployer, uint256 nonce) external pure returns (address);
    function getNonce(address account) external view returns (uint64);
}

// Contract tests model a successful SP1 call by registering the exact output.
contract OutputFixture is IPFTLReceiptSP1VerifierV2 {
    mapping(bytes32 => bool) private allowed;

    function allow(bytes memory values) external {
        allowed[keccak256(values)] = true;
    }

    function verifyProof(bytes32, bytes calldata values, bytes calldata proof) external view {
        require(allowed[keccak256(values)] && keccak256(proof) == keccak256(hex"0102"), "proof rejected");
    }
}

contract MintFixture is IA666WrappedToken {
    uint8 public constant decimals = 6;
    mapping(address => uint256) public balanceOf;
    bool public fail;

    function failMint(bool value) external {
        fail = value;
    }

    function mint(address to, uint256 amount) external {
        require(!fail, "token refused");
        balanceOf[to] += amount;
    }

    function burnFromBridge(address, uint256) external pure {
        revert();
    }
}

// Exercise the production mint body in an isolated EVM without touching a pause flag.
contract OpenMintFixture is Market {
    constructor(IA666WrappedToken t, IPFTLReceiptFinalityVerifierV1 v, Config memory c) Market(t, v, c) {}

    function consumeMintOnly(MintPacket calldata p) external override nonReentrant returns (bytes32) {
        return _consumeMintOnly(p);
    }
}

contract PFTLReceiptFinalityVerifierV2Test {
    VmExport constant vm = VmExport(address(uint160(uint256(keccak256("hevm cheat code")))));
    OutputFixture sp1;
    MintFixture token;
    Market market;
    Verifier verifier;
    bytes32 constant ANCHOR = bytes32(uint256(100));
    bytes32 constant AUTH = bytes32(uint256(777));
    bytes32 constant CHILD = bytes32(uint256(101));
    bytes32 constant ID = bytes32(uint256(18));

    function field(uint256 n) internal pure returns (bytes memory) {
        return abi.encodePacked(bytes32(n), bytes16(0));
    }

    function setUp() public {
        makeMarket(false);
    }

    function makeMarket(bool useProductionPause) private {
        sp1 = new OutputFixture();
        token = new MintFixture();
        address controller = vm.computeCreateAddress(address(this), vm.getNonce(address(this)) + 1);
        verifier = new Verifier(
            Verifier.Config({
                sp1Verifier: sp1,
                baseRouteConfigCommitment: keccak256(field(8)),
                initialAuthority: AUTH,
                pftlChainIdHash: bytes32(uint256(2)),
                pftlGenesisHashCommitment: bytes32(uint256(3)),
                pftlProtocolVersion: 1,
                routeIdCommitment: bytes32(uint256(35)),
                nativeNavAssetIdCommitment: keccak256(field(36)),
                settlementAssetIdCommitment: keccak256(field(37)),
                destinationChainId: block.chainid,
                controller: controller,
                wrappedToken: address(token),
                wrappedTokenRuntimeCodeHash: address(token).codehash,
                maxProofBytes: 1024,
                maxPublicValuesBytes: 8192,
                ancestryAnchorCommitment: ANCHOR,
                ancestryAnchorHeight: 50
            })
        );
        Market.Config memory config = Market.Config(
            block.chainid, field(37), field(36), bytes32(uint256(1)), 2_000_000e6, 250_000e6, address(this)
        );
        IPFTLReceiptFinalityVerifierV1 checker = IPFTLReceiptFinalityVerifierV1(address(verifier));
        market = useProductionPause ? new Market(token, checker, config) : new OpenMintFixture(token, checker, config);
        require(address(market) == controller, "fixture address");
    }

    function packet() internal view returns (Market.MintPacket memory p) {
        p.routeConfigDigest = field(9);
        p.sourcePacketHash = field(20);
        p.reservationId = field(21);
        p.sourceReceiptHash = field(14);
        p.sourceReceiptRoot = field(13);
        p.nativeNavAssetId = field(36);
        p.settlementAssetId = field(37);
        p.pricingReservePacketHash = field(11);
        p.policyHashCommitment = bytes32(uint256(8));
        p.routeEpoch = 2;
        p.pricingNavEpoch = 1;
        p.deadline = uint64(block.timestamp + 3600);
        p.nonce = bytes32(uint256(17));
        p.destinationChainId = block.chainid;
        p.destinationController = address(market);
        p.wrappedToken = address(token);
        p.ethereumRecipient = address(16);
        p.mintAmountAtoms = 1e6;
        p.settlementValueAtoms = 1_002_000;
    }

    function values(Market.MintPacket memory p) internal view returns (Verifier.ReceiptPublicValues memory v) {
        v.proofProgramVersion = 2;
        v.pftlChainIdHash = verifier.pftlChainIdHash();
        v.pftlGenesisHashCommitment = verifier.pftlGenesisHashCommitment();
        v.pftlProtocolVersion = 1;
        v.routeIdCommitment = verifier.routeIdCommitment();
        v.routeTrustClass = verifier.TRUST_CLASS_TRUSTLESS_FINALITY();
        v.committeeRootCommitment = bytes32(uint256(4));
        v.committeeTransitionCommitment = keccak256("");
        v.ancestrySegmentCommitment = bytes32(uint256(888));
        v.startingAuthority = AUTH;
        v.resultingAuthority = AUTH;
        v.finalizedBlockCommitment = CHILD;
        v.finalizedStateRootCommitment = bytes32(uint256(7));
        v.routeEpoch = p.routeEpoch;
        v.policyHashCommitment = p.policyHashCommitment;
        v.baseRouteConfigCommitment = keccak256(field(8));
        v.routeConfigDigestCommitment = keccak256(p.routeConfigDigest);
        v.nativeNavAssetIdCommitment = keccak256(p.nativeNavAssetId);
        v.settlementAssetIdCommitment = keccak256(p.settlementAssetId);
        v.pricingNavEpoch = p.pricingNavEpoch;
        v.pricingReservePacketHashCommitment = keccak256(p.pricingReservePacketHash);
        v.sourceWalletCommitment = bytes32(uint256(12));
        v.sourceReceiptRootCommitment = keccak256(p.sourceReceiptRoot);
        v.sourceReceiptHashCommitment = keccak256(p.sourceReceiptHash);
        v.acceptedReceiptCode = verifier.ACCEPTED_EXPORT_RECEIPT_CODE();
        v.packetDigest = market.packetDigest(p);
        v.destinationChainId = block.chainid;
        v.controller = address(market);
        v.wrappedToken = address(token);
        v.recipient = p.ethereumRecipient;
        v.mintAmountAtoms = p.mintAmountAtoms;
        v.settlementValueAtoms = p.settlementValueAtoms;
        v.packetNonce = p.nonce;
        v.deadline = p.deadline;
        v.sourceHeight = 51;
        v.priorCheckpointCommitment = ANCHOR;
        v.priorHeight = 50;
        v.resultingCheckpointCommitment = CHILD;
        v.finalizedHeight = 51;
        v.receiptIdentifier = ID;
        v.proofNullifier = bytes32(uint256(19));
    }

    function testValidAncestryMintsExactlyOnce() public {
        Market.MintPacket memory p = packet();
        bytes memory v = abi.encode(values(p));
        sp1.allow(v);
        require(verifier.verifyAndMint(v, hex"0102", p) == ID);
        require(verifier.pinnedTipCommitment() == CHILD && verifier.checkpointAuthority(CHILD) == AUTH);
        vm.expectRevert(abi.encodeWithSelector(Verifier.ReceiptAlreadyConsumed.selector, ID));
        verifier.verifyAndMint(v, hex"0102", p);
        require(
            market.totalMintedAtoms() == p.mintAmountAtoms && token.balanceOf(p.ethereumRecipient) == p.mintAmountAtoms
        );
    }

    function testRejectsMadeUpCommittee() public {
        Market.MintPacket memory p = packet();
        Verifier.ReceiptPublicValues memory v = values(p);
        v.startingAuthority = bytes32(uint256(999));
        sp1.allow(abi.encode(v));
        vm.expectRevert(abi.encodeWithSelector(Verifier.WrongAuthority.selector, v.startingAuthority, AUTH));
        verifier.verifyAndMint(abi.encode(v), hex"0102", p);
        require(verifier.pinnedTipCommitment() == ANCHOR);
    }

    function testRejectsSameReceiptReProvedAgainstLaterCheckpoint() public {
        Market.MintPacket memory p = packet();
        Verifier.ReceiptPublicValues memory v = values(p);
        sp1.allow(abi.encode(v));
        verifier.verifyAndMint(abi.encode(v), hex"0102", p);
        v.priorCheckpointCommitment = CHILD;
        v.priorHeight = 51;
        v.finalizedHeight = 52;
        v.finalizedBlockCommitment = bytes32(uint256(102));
        v.resultingCheckpointCommitment = v.finalizedBlockCommitment;
        v.proofNullifier = bytes32(uint256(22));
        sp1.allow(abi.encode(v));
        vm.expectRevert(abi.encodeWithSelector(Verifier.ReceiptAlreadyConsumed.selector, ID));
        verifier.verifyAndMint(abi.encode(v), hex"0102", p);
        require(verifier.pinnedTipCommitment() == CHILD && market.totalMintedAtoms() == p.mintAmountAtoms);
    }

    function testRevertedMintRollsBackAndCanRetry() public {
        Market.MintPacket memory p = packet();
        Verifier.ReceiptPublicValues memory v = values(p);
        bytes memory encoded = abi.encode(v);
        sp1.allow(encoded);
        token.failMint(true);
        vm.expectRevert(bytes("token refused"));
        verifier.verifyAndMint(encoded, hex"0102", p);
        require(!verifier.consumedReceiptIdentifier(ID) && !verifier.consumedProofNullifier(v.proofNullifier));
        require(verifier.pinnedTipCommitment() == ANCHOR && verifier.checkpointAuthority(CHILD) == 0);
        require(
            !market.consumedPacket(v.packetDigest) && market.totalMintedAtoms() == 0
                && token.balanceOf(p.ethereumRecipient) == 0
        );
        token.failMint(false);
        verifier.verifyAndMint(encoded, hex"0102", p);
        require(token.balanceOf(p.ethereumRecipient) == p.mintAmountAtoms);
    }

    function testPlantedAcceptanceCannotAuthorizeMint() public {
        Market.MintPacket memory p = packet();
        bytes32 digest = market.packetDigest(p);
        MockReceiptFinalityVerifier retired = new MockReceiptFinalityVerifier();
        retired.setAccepted(digest, true);
        require(
            retired.isReceiptAccepted(
                p.sourceReceiptRoot,
                p.sourceReceiptHash,
                p.routeConfigDigest,
                verifier.TRUST_CLASS_TRUSTLESS_FINALITY(),
                digest
            ),
            "planted record missing"
        );
        bytes memory encoded = abi.encode(values(p));
        vm.expectRevert(bytes("proof rejected"));
        verifier.verifyAndMint(encoded, hex"0102", p);
        vm.expectRevert(abi.encodeWithSelector(Market.ReceiptNotAccepted.selector, digest));
        market.consumeMintOnly(p);
        require(!verifier.consumedReceiptIdentifier(ID) && market.totalMintedAtoms() == 0);
    }

    function testChangedPacketOrRouteRejected() public {
        Market.MintPacket memory original = packet();
        bytes memory encoded = abi.encode(values(original));
        sp1.allow(encoded);
        for (uint256 i; i < 8; ++i) {
            Market.MintPacket memory p = packet();
            if (i == 0) p.ethereumRecipient = address(900);
            if (i == 1) ++p.mintAmountAtoms;
            if (i == 2) p.wrappedToken = address(901);
            if (i == 3) p.destinationController = address(902);
            if (i == 4) p.routeConfigDigest = field(903);
            if (i == 5) ++p.destinationChainId;
            if (i == 6) p.sourceReceiptRoot = field(904);
            if (i == 7) p.sourceReceiptHash = field(905);
            (bool ok,) = address(verifier).call(abi.encodeCall(verifier.verifyAndMint, (encoded, hex"0102", p)));
            require(!ok && !verifier.consumedReceiptIdentifier(ID));
        }
        require(market.totalMintedAtoms() == 0);
    }

    function checkpoint(uint64 height) internal view returns (Verifier.CheckpointPublicValues memory c) {
        c.proofProgramVersion = 2;
        c.pftlChainIdHash = verifier.pftlChainIdHash();
        c.pftlGenesisHashCommitment = verifier.pftlGenesisHashCommitment();
        c.pftlProtocolVersion = 1;
        c.priorCheckpointCommitment = verifier.pinnedTipCommitment();
        c.priorHeight = verifier.pinnedTipHeight();
        c.resultingCheckpointCommitment = bytes32(uint256(height + 100));
        c.finalizedHeight = height;
        c.proofNullifier = keccak256(abi.encode(height, c.priorCheckpointCommitment));
        c.ancestrySegmentCommitment = bytes32(uint256(888));
        c.startingAuthority = AUTH;
        c.resultingAuthority = AUTH;
    }

    function testStaleCheckpointRejected() public {
        bytes memory above = abi.encode(checkpoint(60));
        sp1.allow(above);
        verifier.advanceCheckpoint(above, hex"0102");
        for (uint64 h = 59; h <= 60; ++h) {
            bytes memory stale = abi.encode(checkpoint(h));
            sp1.allow(stale);
            vm.expectRevert(abi.encodeWithSelector(Verifier.StaleCheckpoint.selector, h, 60));
            verifier.advanceCheckpoint(stale, hex"0102");
        }
        require(verifier.pinnedTipHeight() == 60 && verifier.pinnedTipCommitment() == bytes32(uint256(160)));
    }

    /// Both sides use the identical 20 bps public values that the signed
    /// synthetic witness produced. Only the external SP1 call is a double.
    function testSignedExportMintsThroughBoundController() public {
        bytes memory encoded = vm.readFileBinary("test/fixtures/navcoin-export-values.bin");
        Verifier.ReceiptPublicValues memory v = abi.decode(encoded, (Verifier.ReceiptPublicValues));
        vm.etch(v.wrappedToken, address(token).code);
        bytes32 startingRoot = keccak256(
            hex"daf3984f65566d7cba18f9d256e41a3d559d0ee3af55b816ce8178e64434323cdb8a110fa915101677fc5244e1d8f488"
        );
        Verifier bound = new Verifier(
            Verifier.Config({
                sp1Verifier: sp1,
                initialAuthority: keccak256(abi.encodePacked(uint64(1), startingRoot)),
                baseRouteConfigCommitment: keccak256(repeated(0x10)),
                pftlChainIdHash: keccak256("export-qualification"),
                pftlGenesisHashCommitment: keccak256(repeated(0xab)),
                pftlProtocolVersion: 1,
                routeIdCommitment: keccak256("synthetic-export"),
                nativeNavAssetIdCommitment: keccak256(repeated(0x31)),
                settlementAssetIdCommitment: keccak256(repeated(0x32)),
                destinationChainId: 31337,
                controller: v.controller,
                wrappedToken: v.wrappedToken,
                wrappedTokenRuntimeCodeHash: v.wrappedToken.codehash,
                maxProofBytes: 1024,
                maxPublicValuesBytes: 8192,
                ancestryAnchorCommitment: keccak256(repeated(0x11)),
                ancestryAnchorHeight: 50
            })
        );
        Market.Config memory config = Market.Config(
            31337, repeated(0x32), repeated(0x31), bytes32(uint256(1)), 2_000_000e6, 250_000e6, address(this)
        );
        // Run the constructor at the destination committed by the signed fixture.
        vm.etch(
            v.controller,
            abi.encodePacked(type(OpenMintFixture).creationCode, abi.encode(v.wrappedToken, address(bound), config))
        );
        (bool ok, bytes memory runtime) = v.controller.call("");
        require(ok && runtime.length != 0, "fixture constructor");
        vm.etch(v.controller, runtime);

        Market.MintPacket memory p = Market.MintPacket({
            routeConfigDigest: hex"ec279538181a6fad7582b6c733b4cf5bd206db547fc33eb19def00d39397395cd4c7bca35b450f4b8a5ef8f24bc8cd3b",
            sourcePacketHash: repeated(0x26),
            reservationId: repeated(0x25),
            sourceReceiptHash: hex"bbb1eb952f241d9d0d61a2f50772d6ca353d92ec6112368cdd52dccce349e3676af41f408b6780dd71fe067f959def00",
            sourceReceiptRoot: hex"d1fd62a8d35753ae5820d1ca6a520c5b8aa502d1f75086e751328fd27aac260e2ad29ab91e242cd3728811d271bf50b8",
            settlementAssetId: repeated(0x32),
            nativeNavAssetId: repeated(0x31),
            pricingReservePacketHash: repeated(0x34),
            policyHashCommitment: v.policyHashCommitment,
            routeEpoch: 2,
            pricingNavEpoch: 1,
            deadline: 4_000_000_000,
            nonce: v.packetNonce,
            destinationChainId: 31337,
            destinationController: v.controller,
            wrappedToken: v.wrappedToken,
            ethereumRecipient: v.recipient,
            mintAmountAtoms: 1_000_000,
            settlementValueAtoms: 1_002_000
        });
        sp1.allow(encoded);
        bound.verifyAndMint(encoded, hex"0102", p);
        require(MintFixture(v.wrappedToken).balanceOf(p.ethereumRecipient) == 1_000_000);
        require(bound.pinnedTipHeight() == 52 && bound.consumedReceiptIdentifier(v.receiptIdentifier));
    }

    function repeated(bytes1 value) internal pure returns (bytes memory out) {
        out = new bytes(48);
        for (uint256 i; i < out.length; ++i) {
            out[i] = value;
        }
    }

    function testVerifierPinsRecordedGuestKey() public view {
        string memory info = vm.readFile("../../programs/pftl-uniswap-receipt-v2/program-info.json");
        require(verifier.programVKey() == vm.parseJsonBytes32(info, ".program_vkey"), "guest key differs");
    }

    function testSignedGuestTupleDecodes() public view {
        bytes memory encoded = vm.readFileBinary("test/fixtures/navcoin-export-values.bin");
        Verifier.ReceiptPublicValues memory v = abi.decode(encoded, (Verifier.ReceiptPublicValues));
        require(keccak256(encoded) == keccak256(abi.encode(v)));
        require(v.proofProgramVersion == 2 && v.routeIdCommitment == keccak256("synthetic-export"));
        require(v.destinationChainId == 31337 && v.controller == address(0x3333333333333333333333333333333333333333));
        require(v.wrappedToken == address(0x2222222222222222222222222222222222222222));
        require(v.recipient == address(0x4444444444444444444444444444444444444444));
        require(v.mintAmountAtoms == 1_000_000 && v.settlementValueAtoms == 1_002_000);
        require(v.priorHeight == 50 && v.finalizedHeight == 52 && v.sourceHeight == 52);
        require(v.startingAuthority == keccak256(abi.encodePacked(uint64(1), v.committeeRootCommitment)));
        require(v.resultingAuthority == v.startingAuthority);
        require(
            v.receiptIdentifier
                == keccak256(
                    abi.encodePacked(
                        "postfiat.pftl_uniswap.export_id.v2",
                        bytes1(0),
                        v.pftlChainIdHash,
                        v.pftlGenesisHashCommitment,
                        v.routeIdCommitment,
                        repeated(0x26),
                        uint64(31337),
                        v.controller,
                        v.wrappedToken,
                        v.recipient,
                        uint64(1_000_000)
                    )
                )
        );
    }

    function testGenuinePriorCannotIntroduceUnprovenCheckpoint() public {
        Verifier.CheckpointPublicValues memory c = checkpoint(60);
        sp1.allow(abi.encode(c));
        c.resultingCheckpointCommitment = bytes32(uint256(999));
        vm.expectRevert(bytes("proof rejected"));
        verifier.advanceCheckpoint(abi.encode(c), hex"0102");
        require(
            verifier.canonicalCheckpointHeight(c.resultingCheckpointCommitment) == 0
                && verifier.pinnedTipCommitment() == ANCHOR
        );
    }

    function testReusedProofNullifierRejected() public {
        Verifier.CheckpointPublicValues memory c = checkpoint(60);
        sp1.allow(abi.encode(c));
        verifier.advanceCheckpoint(abi.encode(c), hex"0102");
        bytes32 used = c.proofNullifier;
        c = checkpoint(70);
        c.proofNullifier = used;
        sp1.allow(abi.encode(c));
        vm.expectRevert(abi.encodeWithSelector(Verifier.ProofAlreadyConsumed.selector, used));
        verifier.advanceCheckpoint(abi.encode(c), hex"0102");
    }

    function testUnprovenValuesRejectedBeforeDecoding() public {
        vm.expectRevert(bytes("proof rejected"));
        verifier.advanceCheckpoint(hex"01", hex"ffff");
    }

    function testPausedProductionControllerPreservesReceipt() public {
        makeMarket(true);
        Market.MintPacket memory p = packet();
        bytes memory encoded = abi.encode(values(p));
        sp1.allow(encoded);
        require(market.mintPaused());
        vm.expectRevert(abi.encodeWithSelector(Market.MintingPaused.selector));
        verifier.verifyAndMint(encoded, hex"0102", p);
        require(!verifier.consumedReceiptIdentifier(ID) && verifier.pinnedTipCommitment() == ANCHOR);
        require(market.totalMintedAtoms() == 0);
    }

    function testDifferentBaseRouteCannotUseProof() public {
        Market.MintPacket memory p = packet();
        Verifier.ReceiptPublicValues memory v = values(p);
        v.baseRouteConfigCommitment = keccak256("other route");
        sp1.allow(abi.encode(v));
        vm.expectRevert(abi.encodeWithSelector(Verifier.WrongBinding.selector, bytes32("receipt_commitments")));
        verifier.verifyAndMint(abi.encode(v), hex"0102", p);
        require(!verifier.consumedReceiptIdentifier(ID));
    }

    function testUnknownPriorAndAbsentSegmentRejected() public {
        Verifier.CheckpointPublicValues memory c = checkpoint(60);
        c.priorCheckpointCommitment = bytes32(uint256(909));
        sp1.allow(abi.encode(c));
        vm.expectRevert(abi.encodeWithSelector(Verifier.UnknownPriorCheckpoint.selector, c.priorCheckpointCommitment));
        verifier.advanceCheckpoint(abi.encode(c), hex"0102");
        c = checkpoint(60);
        c.ancestrySegmentCommitment = 0;
        sp1.allow(abi.encode(c));
        vm.expectRevert(abi.encodeWithSelector(Verifier.AbsentAncestrySegment.selector));
        verifier.advanceCheckpoint(abi.encode(c), hex"0102");
    }
}
