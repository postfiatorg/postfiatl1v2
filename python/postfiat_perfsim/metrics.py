"""From the files of a run to the numbers of its result file.

Pure functions over parsed records, so every rule is unit-tested without a chain.
Measure ids M1 to M11 are those of docs/specs/network-benchmark-v1.md, Section 3.
"""

from __future__ import annotations

import json
from collections import Counter
from pathlib import Path
from typing import Any, Iterable

from .stats import long_run_check, summarize

PHASES = ("outbox_resume_ms", "proposal_ms", "vote_requests_ms", "certificate_ms",
          "consensus_v2_precommit_votes_ms", "local_apply_ms", "certified_sends_ms")
VIEW_TIMEOUT_MS = 30_000      # DEFAULT_VIEW_TIMEOUT_MS, crates/node/src/validator_loop.rs
ROUND_TIMEOUT_MS = 15_000     # DEFAULT_LOOP_ROUND_TIMEOUT_MS


def read_jsonl(path: Path) -> list[dict[str, Any]]:
    records = []
    if not path.exists():
        return records
    with open(path) as handle:
        for line in handle:
            line = line.strip()
            if not line:
                continue
            try:
                value = json.loads(line)
            except ValueError:
                continue  # a line cut by the stop of the service
            if isinstance(value, dict):
                records.append(value)
    return records


def record_bytes(record: Any) -> int:
    """The stored record of a block, counted as `scripts/block-byte-account` counts it."""

    return len(json.dumps(record, separators=(",", ":"), ensure_ascii=False).encode())


def block_facts(record: dict[str, Any]) -> dict[str, Any]:
    """Size and header facts of one block record, as the RPC `blocks` returns it."""

    header = record["header"]
    certificate = header.get("certificate") or {}
    return {
        "height": int(header["height"]),
        "record_bytes": record_bytes(record),
        "receipts": header.get("receipt_count", len(record.get("receipt_ids", []))),
        "receipt_ids": list(record.get("receipt_ids", [])),
        "proposer": header.get("proposer"),
        "view": header.get("view", 0),
        "certificate_votes": len(certificate.get("votes", [])),
    }


def index_blocks(facts: Iterable[dict[str, Any]]) -> dict[int, dict[str, Any]]:
    return {int(item["height"]): item for item in facts}


def receipt_placement(stored: dict[int, dict[str, Any]], records: Iterable[dict[str, Any]]
                      ) -> dict[str, Any]:
    """M9 from the chain itself: every transaction the driver saw confirmed is in
    exactly one block, the block the driver was told; none is on the chain twice."""

    where: dict[str, list[int]] = {}
    for height, block in stored.items():
        for tx_id in block.get("receipt_ids", []):
            where.setdefault(tx_id, []).append(height)
    twice = sorted(tx_id for tx_id, heights in where.items() if len(heights) > 1)
    missing = []
    wrong_height = []
    for record in records:
        if record.get("status") != "confirmed" or not record.get("tx_id"):
            continue
        heights = where.get(record["tx_id"])
        if not heights:
            missing.append(record["tx_id"])
        elif record.get("height") is not None and heights != [record["height"]]:
            wrong_height.append(record["tx_id"])
    return {"confirmed_twice": twice, "confirmed_but_not_on_chain": missing,
            "confirmed_at_another_height": wrong_height}


def parse_loop_events(per_validator: dict[str, list[dict[str, Any]]]) -> dict[str, Any]:
    """The loops' event logs: one `block` event per height (written by its
    proposer), and the counts of failed proposals and view changes."""

    blocks: dict[int, dict[str, Any]] = {}
    failed = 0
    view_changes = 0
    tick_errors = 0
    starts: Counter[str] = Counter()
    for name, events in per_validator.items():
        for event in events:
            kind = event.get("event")
            if kind == "block" and isinstance(event.get("height"), int):
                timings = event.get("round_timings_ms") or {}
                blocks[event["height"]] = {
                    "unix_ms": event.get("unix_ms"), "proposer": name,
                    "view": event.get("view", 0), "transactions": event.get("transactions"),
                    "round_ms": event.get("round_ms"),
                    "timings": {key: timings.get(key) for key in PHASES if key in timings},
                }
            elif kind == "proposal_failed":
                failed += 1
            elif kind == "view_change":
                view_changes += 1
            elif kind == "tick_error":
                tick_errors += 1
            elif kind == "started":
                starts[name] += 1
    return {"blocks": blocks, "failed_proposals": failed, "view_changes": view_changes,
            "tick_errors": tick_errors, "starts": dict(starts)}


def seconds(summary_ms: dict[str, Any]) -> dict[str, Any]:
    return {key: (value if key == "count" or value is None else round(value / 1000.0, 3))
            for key, value in summary_ms.items()}


def step_numbers(step: dict[str, Any], records: list[dict[str, Any]],
                 loop_blocks: dict[int, dict[str, Any]],
                 stored_blocks: dict[int, dict[str, Any]]) -> dict[str, Any]:
    """Every number of one load step."""

    start, end = step["started_unix_ms"], step["ended_unix_ms"]
    confirmed = [r for r in records if r["status"] == "confirmed"]
    refused = [r for r in records if r["status"] == "refused"]
    failed = [r for r in records if r["status"] == "failed"]
    refusal_codes: Counter[str] = Counter()
    retried = 0
    for record in records:
        if record.get("refusals"):
            retried += 1
        for refusal in record.get("refusals", []):
            refusal_codes[refusal.get("code", "unknown")] += 1
    confirm_ms = [r["confirmed_unix_ms"] - r["first_try_unix_ms"] for r in confirmed]
    # The client's own share of M1: the quote and the signature before the first
    # submit, for transactions that needed no retry.
    before_submit_ms = [r["submit_unix_ms"] - r["first_try_unix_ms"] for r in confirmed
                        if not r.get("refusals") and r.get("submit_unix_ms") is not None]
    final_ms = []
    return_ms = []
    for record in confirmed:
        block = loop_blocks.get(record.get("height"))
        if block and block.get("unix_ms") is not None:
            until_final = block["unix_ms"] - record["first_try_unix_ms"]
            final_ms.append(until_final)
            return_ms.append(record["confirmed_unix_ms"] - block["unix_ms"])
    heights = sorted(h for h, b in loop_blocks.items()
                     if b.get("unix_ms") is not None and start <= b["unix_ms"] <= end)
    gaps = [loop_blocks[b]["unix_ms"] - loop_blocks[a]["unix_ms"]
            for a, b in zip(heights, heights[1:]) if b == a + 1]
    rounds = [loop_blocks[h]["round_ms"] for h in heights if loop_blocks[h].get("round_ms") is not None]
    per_block_tx = [loop_blocks[h]["transactions"] for h in heights
                    if loop_blocks[h].get("transactions") is not None]
    sizes = [stored_blocks[h]["record_bytes"] for h in heights if h in stored_blocks]
    one_tx_sizes = [stored_blocks[h]["record_bytes"] for h in heights
                    if h in stored_blocks and stored_blocks[h]["receipts"] == 1]
    phases = {}
    for phase in PHASES:
        values = [loop_blocks[h]["timings"][phase] for h in heights
                  if loop_blocks[h]["timings"].get(phase) is not None]
        if values:
            phases[phase] = summarize(values)["median"]
    duration_s = max((end - start) / 1000.0, 1e-9)
    return {
        "name": step["step"],
        "type": step["type"],
        "load": step.get("load"),
        "senders": step["senders"],
        "started_unix_ms": start,
        "ended_unix_ms": end,
        "duration_s": round(duration_s, 3),
        "transactions": {
            "attempted": len(records),
            "confirmed": len(confirmed),
            "refused": len(refused),
            "failed": len(failed),
            "retried_at_least_once": retried,
            "refusals_by_code": dict(sorted(refusal_codes.items())),
            "ended_refused_or_failed_by_code": dict(sorted(Counter(
                r.get("code") or "unknown" for r in refused + failed).items())),
        },
        "time_to_confirm_s": seconds(summarize(confirm_ms)),          # M1
        "time_until_final_s": seconds(summarize(final_ms)),           # M2
        "answer_return_s": seconds(summarize(return_ms)),             # M1 - M2
        "client_before_submit_s": seconds(summarize(before_submit_ms)),
        "throughput_tps": round(len(confirmed) / duration_s, 3),      # M8
        "blocks": {
            "count": len(heights),
            "first_height": heights[0] if heights else None,
            "last_height": heights[-1] if heights else None,
            "transactions_per_block": summarize(per_block_tx),
            "gap_s": seconds(summarize(gaps)),                        # M3 round
            "make_block_s": seconds(summarize(rounds)),               # M3 time to make a block
            "phase_median_ms": phases,
            "record_bytes": summarize(sizes, digits=0),               # M4
            "one_transaction_record_bytes": summarize(one_tx_sizes, digits=0)["median"],
        },
    }


def validator_numbers(name: str, samples: list[dict[str, Any]], blocks_made: int,
                      loop_starts: int) -> dict[str, Any]:
    """Memory, threads, CPU and data growth of one validator (M6 in part, M10)."""

    def peak(role: str, key: str) -> int | None:
        values = [s[role][key] for s in samples if s.get(role, {}).get("up") and key in s[role]]
        return max(values) if values else None

    node_rss, rpc_rss = peak("node", "rss_kb"), peak("rpc", "rss_kb")
    both = [s["node"]["rss_kb"] + s["rpc"]["rss_kb"] for s in samples
            if s.get("node", {}).get("up") and s.get("rpc", {}).get("up")]
    cpu = {}
    for role in ("node", "rpc"):
        ticks = [(s[role]["cpu_ticks"], s.get("clk_tck", 100)) for s in samples
                 if s.get(role, {}).get("up")]
        if len(ticks) >= 2 and blocks_made > 0:
            cpu[role] = round((ticks[-1][0] - ticks[0][0]) / ticks[0][1] / blocks_made, 4)
        else:
            cpu[role] = None
    data = [s["data_kb"] for s in samples if s.get("data_kb")]
    down = sum(1 for s in samples if not s.get("node", {}).get("up", True))
    return {
        "name": name,
        "samples": len(samples),
        "memory_peak_kb": {"node": node_rss, "rpc": rpc_rss,
                           "both": max(both) if both else None,
                           "node_process_high_water": peak("node", "hwm_kb")},
        "threads_peak": {"node": peak("node", "threads"), "rpc": peak("rpc", "threads")},
        "open_files_peak": {"node": peak("node", "fds"), "rpc": peak("rpc", "fds")},
        "cpu_s_per_block": cpu,
        "data_dir_kb": {"first": data[0] if data else None, "last": data[-1] if data else None,
                        "growth_per_block": (round((data[-1] - data[0]) / blocks_made, 2)
                                             if len(data) >= 2 and blocks_made > 0 else None)},
        "node_down_samples": down,
        "loop_starts": loop_starts,
    }


def long_run_numbers(step: dict[str, Any], loop_blocks: dict[int, dict[str, Any]],
                     stored_blocks: dict[int, dict[str, Any]], *, min_blocks: int,
                     max_rise_pct: float) -> dict[str, Any]:
    """Whether the per-block time rises over the long-run step (W6 in small).

    The verdict is on the time to make a block (the proposer's round). The gap
    between blocks and the apply time are reported the same way beside it.
    """

    start, end = step["started_unix_ms"], step["ended_unix_ms"]
    heights = sorted(h for h, b in loop_blocks.items()
                     if b.get("unix_ms") is not None and start <= b["unix_ms"] <= end
                     and b.get("round_ms") is not None)
    rounds = [float(loop_blocks[h]["round_ms"]) for h in heights]
    out = {
        "step": step["step"],
        "measure": "time to make a block at the proposer (round_ms of the loop's block event)",
        "make_block": long_run_check(heights, rounds, min_blocks=min_blocks,
                                     max_rise_pct=max_rise_pct),
    }
    apply_heights = [h for h in heights if loop_blocks[h]["timings"].get("local_apply_ms") is not None]
    out["apply"] = long_run_check(
        apply_heights, [float(loop_blocks[h]["timings"]["local_apply_ms"]) for h in apply_heights],
        min_blocks=min_blocks, max_rise_pct=max_rise_pct)
    gap_heights = [b for a, b in zip(heights, heights[1:]) if b == a + 1]
    out["gap"] = long_run_check(
        gap_heights,
        [float(loop_blocks[b]["unix_ms"] - loop_blocks[b - 1]["unix_ms"]) for b in gap_heights],
        min_blocks=min_blocks, max_rise_pct=max_rise_pct)
    sized = [h for h in heights if h in stored_blocks]
    if len(sized) >= 8:
        quarter = len(sized) // 4
        out["record_bytes_first_quarter_median"] = summarize(
            [stored_blocks[h]["record_bytes"] for h in sized[:quarter]], digits=0)["median"]
        out["record_bytes_last_quarter_median"] = summarize(
            [stored_blocks[h]["record_bytes"] for h in sized[-quarter:]], digits=0)["median"]
    # The per-block series, for a chart of the run (a KPI view reads this).
    out["series"] = {
        "height": heights,
        "make_block_ms": [int(value) for value in rounds],
        "apply_ms": [round(float(loop_blocks[h]["timings"].get("local_apply_ms") or 0), 1)
                     for h in heights],
        "transactions": [loop_blocks[h].get("transactions") for h in heights],
    }
    out["verdict"] = out["make_block"]["verdict"]
    return out


def no_stop_check(loop_blocks: dict[int, dict[str, Any]], steps: list[dict[str, Any]]
                  ) -> dict[str, Any]:
    """No stop: inside a load step (a transaction is always waiting there), every
    gap between two blocks is shorter than the view timeouts of the views the
    later block spans plus one round timeout (network-benchmark-v1, Section 8.1)."""

    worst = None
    violations = []
    ordered = sorted(h for h, b in loop_blocks.items() if b.get("unix_ms") is not None)
    for a, b in zip(ordered, ordered[1:]):
        if b != a + 1:
            continue
        t0, t1 = loop_blocks[a]["unix_ms"], loop_blocks[b]["unix_ms"]
        if not any(s["started_unix_ms"] <= t0 and t1 <= s["ended_unix_ms"] for s in steps):
            continue
        gap = t1 - t0
        view = int(loop_blocks[b].get("view") or 0)
        allowed = sum(VIEW_TIMEOUT_MS * (2 ** v) for v in range(view + 1)) + ROUND_TIMEOUT_MS
        if worst is None or gap > worst["gap_ms"]:
            worst = {"height": b, "gap_ms": gap, "view": view, "allowed_ms": allowed}
        if gap >= allowed:
            violations.append({"height": b, "gap_ms": gap, "view": view, "allowed_ms": allowed})
    # A chain that stops for good makes no later block to measure a gap to: the
    # time from a step's last block (or its start) to its end counts as a gap.
    allowed = VIEW_TIMEOUT_MS + ROUND_TIMEOUT_MS
    for step in steps:
        inside = [loop_blocks[h]["unix_ms"] for h in ordered
                  if step["started_unix_ms"] <= loop_blocks[h]["unix_ms"] <= step["ended_unix_ms"]]
        tail = step["ended_unix_ms"] - (max(inside) if inside else step["started_unix_ms"])
        if tail >= allowed:
            violations.append({"step": step.get("step"), "gap_ms": tail, "allowed_ms": allowed,
                               "no_block_until_the_step_ended": True})
    return {"worst": worst, "violations": violations}


def build_checks(*, steps: list[dict[str, Any]], end_state: dict[str, Any],
                 loop: dict[str, Any], no_stop: dict[str, Any], lost: int, twice: list[str],
                 crashed: list[str], long_run: dict[str, Any] | None,
                 type_checks: list[dict[str, Any]]) -> list[dict[str, Any]]:
    """The pass and fail rules of performance-simulator-v1, Section 8."""

    checks = [
        {"id": "C1", "rule": "no stop", "pass": not no_stop["violations"],
         "detail": {"worst_gap": no_stop["worst"], "violations": no_stop["violations"][:10]}},
        {"id": "C2", "rule": "nothing lost, nothing twice", "pass": lost == 0 and not twice,
         "detail": {"lost": lost, "confirmed_twice": twice[:10]}},
        {"id": "C3", "rule": "one state", "pass": bool(end_state.get("heights_equal"))
         and bool(end_state.get("state_roots_equal")),
         "detail": {"heights": end_state.get("heights"),
                    "distinct_state_roots": end_state.get("distinct_state_roots")}},
        {"id": "C4", "rule": "no crash", "pass": not crashed,
         "detail": {"stopped_or_restarted": crashed}},
        {"id": "C5", "rule": "every step confirmed transactions",
         "pass": all(s["transactions"]["confirmed"] > 0 for s in steps) and bool(steps),
         "detail": {s["name"]: s["transactions"]["confirmed"] for s in steps}},
    ]
    if long_run is not None:
        checks.append({
            "id": "C6", "rule": "the per-block time does not rise over the long run",
            "pass": long_run["verdict"] == "holds",
            "detail": {"verdict": long_run["verdict"],
                       "rise_pct": long_run["make_block"]["rise_pct"],
                       "blocks": long_run["make_block"]["blocks"]}})
    for check in type_checks:
        checks.append({"id": "C7", "rule": check["check"], "pass": bool(check["pass"]),
                       "detail": {k: v for k, v in check.items() if k not in ("check", "pass")}})
    checks.append({
        "id": "I1", "rule": "informative: failed proposals and view changes (not a pass mark)",
        "pass": True,
        "detail": {"failed_proposals": loop["failed_proposals"],
                   "view_changes": loop["view_changes"], "tick_errors": loop["tick_errors"]}})
    return checks


def budget_table(steps: list[dict[str, Any]], validators: int) -> list[dict[str, Any]]:
    """The proposed budgets of network-benchmark-v1, Section 8.2, filled in.

    They are proposals set at 16 validators on separate machines and do not gate
    a run until the owner sets them; a local run fills them in for reading only.
    """

    def first(type_key: str, load: str) -> dict[str, Any] | None:
        return next((s for s in steps if s["type"] == type_key and s.get("load") == load), None)

    l1, l0 = first("transfer", "L1"), first("transfer", "L0")
    b1 = (l1 or l0 or {}).get("time_to_confirm_s", {}).get("p95")
    b2 = (l1 or l0 or {}).get("blocks", {}).get("make_block_s", {}).get("p95")
    b3 = (l0 or {}).get("blocks", {}).get("one_transaction_record_bytes")
    return [
        {"id": "B1", "budget": "a transfer confirms within 6 s at the 95th percentile, under L1",
         "limit": 6.0, "unit": "s", "measured": b1, "measured_at_validators": validators,
         "holds": None if b1 is None else b1 <= 6.0, "gating": False,
         "note": "measured straight at the validator RPC, not through the wallet proxy"},
        {"id": "B2", "budget": "time to make a block under 1.5 s at the 95th percentile",
         "limit": 1.5, "unit": "s", "measured": b2, "measured_at_validators": validators,
         "holds": None if b2 is None else b2 <= 1.5, "gating": False, "note": None},
        {"id": "B3", "budget": "a block with one transfer under 250 KB (set for the new formats)",
         "limit": 250_000, "unit": "bytes", "measured": b3, "measured_at_validators": validators,
         "holds": None if b3 is None else b3 <= 250_000, "gating": False,
         "note": "today's formats; the validators here keep the quorum's votes, not every vote"},
        {"id": "B4", "budget": "a validator sends under 350 GB a month at one block every 3 s",
         "limit": 350, "unit": "GB per month", "measured": None,
         "measured_at_validators": validators, "holds": None, "gating": False,
         "note": "bytes sent (M5) are not measured by version 1 of the simulator"},
    ]
