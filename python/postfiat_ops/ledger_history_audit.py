"""Offline cross-check of a Post Fiat block log, chain tip and checkpoint."""
import argparse
import json
import os
import re
import stat


class AuditError(Exception):
    def __init__(self, status, code, location, **details):
        self.status = status
        self.report = {"ok": False, "code": code, "location": location, **details}


def unique_object(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError("duplicate key")
        result[key] = value
    return result


def reject_constant(value):
    raise ValueError("invalid JSON number")


def load_file(path, name, limit):
    try:
        # Nonblocking open also lets us reject pipes without waiting for a writer.
        with os.fdopen(os.open(path, os.O_RDONLY | os.O_NONBLOCK), "rb") as stream:
            info = os.fstat(stream.fileno())
            if not stat.S_ISREG(info.st_mode) or info.st_size > limit:
                raise AuditError(2, "unsupported_file", name)
            raw = stream.read(info.st_size + 1)
            if len(raw) != info.st_size:
                raise AuditError(2, "file_changed", name)
            result = json.loads(raw.decode("utf-8"), object_pairs_hook=unique_object,
                                parse_constant=reject_constant)
    except OSError:
        raise AuditError(2, "unreadable_file", name) from None
    except (ValueError, RecursionError):
        raise AuditError(2, "invalid_json", name) from None
    if not isinstance(result, dict):
        raise AuditError(2, "invalid_object", name)
    return result


def field(obj, name, kind, location):
    value = obj.get(name)
    if kind == "hash":
        valid = isinstance(value, str) and re.fullmatch("[0-9a-f]{96}", value)
    elif kind in ("u64", "u32"):
        valid = type(value) is int and 0 <= value < 2 ** int(kind[1:])
    else:
        valid = type(value) is kind and (kind is not str or bool(value))
    if not valid:
        raise AuditError(2, "invalid_field", f"{location}.{name}")
    return value


def match(actual, expected, code, location):
    if actual != expected:
        raise AuditError(1, code, location, expected=expected, actual=actual)


def audit(block_log, tip, checkpoint):
    for obj, location, schema in (
        (tip, "tip", "postfiat-chain-tip-v1"),
        (checkpoint, "checkpoint", "postfiat.finalized_checkpoint_verification.v1"),
    ):
        if field(obj, "schema", str, location) != schema:
            raise AuditError(2, "unsupported_schema", location + ".schema")
    match(field(checkpoint, "verified", bool, "checkpoint"), True,
          "unverified_checkpoint", "checkpoint.verified")
    for key, kind in (("chain_id", str), ("genesis_hash", "hash"), ("protocol_version", "u32")):
        match(field(tip, key, kind, "tip"), field(checkpoint, key, kind, "checkpoint"),
              "identity_mismatch", "tip." + key)

    base = field(tip, "history_base_height", "u64", "tip")
    height = field(tip, "height", "u64", "tip")
    anchor = field(checkpoint, "checkpoint_height", "u64", "checkpoint")
    anchor_hash = field(checkpoint, "checkpoint_block_hash", "hash", "checkpoint")
    anchor_root = field(checkpoint, "checkpoint_state_root", "hash", "checkpoint")
    certificate = field(checkpoint, "certificate_id", str, "checkpoint")
    if not 1 <= anchor <= height or (base and anchor != base):
        raise AuditError(1, "checkpoint_out_of_range", "checkpoint.checkpoint_height",
                         actual=anchor, history_base_height=base, tip_height=height)

    parent = anchor_hash if base else "genesis"
    root = anchor_root
    blocks = field(block_log, "blocks", list, "history")
    for index, record in enumerate(blocks):
        location = f"history.blocks[{index}].header"
        if not isinstance(record, dict) or not isinstance(record.get("header"), dict):
            raise AuditError(2, "invalid_field", location)
        header = record["header"]
        current = base + index + 1
        match(field(header, "height", "u64", location), current, "height_mismatch", location + ".height")
        match(field(header, "parent_hash", str, location), parent, "parent_mismatch", location + ".parent_hash")
        parent = field(header, "block_hash", "hash", location)
        root = field(header, "state_root", "hash", location)
        if current == anchor:
            match(parent, anchor_hash, "checkpoint_hash_mismatch", location + ".block_hash")
            match(root, anchor_root, "checkpoint_root_mismatch", location + ".state_root")
            match(field(header, "certificate_id", str, location), certificate,
                  "checkpoint_certificate_mismatch", location + ".certificate_id")
    match(base + len(blocks), height, "tip_height_mismatch", "history.blocks.length")
    match(field(tip, "block_hash", "hash", "tip"), parent, "tip_hash_mismatch", "tip.block_hash")
    match(field(tip, "state_root", "hash", "tip"), root, "tip_root_mismatch", "tip.state_root")
    return {"ok": True, "blocks_checked": len(blocks), "checkpoint_height": anchor,
            "history_base_height": base, "tip_height": height, "tip_hash": parent}


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("history", "tip", "checkpoint"):
        parser.add_argument("--" + name, required=True, metavar="FILE")
    args = parser.parse_args(argv)
    try:
        report = audit(load_file(args.history, "history", 64 << 20),
                       load_file(args.tip, "tip", 1 << 20),
                       load_file(args.checkpoint, "checkpoint", 1 << 20))
        status = 0
    except AuditError as error:
        report, status = error.report, error.status
    print(json.dumps(report, sort_keys=True, separators=(",", ":"), ensure_ascii=True))
    return status
