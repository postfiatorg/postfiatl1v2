"""Compare operator-selected RPC probes against the pinned public-read contract."""
import argparse
import json
import math
import os
from pathlib import Path
import stat

from postfiat_rpc.client import RPC_VERSION, node_placeholder_error

ROOT = Path(__file__).resolve().parents[2]
INVENTORY = ROOT / "docs/runbooks/rpc-method-inventory.json"
CAPTURE = "postfiat.rpc-upgrade-capture.v1"
DIAGNOSTIC = "postfiat.rpc-upgrade-diagnostic.v1"
FEE_INTEGERS = ("protocol_version", "minimum_transfer_fee", "account_reserve",
                "transfer_account_creation_fee", "transfer_fee_byte_quantum",
                "transfer_fee_per_quantum", "burned_fee_total")


def pointer(path, key):
    return path + "/" + str(key).replace("~", "~0").replace("/", "~1")


class Finding(Exception):
    def __init__(self, status, code, source, path):
        self.status = status
        self.report = dict(schema=DIAGNOSTIC, code=code, source=source, path=path)


def unique_keys(pairs):
    obj = {}
    for key, value in pairs:
        if key in obj:
            raise ValueError("duplicate key")
        obj[key] = value
    return obj


def finite_number(token):
    value = float(token)
    if not math.isfinite(value):
        raise ValueError("non-finite number")
    return value


def read_json(path, source):
    try:
        with os.fdopen(os.open(path, os.O_RDONLY | os.O_NONBLOCK), "rb") as stream:
            if not stat.S_ISREG(os.fstat(stream.fileno()).st_mode):
                raise ValueError("expected a regular file")
            limit = 8 * 1024 * 1024
            data = stream.read(limit + 1)
            if len(data) > limit:
                raise ValueError("input too large")
            return json.loads(data.decode("utf-8"), object_pairs_hook=unique_keys,
                              parse_float=finite_number, parse_constant=finite_number)
    except (OSError, ValueError, RecursionError):
        raise Finding(2, "capture_invalid", source, "") from None


def captures(path, source, allowed):
    doc = read_json(path, source)
    if (type(doc) is not dict or set(doc) != {"schema", "release", "methods"}
            or doc["schema"] != CAPTURE or not isinstance(doc["release"], str)
            or not doc["release"] or not isinstance(doc["methods"], dict)):
        raise Finding(2, "capture_invalid", source, "")
    for method, probes in sorted(doc["methods"].items()):
        location = pointer("/methods", method)
        if method not in allowed or not isinstance(probes, dict) or not probes:
            raise Finding(2, "capture_invalid", source, location)
        for name, probe in sorted(probes.items()):
            if (not name or not isinstance(probe, dict) or set(probe) != {"params", "response"}
                    or not isinstance(probe["params"], dict)):
                raise Finding(2, "capture_invalid", source, pointer(location, name))
    return doc["methods"]


def response(response_doc, method, name, source, path):
    def fail(field, code="malformed_envelope"):
        if source == "baseline":
            raise Finding(2, "baseline_invalid", source, path + field)
        raise Finding(1, code, source, path + field)

    r = response_doc
    if not isinstance(r, dict):
        fail("")
    if r.get("version") != RPC_VERSION:
        fail("/version")
    if r.get("id") != name and not node_placeholder_error(r):
        fail("/id")
    if type(r.get("ok")) is not bool:
        fail("/ok")
    if not isinstance(r.get("events"), list):
        fail("/events")
    for i, event in enumerate(r["events"]):
        if not isinstance(event, dict) or any(not isinstance(event.get(k), str)
                                              for k in ("event_type", "subject", "message")):
            fail(f"/events/{i}")
    if r["ok"]:
        if r.get("result") is None or r.get("error") is not None:
            fail("/result" if r.get("result") is None else "/error")
        if method == "fee":
            data = r["result"]
            if not isinstance(data, dict) or data.get("schema") != "postfiat-fee-v1":
                fail("/result/schema", "result_contract_changed")
            for key in ("chain_id", "genesis_hash"):
                if not isinstance(data.get(key), str):
                    fail("/result/" + key, "result_contract_changed")
            for key in FEE_INTEGERS:
                bits = 32 if key == "protocol_version" else 64
                if type(data.get(key)) is not int or not 0 <= data[key] < (1 << bits):
                    fail("/result/" + key, "result_contract_changed")
    else:
        if r.get("result") is not None:
            fail("/result")
        if not isinstance(r.get("error"), dict):
            fail("/error", "error_contract_changed")
        for key in ("code", "message"):
            if not isinstance(r["error"].get(key), str):
                fail("/error/" + key, "error_contract_changed")


def shape(samples):
    """Union of sampled types; object fields present in every object are required."""
    groups = {}
    for value in samples:
        groups.setdefault(type(value), []).append(value)
    result = {}
    for kind, values in groups.items():
        contract = None
        if kind is dict:
            keys = set(values[0])
            for obj in values[1:]:
                keys.intersection_update(obj)
            contract = {k: shape([obj[k] for obj in values]) for k in sorted(keys)}
        elif kind is list:
            contract = shape(item for array in values for item in array)
        result[kind] = contract
    return result


def compare_shape(contract, value, path):
    kind = type(value)
    if kind not in contract:
        raise Finding(1, "result_contract_changed", "candidate", path)
    fields = contract[kind]
    if kind is dict:
        for key, child in fields.items():
            location = pointer(path, key)
            if key not in value:
                raise Finding(1, "result_contract_changed", "candidate", location)
            compare_shape(child, value[key], location)
    elif kind is list and fields:
        for index, item in enumerate(value):
            compare_shape(fields, item, pointer(path, index))


def audit(old, new):
    if not old:
        raise Finding(2, "capture_invalid", "baseline", "/methods")
    # Validate both releases before interpreting differences, including additive probes.
    for source, methods in (("baseline", old), ("candidate", new)):
        for method, probes in sorted(methods.items()):
            for name, probe in sorted(probes.items()):
                path = pointer(pointer("/methods", method), name)
                response(probe["response"], method, name, source, path + "/response")
    for method, probes in sorted(old.items()):
        path = pointer("/methods", method)
        if method not in new:
            raise Finding(1, "method_removed", "candidate", path)
        for name, probe in sorted(probes.items()):
            location = pointer(path, name)
            if name not in new[method]:
                raise Finding(2, "probe_missing", "candidate", location)
            other = new[method][name]
            if json.dumps(probe["params"], sort_keys=True) != json.dumps(other["params"], sort_keys=True):
                raise Finding(2, "params_changed", "candidate", location + "/params")
            before, after = probe["response"], other["response"]
            location += "/response"
            if before["ok"] != after["ok"]:
                raise Finding(1, "outcome_changed", "candidate", location + "/ok")
            if before["ok"]:
                compare_shape(shape([before["result"]]), after["result"], location + "/result")
                if isinstance(before["result"], dict) and "schema" in before["result"]:
                    if before["result"]["schema"] != after["result"]["schema"]:
                        raise Finding(1, "result_contract_changed", "candidate", location + "/result/schema")
            elif before["error"]["code"] != after["error"]["code"]:
                raise Finding(1, "error_contract_changed", "candidate", location + "/error/code")


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline", type=Path)
    parser.add_argument("candidate", type=Path)
    args = parser.parse_args(argv)
    try:
        inventory = read_json(INVENTORY, "inventory")
        allowed = {row["method"] for row in inventory["methods"] if row["posture"] == "read_only_public"}
        audit(captures(args.baseline, "baseline", allowed), captures(args.candidate, "candidate", allowed))
        status, report = 0, dict(schema=DIAGNOSTIC, code="compatible", source="comparison", path="")
    except Finding as error:
        status, report = error.status, error.report
    except RecursionError:
        status, report = 2, dict(schema=DIAGNOSTIC, code="capture_invalid", source="comparison", path="")
    print(json.dumps(report, sort_keys=True, separators=(",", ":")))
    return status
