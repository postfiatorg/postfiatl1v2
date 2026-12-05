"""From the raw records of a run to the numbers and the checks of its result file.

Everything here is a pure function of parsed records, so every rule is
unit-tested without a chain: `evaluate` takes what a run collected (transaction
records, the loops' events, the blocks, the samples, the end state) and returns
every number and every check. Measure ids M1 to M11 are those of
docs/specs/network-benchmark-v1.md, Section 3.

Three rules run through it, each an answer to a review of the first version:

- A check is computed from what is there, not from a flag: a step is complete
  when its workload was done and every claimed send has its record, a block
  belongs to a step by height and not by a clock, and a validator's records
  must cover the run (C9), or empty numbers would pass for healthy ones.
- Two rates that are divided by blocks use the blocks of their own window.
- Where two machines' clocks meet, the times are first brought to the client's
  clock, and a verdict that rests on them is `undecidable` when the clocks are
  not known to agree well enough. It is never passed on a guess.
"""

from __future__ import annotations

import json
import math
from collections import Counter
from pathlib import Path
from typing import Any, Iterable

from .stats import long_run_check, nearest_rank, summarize

PHASES = ("outbox_resume_ms", "proposal_ms", "vote_requests_ms", "certificate_ms",
          "consensus_v2_precommit_votes_ms", "local_apply_ms", "certified_sends_ms")
VIEW_TIMEOUT_MS = 30_000      # DEFAULT_VIEW_TIMEOUT_MS, crates/node/src/validator_loop.rs
ROUND_TIMEOUT_MS = 15_000     # DEFAULT_LOOP_ROUND_TIMEOUT_MS
UNCONFIRMED = ("refused", "abandoned", "not_sent")
VOTE_SETS = ("certificate", "prepare", "precommit")
LONG_RUN_SCOPE_NOTE = (
    "This verdict covers the state the run itself builds (accounts, offers, blocks). It does "
    "not cover fast-payment state, the measured cause of the live slowdown (#506): no fast "
    "payment is sent.")
# A check that compares times read on different machines is decided only while
# the clocks, after correction, are known to agree this well.
C1_CLOCK_TOLERANCE_MS = 1000.0     # against limits of 45 s and more
GAP_CLOCK_FRACTION = 0.10          # a gap between two proposers: the error may be at most this share of it
SAMPLE_CLOCK_TOLERANCE_MS = 500.0  # samples are taken at least a second apart
CLOCK_REASON = ("the clocks of the validators are not known to agree closely enough to place {what} "
                "on one time line")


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
    """Size, header facts and the votes each of the three vote sets keep, for
    one block record as the RPC `blocks` returns it."""

    header = record["header"]
    certificate = header.get("certificate") or {}
    commit = header.get("consensus_v2_commit") or {}
    votes = {
        "certificate": len(certificate.get("votes", [])),
        "prepare": len((commit.get("prepare_qc") or {}).get("votes", [])),
        "precommit": len((commit.get("precommit_qc") or {}).get("votes", [])),
    }
    # What the chain signed with, and in what format it voted: read from the
    # votes themselves. A certificate vote names its algorithm at the top; a
    # vote of a quorum certificate names it inside its signature.
    prepare = (commit.get("prepare_qc") or {}).get("votes") or []
    precommit = (commit.get("precommit_qc") or {}).get("votes") or []
    algorithms = Counter(vote_algorithm(vote) for vote in [*(certificate.get("votes") or []), *prepare, *precommit])
    vote_schemas = Counter(vote.get("schema") or "unknown" for vote in [*prepare, *precommit])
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
        "signature_algorithms": dict(sorted(algorithms.items())),
        "vote_schemas": dict(sorted(vote_schemas.items())),
        "commit_schema": commit.get("schema"),
    }


def vote_algorithm(vote: dict[str, Any]) -> str:
    return vote.get("algorithm_id") or (vote.get("signature") or {}).get("algorithm_id") or "unknown"


def index_blocks(facts: Iterable[dict[str, Any]]) -> dict[int, dict[str, Any]]:
    return {int(item["height"]): item for item in facts}


def vote_tuple(block: dict[str, Any]) -> tuple[int, ...]:
    return tuple(int(block["votes"][name]) for name in VOTE_SETS)


def receipt_placement(stored: dict[int, dict[str, Any]], records: Iterable[dict[str, Any]]
                      ) -> dict[str, Any]:
    """M9 from the chain itself: every transaction the driver saw confirmed is in
    exactly one block, the block the driver was told; none is on the chain twice,
    and none is counted twice by the driver."""

    where: dict[str, list[int]] = {}
    for height, block in stored.items():
        for tx_id in block.get("receipt_ids", []):
            where.setdefault(tx_id, []).append(height)
    twice = sorted(tx_id for tx_id, heights in where.items() if len(heights) > 1)
    missing = []
    wrong_height = []
    no_id = 0
    seen: Counter[str] = Counter()
    for record in records:
        if record.get("status") != "confirmed":
            continue
        if not record.get("tx_id"):
            no_id += 1
            continue
        seen[record["tx_id"]] += 1
        heights = where.get(record["tx_id"])
        if not heights:
            missing.append(record["tx_id"])
        elif record.get("height") is None or heights != [record["height"]]:
            wrong_height.append(record["tx_id"])
    return {"confirmed_twice": twice, "confirmed_but_not_on_chain": missing,
            "confirmed_at_another_height": wrong_height, "confirmed_without_an_id": no_id,
            "confirmed_twice_by_the_driver": sorted(t for t, n in seen.items() if n > 1)}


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


# -- clocks -------------------------------------------------------------------

def to_client_time(unix_ms: int | None, reading: dict[str, Any] | None) -> int | None:
    """A time read on a validator's clock, on the client's clock.

    `reading` holds the offset of that validator against the client (its clock
    minus the client's) at the start and at the end of the run, with the
    client's own time at both readings. Between them the offset is taken to
    move in a straight line. Without both readings the time is given back as
    it is, and the caller must not decide on it (see `clock_bound_ms`).
    """

    if unix_ms is None or not reading:
        return unix_ms
    start, end = reading.get("start") or {}, reading.get("end") or {}
    if start.get("offset_ms") is None or end.get("offset_ms") is None:
        return unix_ms
    first_client = start.get("client_unix_ms")
    last_client = end.get("client_unix_ms")
    if first_client is None or last_client is None or last_client <= first_client:
        return unix_ms - start["offset_ms"]
    # The client's time when the reading was taken: the validator's time, less its offset.
    fraction = (unix_ms - start["offset_ms"] - first_client) / float(last_client - first_client)
    fraction = min(1.0, max(0.0, fraction))
    return int(round(unix_ms - (start["offset_ms"] + (end["offset_ms"] - start["offset_ms"]) * fraction)))


def clock_bound_ms(reading: dict[str, Any] | None) -> float | None:
    """How far a corrected time of one validator may still be off the client's
    clock: the larger reading uncertainty, plus the whole distance the offset
    moved between the two readings (it need not have moved in a straight line).
    None when either reading is missing."""

    if not reading:
        return None
    first, last = reading.get("start") or {}, reading.get("end") or {}
    if first.get("offset_ms") is None or last.get("offset_ms") is None:
        return None
    uncertainties = [r.get("uncertainty_ms") or 0.0 for r in (first, last)]
    return round(max(uncertainties) + abs(last["offset_ms"] - first["offset_ms"]), 1)


def on_client_clock(loop_events: dict[str, list[dict[str, Any]]],
                    samples: dict[str, list[dict[str, Any]]], validators: dict[str, Any]
                    ) -> tuple[dict[str, list[dict[str, Any]]], dict[str, list[dict[str, Any]]]]:
    """Every validator's events and samples with their times on the client's clock."""

    if not validators:
        return loop_events, samples
    events, resource = {}, {}
    for name, rows in loop_events.items():
        reading = validators.get(name)
        events[name] = [{**e, "unix_ms": to_client_time(e.get("unix_ms"), reading)} if "unix_ms" in e else e
                        for e in rows]
    for name, rows in samples.items():
        reading = validators.get(name)
        resource[name] = [{**s, "unix_ms": to_client_time(s.get("unix_ms"), reading)} for s in rows]
    return events, resource


# -- blocks and steps -----------------------------------------------------------

def bind_blocks(steps_raw: list[dict[str, Any]], records: list[dict[str, Any]],
                loop_blocks: dict[int, dict[str, Any]]) -> dict[str, dict[str, Any]]:
    """Which blocks belong to each load step.

    By height wherever the step's confirmed transactions name blocks: from the
    block of its first one to the block of its last one. Set-up transactions
    between two steps then belong to neither step, and no clock is involved. A
    step none of whose transactions name a block falls back to the blocks whose
    events lie in its time window, and says so (`by`).
    """

    by_step: dict[str, set[int]] = {}
    for record in records:
        if record.get("status") == "confirmed" and record.get("height"):
            by_step.setdefault(record["step"], set()).add(int(record["height"]))
    binding = {}
    for step in steps_raw:
        heights = sorted(by_step.get(step["step"], set()))
        if heights:
            inside = [h for h in heights if h in loop_blocks] + [
                h for h in loop_blocks if heights[0] <= h <= heights[-1]]
            binding[step["step"]] = {"first_height": heights[0], "last_height": heights[-1],
                                     "by": "height", "heights": sorted(set(inside))}
            continue
        start, end = step["started_unix_ms"], step["ended_unix_ms"]
        inside = sorted(h for h, b in loop_blocks.items()
                        if b.get("unix_ms") is not None and start <= b["unix_ms"] <= end)
        binding[step["step"]] = {"first_height": inside[0] if inside else None,
                                 "last_height": inside[-1] if inside else None,
                                 "by": "time", "heights": inside}
    return binding


def blocks_between(block_times: list[int], start_ms: int, end_ms: int) -> int:
    """Blocks made after `start_ms` and up to `end_ms` (both on one clock)."""

    return sum(1 for t in block_times if start_ms < t <= end_ms)


def one_transaction_sizes(stored_blocks: dict[int, dict[str, Any]], heights: list[int]) -> list[dict[str, Any]]:
    """The one-transaction blocks of a step, grouped by the votes each of their
    three vote sets kept. A block's size depends on that tuple, so only blocks
    with the same tuple are compared between runs."""

    groups: dict[tuple[int, ...], list[int]] = {}
    for h in heights:
        block = stored_blocks.get(h)
        if block is not None and block["receipts"] == 1:
            groups.setdefault(vote_tuple(block), []).append(int(block["record_bytes"]))
    return [{"votes": list(votes), "blocks": len(sizes),
             "median_bytes": int(nearest_rank(sizes, 50)),
             "min_bytes": min(sizes), "max_bytes": max(sizes)}
            for votes, sizes in sorted(groups.items())]


def step_numbers(step: dict[str, Any], records: list[dict[str, Any]], loop: dict[str, Any],
                 stored_blocks: dict[int, dict[str, Any]], heights: list[int], *,
                 max_unconfirmed_pct: float = 1.0, m2_withheld: str | None = None,
                 gap_clock_error_ms: float | None = 0.0,
                 m2_clock_error_ms: float | None = 0.0) -> dict[str, Any]:
    """Every number of one load step, over the blocks bound to it (`heights`).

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
    timed = [h for h in heights if loop_blocks[h].get("unix_ms") is not None]
    gaps = [loop_blocks[b]["unix_ms"] - loop_blocks[a]["unix_ms"]
            for a, b in zip(timed, timed[1:]) if b == a + 1]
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
    if gap_clock_error_ms is None or not math.isfinite(gap_clock_error_ms):
        gap = withheld(CLOCK_REASON.format(
            what="the gap between blocks (a validator's clock could not be read)"))
        gap["clock_error_ms_at_most"] = None
    else:
        gap = seconds(summarize(gaps))
        if gap_clock_error_ms > 0 and gap.get("count"):
            # Each gap is between two proposers' clocks: this is how far it may be off.
            gap["clock_error_ms_at_most"] = round(gap_clock_error_ms, 1)
    if m2_withheld:
        time_until_final = withheld(m2_withheld)
        answer_return = withheld(m2_withheld)
        if m2_clock_error_ms is None or not math.isfinite(m2_clock_error_ms):
            time_until_final["clock_error_ms_at_most"] = None
            answer_return["clock_error_ms_at_most"] = None
    elif m2_clock_error_ms is None or not math.isfinite(m2_clock_error_ms):
        reason = CLOCK_REASON.format(what="time until final (a validator's clock could not be read)")
        time_until_final = withheld(reason)
        time_until_final["clock_error_ms_at_most"] = None
        answer_return = withheld(reason)
        answer_return["clock_error_ms_at_most"] = None
    else:
        time_until_final = seconds(summarize(final_ms))
        answer_return = seconds(summarize(return_ms))
        if m2_clock_error_ms > 0:
            if time_until_final.get("count"):
                time_until_final["clock_error_ms_at_most"] = round(m2_clock_error_ms, 1)
            if answer_return.get("count"):
                answer_return["clock_error_ms_at_most"] = round(m2_clock_error_ms, 1)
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
        "time_until_final_s": time_until_final,                                 # M2
        "answer_return_s": answer_return,                                       # M1 - M2
        "client_before_submit_s": seconds(summarize(before_submit_ms)),
        "throughput_tps": round(len(confirmed) / duration_s, 3),                # M8
        "blocks": {
            "count": len(heights),
            "first_height": heights[0] if heights else None,
            "last_height": heights[-1] if heights else None,
            "transactions_per_block": summarize(per_block_tx),
            "gap_s": gap,                                                        # M3 round
            "make_block_s": seconds(summarize(rounds)),                         # M3
            "phase_median_ms": phases,
            "record_bytes": summarize(sizes, digits=0),                         # M4
            "one_transaction_record_bytes": summarize(
                [b["record_bytes"] for b in one_tx], digits=0)["median"],
            "one_transaction_fewest_votes_record_bytes": (
                None if not fewest_blocks else int(nearest_rank(
                    [b["record_bytes"] for b in fewest_blocks], 50))),
            "fewest_votes": (fewest_blocks[0].get("votes") if fewest_blocks else None),
            "one_transaction_record_bytes_by_votes": one_transaction_sizes(stored_blocks, heights),
            "failed_proposals": len(in_window(loop["failed"], start, end)),
            "view_changes": len(in_window(loop["view_change_events"], start, end)),
        },
    }


# -- validators --------------------------------------------------------------

def block_times_of(loop_blocks: dict[int, dict[str, Any]]) -> list[int]:
    return sorted(b["unix_ms"] for b in loop_blocks.values() if b.get("unix_ms") is not None)


def _window_rate(rows: list[tuple[int, float]], block_times: Any) -> tuple[float | None, dict[str, Any]]:
    """(value of the last row − of the first row) / the blocks made between those
    two rows. `block_times` is the list of the run's block times, or a plain
    number of blocks for a caller that has none."""

    first_time, last_time = rows[0][0], rows[-1][0]
    blocks = (block_times if isinstance(block_times, (int, float))
              else blocks_between(block_times, first_time, last_time))
    window = {"from_unix_ms": first_time, "to_unix_ms": last_time, "blocks": blocks}
    if blocks <= 0:
        return None, window
    return round((rows[-1][1] - rows[0][1]) / blocks, 4), window


def _service_up(sample: dict[str, Any], role: str) -> bool | None:
    """True when the service was explicitly reported up, False when explicitly
    reported down, and None when service status is absent (unknown, not up)."""
    info = sample.get(role)
    if isinstance(info, dict) and isinstance(info.get("up"), bool):
        return info["up"]
    return None


def _is_num(value: Any) -> bool:
    return isinstance(value, (int, float)) and not isinstance(value, bool) and math.isfinite(value)


def _sample_usable(sample: dict[str, Any]) -> bool:
    """True only when a sample has a finite timestamp, positive data_kb,
    explicit boolean service statuses for both services, and finite memory and
    CPU readings for every service reported up."""
    if not isinstance(sample, dict):
        return False
    if not _is_num(sample.get("unix_ms")):
        return False
    if not _is_num(sample.get("data_kb")) or sample["data_kb"] <= 0:
        return False
    for role in ("node", "rpc"):
        up = _service_up(sample, role)
        if up is None:
            return False
        if up is True:
            info = sample[role]
            if not (_is_num(info.get("rss_kb")) and info["rss_kb"] > 0
                    and _is_num(info.get("hwm_kb")) and info["hwm_kb"] > 0
                    and _is_num(info.get("cpu_ticks")) and info["cpu_ticks"] >= 0):
                return False
    return True


def validator_numbers(name: str, samples: list[dict[str, Any]], block_times: Any,
                      loop_starts: int, *, clocks_decidable: bool = True) -> dict[str, Any]:
    """Memory, threads, CPU and data growth of one validator (M6 in part, M10).

    The memory peak of a service is the larger of two readings: the kernel's own
    high-water mark of its main process (`VmHWM`, a true peak), and the largest
    sampled resident memory of the whole service with its child processes.

    CPU seconds per block and data growth per block are each divided by the
    blocks made between that series' own first and last reading, not by the
    blocks of the whole run: the samplers start after the first blocks and stop
    before the last are read. `block_times` is the run's list of block times.
    A plain number is accepted as the count of blocks. When `clocks_decidable`
    is False and `block_times` is a list of block timestamps, cross-clock
    window block counts and rates are withheld (None).
    """

    def peak(role: str, key: str) -> int | None:
        values = [s[role][key] for s in samples
                  if _service_up(s, role) is True and _is_num(s[role].get(key))]
        return max(values) if values else None

    def memory(role: str) -> int | None:
        readings = [value for value in (peak(role, "rss_kb"), peak(role, "hwm_kb")) if value]
        return max(readings) if readings else None

    def readable(role: str, key: str) -> list[tuple[int, float]]:
        return [(s["unix_ms"], s[role][key]) for s in samples
                if _service_up(s, role) is True and _is_num(s[role].get(key))
                and _is_num(s.get("unix_ms"))]

    cross_clock_blocked = (not clocks_decidable) and not isinstance(block_times, (int, float))
    node_peak, rpc_peak = memory("node"), memory("rpc")
    cpu, cpu_windows = {}, {}
    hz = next((s.get("clk_tck", 100) for s in samples if _is_num(s.get("clk_tck")) and s["clk_tck"] > 0), 100)
    for role in ("node", "rpc"):
        rows = readable(role, "cpu_ticks")
        if len(rows) >= 2:
            if cross_clock_blocked:
                cpu[role] = None
                cpu_windows[role] = {
                    "from_unix_ms": rows[0][0], "to_unix_ms": rows[-1][0], "blocks": None,
                    "withheld": CLOCK_REASON.format(what=f"{role} CPU seconds per block"),
                }
            else:
                # CPU seconds (the ticks over the clock ticks per second of that machine) per block of the window.
                rate, window = _window_rate([(t, v / float(hz)) for t, v in rows], block_times)
                cpu[role] = rate
                cpu_windows[role] = window
        else:
            cpu[role] = None
    together = [s["node"]["rss_kb"] + s["rpc"]["rss_kb"] for s in samples
                if _service_up(s, "node") is True and _service_up(s, "rpc") is True
                and _is_num(s["node"].get("rss_kb")) and _is_num(s["rpc"].get("rss_kb"))]
    data = [(s["unix_ms"], s["data_kb"]) for s in samples
            if _is_num(s.get("data_kb")) and s["data_kb"] > 0 and _is_num(s.get("unix_ms"))]
    if len(data) >= 2:
        if cross_clock_blocked:
            growth = None
            data_window = {
                "from_unix_ms": data[0][0], "to_unix_ms": data[-1][0], "blocks": None,
                "withheld": CLOCK_REASON.format(what="data folder growth per block"),
            }
        else:
            growth, data_window = _window_rate(data, block_times)
    else:
        growth, data_window = None, None
    return {
        "name": name,
        "samples": len(samples),
        "memory_peak_kb": {"node": node_peak, "rpc": rpc_peak,
                           # The two services' peaks added, each taken at its own moment.
                           "both": (node_peak + rpc_peak) if node_peak and rpc_peak else None,
                           # Both services at one and the same sample: a simultaneous reading.
                           "both_at_one_sample": max(together) if together else None,
                           "node_sampled": peak("node", "rss_kb"),
                           "rpc_sampled": peak("rpc", "rss_kb")},
        "threads_peak": {"node": peak("node", "threads"), "rpc": peak("rpc", "threads")},
        "open_files_peak": {"node": peak("node", "fds"), "rpc": peak("rpc", "fds")},
        "cpu_s_per_block": cpu,
        "cpu_window": cpu_windows,
        "data_dir_kb": {"first": data[0][1] if data else None, "last": data[-1][1] if data else None,
                        "growth_per_block": (round(growth, 2) if growth is not None else None),
                        "window": data_window},
        "node_down_samples": sum(1 for s in samples if _service_up(s, "node") is False),
        "rpc_down_samples": sum(1 for s in samples if _service_up(s, "rpc") is False),
        "node_unknown_samples": sum(1 for s in samples if _service_up(s, "node") is None),
        "rpc_unknown_samples": sum(1 for s in samples if _service_up(s, "rpc") is None),
        "loop_starts": loop_starts,
    }


def data_growth_by_quarter(heights: list[int], loop_blocks: dict[int, dict[str, Any]],
                           samples: dict[str, list[dict[str, Any]]], block_times: list[int],
                           *, decidable: bool = True) -> dict[str, Any]:
    """Data folder growth per block in the first and the last quarter of the
    long-run step, averaged over the validators (the slope W6 asks for).

    Each validator's growth is divided by the blocks made between its own first
    and last sample inside the quarter, which is a few blocks short of the
    quarter when the samples are seconds apart. The windows pair the time on a
    validator's clock with the time on the proposers' clocks, so they need the
    clocks to agree; when they do not, the growth is withheld with the reason.
    """

    if len(heights) < 8:
        return {"first_quarter_kb_per_block": None, "last_quarter_kb_per_block": None,
                "change_pct": None}
    if not decidable:
        return {"first_quarter_kb_per_block": None, "last_quarter_kb_per_block": None,
                "change_pct": None, "withheld": CLOCK_REASON.format(what="the data folder's growth by quarter")}
    quarter = len(heights) // 4
    windows = {
        "first": (loop_blocks[heights[0]]["unix_ms"], loop_blocks[heights[quarter]]["unix_ms"]),
        "last": (loop_blocks[heights[-quarter - 1]]["unix_ms"], loop_blocks[heights[-1]]["unix_ms"]),
    }
    out = {}
    for label, (start, end) in windows.items():
        rates = []
        for series in samples.values():
            inside = [(s["unix_ms"], s["data_kb"]) for s in series
                      if s.get("data_kb") and s.get("unix_ms") is not None
                      and start <= s["unix_ms"] <= end]
            if len(inside) >= 2:
                rate, _window = _window_rate(inside, block_times)
                if rate is not None:
                    rates.append(rate)
        out[label] = round(sum(rates) / len(rates), 2) if rates else None
    change = None
    if out["first"] and out["last"] is not None:
        change = round((out["last"] - out["first"]) / out["first"] * 100.0, 2)
    return {"first_quarter_kb_per_block": out["first"], "last_quarter_kb_per_block": out["last"],
            "change_pct": change}


def long_run_numbers(step: dict[str, Any], loop: dict[str, Any],
                     stored_blocks: dict[int, dict[str, Any]], heights: list[int],
                     samples: dict[str, list[dict[str, Any]]] | None = None, *,
                     min_blocks: int = 200, max_rise_pct: float = 20.0,
                     max_rise_pct_per_1000_blocks: float = 20.0,
                     max_more_failed_proposals: int = 2, block_times: list[int] | None = None,
                     gap_clock_error_ms: float | None = 0.0, samples_decidable: bool = True,
                     ) -> dict[str, Any]:
    """Whether the chain slows down over the long-run step (W6 in small).

    Three series are tested the same way (`stats.long_run_check`): the time to
    make a block at the proposer, the time to apply a block, and the gap between
    blocks. State growth shows first in the apply time, which is a small part of
    the round; time lost to failed rounds shows only in the gap. The verdict is
    `rises` when ANY of the three rises, or when the second half of the step has
    more failed proposals than the first half by more than
    `max_more_failed_proposals`.

    The round and the apply time are each read on one machine. The gap is read
    on two: when the clocks are not known to agree within a tenth of the gap,
    the gap series is `undecidable`, and so is the verdict unless another
    series already says `rises`.
    """

    loop_blocks = loop["blocks"]
    start, end = step["started_unix_ms"], step["ended_unix_ms"]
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
    if gap_clock_error_ms is None or not math.isfinite(gap_clock_error_ms):
        out["gap"] = long_run_check([], [], **limits)
        out["gap"]["blocks"] = len(gap_heights)
        out["gap"]["verdict"] = "undecidable"
        out["gap"]["undecidable_because"] = CLOCK_REASON.format(
            what="the gap between blocks (a validator's clock could not be read)")
    else:
        gaps = [float(loop_blocks[b]["unix_ms"] - loop_blocks[b - 1]["unix_ms"]) for b in gap_heights]
        out["gap"] = long_run_check(gap_heights, gaps, **limits)
        first_gap = out["gap"]["first_quarter_median_ms"]
        # `gap_clock_error_ms` is already the two-clock gap bound (2 * clock_error).
        if first_gap and gap_clock_error_ms > GAP_CLOCK_FRACTION * first_gap:
            out["gap"]["verdict"] = "undecidable"
            out["gap"]["undecidable_because"] = CLOCK_REASON.format(
                what="the gap between blocks (the clocks may be "
                     f"{gap_clock_error_ms:.0f} ms apart, a tenth of the gap is "
                     f"{GAP_CLOCK_FRACTION * first_gap:.0f} ms)")
    failed = in_window(loop["failed"], start, end)
    middle = start + (end - start) / 2.0
    first_half = sum(1 for e in failed if e["unix_ms"] <= middle)
    out["failed_proposals"] = {"first_half": first_half, "second_half": len(failed) - first_half,
                               "max_more_in_second_half": max_more_failed_proposals}
    out["view_changes"] = len(in_window(loop["view_change_events"], start, end))
    out["data_folder_growth"] = data_growth_by_quarter(
        heights, loop_blocks, samples or {}, block_times or [], decidable=samples_decidable)
    sized = [h for h in heights if h in stored_blocks]
    if len(sized) >= 8:
        quarter = len(sized) // 4
        out["record_bytes_first_quarter_median"] = summarize(
            [stored_blocks[h]["record_bytes"] for h in sized[:quarter]], digits=0)["median"]
        out["record_bytes_last_quarter_median"] = summarize(
            [stored_blocks[h]["record_bytes"] for h in sized[-quarter:]], digits=0)["median"]
    # The per-block series, for a chart of the run (a KPI view reads this).
    # An apply time the loop did not report is null, never 0.
    out["series"] = {
        "height": heights,
        "make_block_ms": [int(value) for value in rounds],
        "apply_ms": [round(float(loop_blocks[h]["timings"]["local_apply_ms"]), 1)
                     if loop_blocks[h]["timings"].get("local_apply_ms") is not None else None
                     for h in heights],
        "transactions": [loop_blocks[h].get("transactions") for h in heights],
    }
    rising = [name for name in ("make_block", "apply", "gap") if out[name]["verdict"] == "rises"]
    if len(failed) - first_half > first_half + max_more_failed_proposals:
        rising.append("failed_proposals")
    out["rising"] = rising
    if rising:
        out["verdict"] = "rises"
    elif any(out[name]["verdict"] == "undecidable" for name in ("make_block", "apply", "gap")):
        out["verdict"] = "undecidable"
    elif any(out[name]["verdict"] == "too_few_blocks" for name in ("make_block", "apply", "gap")):
        out["verdict"] = "too_few_blocks"
    else:
        out["verdict"] = "holds"
    return out


def no_stop_check(loop_blocks: dict[int, dict[str, Any]], steps_raw: list[dict[str, Any]],
                  binding: dict[str, dict[str, Any]], *, clock_error_ms: float | None = 0.0
                  ) -> dict[str, Any]:
    """No stop: inside a load step (a transaction is always waiting there), every
    gap between two blocks is shorter than the view timeouts of the views the
    later block spans plus one round timeout (network-benchmark-v1, Section 8.1).

    The step's blocks are those of `binding` (by height). Three waits count:
    between two of its consecutive blocks, from the start of the step to its
    first block, and from its last block to the end of the step, so a chain that
    stops for good is caught whether or not a later block exists. A step in
    which nothing was submitted expects no block and has no waits.
    """

    worst = None
    violations = []
    for step in steps_raw:
        if not step.get("submitted", True):
            continue
        heights = binding[step["step"]]["heights"]
        for a, b in zip(heights, heights[1:]):
            if b != a + 1:
                continue
            t0, t1 = loop_blocks[a]["unix_ms"], loop_blocks[b]["unix_ms"]
            if t0 is None or t1 is None:
                continue
            gap = t1 - t0
            view = int(loop_blocks[b].get("view") or 0)
            allowed = sum(VIEW_TIMEOUT_MS * (2 ** v) for v in range(view + 1)) + ROUND_TIMEOUT_MS
            if worst is None or gap > worst["gap_ms"]:
                worst = {"height": b, "gap_ms": gap, "view": view, "allowed_ms": allowed}
            if gap >= allowed:
                violations.append({"height": b, "gap_ms": gap, "view": view, "allowed_ms": allowed})
        allowed = VIEW_TIMEOUT_MS + ROUND_TIMEOUT_MS
        start, end = step["started_unix_ms"], step["ended_unix_ms"]
        if heights and loop_blocks[heights[0]].get("unix_ms") is not None:
            # The transaction of the step was submitted as the step began: its block is the first.
            first = loop_blocks[heights[0]]
            view = int(first.get("view") or 0)
            first_allowed = sum(VIEW_TIMEOUT_MS * (2 ** v) for v in range(view + 1)) + ROUND_TIMEOUT_MS
            wait = first["unix_ms"] - start
            if wait >= first_allowed:
                violations.append({"step": step.get("step"), "gap_ms": wait, "view": view,
                                   "allowed_ms": first_allowed, "no_block_at_the_start_of_the_step": True})
            last_time = loop_blocks[heights[-1]]["unix_ms"]
        else:
            last_time = start   # no block at all in the step
        tail = end - last_time
        if tail >= allowed:
            violations.append({"step": step.get("step"), "gap_ms": tail, "allowed_ms": allowed,
                               "no_block_until_the_step_ended": True})
    return {"worst": worst, "violations": violations,
            "decidable": (clock_error_ms is not None and math.isfinite(clock_error_ms)
                          and clock_error_ms <= C1_CLOCK_TOLERANCE_MS)}


def workload_of(step: dict[str, Any], records: list[dict[str, Any]]) -> dict[str, Any]:
    """Whether a load step did the work its template asked for.

    `claimed` and `complete` are the driver's, read while the step ran;
    `recorded` is counted here, from the records of the step. The step is
    complete only when the driver finished the workload and every claim still
    has its record: records that went missing after the step are a workload
    that was cut short. A step without this information (a result written by an
    older version of the simulator) is not known to be complete.
    """

    raw = step.get("workload") if isinstance(step.get("workload"), dict) else {}
    recorded = len(records)
    target = {k: v for k, v in (raw.get("target") or {}).items() if v is not None}
    if not isinstance(raw.get("claimed"), int):
        return {"target": target, "claimed": None, "recorded": recorded, "complete": None,
                "stop_reason": raw.get("stop_reason"),
                "why": "the step does not say how many sends its driver claimed"
                       if raw else "the step does not say how much work was asked of the senders"}
    out = {"target": target, "claimed": raw["claimed"], "recorded": recorded,
           "stop_reason": raw.get("stop_reason"), "worker_errors": raw.get("worker_errors", 0),
           "complete": bool(raw.get("complete"))}
    asked = target.get("transactions")
    if not raw.get("complete"):
        out["complete"] = False
        out["why"] = ("a sender broke off" if raw.get("stop_reason") == "worker_error" else
                      f"the step ended before its workload was done ({raw.get('stop_reason')})")
    elif isinstance(asked, int) and asked != raw["claimed"]:
        # A fixed count is complete at exactly that count, whatever the driver wrote.
        out["complete"] = False
        out["why"] = f"{asked} transactions were asked for, {raw['claimed']} were claimed"
    elif recorded != raw["claimed"]:
        out["complete"] = False
        out["why"] = f"{raw['claimed'] - recorded} of its {raw['claimed']} claimed sends left no record"
    return out


def sample_coverage(name: str, series: list[dict[str, Any]], window_start: int, window_end: int,
                    *, sample_interval_s: float | None = None) -> dict[str, Any] | None:
    """Do one validator's samples cover the time the steps ran in? None when
    they do. The samplers start before the first step and stop after the last,
    so a stream that begins late, ends early or has a hole is missing
    observations, and its numbers are not the run's.

    When `sample_interval_s` is configured, allowable edges and holes are
    checked against that configured interval rather than estimated from the
    surviving stream (otherwise deleting everything except the first and last
    reading inflates the estimated interval to the whole run)."""

    raw_times = [s["unix_ms"] for s in series if isinstance(s, dict) and _is_num(s.get("unix_ms"))]
    if len(raw_times) >= 2 and min(b - a for a, b in zip(raw_times, raw_times[1:])) < 0:
        return {"validator": name, "problem": "sample timestamps go backward"}
    times = [s["unix_ms"] for s in series if _sample_usable(s)]
    if len(times) < 2:
        return {"validator": name, "samples": len(series), "usable_samples": len(times),
                "problem": "fewer than two usable resource samples carry a time"}
    spacing = sorted(b - a for a, b in zip(times, times[1:]))
    if spacing[0] < 0:
        return {"validator": name, "problem": "sample timestamps go backward"}
    if sample_interval_s is not None and _is_num(sample_interval_s) and float(sample_interval_s) > 0:
        expected_ms = float(sample_interval_s) * 1000.0
        tolerance = max(2.0 * expected_ms + 2_000.0, 4_000.0)
        max_gap = max(5.0 * expected_ms + 2_000.0, 7_000.0)
    else:
        # Even without a configured interval, cap the baseline at the default
        # 5 s interval so a sparse stream cannot self-justify arbitrary holes.
        expected_ms = min(float(spacing[len(spacing) // 2]), 5_000.0)
        tolerance = 2.0 * expected_ms + 2_000.0
        max_gap = max(5.0 * expected_ms, 25_000.0)
    if times[0] > window_start + tolerance:
        return {"validator": name, "problem": "the samples begin after the first step started",
                "late_by_ms": times[0] - window_start}
    if times[-1] < window_end - tolerance:
        return {"validator": name, "problem": "the samples end before the last step ended",
                "early_by_ms": window_end - times[-1]}
    largest = spacing[-1]
    if largest > max_gap:
        out = {"validator": name, "problem": "a hole between two samples",
               "largest_gap_ms": largest, "allowed_gap_ms": max_gap}
        if sample_interval_s is not None:
            out["configured_interval_ms"] = expected_ms
        else:
            out["typical_gap_ms"] = spacing[len(spacing) // 2]
        return out
    return None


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
             m2_withheld: str | None = None, clocks: dict[str, Any] | None = None) -> dict[str, Any]:
    """Every number and every check of a run, from what the run collected.

    `clocks` names each validator's clock readings at the start and at the end
    of the run (`{validator: {start: {...}, end: {...}}}`); with them every
    validator's time is first put on the client's clock. Without them (one
    machine) the times are taken as they are.

    The checks (performance-simulator-v1, Section 8):
    C1 no stop; C2 nothing lost, nothing twice; C3 one state; C4 no crash;
    C5 every step ran its whole workload and confirmed transactions; C6 the
    chain does not slow down over the long run; C7 a type's own check; C8
    transactions are answered; C9 the records are complete and cover the run.

    A check that cannot be decided because two machines' clocks are not known
    to agree passes neither: it has `undecidable` true and its reason.
    """

    clock_error: float | None = 0.0
    if clocks:
        bounds = [clock_bound_ms(reading) for reading in clocks.values()]
        clock_error = None if (not bounds or any(b is None for b in bounds)) else max(bounds)
        loop_events, samples = on_client_clock(loop_events, samples, clocks)
    loop = parse_loop_events(loop_events)
    stored = index_blocks(block_facts_list)
    placement = receipt_placement(stored, tx_records)
    by_step: dict[str, list[dict[str, Any]]] = {}
    for record in tx_records:
        by_step.setdefault(record["step"], []).append(record)
    long_rule = rules.get("long_run", {})
    max_unconfirmed = float(rules.get("max_unconfirmed_pct", 1.0))
    binding = bind_blocks(steps_raw, tx_records, loop["blocks"])
    block_times = block_times_of(loop["blocks"])
    gap_error: float | None = None if clock_error is None else 2.0 * clock_error
    # A step in which nothing was submitted (no sender could sign) expects no block.
    steps_for_checks = [{**raw, "submitted": any(r.get("status") != "not_sent"
                                                 for r in by_step.get(raw["step"], []))}
                        for raw in steps_raw]
    samples_decidable = clock_error is not None and clock_error <= SAMPLE_CLOCK_TOLERANCE_MS
    steps = []
    for raw in steps_raw:
        records = by_step.get(raw["step"], [])
        numbers = step_numbers(raw, records, loop, stored, binding[raw["step"]]["heights"],
                               max_unconfirmed_pct=max_unconfirmed, m2_withheld=m2_withheld,
                               gap_clock_error_ms=gap_error, m2_clock_error_ms=clock_error)
        numbers.update({"benchmark_id": raw.get("benchmark_id"), "note": raw.get("note"),
                        "long_run": bool(raw.get("long_run")),
                        "stopped_early": bool(raw.get("stopped_early")),
                        "bound_by": binding[raw["step"]]["by"],
                        "workload": workload_of(raw, records),
                        # What a step with a block target asked of the chain's height, and what it saw.
                        "block_target": raw.get("block_target")})
        steps.append(numbers)
    validators = []
    crashed = []
    incomplete = []
    for name in validator_names:
        series = samples.get(name, [])
        numbers = validator_numbers(name, series, block_times, loop["starts"].get(name, 0),
                                    clocks_decidable=samples_decidable)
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
        if numbers["node_unknown_samples"] or numbers["rpc_unknown_samples"]:
            reasons.append(f"{numbers['node_unknown_samples']} samples lacked validator service "
                           f"status (unknown), {numbers['rpc_unknown_samples']} lacked RPC service "
                           "status (unknown)")
        if reasons:
            crashed.append({"validator": name, "why": reasons})
        missing = []
        if not loop_events.get(name):
            missing.append("the block loop's event log")
        if not series:
            missing.append("the resource samples")
        else:
            if numbers["node_unknown_samples"] or numbers["rpc_unknown_samples"]:
                missing.append("service status in the resource samples")
            unusable = sum(1 for s in series if not _sample_usable(s))
            if unusable:
                missing.append(f"{unusable} of {len(series)} samples lack usable memory/CPU/disk readings")
            if (numbers["memory_peak_kb"]["node"] is None
                    or numbers["memory_peak_kb"]["rpc"] is None
                    or numbers["memory_peak_kb"]["both_at_one_sample"] is None):
                missing.append("usable memory readings")
            if numbers["data_dir_kb"]["first"] is None or numbers["data_dir_kb"]["last"] is None:
                missing.append("usable data-directory size readings")
            for role in ("node", "rpc"):
                up_count = sum(1 for s in series if _service_up(s, role) is True)
                cpu_count = sum(1 for s in series if _service_up(s, role) is True
                                and _is_num(s[role].get("cpu_ticks")) and _is_num(s.get("unix_ms")))
                if up_count >= 2 and cpu_count < 2 or (up_count == 1 and cpu_count < 1):
                    missing.append(f"usable {role} CPU readings")
        if loop_events.get(name) and not loop["starts"].get(name):
            missing.append("the block loop's start event")
        if missing:
            incomplete.append({"validator": name, "missing": missing})
    # Coverage: every block the chain holds has its event, and the samples span the steps.
    without_event = sorted(h for h in stored if h not in loop["blocks"])
    if without_event:
        incomplete.append({"blocks_without_a_block_event": len(without_event),
                           "first_height": without_event[0], "last_height": without_event[-1]})
    if steps_raw:
        window_start = min(s["started_unix_ms"] for s in steps_raw)
        window_end = max(s["ended_unix_ms"] for s in steps_raw)
        configured_interval = rules.get("sample_interval_s")
        for name in validator_names:
            if samples.get(name):
                problem = sample_coverage(name, samples[name], window_start, window_end,
                                          sample_interval_s=configured_interval)
                if problem:
                    incomplete.append(problem)
    long_step = next((s for s in steps_raw if s.get("long_run")), None)
    long_run = None if long_step is None else long_run_numbers(
        long_step, loop, stored, binding[long_step["step"]]["heights"], samples,
        min_blocks=int(long_rule.get("min_blocks", 200)),
        max_rise_pct=float(long_rule.get("max_rise_pct", 20.0)),
        max_rise_pct_per_1000_blocks=float(long_rule.get("max_rise_pct_per_1000_blocks", 20.0)),
        max_more_failed_proposals=int(long_rule.get("max_more_failed_proposals", 2)),
        block_times=block_times, gap_clock_error_ms=gap_error, samples_decidable=samples_decidable)
    no_stop = no_stop_check(loop["blocks"], steps_for_checks, binding, clock_error_ms=clock_error)
    unseen = sum(item.get("unseen_on_chain", 0) for item in sequence_check)
    unread = sum(item.get("unread", item.get("senders_unread", 0)) for item in sequence_check)
    # Per sender: the sequence of each account on the chain against what the
    # driver saw that account confirm. A sum over senders would hide one that
    # is short behind another that is ahead.
    out_of_step = [{"step": item["step"], "sender": s.get("sender"), "confirmed_by_the_driver": s.get("confirmed"),
                    "sequence_advance": s.get("sequence_advance")}
                   for item in sequence_check for s in item.get("senders", [])
                   if s.get("matches") is False]
    lost_parts = {
        "confirmed_twice": placement["confirmed_twice"][:10],
        "confirmed_but_not_on_chain": placement["confirmed_but_not_on_chain"][:10],
        "confirmed_at_another_height": placement["confirmed_at_another_height"][:10],
        "confirmed_without_an_id": placement["confirmed_without_an_id"],
        "confirmed_twice_by_the_driver": placement["confirmed_twice_by_the_driver"][:10],
        "on_chain_but_unseen_by_the_driver": unseen,
        "senders_out_of_step": out_of_step[:10],
        "senders_whose_sequence_could_not_be_read": unread,
        "blocks_read": len(stored),
        "sequence_cross_check": sequence_check,
    }
    c2_pass = not (placement["confirmed_twice"] or placement["confirmed_but_not_on_chain"]
                   or placement["confirmed_at_another_height"] or placement["confirmed_without_an_id"]
                   or placement["confirmed_twice_by_the_driver"] or unseen or unread or out_of_step)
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
    workloads = [{"step": s["name"], "confirmed": s["transactions"]["confirmed"],
                  "attempted": s["transactions"]["attempted"], **s["workload"]} for s in steps]
    c1 = {"id": "C1", "rule": "no stop", "pass": not no_stop["violations"] and no_stop["decidable"],
          "detail": {"worst_gap": no_stop["worst"], "violations": no_stop["violations"][:10]}}
    if not no_stop["decidable"]:
        c1.update(undecidable=True,
                  reason=CLOCK_REASON.format(what="the gaps between blocks against their limits"))
    checks = [
        c1,
        {"id": "C2", "rule": "nothing lost, nothing twice", "pass": c2_pass, "detail": lost_parts},
        {"id": "C3", "rule": "one state", "pass": bool(end_state.get("heights_equal"))
         and bool(end_state.get("state_roots_equal")),
         "detail": {"heights": end_state.get("heights"),
                    "distinct_state_roots": end_state.get("distinct_state_roots")}},
        {"id": "C4", "rule": "no crash", "pass": not crashed,
         "detail": {"stopped_or_restarted": crashed}},
        {"id": "C5", "rule": "every step ran its whole workload and confirmed transactions",
         "pass": bool(steps) and all(s["transactions"]["confirmed"] > 0 and s["workload"]["complete"] is True
                                     for s in steps),
         "detail": {"steps": workloads}},
    ]
    if long_run is not None:
        entry = {
            "id": "C6", "rule": "the chain does not slow down over the long run",
            "pass": long_run["verdict"] == "holds",
            "detail": {"verdict": long_run["verdict"], "rising": long_run["rising"],
                       "make_block_rise_pct": long_run["make_block"]["rise_pct"],
                       "apply_rise_pct": long_run["apply"]["rise_pct"],
                       "gap_rise_pct": long_run["gap"]["rise_pct"],
                       "blocks": long_run["make_block"]["blocks"],
                       "scope_note": long_run["scope_note"]}}
        if long_run["verdict"] == "undecidable":
            entry.update(undecidable=True, reason=long_run["gap"].get("undecidable_because"))
        checks.append(entry)
    for check in type_checks:
        checks.append({"id": "C7", "rule": check["check"], "pass": bool(check["pass"]),
                       "detail": {k: v for k, v in check.items() if k not in ("check", "pass")}})
    checks.append({
        "id": "C8", "rule": "transactions are answered: refused, abandoned and unsent ones stay "
                            "within the step's limit (none under one sender)",
        "pass": not over, "detail": {"steps_over_the_limit": over}})
    checks.append({
        "id": "C9", "rule": "the records are complete and cover the run: every validator's event "
                            "log and samples, a block event for every block, samples over the "
                            "whole time the steps ran, and every block",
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
        "blocks_made": len(loop["blocks"]),
        "failed_proposals": loop["failed_proposals"],
        "view_changes": loop["view_changes"],
        "clock_error_ms_at_most": (None if clock_error is None else round(clock_error, 1)) if clocks else 0.0,
    }
