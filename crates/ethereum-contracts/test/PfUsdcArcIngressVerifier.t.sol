// SPDX-License-Identifier: MIT OR Apache-2.0
pragma solidity ^0.8.24;
import {PfUsdcArcIngressVerifier, IArcIngressProof} from "../src/PfUsdcArcIngressVerifier.sol";

contract ArcEraTest is IArcIngressProof {
    PfUsdcArcIngressVerifier internal pin;
    function verifyProof(bytes32, bytes calldata, bytes calldata) external pure {}

    function journal(uint256 id, uint64 height, uint256 beforeSet, uint256 afterSet, uint256 hash)
        internal
        pure
        returns (bytes memory)
    {
        return abi.encodePacked(
            "PFTL-PFUSDC-ARC-INGRESS-V1",
            new bytes(80),
            id,
            uint64(1),
            bytes32(0),
            bytes32(0),
            hash,
            height,
            beforeSet,
            afterSet
        );
    }

    function rejected(bytes memory data) internal {
        try pin.admit(data, hex"01") {
            revert("admitted");
        }
            catch (bytes memory reason) {
            require(bytes4(reason) == PfUsdcArcIngressVerifier.InvalidEra.selector);
        }
    }

    function testRetiredEraRequiresPinnedTransitionWithinWindow() public {
        pin = new PfUsdcArcIngressVerifier(this, bytes32(uint256(1)), keccak256(new bytes(80)), 10, bytes32(uint256(1)));
        pin.admit(journal(1, 12, 1, 1, 10), hex"01");
        pin.admit(journal(2, 13, 1, 2, 11), hex"01");
        rejected(journal(3, 14, 1, 1, 12));
        rejected(journal(3, 11, 1, 1, 9));
        rejected(journal(3, 12, 1, 1, 99));
        rejected(journal(3, 13, 1, 1, 11));
        pin.admit(journal(4, 268, 2, 2, 20), hex"01");
        pin.admit(journal(3, 12, 1, 1, 10), hex"01");
        pin.admit(journal(5, 269, 2, 2, 21), hex"01");
        rejected(journal(6, 12, 1, 1, 10));
        require(!pin.consumed(bytes32(uint256(6))) && pin.head() == 269);
    }
}
