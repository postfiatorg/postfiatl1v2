"""Join each payment to what the validators logged about it.

A row has the shape of `timeline.jsonl` in the 17 December result folders:
one line per payment, matched to `samples.jsonl` by transaction `id`, with
the clock time of each step, the intervals between them and one entry per
validator the payment was copied to.
"""

from __future__ import annotations

import json
import shutil
from pathlib import Path

LOOP_PREFIX = "validator-loop "
LOOP_SCHEMA = "postfiat-validator-loop-event-v1"
EVENT_FILES = ("transport-validator-events.ndjson", "rpc-events.ndjson")
LOOP_FILE = "loop-events.ndjson"


def loop_lines(path):
    """The validator loop's JSON lines out of a service's error stream."""
    path = Path(path)
    if not path.exists():
        return []
    return [line[len(LOOP_PREFIX):].rstrip("\n")
            for line in path.read_text(errors="replace").splitlines(keepends=True)
            if line.startswith(LOOP_PREFIX + "{")]


LOOP_EVENTS = "validator-loop-events.jsonl"


def collect_logs(logs, validators, destination, data=None):
    """Copy every validator's event logs into the result folder, one folder each: the
    transport and RPC event logs, the loop lines of both services' error streams, and
    from `data` the validator loop's own `validator-loop/events.jsonl`."""
    logs, destination = Path(logs), Path(destination)
    for validator in validators:
        folder = destination / validator
        folder.mkdir(parents=True, exist_ok=True)
        for name in EVENT_FILES:
            source = logs / validator / name
            if source.exists():
                shutil.copyfile(source, folder / name)
        if data is not None:
            source = Path(data) / validator / "validator-loop" / "events.jsonl"
            if source.exists():
                shutil.copyfile(source, folder / LOOP_EVENTS)
        lines = loop_lines(logs / f"{validator}.stderr.log") + loop_lines(logs / f"{validator}-rpc.stderr.log")
        (folder / LOOP_FILE).write_text("".join(line + "\n" for line in lines))
    return destination


def read_events(collected):
    events = []
    for path in sorted(Path(collected).glob(f"*/{LOOP_FILE}")):
        for line in path.read_text().splitlines():
            try:
                event = json.loads(line)
            except ValueError:
                continue
            if event.get("schema") == LOOP_SCHEMA and "event" in event:
                events.append(event)
    return events


def gap(later, earlier):
    return None if later is None or earlier is None else round(later - earlier, 3)


class Index:
    """Events grouped the ways the join needs them."""

    def __init__(self, events):
        self.admitted, self.receipts, self.forward_admitted = {}, {}, {}
        self.rounds, self.blocks, self.sent, self.received, self.shared = {}, {}, {}, {}, {}
        for event in events:
            kind, node = event["event"], event.get("node_id")
            if kind == "tx_admitted":
                self.admitted.setdefault(event["tx_id"], event)
            elif kind == "receipt_confirmed":
                self.receipts.setdefault(event["tx_id"], event)
            elif kind == "forward_admitted":
                self.forward_admitted[(event["tx_id"], node)] = event
            elif kind in ("round_start", "proposal_built", "certified"):
                self.rounds.setdefault((event["height"], event["view"]), {"proposer": node})[kind] = event
            elif kind == "block":
                self.blocks[(event["height"], event["view"])] = event
            elif kind == "forward_sent":
                self.sent[event["message_id"]] = event
            elif kind == "forward_received":
                for tx_id in event.get("tx_ids", []):
                    self.received.setdefault(tx_id, []).append(event)
            elif kind == "tx_shared":
                self.shared.setdefault(node, []).append(event)

    def round_row(self, height, view):
        """Clock times and intervals of one block round, at its proposer."""
        steps = self.rounds.get((height, view), {})
        block = self.blocks.get((height, view))
        start = (steps.get("round_start") or {}).get("round_start_ms")
        built = (steps.get("proposal_built") or {}).get("proposal_built_ms")
        certified = (steps.get("certified") or {}).get("certified_ms")
        logged = block and block["unix_ms"]
        return {
            "proposer": (block or {}).get("node_id") or steps.get("proposer"),
            "unix_ms": {"round_start": start, "built": built, "certified": certified,
                        "block_logged": logged},
            "interval_ms": {"build": gap(built, start), "votes": gap(certified, built),
                            "post_cert": gap(logged, certified),
                            "round": (block or {}).get("round_ms")},
            "round_timings_ms": (block or {}).get("round_timings_ms"),
        }


def payment_row(index, sample, validators, phase):
    tx_id = sample["id"]
    admitted = index.admitted.get(tx_id)
    receipt = index.receipts.get(tx_id)
    if not admitted and not receipt:
        return None
    receiver = (admitted or receipt)["node_id"]
    admitted_ms = admitted and admitted["admission_ms"]
    start_ms = admitted and round(admitted_ms - admitted["elapsed_ms"], 1)
    height, view = (receipt["height"], receipt["view"]) if receipt else (None, None)
    round_row = index.round_row(height, view) if receipt else index.round_row(-1, -1)
    proposer = round_row["proposer"]
    first_round = round_row["unix_ms"]["round_start"]
    # The share event names a height, not a transaction. It is this payment's only when
    # exactly one single-entry share at the receiver, for the payment's own block height,
    # lies between admission and receipt. Otherwise the step is reported unknown.
    receipt_ms = receipt and receipt["receipt_confirmed_ms"]
    candidates = [event["unix_ms"] for event in index.shared.get(receiver, [])
                  if admitted_ms is not None and receipt_ms is not None
                  and event.get("height") == height and event.get("entries") == 1
                  and admitted_ms <= event["unix_ms"] <= receipt_ms]
    shared = candidates[0] if len(candidates) == 1 else None
    hops = {}
    for validator in validators:
        got = next((event for event in index.received.get(tx_id, [])
                    if event["node_id"] == validator and event.get("from") == receiver), None)
        sent = got and index.sent.get(got["message_id"])
        taken = index.forward_admitted.get((tx_id, validator))
        hops[validator] = {"sent": sent and sent["forward_sent_ms"],
                           "received": got and got["forward_received_ms"],
                           "admitted": taken and taken["forward_admitted_ms"],
                           "admission_ms": taken and taken["elapsed_ms"]}
    target = proposer if proposer and proposer != receiver else None
    hop = hops.get(target, {})
    logged = round_row["unix_ms"]["block_logged"]
    unknown = [name for name, value in (("admitted", admitted_ms), ("receipt", receipt_ms),
                                        ("shared", shared), ("round", first_round)) if value is None]
    return {
        "id": tx_id, "phase": phase, "height": height, "view": view, "receiver": receiver,
        "proposer": proposer, "target": target, "verified_forced": None,
        "wait_ms": sample.get("wait_ms"),
        "unix_ms": {"rpc_start_est": start_ms, "admitted": admitted_ms, "shared": shared,
                    "sent": hop.get("sent"), "received": hop.get("received"),
                    "forward_admitted": hop.get("admitted"), **round_row["unix_ms"],
                    "receipt": receipt_ms},
        "interval_ms": {"admission": gap(admitted_ms, start_ms), "to_share": gap(shared, admitted_ms),
                        "queue": gap(first_round, admitted_ms),
                        **{key: round_row["interval_ms"][key] for key in ("build", "votes", "post_cert")},
                        "receipt_lag_approx": gap(receipt_ms, logged),
                        "round": round_row["interval_ms"]["round"]},
        "hops": hops, "round_timings_ms": round_row["round_timings_ms"], "unknown": unknown,
    }


def payment_timeline(collected, samples, validators, phase):
    """One row per sample that went through a block and was seen in the logs."""
    index = Index(read_events(collected))
    rows = (payment_row(index, sample, validators, phase) for sample in samples if sample.get("id"))
    return [row for row in rows if row]


def empty_rounds(collected, since_ms, until_ms=None):
    """Empty blocks logged in the window, in height order, in the same row shape."""
    index = Index(read_events(collected))
    rows = []
    for (height, view), block in sorted(index.blocks.items()):
        if block.get("kind") != "heartbeat" or block.get("transactions") != 0:
            continue
        if block["unix_ms"] < since_ms or (until_ms is not None and block["unix_ms"] > until_ms):
            continue
        rows.append({"id": None, "phase": "empty-round", "height": height, "view": view,
                     "receiver": None, "target": None, "wait_ms": block.get("round_ms"),
                     **index.round_row(height, view)})
    return rows
