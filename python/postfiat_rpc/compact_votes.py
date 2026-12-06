"""Read certificate membership from a trusted node's finalized block at its own height."""

import base64
import struct


# SignatureScheme::signature_len in crates/crypto_provider/src/signature.rs.
_SIGNATURE_LENGTH = {1: 3309, 2: 4627, 3: 29792, 4: 29792}


def compact_records(certificate, kind, names, root):
    """Read (position, scheme tag, signature length) from the named slot."""
    proposal = kind == 5
    if kind not in (1, 2, 3, 4, 5) or names != sorted(set(names)):
        raise ValueError("invalid compact slot or committee")
    if ("signature" if proposal else "votes") in certificate:
        raise ValueError("ambiguous compact slot")
    text = certificate["signature_set" if proposal else "vote_set"]
    raw = base64.b64decode(text, validate=True)
    if base64.b64encode(raw).decode("ascii") != text or len(raw) < 54:
        raise ValueError("invalid compact vote set encoding")
    version, slot, actual_root, size, count = struct.unpack_from(">BB48sHH", raw)
    if version != 1 or slot != kind or actual_root.hex() != root or size != len(names) or not 1 <= size <= 1024:
        raise ValueError("invalid compact certificate header")
    quorum = 2 * size // 3 + 1
    if proposal:
        if count != 1:
            raise ValueError("expected one proposal signature")
    elif certificate["validators"] != names or certificate["quorum"] != quorum or not quorum <= count <= size:
        raise ValueError("invalid compact certificate committee or quorum")
    records = []
    offset = 54
    for _ in range(count):
        if offset + 5 > len(raw):
            raise ValueError("truncated compact vote")
        position, tag, length = struct.unpack_from(">HBH", raw, offset)
        offset += 5 + length
        if (_SIGNATURE_LENGTH.get(tag) != length or offset > len(raw) or position >= size
                or (records and position <= records[-1][0])):
            raise ValueError("invalid compact certificate signer or scheme")
        records.append((position, tag, length))
    if offset != len(raw):
        raise ValueError("trailing compact vote data")
    if proposal and names[records[0][0]] != certificate["proposer"]:
        raise ValueError("compact proposal signer mismatch")
    return records


def compact_positions(certificate, kind, names, root):
    """Decode a block, prepare, precommit, or timeout certificate."""
    if kind not in (1, 2, 3, 4):
        raise ValueError("unsupported compact quorum certificate kind")
    return [position for position, _, _ in compact_records(certificate, kind, names, root)]


def commit_vote_slots(commit):
    """Yield the signature-bearing slots of a consensus v2 commit in wire order."""
    if not commit:
        return
    yield "proposal", commit["proposal"], 5
    yield "prepare_qc", commit["prepare_qc"], 2
    yield "precommit_qc", commit["precommit_qc"], 3
    if commit.get("timeout_certificate"):
        yield "timeout", commit["timeout_certificate"], 4
    for index, qc in enumerate(commit.get("prior_qcs", [])):
        yield f"prior_qcs[{index}]", qc, {"prepare": 2, "precommit": 3}[qc["phase"]]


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
    if kind not in (1, 2, 3, 4):
        raise ValueError("unsupported compact quorum certificate kind")
    votes = compact_records(certificate, kind, names, root)
    if any(tag != 1 for _, tag, _ in votes):
        raise ValueError("signature scheme differs from registered key")
    return [names[i] for i, _, _ in votes]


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
