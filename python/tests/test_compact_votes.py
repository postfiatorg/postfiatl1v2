import base64
import struct

import pytest

from postfiat_rpc.compact_votes import accepting_voters, compact_positions, compact_voters


def test_historical_committee_and_activation():
    names = ["a", "b", "c", "d"]
    root = "01" * 48
    registry = {
        "schema": "postfiat-validators-v1", "chain_id": "fixture", "genesis_hash": "02" * 48, "height": 7,
        "registry_root": root, "committee_root": "03" * 48,
        "validators": [{"node_id": n, "algorithm_id": "ML-DSA-65", "public_key_hex": "04" * 1952}
                       for n in names],
    }
    raw = struct.pack(">BB48sHH", 1, 1, bytes.fromhex(root), 4, 3)
    raw += b"".join(struct.pack(">HBH", i, 1, 3309) + bytes(3309) for i in (0, 1, 3))
    cert = {"validators": names, "registry_root": root, "quorum": 3,
            "vote_set": base64.b64encode(raw).decode()}

    class Validator:
        def status(self):
            return {**registry, "compact_vote_activation_height": 7}

        def validators(self, height):
            assert height == 7
            return registry

    assert accepting_voters(Validator(), 7, cert) == {"a", "b", "d"}
    assert accepting_voters(Validator(), 6, {"votes": [{"validator": "a", "accept": True}]}) == {"a"}
    with pytest.raises(ValueError):
        accepting_voters(Validator(), 6, cert)
    for historical in ({**registry, "height": 8}, {**registry, "registry_root": "ff" * 48}):
        with pytest.raises(ValueError):
            compact_voters(cert, 1, historical, 7)
    with pytest.raises(ValueError):
        compact_voters({**cert, "votes": []}, 1, registry, 7)


@pytest.mark.parametrize("kind", [5, 255])
def test_quorum_certificate_reader_refuses_other_slots(kind):
    root = bytes(48)
    raw = struct.pack(">BB48sHHHBH", 1, kind, root, 1, 1, 0, 1, 3309) + bytes(3309)
    cert = {"validators": ["a"], "quorum": 1, "vote_set": base64.b64encode(raw).decode()}
    with pytest.raises(ValueError, match="certificate kind"):
        compact_positions(cert, kind, cert["validators"], root.hex())


def test_variable_length_records_and_registry_scheme():
    names = ["a", "b", "c"]
    root = bytes(48)
    header = struct.pack(">BB48sHH", 1, 1, root, 3, 3)
    rows = b"".join(struct.pack(">HBH", i, tag, length) + bytes(length)
                    for i, (tag, length) in enumerate([(2, 4627), (1, 3309), (3, 29792)]))
    cert = {"quorum": 3, "validators": names, "registry_root": root.hex(),
            "vote_set": base64.b64encode(header + rows).decode()}
    assert compact_positions(cert, 1, names, root.hex()) == [0, 1, 2]
    registry = {"schema": "postfiat-validators-v1", "height": 8, "registry_root": root.hex(), "validators": [
        {"node_id": n, "algorithm_id": "ML-DSA-65", "public_key_hex": "00" * 1952} for n in names]}
    with pytest.raises(ValueError, match="registered key"):
        compact_voters(cert, 1, registry, 8)
    for truncated in (header + rows[:-1], header + rows + b"x", header + rows[:2]):
        with pytest.raises(ValueError):
            compact_positions(dict(cert, vote_set=base64.b64encode(truncated).decode()), 1, names, root.hex())
