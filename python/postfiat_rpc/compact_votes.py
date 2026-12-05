"""Read certificate membership from a trusted node's finalized block at its own height."""

import base64
import struct


def compact_positions(certificate, kind, names, root):
    """Decode a block, prepare, precommit, or timeout certificate."""
    if kind not in (1, 2, 3, 4):
        raise ValueError("unsupported compact quorum certificate kind")
    if "votes" in certificate or certificate["validators"] != names or names != sorted(set(names)):
        raise ValueError("compact certificate committee mismatch")
    text = certificate["vote_set"]
    raw = base64.b64decode(text, validate=True)
    if base64.b64encode(raw).decode("ascii") != text or len(raw) < 54:
        raise ValueError("invalid compact vote set encoding")
    version, slot, actual_root, size, count = struct.unpack_from(">BB48sHH", raw)
    quorum = 2 * size // 3 + 1
    if (version != 1 or slot != kind or actual_root.hex() != root or not 1 <= size <= 1024
            or size != len(names) or certificate["quorum"] != quorum or not quorum <= count <= size
            or len(raw) != 54 + count * 3314):
        raise ValueError("invalid compact certificate header")
    positions = []
    for offset in range(54, len(raw), 3314):
        position, tag, length = struct.unpack_from(">HBH", raw, offset)
        if position >= size or (positions and position <= positions[-1]) or tag != 1 or length != 3309:
            raise ValueError("invalid compact certificate signer or scheme")
        positions.append(position)
    return positions


def compact_voters(certificate, kind, registry, height):
    if registry.get("height") != height:
        raise ValueError("registry is for another height")
    records = registry["validators"]
    names = [r["node_id"] for r in records]
    if any(r["algorithm_id"] != "ML-DSA-65" or len(r["public_key_hex"]) != 3904 for r in records):
        raise ValueError("invalid compact certificate registry")
    root = registry["registry_root" if kind == 1 else "committee_root"]
    carried = certificate["registry_root"] if kind == 1 else certificate["domain"]["committee_root"]
    if carried != root:
        raise ValueError("compact certificate root mismatch")
    return [names[i] for i in compact_positions(certificate, kind, names, root)]


def compact_at(status, height):
    activation = status.get("compact_vote_activation_height")
    if activation is None:
        return False
    if type(activation) is not int or activation <= 0:
        raise ValueError("invalid compact vote activation height")
    return height >= activation


def accepting_voters(client, height, certificate):
    status = client.status()
    if compact_at(status, height):
        registry = client.validators(height)
        if registry["genesis_hash"] != status["genesis_hash"] or registry["chain_id"] != status["chain_id"]:
            raise ValueError("compact registry chain mismatch")
        return set(compact_voters(certificate, 1, registry, height))
    if "vote_set" in certificate:
        raise ValueError("unexpected compact certificate before activation")
    return {vote["validator"] for vote in certificate["votes"] if vote["accept"]}
