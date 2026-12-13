// SPDX-License-Identifier: MIT OR Apache-2.0
pragma solidity ^0.8.24;

interface IArcIngressProof {
    function verifyProof(bytes32 key, bytes calldata journal, bytes calldata proof) external view;
}

/// Stateful EVM consumer of the same 314-byte Arc SP1 journal as the Rust route.
/// Deploy a separate instance per immutable governance bootstrap.
contract PfUsdcArcIngressVerifier {
    uint64 public constant MAX_RETIRED_ERA_AGE = 256;
    IArcIngressProof public immutable verifier;
    bytes32 private immutable runtime;
    bytes32 public immutable programKey;
    // keccak256(route || chain || vault || token)
    bytes32 public immutable routeHash;
    uint64 public head;
    bytes32 public validators;
    uint64 private rotations;

    struct Pin {
        bytes32 transition;
        uint64 era;
    }
    mapping(uint64 => Pin) private pins;
    mapping(bytes32 => bool) public consumed;
    error InvalidProof();
    error InvalidEra();

    constructor(IArcIngressProof sp1, bytes32 key, bytes32 route, uint64 height, bytes32 initialSet) {
        if (address(sp1).code.length == 0 || key == 0 || route == 0 || height == 0 || initialSet == 0) {
            revert InvalidProof();
        }
        verifier = sp1;
        runtime = address(sp1).codehash;
        programKey = key;
        routeHash = route;
        head = height;
        validators = initialSet;
    }

    function admit(bytes calldata journal, bytes calldata proof) external returns (bytes32 id) {
        if (
            journal.length != 314 || bytes26(journal[:26]) != bytes26("PFTL-PFUSDC-ARC-INGRESS-V1")
                || keccak256(journal[26:106]) != routeHash || address(verifier).codehash != runtime || proof.length == 0
                || proof.length > 4096
        ) revert InvalidProof();
        id = bytes32(journal[106:138]);
        if (id == 0 || consumed[id] || bytes8(journal[138:146]) == 0) revert InvalidProof();
        verifier.verifyProof(programKey, journal, proof);
        uint64 height = uint64(bytes8(journal[242:250]));
        bytes32 input = bytes32(journal[250:282]);
        bytes32 output = bytes32(journal[282:314]);
        bytes32 transition = keccak256(journal[210:]);
        uint64 slot = height % (MAX_RETIRED_ERA_AGE + 1);
        if (height > head) {
            if (input != validators || output == 0) revert InvalidEra();
            pins[slot] = Pin(transition, rotations);
            if (input != output) ++rotations;
            head = height;
            validators = output;
        } else {
            Pin storage pin = pins[slot];
            if (head - height > MAX_RETIRED_ERA_AGE || pin.transition != transition || rotations - pin.era > 64) {
                revert InvalidEra();
            }
        }
        consumed[id] = true;
    }
}
