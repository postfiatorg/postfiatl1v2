"""From the raw records of a run to the numbers and the checks of its result file.

Everything here is a pure function of parsed records, so every rule is
unit-tested without a chain: `evaluate` takes what a run collected (transaction
records, the loops' events, the blocks, the samples, the end state) and returns
every number and every check. Measure ids M1 to M11 are those of
docs/specs/network-benchmark-v1.md, Section 3.
"""

from __future__ import annotations

import json
from collections import Counter
from pathlib import Path
from typing import Any, Iterable

from .stats import long_run_check, nearest_rank, summarize

PHASES = ("outbox_resume_ms", "proposal_ms", "vote_requests_ms", "certificate_ms",
          "consensus_v2_precommit_votes_ms", "local_apply_ms", "certified_sends_ms")
VIEW_TIMEOUT_MS = 30_000      # DEFAULT_VIEW_TIMEOUT_MS, crates/node/src/validator_loop.rs
ROUND_TIMEOUT_MS = 15_000     # DEFAULT_LOOP_ROUND_TIMEOUT_MS
UNCONFIRMED = ("refused", "abandoned", "not_sent")
LONG_RUN_SCOPE_NOTE = (
    "This verdict covers the state the run itself builds (accounts, offers, blocks). It does "
    "not cover fast-payment state, the measured cause of the live slowdown (#506): no fast "
    "payment is sent.")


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
    """Size, header facts and the votes each of the three vote sets keeps, for
    one block record as the RPC `blocks` returns it."""

    header = record["header"]
    certificate = header.get("certificate") or {}
    commit = header.get("consensus_v2_commit") or {}
    votes = {
        "certificate": len(certificate.get("votes", [])),
        "prepare": len((commit.get("prepare_qc") or {}).get("votes", [])),
        "precommit": len((commit.get("precommit_qc") or {}).get("votes", [])),
    }
    return {
        "height": int(header["height"]),
        "record_bytes": record_bytes(record),
        "receipts": header.get("receipt_count", len(record.get("receipt_ids", []))),
        "receipt_ids": list(record.get("receipt_ids", [])),
        "proposer": header.get("proposer"),
        "view": header.get("view", 0),
        "certificate_votes": votes["certificate"],
        "votes": votes,
        "votes_total": sum(votes.values()),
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
    no_id = 0
    for record in records:
        if record.get("status") != "confirmed":
            continue
        if not record.get("tx_id"):
            no_id += 1
            continue
        heights = where.get(record["tx_id"])
        if not heights:
            missing.append(record["tx_id"])
        elif record.get("height") is None or heights != [record["height"]]:
            wrong_height.append(record["tx_id"])
    return {"confirmed_twice": twice, "confirmed_but_not_on_chain": missing,
            "confirmed_at_another_height": wrong_height, "confirmed_without_an_id": no_id}


def parse_loop_events(per_validator: dict[str, list[dict[str, Any]]]) -> dict[str, Any]:
    """The loops' event logs: one `block` event per height (written by its
    proposer), and every failed proposal and view change with its time."""

    blocks: dict[int, dict[str, Any]] = {}
    failed: list[dict[str, Any]] = []
    view_changes: list[dict[str, Any]] = []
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
                failed.append({"unix_ms": event.get("unix_ms"), "height": event.get("height"),
                               "round_ms": event.get("round_ms"), "proposer": name})
            elif kind == "view_change":
                view_changes.append({"unix_ms": event.get("unix_ms"),
                                     "height": event.get("height"), "validator": name})
            elif kind == "tick_error":
                tick_errors += 1
            elif kind == "started":
                starts[name] += 1
    return {"blocks": blocks, "failed": failed, "view_change_events": view_changes,
            "failed_proposals": len(failed), "view_changes": len(view_changes),
            "tick_errors": tick_errors, "starts": dict(starts)}


def seconds(summary_ms: dict[str, Any]) -> dict[str, Any]:
    return {key: (value if key in ("count", "too_few_for") or value is None
                  else round(value / 1000.0, 3))
            for key, value in summary_ms.items()}


def withheld(reason: str) -> dict[str, Any]:
    out = summarize([])
    out["withheld"] = reason
    return out


def elapsed_ms(record: dict[str, Any]) -> int | None:
    if record.get("elapsed_ms") is not None:
        return record["elapsed_ms"]
    end = record.get("confirmed_unix_ms") or record.get("ended_unix_ms")
    return None if end is None else end - record["first_try_unix_ms"]


def in_window(events: list[dict[str, Any]], start: int, end: int) -> list[dict[str, Any]]:
    return [e for e in events if e.get("unix_ms") is not None and start <= e["unix_ms"] <= end]


def step_numbers(step: dict[str, Any], records: list[dict[str, Any]], loop: dict[str, Any],
                 stored_blocks: dict[int, dict[str, Any]], *, max_unconfirmed_pct: float = 1.0,
                 m2_withheld: str | None = None) -> dict[str, Any]:
    """Every number of one load step.

    The time to confirm is taken over every transaction that was attempted. A
    transaction that was refused or abandoned enters at the time the sender
    gave up on it, which is a lower bound of what a user waited: a step in which
    most transactions fail cannot show a fine median.
    """

    loop_blocks = loop["blocks"]
    start, end = step["started_unix_ms"], step["ended_unix_ms"]
    by_status = {status: [r for r in records if r["status"] == status]
                 for status in ("confirmed",) + UNCONFIRMED}
    confirmed = by_status["confirmed"]
    unconfirmed = [r for r in records if r["status"] != "confirmed"]
    refusal_codes: Counter[str] = Counter()
    retried = 0
    for record in records:
        if record.get("refusals"):
            retried += 1
        for refusal in record.get("refusals", []):
            refusal_codes[refusal.get("code", "unknown")] += 1
    all_ms = [value for value in (elapsed_ms(r) for r in records) if value is not None]
    confirmed_ms = [value for value in (elapsed_ms(r) for r in confirmed) if value is not None]
    before_submit_ms = [r["submit_unix_ms"] - r["first_try_unix_ms"] for r in confirmed
                        if not r.get("refusals") and r.get("submit_unix_ms") is not None]
    final_ms = []
    return_ms = []
    for record in confirmed:
        block = loop_blocks.get(record.get("height"))
        if block and block.get("unix_ms") is not None and record.get("confirmed_unix_ms"):
            final_ms.append(block["unix_ms"] - record["first_try_unix_ms"])
            return_ms.append(record["confirmed_unix_ms"] - block["unix_ms"])
    heights = sorted(h for h, b in loop_blocks.items()
                     if b.get("unix_ms") is not None and start <= b["unix_ms"] <= end)
    gaps = [loop_blocks[b]["unix_ms"] - loop_blocks[a]["unix_ms"]
            for a, b in zip(heights, heights[1:]) if b == a + 1]
    rounds = [loop_blocks[h]["round_ms"] for h in heights if loop_blocks[h].get("round_ms") is not None]
    per_block_tx = [loop_blocks[h]["transactions"] for h in heights
                    if loop_blocks[h].get("transactions") is not None]
    sizes = [stored_blocks[h]["record_bytes"] for h in heights if h in stored_blocks]
    one_tx = [stored_blocks[h] for h in heights
              if h in stored_blocks and stored_blocks[h]["receipts"] == 1]
    # A block's size depends on how many votes each of its three vote sets
    # happened to keep. The size that repeats between runs is that of the
    # one-transaction blocks with the fewest votes (the quorum in each set).
    fewest = min((b.get("votes_total", 0) for b in one_tx), default=None)
    fewest_blocks = [b for b in one_tx if b.get("votes_total", 0) == fewest]
    phases = {}
    for phase in PHASES:
        values = [loop_blocks[h]["timings"][phase] for h in heights
                  if loop_blocks[h]["timings"].get(phase) is not None]
        if values:
            phases[phase] = summarize(values)["median"]
    duration_s = max((end - start) / 1000.0, 1e-9)
    attempted = len(records)
    unconfirmed_pct = round(len(unconfirmed) / attempted * 100.0, 3) if attempted else None
    limit = 0.0 if step["senders"] == 1 else float(max_unconfirmed_pct)
    return {
        "name": step["step"],
        "type": step["type"],
        "load": step.get("load"),
        "senders": step["senders"],
        "started_unix_ms": start,
        "ended_unix_ms": end,
        "duration_s": round(duration_s, 3),
        "transactions": {
            "attempted": attempted,
            "confirmed": len(confirmed),
            "refused": len(by_status["refused"]),
            "abandoned": len(by_status["abandoned"]),
            "not_sent": len(by_status["not_sent"]),
            "unconfirmed": len(unconfirmed),
            "unconfirmed_pct": unconfirmed_pct,
            "unconfirmed_limit_pct": limit,
            "retried_at_least_once": retried,
            "refusals_by_code": dict(sorted(refusal_codes.items())),
            "unconfirmed_by_code": dict(sorted(Counter(
                r.get("code") or "unknown" for r in unconfirmed).items())),
        },
        # M1 over every attempted transaction; unconfirmed ones at their give-up time.
        "time_to_confirm_s": seconds(summarize(all_ms)),
        "time_to_confirm_includes_unconfirmed": len(all_ms) - len(confirmed_ms),
        "time_to_confirm_confirmed_only_s": seconds(summarize(confirmed_ms)),
        "time_until_final_s": (withheld(m2_withheld) if m2_withheld
                               else seconds(summarize(final_ms))),              # M2
        "answer_return_s": (withheld(m2_withheld) if m2_withheld
                            else seconds(summarize(return_ms))),               # M1 - M2
        "client_before_submit_s": seconds(summarize(before_submit_ms)),
        "throughput_tps": round(len(confirmed) / duration_s, 3),                # M8
        "blocks": {
            "count": len(heights),
            "first_height": heights[0] if heights else None,
            "last_height": heights[-1] if heights else None,
            "transactions_per_block": summarize(per_block_tx),
            "gap_s": seconds(summarize(gaps)),                                  # M3 round
            "make_block_s": seconds(summarize(rounds)),                         # M3
            "phase_median_ms": phases,
            "record_bytes": summarize(sizes, digits=0),                         # M4
            "one_transaction_record_bytes": summarize(
                [b["record_bytes"] for b in one_tx], digits=0)["median"],
            "one_transaction_fewest_votes_record_bytes": (
                None if not fewest_blocks else int(nearest_rank(
                    [b["record_bytes"] for b in fewest_blocks], 50))),
            "fewest_votes": (fewest_blocks[0].get("votes") if fewest_blocks else None),
            "failed_proposals": len(in_window(loop["failed"], start, end)),
            "view_changes": len(in_window(loop["view_change_events"], start, end)),
        },
    }


def validator_numbers(name: str, samples: list[dict[str, Any]], blocks_made: int,
                      loop_starts: int) -> dict[str, Any]:
    """Memory, threads, CPU and data growth of one validator (M6 in part, M10).

    The memory peak of a service is the larger of two readings: the kernel's own
    high-water mark of its main process (`VmHWM`, a true peak), and the largest
    sampled resident memory of the whole service with its child processes.
    """

    def peak(role: str, key: str) -> int | None:
        values = [s[role][key] for s in samples if s.get(role, {}).get("up") and key in s[role]]
        return max(values) if values else None

    def memory(role: str) -> int | None:
        readings = [value for value in (peak(role, "rss_kb"), peak(role, "hwm_kb")) if value]
        return max(readings) if readings else None

    node_peak, rpc_peak = memory("node"), memory("rpc")
    cpu = {}
    for role in ("node", "rpc"):
        ticks = [(s[role]["cpu_ticks"], s.get("clk_tck", 100)) for s in samples
                 if s.get(role, {}).get("up")]
        if len(ticks) >= 2 and blocks_made > 0:
            cpu[role] = round((ticks[-1][0] - ticks[0][0]) / ticks[0][1] / blocks_made, 4)
        else:
            cpu[role] = None
    data = [s["data_kb"] for s in samples if s.get("data_kb")]
    return {
        "name": name,
        "samples": len(samples),
        "memory_peak_kb": {"node": node_peak, "rpc": rpc_peak,
                           "both": (node_peak + rpc_peak) if node_peak and rpc_peak else None,
                           "node_sampled": peak("node", "rss_kb"),
                           "rpc_sampled": peak("rpc", "rss_kb")},
        "threads_peak": {"node": peak("node", "threads"), "rpc": peak("rpc", "threads")},
        "open_files_peak": {"node": peak("node", "fds"), "rpc": peak("rpc", "fds")},
        "cpu_s_per_block": cpu,
        "data_dir_kb": {"first": data[0] if data else None, "last": data[-1] if data else None,
                        "growth_per_block": (round((data[-1] - data[0]) / blocks_made, 2)
                                             if len(data) >= 2 and blocks_made > 0 else None)},
        "node_down_samples": sum(1 for s in samples if not s.get("node", {}).get("up", True)),
        "rpc_down_samples": sum(1 for s in samples if not s.get("rpc", {}).get("up", True)),
        "loop_starts": loop_starts,
    }


def data_growth_by_quarter(step: dict[str, Any], heights: list[int],
                           loop_blocks: dict[int, dict[str, Any]],
                           samples: dict[str, list[dict[str, Any]]]) -> dict[str, Any]:
    """Data folder growth per block in the first and the last quarter of the
    long-run step, averaged over the validators (the slope W6 asks for)."""

    if len(heights) < 8:
        return {"first_quarter_kb_per_block": None, "last_quarter_kb_per_block": None,
                "change_pct": None}
    quarter = len(heights) // 4
    windows = {
        "first": (loop_blocks[heights[0]]["unix_ms"], loop_blocks[heights[quarter]]["unix_ms"]),
        "last": (loop_blocks[heights[-quarter - 1]]["unix_ms"], loop_blocks[heights[-1]]["unix_ms"]),
    }
    out = {}
    for label, (start, end) in windows.items():
        rates = []
        for series in samples.values():
            inside = [s["data_kb"] for s in series
                      if s.get("data_kb") and start <= s.get("unix_ms", 0) <= end]
            if len(inside) >= 2:
                rates.append((inside[-1] - inside[0]) / quarter)
        out[label] = round(sum(rates) / len(rates), 2) if rates else None
    change = None
    if out["first"] and out["last"] is not None:
        change = round((out["last"] - out["first"]) / out["first"] * 100.0, 2)
    return {"first_quarter_kb_per_block": out["first"], "last_quarter_kb_per_block": out["last"],
            "change_pct": change}


def long_run_numbers(step: dict[str, Any], loop: dict[str, Any],
                     stored_blocks: dict[int, dict[str, Any]],
                     samples: dict[str, list[dict[str, Any]]] | None = None, *,
                     min_blocks: int = 200, max_rise_pct: float = 20.0,
                     max_rise_pct_per_1000_blocks: float = 20.0,
                     max_more_failed_proposals: int = 2) -> dict[str, Any]:
    """Whether the chain slows down over the long-run step (W6 in small).

    Three series are tested the same way (`stats.long_run_check`): the time to
    make a block at the proposer, the time to apply a block, and the gap between
    blocks. State growth shows first in the apply time, which is a small part of
    the round; time lost to failed rounds shows only in the gap. The verdict is
    `rises` when ANY of the three rises, or when the second half of the step has
    more failed proposals than the first half by more than
    `max_more_failed_proposals`.
    """

    loop_blocks = loop["blocks"]
    start, end = step["started_unix_ms"], step["ended_unix_ms"]
    heights = sorted(h for h, b in loop_blocks.items()
                     if b.get("unix_ms") is not None and start <= b["unix_ms"] <= end
                     and b.get("round_ms") is not None)
    limits = {"min_blocks": min_blocks, "max_rise_pct": max_rise_pct,
              "max_rise_pct_per_1000_blocks": max_rise_pct_per_1000_blocks}
    rounds = [float(loop_blocks[h]["round_ms"]) for h in heights]
    out: dict[str, Any] = {
        "step": step["step"],
        "scope_note": LONG_RUN_SCOPE_NOTE,
        "make_block": long_run_check(heights, rounds, **limits),
    }
    apply_heights = [h for h in heights if loop_blocks[h]["timings"].get("local_apply_ms") is not None]
    out["apply"] = long_run_check(
        apply_heights, [float(loop_blocks[h]["timings"]["local_apply_ms"]) for h in apply_heights],
        **limits)
    gap_heights = [b for a, b in zip(heights, heights[1:]) if b == a + 1]
    out["gap"] = long_run_check(
        gap_heights,
        [float(loop_blocks[b]["unix_ms"] - loop_blocks[b - 1]["unix_ms"]) for b in gap_heights],
        **limits)
    failed = in_window(loop["failed"], start, end)
    middle = start + (end - start) / 2.0
    first_half = sum(1 for e in failed if e["unix_ms"] <= middle)
    out["failed_proposals"] = {"first_half": first_half, "second_half": len(failed) - first_half,
                               "max_more_in_second_half": max_more_failed_proposals}
    out["view_changes"] = len(in_window(loop["view_change_events"], start, end))
    out["data_folder_growth"] = data_growth_by_quarter(step, heights, loop_blocks, samples or {})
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
    rising = [name for name in ("make_block", "apply", "gap") if out[name]["verdict"] == "rises"]
    if len(failed) - first_half > first_half + max_more_failed_proposals:
        rising.append("failed_proposals")
    out["rising"] = rising
    if rising:
        out["verdict"] = "rises"
    elif any(out[name]["verdict"] == "too_few_blocks" for name in ("make_block", "apply", "gap")):
        out["verdict"] = "too_few_blocks"
    else:
        out["verdict"] = "holds"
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


def budget_table(steps: list[dict[str, Any]], validators: int) -> list[dict[str, Any]]:
    """The proposed budgets of network-benchmark-v1, Section 8.2, filled in.

    They are proposals set at 16 validators on separate machines and do not gate
    a run until the owner sets them; a local run fills them in for reading only.
    """

    def first(type_key: str, load: str) -> dict[str, Any] | None:
        return next((s for s in steps if s["type"] == type_key and s.get("load") == load), None)

    l1, l0 = first("transfer", "L1"), first("transfer", "L0")
    used = l1 or l0 or {}
    used_load = "L1" if l1 else ("L0" if l0 else None)
    b1 = used.get("time_to_confirm_s", {}).get("p95")
    b2 = used.get("blocks", {}).get("make_block_s", {}).get("p95")
    b3 = (l0 or {}).get("blocks", {}).get("one_transaction_fewest_votes_record_bytes")
    return [
        {"id": "B1", "budget": "a transfer confirms within 6 s at the 95th percentile (proposed to be read under L1)",
         "limit": 6.0, "unit": "s", "measured": b1, "measured_under": used_load,
         "measured_at_validators": validators,
         "holds": None if b1 is None else b1 <= 6.0, "gating": False,
         "note": "measured straight at the validator RPC, not through the wallet proxy"
                 + ("" if used_load == "L1" else "; NOT under L1: the template has no L1 transfer step")},
        {"id": "B2", "budget": "time to make a block under 1.5 s at the 95th percentile",
         "limit": 1.5, "unit": "s", "measured": b2, "measured_under": used_load,
         "measured_at_validators": validators,
         "holds": None if b2 is None else b2 <= 1.5, "gating": False, "note": None},
        {"id": "B3", "budget": "a block with one transfer under 250 KB (set for the new formats)",
         "limit": 250_000, "unit": "bytes", "measured": b3, "measured_under": "L0" if l0 else None,
         "measured_at_validators": validators,
         "holds": None if b3 is None else b3 <= 250_000, "gating": False,
         "note": "today's formats; the block with the fewest votes kept (the quorum in each set)"},
        {"id": "B4", "budget": "a validator sends under 350 GB a month at one block every 3 s",
         "limit": 350, "unit": "GB per month", "measured": None, "measured_under": None,
         "measured_at_validators": validators, "holds": None, "gating": False,
         "note": "bytes sent (M5) are not measured by version 1 of the simulator"},
    ]


def evaluate(*, validator_names: list[str], steps_raw: list[dict[str, Any]],
             tx_records: list[dict[str, Any]], loop_events: dict[str, list[dict[str, Any]]],
             block_facts_list: list[dict[str, Any]], samples: dict[str, list[dict[str, Any]]],
             end_state: dict[str, Any], alive: dict[str, dict[str, bool]],
             sequence_check: list[dict[str, Any]], type_checks: list[dict[str, Any]],
             rules: dict[str, Any], expected_loop_starts: int = 1,
             m2_withheld: str | None = None) -> dict[str, Any]:
    """Every number and every check of a run, from what the run collected.

    The checks (performance-simulator-v1, Section 8):
    C1 no stop; C2 nothing lost, nothing twice; C3 one state; C4 no crash;
    C5 every step confirmed transactions; C6 the chain does not slow down over
    the long run; C7 a type's own check; C8 transactions are answered;
    C9 the records are complete.
    """

    loop = parse_loop_events(loop_events)
    stored = index_blocks(block_facts_list)
    placement = receipt_placement(stored, tx_records)
    by_step: dict[str, list[dict[str, Any]]] = {}
    for record in tx_records:
        by_step.setdefault(record["step"], []).append(record)
    long_rule = rules.get("long_run", {})
    max_unconfirmed = float(rules.get("max_unconfirmed_pct", 1.0))
    steps = []
    for raw in steps_raw:
        numbers = step_numbers(raw, by_step.get(raw["step"], []), loop, stored,
                               max_unconfirmed_pct=max_unconfirmed, m2_withheld=m2_withheld)
        numbers.update({"benchmark_id": raw.get("benchmark_id"), "note": raw.get("note"),
                        "long_run": bool(raw.get("long_run")),
                        "stopped_early": bool(raw.get("stopped_early"))})
        steps.append(numbers)
    total_blocks = len(loop["blocks"])
    validators = []
    crashed = []
    incomplete = []
    for name in validator_names:
        series = samples.get(name, [])
        numbers = validator_numbers(name, series, total_blocks, loop["starts"].get(name, 0))
        validators.append(numbers)
        state = alive.get(name)
        reasons = []
        if state is not None and not all(state.values()):
            reasons.append("a service was not running at the end")
        if numbers["loop_starts"] > expected_loop_starts:
            reasons.append(f"the block loop started {numbers['loop_starts']} times")
        if numbers["node_down_samples"] or numbers["rpc_down_samples"]:
            reasons.append(f"{numbers['node_down_samples']} samples found the validator service "
                           f"down, {numbers['rpc_down_samples']} the RPC service")
        if reasons:
            crashed.append({"validator": name, "why": reasons})
        missing = []
        if not loop_events.get(name):
            missing.append("the block loop's event log")
        if not series:
            missing.append("the resource samples")
        if missing:
            incomplete.append({"validator": name, "missing": missing})
    long_step = next((s for s in steps_raw if s.get("long_run")), None)
    long_run = None if long_step is None else long_run_numbers(
        long_step, loop, stored, samples,
        min_blocks=int(long_rule.get("min_blocks", 200)),
        max_rise_pct=float(long_rule.get("max_rise_pct", 20.0)),
        max_rise_pct_per_1000_blocks=float(long_rule.get("max_rise_pct_per_1000_blocks", 20.0)),
        max_more_failed_proposals=int(long_rule.get("max_more_failed_proposals", 2)))
    no_stop = no_stop_check(loop["blocks"], steps_raw)
    unseen = sum(item.get("unseen_on_chain", 0) for item in sequence_check)
    unread = sum(item.get("senders_unread", 0) for item in sequence_check)
    lost_parts = {
        "confirmed_twice": placement["confirmed_twice"][:10],
        "confirmed_but_not_on_chain": placement["confirmed_but_not_on_chain"][:10],
        "confirmed_at_another_height": placement["confirmed_at_another_height"][:10],
        "confirmed_without_an_id": placement["confirmed_without_an_id"],
        "on_chain_but_unseen_by_the_driver": unseen,
        "senders_whose_sequence_could_not_be_read": unread,
        "blocks_read": len(stored),
        "sequence_cross_check": sequence_check,
    }
    c2_pass = not (placement["confirmed_twice"] or placement["confirmed_but_not_on_chain"]
                   or placement["confirmed_at_another_height"]
                   or placement["confirmed_without_an_id"] or unseen or unread)
    over = [{"step": s["name"], "unconfirmed": s["transactions"]["unconfirmed"],
             "attempted": s["transactions"]["attempted"],
             "unconfirmed_pct": s["transactions"]["unconfirmed_pct"],
             "limit_pct": s["transactions"]["unconfirmed_limit_pct"],
             "by_code": s["transactions"]["unconfirmed_by_code"]}
            for s in steps if s["transactions"]["unconfirmed"]
            and (s["transactions"]["unconfirmed_pct"] or 0) > s["transactions"]["unconfirmed_limit_pct"]]
    end_height = end_state.get("height")
    if end_height is not None and len(stored) != end_height:
        incomplete.append({"blocks_read": len(stored), "chain_height": end_height})
    if end_height is None:
        incomplete.append({"missing": ["the end state of the chain"]})
    checks = [
        {"id": "C1", "rule": "no stop", "pass": not no_stop["violations"],
         "detail": {"worst_gap": no_stop["worst"], "violations": no_stop["violations"][:10]}},
        {"id": "C2", "rule": "nothing lost, nothing twice", "pass": c2_pass, "detail": lost_parts},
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
            "id": "C6", "rule": "the chain does not slow down over the long run",
            "pass": long_run["verdict"] == "holds",
            "detail": {"verdict": long_run["verdict"], "rising": long_run["rising"],
                       "make_block_rise_pct": long_run["make_block"]["rise_pct"],
                       "apply_rise_pct": long_run["apply"]["rise_pct"],
                       "gap_rise_pct": long_run["gap"]["rise_pct"],
                       "blocks": long_run["make_block"]["blocks"],
                       "scope_note": long_run["scope_note"]}})
    for check in type_checks:
        checks.append({"id": "C7", "rule": check["check"], "pass": bool(check["pass"]),
                       "detail": {k: v for k, v in check.items() if k not in ("check", "pass")}})
    checks.append({
        "id": "C8", "rule": "transactions are answered: refused, abandoned and unsent ones stay "
                            "within the step's limit (none under one sender)",
        "pass": not over, "detail": {"steps_over_their_limit": over}})
    checks.append({
        "id": "C9", "rule": "the records are complete: every validator's event log and samples, "
                            "and every block",
        "pass": not incomplete, "detail": {"incomplete": incomplete}})
    checks.append({
        "id": "I1", "rule": "informative: failed proposals and view changes in the whole run "
                            "(compare decides on them)",
        "pass": True,
        "detail": {"failed_proposals": loop["failed_proposals"],
                   "view_changes": loop["view_changes"], "tick_errors": loop["tick_errors"]}})
    memory = [v["memory_peak_kb"]["both"] / 1024.0 for v in validators
              if v["memory_peak_kb"]["both"]]
    return {
        "steps": steps,
        "validators": validators,
        "memory_per_validator_mb": summarize(memory, digits=1),
        "long_run": long_run,
        "checks": checks,
        "blocks_made": total_blocks,
        "failed_proposals": loop["failed_proposals"],
        "view_changes": loop["view_changes"],
    }
