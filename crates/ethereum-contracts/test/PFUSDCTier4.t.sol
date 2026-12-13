// SPDX-License-Identifier: MIT OR Apache-2.0
pragma solidity ^0.8.24;

import {
    ERC20BridgeVaultV2,
    IArbSysPfUsdcV1,
    IERC20BridgeTokenV2,
    IPFTLFinalityVerifierV1,
    IPfUsdcIngressAnchorV1
} from "../src/ERC20BridgeVaultV2.sol";
import {PFTLFinalityVerifierV1, ISP1Verifier} from "../src/PFTLFinalityVerifierV1.sol";
import {PfUsdcIngressAnchorV1, IArbitrumBridgeV1, IArbitrumOutboxV1} from "../src/PfUsdcIngressAnchorV1.sol";
import {ArcPfUsdcDeploymentFactory} from "../src/ArcPfUsdcDeploymentFactory.sol";

contract Tier4MockToken is IERC20BridgeTokenV2 {
    bool public shortPay;
    function setShortPay(bool value) external { shortPay = value; }
    mapping(address => uint256) public balanceOf;
    mapping(address => mapping(address => uint256)) public allowance;

    function mint(address to, uint256 amount) external {
        balanceOf[to] += amount;
    }

    function approve(address spender, uint256 amount) external returns (bool) {
        allowance[msg.sender][spender] = amount;
        return true;
    }

    function transfer(address to, uint256 amount) external returns (bool) {
        balanceOf[msg.sender] -= amount;
        balanceOf[to] += shortPay ? amount - 1 : amount;
        return true;
    }

    function transferFrom(address from, address to, uint256 amount) external returns (bool) {
        allowance[from][msg.sender] -= amount;
        balanceOf[from] -= amount;
        balanceOf[to] += amount;
        return true;
    }
}

contract Tier4MockSP1Verifier is ISP1Verifier {
    bool public reject;

    function setReject(bool reject_) external {
        reject = reject_;
    }

    function verifyProof(bytes32, bytes calldata, bytes calldata) external view {
        require(!reject, "mock SP1 rejection");
    }
}

contract Tier4TemporaryFinality is IPFTLFinalityVerifierV1 {
    function verifyAndConsume(bytes calldata, bytes calldata)
        external
        pure
        returns (address, uint256, bytes32, bytes32, bytes32)
    {
        revert("temporary");
    }
}

contract Tier4FixedFinality is IPFTLFinalityVerifierV1 {
    address private immutable recipient;
    uint256 private immutable amount;

    constructor(address recipient_, uint256 amount_) {
        recipient = recipient_;
        amount = amount_;
    }

    function verifyAndConsume(bytes calldata, bytes calldata)
        external
        view
        returns (address, uint256, bytes32, bytes32, bytes32)
    {
        return (recipient, amount, keccak256("fee-withdrawal"), keccak256("fee-burn"), keccak256("fee-packet"));
    }
}

contract Tier4FeeToken is IERC20BridgeTokenV2 {
    mapping(address => uint256) public balanceOf;
    mapping(address => mapping(address => uint256)) public allowance;

    function mint(address to, uint256 amount) external {
        balanceOf[to] += amount;
    }

    function approve(address spender, uint256 amount) external returns (bool) {
        allowance[msg.sender][spender] = amount;
        return true;
    }

    function transfer(address to, uint256 amount) external returns (bool) {
        balanceOf[msg.sender] -= amount;
        balanceOf[to] += amount - 1;
        return true;
    }

    function transferFrom(address from, address to, uint256 amount) external returns (bool) {
        allowance[from][msg.sender] -= amount;
        balanceOf[from] -= amount;
        balanceOf[to] += amount - 1;
        return true;
    }
}

contract Tier4MockArbSys is IArbSysPfUsdcV1 {
    address public destination;
    bytes public data;
    uint256 public nextOutputIndex = 77;
    bool public reject;

    function setReject(bool reject_) external {
        reject = reject_;
    }

    function sendTxToL1(address destination_, bytes calldata data_) external payable returns (uint256) {
        require(!reject, "mock ArbSys rejection");
        destination = destination_;
        data = data_;
        return nextOutputIndex++;
    }
}

contract Tier4MockIngressAnchor is IPfUsdcIngressAnchorV1 {
    function recordDepositV1(
        bytes32,
        address,
        bytes32,
        string calldata,
        uint256,
        bytes32,
        bytes32,
        uint256,
        address,
        address
    ) external {}
}

contract Tier4MockBridge is IArbitrumBridgeV1 {
    address public activeOutbox;

    function setActiveOutbox(address outbox) external {
        activeOutbox = outbox;
    }
}

contract Tier4MockOutbox is IArbitrumOutboxV1 {
    address public l2ToL1Sender;

    function setL2ToL1Sender(address sender) external {
        l2ToL1Sender = sender;
    }

    function relay(address destination, bytes calldata data) external returns (bool, bytes memory) {
        return destination.call(data);
    }
}

/// Faithful replica of the routing, `addRoute`, and `freezeRoute` semantics of
/// `external/sp1-contracts/contracts/src/SP1VerifierGateway.sol` (the contract deployed on Arc
/// testnet at 0x532D3a80…). Kept in-test so the suite does not depend on `allow_paths`.
contract Tier4GatewayReplica is ISP1Verifier {
    struct VerifierRoute {
        address verifier;
        bool frozen;
    }

    error RouteNotFound(bytes4 selector);
    error RouteIsFrozen(bytes4 selector);
    error RouteAlreadyExists(address verifier);
    error SelectorCannotBeZero();
    error NotOwner();

    address public immutable owner;
    mapping(bytes4 => VerifierRoute) public routes;

    constructor(address initialOwner) {
        owner = initialOwner;
    }

    function verifyProof(bytes32 programVKey, bytes calldata publicValues, bytes calldata proofBytes) external view {
        bytes4 selector = bytes4(proofBytes[:4]);
        VerifierRoute memory route = routes[selector];
        if (route.verifier == address(0)) {
            revert RouteNotFound(selector);
        } else if (route.frozen) {
            revert RouteIsFrozen(selector);
        }
        ISP1Verifier(route.verifier).verifyProof(programVKey, publicValues, proofBytes);
    }

    function addRoute(address verifier) external {
        if (msg.sender != owner) revert NotOwner();
        bytes4 selector = bytes4(Tier4HashedVerifier(verifier).VERIFIER_HASH());
        if (selector == bytes4(0)) revert SelectorCannotBeZero();
        VerifierRoute storage route = routes[selector];
        if (route.verifier != address(0)) revert RouteAlreadyExists(route.verifier);
        route.verifier = verifier;
    }

    function freezeRoute(bytes4 selector) external {
        if (msg.sender != owner) revert NotOwner();
        VerifierRoute storage route = routes[selector];
        if (route.verifier == address(0)) revert RouteNotFound(selector);
        if (route.frozen) revert RouteIsFrozen(selector);
        route.frozen = true;
    }
}

/// Stand-in for a routed SP1 verifier. `strict` models the real Groth16 verifier (which rejects
/// anything that is not a valid proof); `!strict` models an attacker-supplied permissive contract.
contract Tier4HashedVerifier is ISP1Verifier {
    bytes32 private immutable verifierHash;
    bool private immutable strict;

    constructor(bytes32 verifierHash_, bool strict_) {
        verifierHash = verifierHash_;
        strict = strict_;
    }

    function VERIFIER_HASH() external view returns (bytes32) {
        return verifierHash;
    }

    function verifyProof(bytes32, bytes calldata, bytes calldata) external view {
        require(!strict, "groth16: invalid proof");
    }
}

interface Tier4Clock {
    function warp(uint256 time) external;
}

contract PFUSDCTier4Test {
    bytes private constant SCHEMA = "postfiat.pfusdc.egress_public_values.v1";
    bytes private constant CHECKPOINT_SCHEMA = "postfiat.pfusdc.checkpoint_public_values.v1";
    bytes32 private constant PROGRAM_VKEY = keccak256("program-vkey");
    address private constant RECIPIENT = address(0xBEEF);

    Tier4MockToken private token;
    Tier4MockSP1Verifier private sp1;
    PFTLFinalityVerifierV1 private verifier;
    ERC20BridgeVaultV2 private vault;
    Tier4MockArbSys private arbSys;
    Tier4MockIngressAnchor private ingressAnchor;
    bytes private genesis48;
    bytes private route48;
    bytes private asset48;
    bytes private initialCheckpoint48;
    bytes32 private initialCheckpoint;

    function setUp() public {
        token = new Tier4MockToken();
        sp1 = new Tier4MockSP1Verifier();
        arbSys = new Tier4MockArbSys();
        ingressAnchor = new Tier4MockIngressAnchor();
        genesis48 = _h48(0x11);
        route48 = _h48(0x22);
        asset48 = _h48(0x33);
        initialCheckpoint48 = _h48(0x10);
        initialCheckpoint = keccak256(initialCheckpoint48);

        Tier4TemporaryFinality temporaryFinality = new Tier4TemporaryFinality();
        ERC20BridgeVaultV2 temporaryVault = new ERC20BridgeVaultV2(
            token,
            IPFTLFinalityVerifierV1(address(temporaryFinality)),
            address(token).codehash,
            arbSys,
            address(ingressAnchor),
            address(this)
        );
        bytes32 vaultCodeHash = address(temporaryVault).codehash;
        verifier = _verifier(vaultCodeHash);
        vault = new ERC20BridgeVaultV2(
            token,
            IPFTLFinalityVerifierV1(address(verifier)),
            address(token).codehash,
            arbSys,
            address(ingressAnchor),
            address(this)
        );
        _assertEq(address(vault).codehash, vaultCodeHash, "vault code hash must be constructor-independent");
        token.mint(address(vault), 1_000_000);
    }

    function _verifier(bytes32 vaultCodeHash) private returns (PFTLFinalityVerifierV1) {
        PFTLFinalityVerifierV1.Config memory config = PFTLFinalityVerifierV1.Config({
            sp1Verifier: sp1,
            programVKey: PROGRAM_VKEY,
            pftlChainIdHash: keccak256(bytes("postfiat-tier4-test")),
            pftlGenesisHashCommitment: keccak256(genesis48),
            pftlProtocolVersion: 1,
            routeProfileHashCommitment: keccak256(route48),
            routeEpoch: 7,
            assetIdCommitment: keccak256(asset48),
            arbitrumChainId: uint64(block.chainid),
            vaultRuntimeCodeHash: vaultCodeHash,
            token: address(token),
            tokenRuntimeCodeHash: address(token).codehash,
            maxProofBytes: 4096,
            maxPublicValuesBytes: 16384,
            initialCheckpointCommitment: initialCheckpoint,
            initialFinalizedHeight: 10,
            initialCommitteeRootCommitment: keccak256(_h48(0x41))
        });
        return new PFTLFinalityVerifierV1(config);
    }

    function _directVault() private returns (ERC20BridgeVaultV2) {
        IArbSysPfUsdcV1 direct = IArbSysPfUsdcV1(address(0));
        ERC20BridgeVaultV2 template = new ERC20BridgeVaultV2(token,
            IPFTLFinalityVerifierV1(address(verifier)), address(token).codehash, direct, address(ingressAnchor), address(this));
        PFTLFinalityVerifierV1 v = _verifier(address(template).codehash);
        return new ERC20BridgeVaultV2(token,
            IPFTLFinalityVerifierV1(address(v)), address(token).codehash, direct, address(ingressAnchor), address(this));
    }

    function testExpiredNonAdmissionRequiresFinalExclusionAndPaysOnce() public {
        ERC20BridgeVaultV2 target = _directVault();
        Tier4Clock clock = Tier4Clock(address(uint160(uint256(keccak256("hevm cheat code")))));
        bytes32 route = 0x7e85699a3d915d61597d4e060cb0eabf5a375452e07462794176c1852ad8cbb9;
        // Shared with the Rust exit-root test.
        bytes32 timeoutRoute = 0xb558889d56a39d99629cb909881902e1e36c2bdc878114507899be827657a2a7;
        token.mint(address(this), 42);
        token.approve(address(target), 42);
        bytes32 id = target.depositV2(42, "alice", bytes32(uint256(1)), route);
        uint256 expiry = target.depositExpiresAt(id);
        require(expiry == block.timestamp + 7 days, "wrong deadline");
        bytes memory checkpoint = _checkpointPublicValues(initialCheckpoint48, _h48(0x44), 11, _h48(0x41), bytes(""));
        bytes memory values = abi.encodePacked("PFTL-ARC-REFUND-V1", route48, timeoutRoute, id, checkpoint);
        Tier4MockOutbox caller = new Tier4MockOutbox();
        bytes memory callData = abi.encodeCall(target.refundExpiredDeposit, (values, hex"4388a21c"));
        clock.warp(expiry - 1);
        (bool ok,) = caller.relay(address(target), callData);
        require(!ok, "early refund");
        (ok,) = caller.relay(address(target), abi.encodeCall(target.refundRejectedDeposit, (values, hex"4388a21c")));
        require(!ok, "timeout bypass through cancellation");
        clock.warp(expiry);
        // A claimed deposit has no valid PFTL exclusion proof.
        sp1.setReject(true);
        (ok,) = caller.relay(address(target), callData);
        require(!ok && token.balanceOf(address(target)) == 42, "paid without exclusion");
        sp1.setReject(false);
        target.setPaused(true);
        (ok,) = caller.relay(address(target), callData);
        require(ok && token.balanceOf(address(this)) == 42 && token.balanceOf(address(caller)) == 0, "wrong refund");
        (ok,) = caller.relay(address(target), callData);
        require(!ok && target.depositSeen(id), "replay");
        bytes memory normal = abi.encodePacked("PFTL-ARC-REFUND-V1", route48, route, id, checkpoint);
        (ok,) = caller.relay(address(target), abi.encodeCall(target.refundRejectedDeposit, (normal, hex"4388a21c")));
        require(!ok, "second refund through cancellation");
    }

    function testDirectDepositAccumulatorBindsOrderAndExpiry() public {
        ERC20BridgeVaultV2 target = _directVault();
        token.mint(address(this), 2);
        token.approve(address(target), 2);
        bytes32 accumulator;
        for (uint256 i; i < 2; ++i) {
            bytes32 id = target.depositV2(1, "alice", bytes32(i), keccak256("route"));
            accumulator = keccak256(abi.encode("PFTL-ARC-DEPOSITS-V1", accumulator, id, block.timestamp + 7 days));
            require(target.depositAccumulator() == accumulator, "wrong accumulator");
        }
    }

    function testPermissionlessRefundChecksFinalityPaysOriginalDepositorOnlyOnce() public {
        ERC20BridgeVaultV2 target = _directVault();
        bytes32 route = keccak256("refund-route");
        token.mint(address(this), 42);
        token.approve(address(target), 42);
        bytes32 id = target.depositV2(42, "alice", bytes32(uint256(1)), route);
        bytes memory checkpoint = _checkpointPublicValues(initialCheckpoint48, _h48(0x44), 11, _h48(0x41), bytes(""));
        bytes memory values = abi.encodePacked("PFTL-ARC-REFUND-V1", route48, route, id, checkpoint);
        Tier4MockOutbox caller = new Tier4MockOutbox();
        bytes memory callData = abi.encodeCall(target.refundRejectedDeposit, (values, hex"4388a21c"));
        sp1.setReject(true);
        (bool ok,) = caller.relay(address(target), callData);
        require(!ok && token.balanceOf(address(target)) == 42, "invalid proof paid");
        sp1.setReject(false);
        bytes memory wrong = abi.encodePacked("PFTL-ARC-REFUND-V1", route48, bytes32(uint256(1)), id, checkpoint);
        bytes memory reason;
        (ok, reason) = caller.relay(address(target), abi.encodeCall(target.refundRejectedDeposit, (wrong, hex"4388a21c")));
        require(!ok && bytes4(reason) == ERC20BridgeVaultV2.DepositNotRefundable.selector, "wrong route accepted");
        token.setShortPay(true);
        (ok, reason) = caller.relay(address(target), callData);
        require(!ok && keccak256(reason) == keccak256(abi.encodeWithSelector(
            ERC20BridgeVaultV2.UnexpectedTokenBalanceDelta.selector, 42, 41)), "wrong delta");
        (,bool refunded,,) = target.refundableDeposits(id);
        require(!refunded && token.balanceOf(address(target)) == 42, "partial payment persisted");
        token.setShortPay(false);
        target.setPaused(true);
        (ok,) = caller.relay(address(target), callData);
        require(ok && token.balanceOf(address(this)) == 42 && token.balanceOf(address(caller)) == 0, "wrong refund");
        (ok, reason) = caller.relay(address(target), callData);
        require(!ok && bytes4(reason) == ERC20BridgeVaultV2.DepositNotRefundable.selector && target.depositSeen(id), "refunded twice");
    }

    function testDepositEmitsCanonicalTier4SendAndRevertsAtomicallyWhenSendFails() public {
        token.mint(address(this), 1_000);
        token.approve(address(vault), 1_000);
        bytes32 nonce = keccak256("deposit-nonce");
        bytes32 routeBinding = keccak256("route-binding");
        bytes32 depositId = vault.depositV2(125, "pf-tier4-recipient", nonce, routeBinding);

        _assertTrue(arbSys.destination() == address(ingressAnchor), "ingress anchor destination");
        bytes memory expected = abi.encodeCall(
            IPfUsdcIngressAnchorV1.recordDepositV1,
            (
                depositId,
                address(this),
                keccak256(bytes("pf-tier4-recipient")),
                "pf-tier4-recipient",
                125,
                nonce,
                routeBinding,
                block.chainid,
                address(vault),
                address(token)
            )
        );
        _assertTrue(keccak256(arbSys.data()) == keccak256(expected), "canonical send calldata");

        arbSys.setReject(true);
        uint256 walletBefore = token.balanceOf(address(this));
        uint256 vaultBefore = token.balanceOf(address(vault));
        (bool ok,) = address(vault)
            .call(abi.encodeCall(ERC20BridgeVaultV2.depositV2, (100, "pf-rejected", bytes32(uint256(2)), routeBinding)));
        _assertTrue(!ok, "failed commitment must revert deposit");
        _assertEq(token.balanceOf(address(this)), walletBefore, "failed send refunds depositor");
        _assertEq(token.balanceOf(address(vault)), vaultBefore, "failed send leaves vault unchanged");
    }

    function testProductionIngressAnchorPinsOutboxSenderRouteAndReplay() public {
        Tier4MockBridge bridge = new Tier4MockBridge();
        Tier4MockOutbox outbox = new Tier4MockOutbox();
        bridge.setActiveOutbox(address(outbox));
        outbox.setL2ToL1Sender(address(vault));
        bytes32 routeBinding = keccak256("production-anchor-route");
        PfUsdcIngressAnchorV1 anchor =
            new PfUsdcIngressAnchorV1(bridge, address(vault), address(token), block.chainid, routeBinding);
        bytes32 depositId = keccak256("production-anchor-deposit");
        bytes memory callData = abi.encodeCall(
            IPfUsdcIngressAnchorV1.recordDepositV1,
            (
                depositId,
                address(this),
                keccak256(bytes("pf-production-recipient")),
                "pf-production-recipient",
                125,
                keccak256("production-anchor-nonce"),
                routeBinding,
                block.chainid,
                address(vault),
                address(token)
            )
        );
        (bool ok,) = outbox.relay(address(anchor), callData);
        _assertTrue(ok, "active outbox message accepted");
        _assertTrue(anchor.depositSeen(depositId), "anchor replay key consumed");

        (ok,) = outbox.relay(address(anchor), callData);
        _assertTrue(!ok, "duplicate anchor message rejected");
        outbox.setL2ToL1Sender(address(0xCAFE));
        bytes memory secondCall = abi.encodeCall(
            IPfUsdcIngressAnchorV1.recordDepositV1,
            (
                keccak256("second-production-anchor-deposit"),
                address(this),
                keccak256(bytes("pf-production-recipient")),
                "pf-production-recipient",
                125,
                keccak256("second-production-anchor-nonce"),
                routeBinding,
                block.chainid,
                address(vault),
                address(token)
            )
        );
        (ok,) = outbox.relay(address(anchor), secondCall);
        _assertTrue(!ok, "wrong L2 sender rejected");
    }

    function testProductionIngressAnchorRuntimeHashDoesNotDependOnRouteBinding() public {
        Tier4MockBridge bridge = new Tier4MockBridge();
        PfUsdcIngressAnchorV1 first =
            new PfUsdcIngressAnchorV1(bridge, address(vault), address(token), block.chainid, keccak256("route-a"));
        PfUsdcIngressAnchorV1 second =
            new PfUsdcIngressAnchorV1(bridge, address(vault), address(token), block.chainid, keccak256("route-b"));
        _assertEq(
            address(first).codehash, address(second).codehash, "route binding must not change anchor runtime hash"
        );
        _assertTrue(
            first.governedRouteBinding() != second.governedRouteBinding(), "route binding remains instance-pinned"
        );
    }

    function testArcDirectIngressPinsVaultAndRevertsAtomicallyOnWrongRoute() public {
        ArcPfUsdcDeploymentFactory factory = new ArcPfUsdcDeploymentFactory();
        Tier4TemporaryFinality temporary = new Tier4TemporaryFinality();
        bytes32 routeBinding = keccak256("arc-direct-route");
        Tier4MockOutbox unauthorizedCaller = new Tier4MockOutbox();
        (bool unauthorizedFactoryOk,) = unauthorizedCaller.relay(
            address(factory),
            abi.encodeCall(
                ArcPfUsdcDeploymentFactory.deploy,
                (token, IPFTLFinalityVerifierV1(address(temporary)), routeBinding, address(this))
            )
        );
        _assertTrue(!unauthorizedFactoryOk, "non-deployer factory call accepted");
        (PfUsdcIngressAnchorV1 directAnchor, ERC20BridgeVaultV2 directVault) =
            factory.deploy(token, temporary, routeBinding, address(this));

        (bool factoryReplayOk,) = address(factory)
            .call(
                abi.encodeCall(
                    ArcPfUsdcDeploymentFactory.deploy,
                    (token, IPFTLFinalityVerifierV1(address(temporary)), routeBinding, address(this))
                )
            );
        _assertTrue(!factoryReplayOk, "direct factory replay accepted");

        _assertTrue(directAnchor.directIngress(), "anchor direct mode disabled");
        _assertTrue(directVault.directIngress(), "vault direct mode disabled");
        _assertTrue(directAnchor.l2Vault() == address(directVault), "anchor vault binding");

        token.mint(address(this), 2_000_000);
        token.approve(address(directVault), 2_000_000);
        bytes32 depositId =
            directVault.depositV2(1_000_000, "pf-arc-recipient", keccak256("arc-direct-nonce"), routeBinding);
        _assertTrue(directAnchor.depositSeen(depositId), "direct anchor omitted deposit");
        _assertEq(token.balanceOf(address(directVault)), 1_000_000, "direct vault pull");

        uint256 walletBefore = token.balanceOf(address(this));
        uint256 vaultBefore = token.balanceOf(address(directVault));
        (bool ok,) = address(directVault)
            .call(
                abi.encodeCall(
                    ERC20BridgeVaultV2.depositV2,
                    (500_000, "pf-arc-recipient", keccak256("wrong-route-nonce"), keccak256("wrong-route"))
                )
            );
        _assertTrue(!ok, "wrong direct route accepted");
        _assertEq(token.balanceOf(address(this)), walletBefore, "failed direct deposit changed wallet");
        _assertEq(token.balanceOf(address(directVault)), vaultBefore, "failed direct deposit changed vault");

        bytes memory unauthorized = abi.encodeCall(
            IPfUsdcIngressAnchorV1.recordDepositV1,
            (
                keccak256("forged-direct-id"),
                address(this),
                keccak256(bytes("pf-arc-recipient")),
                "pf-arc-recipient",
                1,
                keccak256("forged-direct-nonce"),
                routeBinding,
                block.chainid,
                address(directVault),
                address(token)
            )
        );
        (ok,) = address(directAnchor).call(unauthorized);
        _assertTrue(!ok, "non-vault direct anchor caller accepted");
    }

    function testProofNativeWithdrawalPaysExactlyAndConsumesReplayKeys() public {
        bytes memory publicValues = _publicValues(address(vault), true, 11, _h48(0x44), _h32(0x99));
        uint256 vaultBefore = token.balanceOf(address(vault));
        uint256 recipientBefore = token.balanceOf(RECIPIENT);

        bytes32 withdrawalCommitment = vault.withdrawWithProof(publicValues, hex"01020304");

        _assertEq(token.balanceOf(address(vault)), vaultBefore - 125, "vault debit");
        _assertEq(token.balanceOf(RECIPIENT), recipientBefore + 125, "recipient credit");
        _assertTrue(vault.consumedWithdrawalIdCommitment(withdrawalCommitment), "withdrawal consumed");
        _assertEq(verifier.latestFinalizedHeight(), 11, "checkpoint height");
        _expectWithdrawRevert(publicValues, hex"01020304");
    }

    function testRejectedReceiptCodeCannotReachSP1OrMoveMoney() public {
        bytes memory publicValues = _publicValues(address(vault), false, 11, _h48(0x44), _h32(0x99));
        uint256 beforeBalance = token.balanceOf(address(vault));
        _expectWithdrawRevert(publicValues, hex"01020304");
        _assertEq(token.balanceOf(address(vault)), beforeBalance, "rejected vault unchanged");
        _assertEq(token.balanceOf(RECIPIENT), 0, "rejected recipient unchanged");
    }

    function testWrongVaultAndInvalidSP1ProofFailBeforeMutation() public {
        bytes memory wrongVault = _publicValues(address(0xCAFE), true, 11, _h48(0x44), _h32(0x99));
        _expectWithdrawRevert(wrongVault, hex"01020304");

        sp1.setReject(true);
        bytes memory publicValues = _publicValues(address(vault), true, 11, _h48(0x44), _h32(0x99));
        _expectWithdrawRevert(publicValues, hex"01020304");
        _assertEq(verifier.latestFinalizedHeight(), 10, "invalid proof checkpoint unchanged");
        _assertEq(token.balanceOf(RECIPIENT), 0, "invalid proof recipient unchanged");
    }

    function testUnprovedCommitteeChangeFailsBeforeMutation() public {
        bytes memory publicValues =
            _publicValuesWithCommittee(address(vault), true, 11, _h48(0x44), _h32(0x99), _h48(0x42), bytes(""));
        _expectWithdrawRevert(publicValues, hex"01020304");
        _assertEq(verifier.latestFinalizedHeight(), 10, "committee mismatch checkpoint unchanged");
        _assertEq(token.balanceOf(RECIPIENT), 0, "committee mismatch recipient unchanged");
    }

    function testProvedCommitteeChangeMustStartAtStoredCommitteeRoot() public {
        bytes memory wrongStart =
            _publicValuesWithCommittee(address(vault), true, 11, _h48(0x44), _h32(0x98), _h48(0x42), _h48(0x40));
        _expectWithdrawRevert(wrongStart, hex"01020304");

        bytes memory provedTransition =
            _publicValuesWithCommittee(address(vault), true, 11, _h48(0x44), _h32(0x99), _h48(0x42), _h48(0x41));
        vault.withdrawWithProof(provedTransition, hex"01020304");
        _assertEq(
            verifier.latestCommitteeRootCommitment(), keccak256(_h48(0x42)), "proved transition advances committee root"
        );
    }

    function testWrongProofProgramVersionFailsBeforeSP1AndMutation() public {
        bytes memory publicValues = _publicValues(address(vault), true, 11, _h48(0x44), _h32(0x99));
        // Canonical tag 2 starts after magic, schema-length, schema, and field 1.
        uint256 versionOffset = 17 + 4 + SCHEMA.length + 6 + SCHEMA.length + 6;
        publicValues[versionOffset + 3] = 0x02;
        _expectWithdrawRevert(publicValues, hex"01020304");
        _assertEq(verifier.latestFinalizedHeight(), 10, "wrong program version checkpoint unchanged");
        _assertEq(token.balanceOf(RECIPIENT), 0, "wrong program version recipient unchanged");
    }

    function testCheckpointOnlyProofKeepsFinalityWindowLive() public {
        bytes memory checkpoint11 = _checkpointPublicValues(initialCheckpoint48, _h48(0x44), 11, _h48(0x41), bytes(""));
        verifier.advanceCheckpoint(checkpoint11, hex"01020304");
        _assertEq(verifier.latestFinalizedHeight(), 11, "checkpoint-only height");
        _assertEq(verifier.latestCheckpointCommitment(), keccak256(_h48(0x44)), "checkpoint-only root");

        bytes memory checkpoint12 = _checkpointPublicValues(_h48(0x44), _h48(0x45), 12, _h48(0x41), bytes(""));
        verifier.advanceCheckpoint(checkpoint12, hex"01020304");
        _assertEq(verifier.latestFinalizedHeight(), 12, "second checkpoint height");

        // Advancing the maintenance checkpoint must not strand an unclaimed
        // withdrawal finalized at the earlier accepted checkpoint.
        bytes memory historicalWithdrawal = _publicValues(address(vault), true, 11, _h48(0x44), _h32(0x97));
        vault.withdrawWithProof(historicalWithdrawal, hex"01020304");
        _assertEq(token.balanceOf(RECIPIENT), 125, "historical withdrawal remains claimable");
        _assertEq(verifier.latestFinalizedHeight(), 12, "historical claim cannot roll back tip");

        (bool replayOk,) = address(verifier)
            .call(abi.encodeCall(PFTLFinalityVerifierV1.advanceCheckpoint, (checkpoint11, hex"01020304")));
        _assertTrue(!replayOk, "stale checkpoint replay must fail");
    }

    function testCheckpointOnlyProofRejectsWrongCommitteeAndInvalidProof() public {
        bytes memory wrongCommittee =
            _checkpointPublicValues(initialCheckpoint48, _h48(0x44), 11, _h48(0x42), bytes(""));
        (bool committeeOk,) = address(verifier)
            .call(abi.encodeCall(PFTLFinalityVerifierV1.advanceCheckpoint, (wrongCommittee, hex"01020304")));
        _assertTrue(!committeeOk, "unproved checkpoint committee change must fail");

        sp1.setReject(true);
        bytes memory valid = _checkpointPublicValues(initialCheckpoint48, _h48(0x44), 11, _h48(0x41), bytes(""));
        (bool proofOk,) =
            address(verifier).call(abi.encodeCall(PFTLFinalityVerifierV1.advanceCheckpoint, (valid, hex"01020304")));
        _assertTrue(!proofOk, "invalid checkpoint proof must fail");
        _assertEq(verifier.latestFinalizedHeight(), 10, "invalid checkpoint proof does not mutate");
    }

    function testNonExactTokenDeltasRevertIngressAndEgressAtomically() public {
        Tier4FeeToken feeToken = new Tier4FeeToken();
        Tier4TemporaryFinality temporary = new Tier4TemporaryFinality();
        ERC20BridgeVaultV2 ingressVault = new ERC20BridgeVaultV2(
            feeToken, temporary, address(feeToken).codehash, arbSys, address(ingressAnchor), address(this)
        );
        feeToken.mint(address(this), 100);
        feeToken.approve(address(ingressVault), 100);
        (bool depositOk,) = address(ingressVault)
            .call(
                abi.encodeCall(
                    ERC20BridgeVaultV2.depositV2,
                    (100, "pf-fee-recipient", keccak256("fee-deposit"), keccak256("fee-route"))
                )
            );
        _assertTrue(!depositOk, "fee token ingress accepted");
        _assertEq(feeToken.balanceOf(address(this)), 100, "fee ingress changed sender");
        _assertEq(feeToken.balanceOf(address(ingressVault)), 0, "fee ingress changed vault");

        Tier4FixedFinality fixedFinality = new Tier4FixedFinality(RECIPIENT, 100);
        ERC20BridgeVaultV2 egressVault = new ERC20BridgeVaultV2(
            feeToken, fixedFinality, address(feeToken).codehash, arbSys, address(ingressAnchor), address(this)
        );
        feeToken.mint(address(egressVault), 100);
        (bool withdrawalOk,) =
            address(egressVault).call(abi.encodeCall(ERC20BridgeVaultV2.withdrawWithProof, (hex"01", hex"01")));
        _assertTrue(!withdrawalOk, "fee token egress accepted");
        _assertEq(feeToken.balanceOf(address(egressVault)), 100, "fee egress changed vault");
        _assertEq(feeToken.balanceOf(RECIPIENT), 0, "fee egress changed recipient");
    }

    function testPauseBlocksNewWorkWithoutRewritingConsumedClaims() public {
        token.mint(address(this), 1_000);
        token.approve(address(vault), 1_000);
        bytes32 routeBinding = keccak256("pause-route");
        bytes32 depositId = vault.depositV2(125, "pf-pause-recipient", keccak256("pause-deposit"), routeBinding);
        bytes memory publicValues = _publicValues(address(vault), true, 11, _h48(0x44), _h32(0x99));
        bytes32 withdrawalCommitment = vault.withdrawWithProof(publicValues, hex"01020304");
        _assertTrue(vault.depositSeen(depositId), "accepted deposit replay key missing");
        _assertTrue(vault.consumedWithdrawalIdCommitment(withdrawalCommitment), "withdrawal replay key missing");

        vault.setPaused(true);
        uint256 walletBefore = token.balanceOf(address(this));
        uint256 vaultBefore = token.balanceOf(address(vault));
        (bool depositOk,) = address(vault)
            .call(
                abi.encodeCall(
                    ERC20BridgeVaultV2.depositV2, (100, "pf-paused-new", keccak256("paused-new"), routeBinding)
                )
            );
        _assertTrue(!depositOk, "paused vault accepted new deposit");
        _assertEq(token.balanceOf(address(this)), walletBefore, "paused deposit changed wallet");
        _assertEq(token.balanceOf(address(vault)), vaultBefore, "paused deposit changed vault");
        _assertTrue(vault.depositSeen(depositId), "pause rewrote deposit replay key");
        _assertTrue(vault.consumedWithdrawalIdCommitment(withdrawalCommitment), "pause rewrote withdrawal replay key");

        vault.setPaused(false);
        _assertTrue(vault.depositSeen(depositId), "resume rewrote deposit replay key");
        _assertTrue(vault.consumedWithdrawalIdCommitment(withdrawalCommitment), "resume rewrote withdrawal replay key");
    }

    function testFuzzMalformedPublicValuesCannotMutate(bytes memory publicValues, bytes memory proof) public {
        uint256 vaultBefore = token.balanceOf(address(vault));
        uint256 recipientBefore = token.balanceOf(RECIPIENT);
        (bool ok,) = address(vault).call(abi.encodeCall(ERC20BridgeVaultV2.withdrawWithProof, (publicValues, proof)));
        _assertTrue(!ok, "malformed public values unexpectedly withdrew");
        _assertEq(token.balanceOf(address(vault)), vaultBefore, "malformed public values changed vault");
        _assertEq(token.balanceOf(RECIPIENT), recipientBefore, "malformed public values changed recipient");
    }

    function testFuzzRejectedSP1ProofCannotMutate(bytes memory proof) public {
        sp1.setReject(true);
        bytes memory publicValues = _publicValues(address(vault), true, 11, _h48(0x44), _h32(0x99));
        uint256 vaultBefore = token.balanceOf(address(vault));
        uint256 recipientBefore = token.balanceOf(RECIPIENT);
        (bool ok,) = address(vault).call(abi.encodeCall(ERC20BridgeVaultV2.withdrawWithProof, (publicValues, proof)));
        _assertTrue(!ok, "rejected SP1 proof unexpectedly withdrew");
        _assertEq(verifier.latestFinalizedHeight(), 10, "rejected SP1 proof changed checkpoint");
        _assertEq(token.balanceOf(address(vault)), vaultBefore, "rejected SP1 proof changed vault");
        _assertEq(token.balanceOf(RECIPIENT), recipientBefore, "rejected SP1 proof changed recipient");
    }

    function testFuzzExactDepositDeltaAndReplay(uint64 rawAmount, bytes32 nonceSeed, bytes32 routeSeed) public {
        uint256 amount = uint256(rawAmount) + 1;
        bytes32 routeBinding = keccak256(abi.encode("pfusdc-fuzz-route", routeSeed));
        token.mint(address(this), amount);
        token.approve(address(vault), amount);
        uint256 walletBefore = token.balanceOf(address(this));
        uint256 vaultBefore = token.balanceOf(address(vault));
        bytes32 depositId = vault.depositV2(amount, "pf-fuzz-recipient", nonceSeed, routeBinding);
        _assertTrue(vault.depositSeen(depositId), "fuzz deposit replay key missing");
        _assertEq(walletBefore - token.balanceOf(address(this)), amount, "fuzz deposit wallet delta");
        _assertEq(token.balanceOf(address(vault)) - vaultBefore, amount, "fuzz deposit vault delta");

        uint256 walletAfter = token.balanceOf(address(this));
        uint256 vaultAfter = token.balanceOf(address(vault));
        (bool replayOk,) = address(vault)
            .call(abi.encodeCall(ERC20BridgeVaultV2.depositV2, (amount, "pf-fuzz-recipient", nonceSeed, routeBinding)));
        _assertTrue(!replayOk, "fuzz deposit replay accepted");
        _assertEq(token.balanceOf(address(this)), walletAfter, "fuzz replay changed wallet");
        _assertEq(token.balanceOf(address(vault)), vaultAfter, "fuzz replay changed vault");
    }

    function invariantFrozenTier4BindingsRemainPinned() public view {
        _assertTrue(address(vault.token()) == address(token), "vault token binding changed");
        _assertTrue(address(vault.finalityVerifier()) == address(verifier), "vault verifier binding changed");
        _assertTrue(vault.tokenRuntimeCodeHash() == address(token).codehash, "vault token code hash changed");
        _assertTrue(address(verifier.sp1Verifier()) == address(sp1), "SP1 verifier binding changed");
        _assertTrue(verifier.programVKey() == PROGRAM_VKEY, "program vkey changed");
    }

    // ---------------------------------------------------------------------------------------
    // Gateway-owner finding (pfUSDC on Arc review packet, §04). These tests pin the exact power
    // of the SP1 gateway owner when PFTLFinalityVerifierV1 is bound to a gateway rather than
    // directly to the Groth16 verifier, as on Arc testnet (verifier 0x1D436908… → gateway
    // 0x532D3a80… → route 0x4388a21c → SP1VerifierGroth16 0xd3b199D0…).
    // ---------------------------------------------------------------------------------------

    bytes4 private constant GROTH16_V6_1_0_SELECTOR = 0x4388a21c;
    bytes32 private constant GROTH16_V6_1_0_VERIFIER_HASH =
        0x4388a21c687fdd5f218d7e3d13190cac4c5355818d3605fd5fb811df468ee696;

    function testGatewayOwnerCannotReplaceTheRegisteredGroth16Route() public {
        (Tier4GatewayReplica gateway,,) = _gatewayBoundPair();
        Tier4HashedVerifier impostor = new Tier4HashedVerifier(GROTH16_V6_1_0_VERIFIER_HASH, false);
        (bool ok, bytes memory ret) = address(gateway).call(abi.encodeCall(gateway.addRoute, (address(impostor))));
        _assertTrue(!ok, "gateway owner replaced the registered route");
        _assertTrue(bytes4(ret) == Tier4GatewayReplica.RouteAlreadyExists.selector, "unexpected revert reason");
    }

    function testGatewayBoundVerifierRejectsForgedProofUnderRegisteredSelector() public {
        (, PFTLFinalityVerifierV1 gwVerifier, ERC20BridgeVaultV2 gwVault) = _gatewayBoundPair();
        bytes memory publicValues = _publicValues(address(gwVault), true, 11, _h48(0x44), _h32(0x99));
        (bool ok,) = address(gwVault)
            .call(
                abi.encodeCall(
                    ERC20BridgeVaultV2.withdrawWithProof, (publicValues, abi.encodePacked(GROTH16_V6_1_0_SELECTOR))
                )
            );
        _assertTrue(!ok, "forged proof accepted under the Groth16 selector");
        _assertEq(gwVerifier.latestFinalizedHeight(), 10, "checkpoint moved on rejected proof");
    }

    /// PoC for the open finding: the gateway owner registers a permissive verifier under a *new*
    /// selector, and because PFTLFinalityVerifierV1 forwards `proofBytes` without pinning the
    /// selector, a "proof" carrying that selector releases funds. Mitigation under audit: bind
    /// `sp1Verifier` directly to the Groth16 verifier and/or require `bytes4(proofBytes) ==
    /// GROTH16_V6_1_0_SELECTOR` in the finality verifier.
    function testGatewayOwnerCanAdmitUnprovenWithdrawalViaForeignSelectorPoC() public {
        (Tier4GatewayReplica gateway,, ERC20BridgeVaultV2 gwVault) = _gatewayBoundPair();
        bytes memory publicValues = _publicValues(address(gwVault), true, 11, _h48(0x44), _h32(0x99));
        bytes4 foreignSelector = 0xdeadbeef;
        bytes memory foreignProof = abi.encodePacked(foreignSelector);

        // Before the owner acts, the foreign selector has no route and the withdrawal reverts.
        (bool okBefore,) =
            address(gwVault).call(abi.encodeCall(ERC20BridgeVaultV2.withdrawWithProof, (publicValues, foreignProof)));
        _assertTrue(!okBefore, "unrouted selector accepted");

        Tier4HashedVerifier permissive = new Tier4HashedVerifier(bytes32(foreignSelector), false);
        gateway.addRoute(address(permissive)); // this test contract is the gateway owner

        uint256 vaultBefore = token.balanceOf(address(gwVault));
        uint256 recipientBefore = token.balanceOf(RECIPIENT);
        gwVault.withdrawWithProof(publicValues, foreignProof);
        _assertEq(token.balanceOf(address(gwVault)), vaultBefore - 125, "PoC: vault not debited");
        _assertEq(token.balanceOf(RECIPIENT), recipientBefore + 125, "PoC: recipient not credited");
    }

    function testGatewayOwnerCanFreezeTheRouteAndHaltEgress() public {
        (Tier4GatewayReplica gateway,, ERC20BridgeVaultV2 gwVault) = _gatewayBoundPair();
        bytes memory publicValues = _publicValues(address(gwVault), true, 11, _h48(0x44), _h32(0x99));
        gateway.freezeRoute(GROTH16_V6_1_0_SELECTOR);
        (bool ok, bytes memory ret) = address(gwVault)
            .call(
                abi.encodeCall(
                    ERC20BridgeVaultV2.withdrawWithProof, (publicValues, abi.encodePacked(GROTH16_V6_1_0_SELECTOR))
                )
            );
        _assertTrue(!ok, "frozen route still served a withdrawal");
        _assertTrue(bytes4(ret) == Tier4GatewayReplica.RouteIsFrozen.selector, "unexpected revert reason");
    }

    /// Deploys a verifier + vault pair whose `sp1Verifier` is a gateway (owned by this test) with
    /// the Groth16 v6.1.0 selector routed to a strict verifier, mirroring the Arc testnet topology.
    function _gatewayBoundPair()
        private
        returns (Tier4GatewayReplica gateway, PFTLFinalityVerifierV1 gwVerifier, ERC20BridgeVaultV2 gwVault)
    {
        gateway = new Tier4GatewayReplica(address(this));
        gateway.addRoute(address(new Tier4HashedVerifier(GROTH16_V6_1_0_VERIFIER_HASH, true)));

        PFTLFinalityVerifierV1.Config memory config = PFTLFinalityVerifierV1.Config({
            sp1Verifier: ISP1Verifier(address(gateway)),
            programVKey: PROGRAM_VKEY,
            pftlChainIdHash: keccak256(bytes("postfiat-tier4-test")),
            pftlGenesisHashCommitment: keccak256(genesis48),
            pftlProtocolVersion: 1,
            routeProfileHashCommitment: keccak256(route48),
            routeEpoch: 7,
            assetIdCommitment: keccak256(asset48),
            arbitrumChainId: uint64(block.chainid),
            vaultRuntimeCodeHash: address(vault).codehash,
            token: address(token),
            tokenRuntimeCodeHash: address(token).codehash,
            maxProofBytes: 4096,
            maxPublicValuesBytes: 16384,
            initialCheckpointCommitment: initialCheckpoint,
            initialFinalizedHeight: 10,
            initialCommitteeRootCommitment: keccak256(_h48(0x41))
        });
        gwVerifier = new PFTLFinalityVerifierV1(config);
        gwVault = new ERC20BridgeVaultV2(
            token,
            IPFTLFinalityVerifierV1(address(gwVerifier)),
            address(token).codehash,
            arbSys,
            address(ingressAnchor),
            address(this)
        );
        _assertEq(address(gwVault).codehash, address(vault).codehash, "gateway-bound vault code hash drifted");
        token.mint(address(gwVault), 1_000_000);
    }

    function _publicValues(
        address vaultAddress,
        bool accepted,
        uint64 finalizedHeight,
        bytes memory resultingCheckpoint,
        bytes memory nullifier
    ) private view returns (bytes memory out) {
        return _publicValuesWithCommittee(
            vaultAddress, accepted, finalizedHeight, resultingCheckpoint, nullifier, _h48(0x41), bytes("")
        );
    }

    function _checkpointPublicValues(
        bytes memory priorCheckpoint,
        bytes memory resultingCheckpoint,
        uint64 finalizedHeight,
        bytes memory committeeRoot,
        bytes memory transitionStartRoot
    ) private view returns (bytes memory out) {
        out = abi.encodePacked("PFTL-PFUSDC-TIER4", uint32(CHECKPOINT_SCHEMA.length), CHECKPOINT_SCHEMA);
        out = bytes.concat(out, _field(1, CHECKPOINT_SCHEMA));
        out = bytes.concat(out, _field(2, abi.encodePacked(uint32(1))));
        out = bytes.concat(out, _field(3, bytes("postfiat-tier4-test")));
        out = bytes.concat(out, _field(4, genesis48));
        out = bytes.concat(out, _field(5, abi.encodePacked(uint32(1))));
        out = bytes.concat(out, _field(6, priorCheckpoint));
        out = bytes.concat(out, _field(7, resultingCheckpoint));
        out = bytes.concat(out, _field(8, abi.encodePacked(uint64(1))));
        out = bytes.concat(out, _field(9, committeeRoot));
        out = bytes.concat(out, _field(10, transitionStartRoot));
        out = bytes.concat(out, _field(11, abi.encodePacked(finalizedHeight)));
        out = bytes.concat(out, _field(12, abi.encodePacked(uint64(0))));
        out = bytes.concat(out, _field(13, resultingCheckpoint));
        out = bytes.concat(out, _field(14, priorCheckpoint));
        out = bytes.concat(out, _field(15, _h48(0x66)));
    }

    function _publicValuesWithCommittee(
        address vaultAddress,
        bool accepted,
        uint64 finalizedHeight,
        bytes memory resultingCheckpoint,
        bytes memory nullifier,
        bytes memory committeeRoot,
        bytes memory transitionStartRoot
    ) private view returns (bytes memory out) {
        out = abi.encodePacked("PFTL-PFUSDC-TIER4", uint32(SCHEMA.length), SCHEMA);
        out = bytes.concat(out, _field(1, SCHEMA));
        out = bytes.concat(out, _field(2, abi.encodePacked(uint32(1))));
        out = bytes.concat(out, _field(3, bytes("postfiat-tier4-test")));
        out = bytes.concat(out, _field(4, genesis48));
        out = bytes.concat(out, _field(5, abi.encodePacked(uint32(1))));
        out = bytes.concat(out, _field(6, route48));
        out = bytes.concat(out, _field(7, abi.encodePacked(uint64(7))));
        out = bytes.concat(out, _field(8, initialCheckpoint48));
        out = bytes.concat(out, _field(9, resultingCheckpoint));
        out = bytes.concat(out, _field(10, abi.encodePacked(uint64(1))));
        out = bytes.concat(out, _field(11, committeeRoot));
        out = bytes.concat(out, _field(12, transitionStartRoot));
        out = bytes.concat(out, _field(13, abi.encodePacked(finalizedHeight)));
        out = bytes.concat(out, _field(14, abi.encodePacked(uint64(0))));
        out = bytes.concat(out, _field(15, resultingCheckpoint));
        out = bytes.concat(out, _field(16, _h48(0x55)));
        out = bytes.concat(out, _field(17, _h48(0x66)));
        out = bytes.concat(out, _field(18, _h48(0x77)));
        out = bytes.concat(out, _field(19, abi.encodePacked(uint64(0))));
        out = bytes.concat(out, _field(20, _h48(0x78)));
        out = bytes.concat(out, _field(21, _h48(0x79)));
        out = bytes.concat(out, _field(22, accepted ? bytes("accepted") : bytes("rejected")));
        out = bytes.concat(out, _field(23, asset48));
        out = bytes.concat(out, _field(24, _h48(0x80)));
        out = bytes.concat(out, _field(25, _h48(0x81)));
        out = bytes.concat(out, _field(26, _h48(0x82)));
        out = bytes.concat(out, _field(27, abi.encodePacked(uint64(125))));
        out = bytes.concat(out, _field(28, abi.encodePacked(RECIPIENT)));
        out = bytes.concat(out, _field(29, _h48(0x83)));
        out = bytes.concat(out, _field(30, _h48(0x84)));
        out = bytes.concat(out, _field(31, abi.encodePacked(finalizedHeight)));
        out = bytes.concat(out, _field(32, abi.encodePacked(uint64(block.chainid))));
        out = bytes.concat(out, _field(33, abi.encodePacked(vaultAddress)));
        out = bytes.concat(out, _field(34, abi.encodePacked(address(vault).codehash)));
        out = bytes.concat(out, _field(35, abi.encodePacked(address(token))));
        out = bytes.concat(out, _field(36, abi.encodePacked(address(token).codehash)));
        out = bytes.concat(out, _field(37, _h32(0x85)));
        out = bytes.concat(out, _field(38, _h48(0x86)));
        out = bytes.concat(out, _field(39, nullifier));
    }

    function _field(uint16 tag, bytes memory value) private pure returns (bytes memory) {
        return abi.encodePacked(tag, uint32(value.length), value);
    }

    function _h32(uint8 value) private pure returns (bytes memory out) {
        out = new bytes(32);
        for (uint256 i = 0; i < out.length; i++) {
            out[i] = bytes1(value);
        }
    }

    function _h48(uint8 value) private pure returns (bytes memory out) {
        out = new bytes(48);
        for (uint256 i = 0; i < out.length; i++) {
            out[i] = bytes1(value);
        }
    }

    function _expectWithdrawRevert(bytes memory publicValues, bytes memory proof) private {
        (bool ok,) = address(vault).call(abi.encodeCall(ERC20BridgeVaultV2.withdrawWithProof, (publicValues, proof)));
        _assertTrue(!ok, "withdrawal must revert");
    }

    function _assertTrue(bool value, string memory message) private pure {
        require(value, message);
    }

    function _assertEq(uint256 actual, uint256 expected, string memory message) private pure {
        require(actual == expected, message);
    }

    function _assertEq(bytes32 actual, bytes32 expected, string memory message) private pure {
        require(actual == expected, message);
    }
}
