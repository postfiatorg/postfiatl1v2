// SPDX-License-Identifier: MIT OR Apache-2.0
pragma solidity ^0.8.24;

import {ArcConformanceProbe} from "../src/ArcConformanceProbe.sol";

contract ArcConformanceProbeTest {
    error Sha256BoundaryDigestMismatch(uint256 length, bytes32 expected, bytes32 actual);

    ArcConformanceProbe private probe;

    bytes32 private constant TWO_G_X = 0x030644e72e131a029b85045b68181585d97816a916871ca8d3c208c16d87cfd3;
    bytes32 private constant TWO_G_Y = 0x15ed738c0e0a7c92e7845f96b2ae9c0a68a6a449e3538fc7ff3ebf7a5a18a2c4;

    function setUp() public {
        probe = new ArcConformanceProbe();
    }

    function testSha256KnownVector() public view {
        (bytes32 digest,) = probe.sha256Probe(bytes("abc"));
        require(digest == sha256(bytes("abc")), "SHA-256 precompile mismatch");
        require(
            digest == 0xba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad,
            "SHA-256 known vector mismatch"
        );
    }

    function testSha256BoundaryVectors() public view {
        // Python hashlib.sha256(bytes(range(length))).hexdigest()
        _assertSha256(1, 0x6e340b9cffb37a989ca544e6bb780a2c78901d3fb33738768511a30617afa01d);
        // The padding marker and length fit at 55 bytes but need another block at 56.
        _assertSha256(55, 0x463eb28e72f82e0a96c0a4cc53690c571281131f672aa229e0d45ae59b598b59);
        _assertSha256(56, 0xda2ae4d6b36748f2a318f23e7ab1dfdf45acdc9d049bd80e59de82a60895f562);
        // Exercise the data block boundary on both sides and at exactly 64 bytes.
        _assertSha256(63, 0x29af2686fd53374a36b0846694cc342177e428d1647515f078784d69cdb9e488);
        _assertSha256(64, 0xfdeab9acf3710362bd2658cdc9a29e8f9c757fcf9811603a8c447cd1d9151108);
        _assertSha256(65, 0x4bfd2c8b6f1eec7a2afeb48b934ee4b2694182027e6d0fc075074f2fabb31781);
    }

    function _assertSha256(uint256 length, bytes32 expected) private view {
        bytes memory input = new bytes(length);
        for (uint256 i = 0; i < length; ++i) {
            input[i] = bytes1(uint8(i));
        }
        (bytes32 digest,) = probe.sha256Probe(input);
        if (digest != expected) revert Sha256BoundaryDigestMismatch(length, expected, digest);
    }

    function testBn254AddAndMulKnownVector() public view {
        bytes memory addInput = abi.encode(uint256(1), uint256(2), uint256(1), uint256(2));
        bytes memory mulInput = abi.encode(uint256(1), uint256(2), uint256(2));
        (bytes memory addOutput,) = probe.bn254Add(addInput);
        (bytes memory mulOutput,) = probe.bn254Mul(mulInput);
        bytes memory expected = abi.encode(TWO_G_X, TWO_G_Y);
        require(keccak256(addOutput) == keccak256(expected), "BN254 add known vector mismatch");
        require(keccak256(mulOutput) == keccak256(expected), "BN254 mul known vector mismatch");
    }

    function testBn254EmptyPairingProductIsOne() public view {
        (bool valid,) = probe.bn254Pairing("");
        require(valid, "BN254 empty pairing product must be one");
    }

    function testRejectsMalformedPairingInput() public view {
        try probe.bn254Pairing(hex"01") returns (bool, uint256) {
            revert("malformed pairing input unexpectedly accepted");
        } catch {}
    }
}
