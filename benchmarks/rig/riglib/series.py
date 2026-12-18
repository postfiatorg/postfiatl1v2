"""The payment series of the performance plan, run through benchmarks/feature-payments/run.

One result folder holds, for each series, the benchmark's own files
(measurements.jsonl, samples.jsonl, state.json, trace.jsonl) and a
timeline.jsonl joined from the validators' event logs.
"""

from __future__ import annotations

import json
import math
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from .network import RigError

RUNNER = "benchmarks/feature-payments/run"
MAX_FEE_ATOMS = 5000
AMOUNT_ATOMS = 2000
CYCLE_PAYMENTS = 10
LANES = 5
ATTEMPTS = 8
RESUME_PAUSE_SECONDS = 30


def check_count(count):
    if type(count) is not int or count < 1:
        raise RigError("--count must be a whole number of at least 1")
    return count


def cycles(count):
    """Payments per cycle and cycle count that give exactly `count` payments of each kind.
    A cycle is one deposit, its payments and one withdrawal, and keeps each FastPay
    inventory within the benchmark's 16 objects. The benchmark sends the same number
    in every cycle, so the cycle size is the largest divisor of `count` up to ten."""
    check_count(count)
    per_cycle = max(size for size in range(1, CYCLE_PAYMENTS + 1) if count % size == 0)
    return per_cycle, count // per_cycle


def runner_arguments(proxy_url, pair, meta, out, extra, attempt=1):
    (root_1, everyday_1), (root_2, everyday_2) = pair
    trace = "trace.jsonl" if attempt == 1 else f"trace-{attempt}.jsonl"  # a restart needs a new file
    return ["--proxy", proxy_url, "--root-1", root_1, "--everyday-1", everyday_1,
            "--root-2", root_2, "--everyday-2", everyday_2,
            "--source", "simulated", "--release", meta["release"], "--commit", meta["commit"],
            "--machines", meta["machines"], "--max-fee-atoms", str(MAX_FEE_ATOMS),
            "--amount-atoms", str(AMOUNT_ATOMS), "--out", str(out),
            "--trace", str(Path(out) / trace), *extra]


SERIES = ("payments-near", "payments-far", "five-at-once", "empty-rounds")


def chosen(text):
    """The series named by `--series`, in the order the rig runs them; all with no list."""
    if not text:
        return list(SERIES)
    names = [name.strip() for name in text.split(",") if name.strip()]
    unknown = [name for name in names if name not in SERIES]
    if unknown or not names:
        raise RigError(f"--series takes a comma-separated list of: {', '.join(SERIES)}")
    return [name for name in SERIES if name in names]


def payments_expected(count, fastpay_only=False):
    """How many of each step a payments series must confirm."""
    cycle_count = cycles(count)[1]
    wanted = {"fast-payment": count, "into-fastpay": cycle_count, "out-of-fastpay": cycle_count}
    return wanted if fastpay_only else {"normal-payment": count, **wanted}


def payments_arguments(count, gap_ms, cert=False, fastpay_only=False):
    """`count` normal payments and `count` FastPay payments, one at a time; with
    `fastpay_only`, the deposits, FastPay payments and withdrawals alone."""
    per_cycle, cycle_count = cycles(count)
    wrap = per_cycle * (AMOUNT_ATOMS + MAX_FEE_ATOMS) + 10_000
    total = cycle_count * (2 * (wrap + per_cycle * AMOUNT_ATOMS) + (2 * per_cycle + 4) * MAX_FEE_ATOMS)
    return ["--step", "fastpay" if fastpay_only else "all", "--payments-per-cycle", str(per_cycle), "--count", str(cycle_count),
            "--wrap-atoms", str(wrap), "--max-total-atoms", str(total), "--gap-ms", str(gap_ms),
            *(["--cert"] if cert else [])]


def lane_arguments(count, gap_ms):
    total = count * (AMOUNT_ATOMS + MAX_FEE_ATOMS) + 4 * MAX_FEE_ATOMS
    return ["--step", "normal-payment", "--count", str(count), "--max-total-atoms", str(total),
            "--gap-ms", str(gap_ms)]


def lane_counts(count):
    """Split `count` payments over five lanes that run together."""
    return [count // LANES + (1 if lane < count % LANES else 0) for lane in range(LANES)]


def read_lines(path):
    path = Path(path)
    if not path.exists():
        return []
    return [json.loads(line) for line in path.read_text().splitlines() if line.strip()]


def write_lines(path, rows):
    Path(path).write_text("".join(json.dumps(row, separators=(",", ":")) + "\n" for row in rows))


def nearest_rank(values, percent):
    ordered = sorted(values)
    return ordered[max(0, math.ceil(percent / 100 * len(ordered)) - 1)] if ordered else None


def wait_summary(values):
    if not values:
        return None
    return {"p50": nearest_rank(values, 50), "p90": nearest_rank(values, 90),
            "p95": nearest_rank(values, 95), "max": max(values)}


def measurement(meta, step, label, tries, confirmed, waits, note):
    """One summary line in the benchmark's own `feature-measurement-v1` shape."""
    return {"schema": "feature-measurement-v1", "feature": "execution-and-state", "step": step,
            "label": label, "source": "simulated", "network": meta["network"],
            "release": meta["release"], "commit": meta["commit"], "validators": meta["validators"],
            "machines": meta["machines"],
            "measured_at": time.strftime("%Y-%m-%dT%H:%M:%S.000Z", time.gmtime()),
            "tries": tries, "confirmed": confirmed, "refused": tries - confirmed,
            "wait_ms": wait_summary(waits), "note": note}


def run_resumable(runner, pair, meta, out, extra, pause=time.sleep):
    """Run the benchmark, and after a failure run it again in the same folder, which
    is how it resumes, after a pause. Returns (exit code, attempts).

    `runner.execute(arguments, out)` runs it and leaves its files in `out`;
    `runner.path(out)` is that folder as the benchmark process sees it.
    """
    for attempt in range(1, ATTEMPTS + 1):
        code = runner.execute(runner_arguments(runner.proxy_url, pair, meta, runner.path(out), extra,
                                               attempt), out)
        if code == 0 or attempt == ATTEMPTS:
            break
        # The usual cause is a read that ran ahead of a slow validator ("waiting for matching
        # balances", a quote with an old sequence). Give the network time before resuming.
        pause(RESUME_PAUSE_SECONDS)
    # Any other exit, a signal's negative code included, is a failure.
    return (0 if code == 0 else 1), attempt


NUDGE_STEPS = ("into-fastpay", "fast-payment", "out-of-fastpay")
NUDGE_NOTE = ("Block nudge: after each FastPay step finished, and after the recorded nudge delay, a "
              "third wallet sent one normal payment so that a block was made and the FastPay change "
              "became spendable without waiting for the 60 s empty block. The nudge is sent after "
              "the measured clock of that step has stopped. Its own round can still be in progress "
              "when the next step starts.")


def fastpay_rows(samples_text):
    """How many FastPay steps a samples.jsonl records so far."""
    return sum(1 for line in samples_text.splitlines()
               if any(f'"step":"{step}"' in line for step in NUDGE_STEPS))


NUDGE_ATTEMPTS = 2


def run_payments(runner, pair, nudge_pairs, meta, out, count, gap_ms, cert=False, poll=1.0,
                 nudge_delay=0.0, fastpay_only=False):
    """`count` normal and `count` FastPay payments, with a block nudge after each FastPay step.
    Returns (exit code, attempts, nudge tally).

    `nudge_pairs` are wallet pairs kept for nudging. A nudge counts as succeeded only
    when its benchmark process exits zero. When one fails, its pair may be left with a
    payment the benchmark cannot resolve, so the next nudge uses the next pair. With no
    pair left the series goes on without nudges: each FastPay step then waits for the
    next empty block. An error in the watcher is raised here once the series ends.
    """
    out = Path(out)
    nudges = out.parent / f"{out.name}-nudges"
    tally = {"attempted": 0, "succeeded": 0, "pairs_given_up": 0}
    done, fault = threading.Event(), []
    left = list(nudge_pairs if isinstance(nudge_pairs[0], list) else [nudge_pairs])

    def nudge(pause=time.sleep):
        """One nudge with the pair in use; on failure that pair is given up."""
        if not left:
            return False
        tally["attempted"] += 1
        folder = nudges / f"nudge-{tally['attempted']:03d}"
        for attempt in range(1, NUDGE_ATTEMPTS + 1):
            code = runner.execute(runner_arguments(runner.proxy_url, left[0], meta, runner.path(folder),
                                                   lane_arguments(1, 0), attempt), folder, fetch=False)
            if code == 0:
                tally["succeeded"] += 1
                return True
            if attempt < NUDGE_ATTEMPTS:
                pause(RESUME_PAUSE_SECONDS)
        left.pop(0)
        tally["pairs_given_up"] += 1
        return False

    seen = [0]

    def catch_up(stop_early=lambda: False):
        rows = runner.fastpay_rows(out)  # a read or transport failure is raised, not hidden
        while seen[0] < rows and not stop_early():
            seen[0] += 1
            done.wait(nudge_delay)  # let every validator take the FastPay step in before the block
            nudge(done.wait)

    def watch():
        try:
            while not done.is_set():
                catch_up(done.is_set)
                done.wait(poll)
        except BaseException as error:  # noqa: BLE001 - handed to the caller below
            fault.append(error)

    # The first nudge appoints a nudge wallet's key and proves the nudge works before the series.
    while left and not nudge():
        pass
    tally["without_nudges"] = not left
    watcher = threading.Thread(target=watch, daemon=True)
    watcher.start()
    try:
        code, attempts = run_resumable(runner, pair, meta, out,
                                       payments_arguments(count, gap_ms, cert, fastpay_only))
    finally:
        done.set()
        watcher.join()  # nothing goes on while a nudge is still in flight
    if fault:
        raise RigError(f"the block-nudge watcher failed: {fault[0]}") from fault[0]
    catch_up()  # rows written after the watcher's last look still get their nudge
    return code, attempts, tally


def estimate_seconds(count, gap_ms, heartbeat_ms, clients=2, nudge_delay_ms=8000, names=SERIES,
                     fastpay_only=False):
    """A deliberately generous guess at how long one build's series take on rented
    machines, for the check against the watchdog."""
    per_cycle, cycle_count = cycles(count)
    gap = gap_ms / 1000
    normal, nudge, fast, setup = 20, 30 + nudge_delay_ms / 1000, 5, 600
    payments = count * (fast + nudge + gap) + cycle_count * 2 * (normal + nudge)
    if not fastpay_only:
        payments += count * (normal + gap)
    lanes = max(lane_counts(count)) * (2 * normal + gap) + 120
    empty = count * heartbeat_ms / 1000 + 60
    clients = sum(1 for name in ("payments-near", "payments-far") if name in names) if names is not SERIES \
        else clients
    return int(setup + clients * (payments + 60) + (lanes if "five-at-once" in names else 0)
               + (empty if "empty-rounds" in names else 0))


def run_lanes(runner, pairs, meta, out, count, gap_ms):
    """Five benchmark processes at once, each with its own wallet pair, so five
    payments are in flight together. Writes the lanes and one combined folder."""
    out = Path(out)
    out.mkdir(parents=True, exist_ok=True)
    counts = lane_counts(count)
    if len(pairs) < LANES:
        raise RigError("five-at-once needs five wallet pairs")

    def lane(index):
        if counts[index] == 0:
            return 0, 0
        return run_resumable(runner, pairs[index], meta, out / f"lane-{index + 1}",
                             lane_arguments(counts[index], gap_ms))

    check_count(count)
    with ThreadPoolExecutor(max_workers=LANES) as pool:
        codes, attempts = zip(*pool.map(lane, range(LANES)))
    samples, measurements = [], []
    for index in range(LANES):
        folder = out / f"lane-{index + 1}"
        samples += [{**row, "lane": index + 1} for row in read_lines(folder / "samples.jsonl")]
        measurements += [{**row, "lane": index + 1} for row in read_lines(folder / "measurements.jsonl")]
    timed = [row for row in samples if not row.get("setup") and row.get("step") == "normal-payment"]
    waits = [row["wait_ms"] for row in timed if row.get("accepted") and row.get("wait_ms") is not None]
    line = measurement(meta, "normal-payment", "five-at-once", sum(counts), len(waits), waits,
                       "Five lanes at once through the proxy, one wallet pair per lane. "
                       "lane_attempts counts the runs of each lane; above 1 it was resumed.")
    line["lane_attempts"] = list(attempts)
    measurements.append(line)
    write_lines(out / "samples.jsonl", samples)
    write_lines(out / "measurements.jsonl", measurements)
    return (1 if any(code != 0 for code in codes) else 0), max(attempts)


def valid_round(row):
    """An empty round counts as a sample only with a usable round time."""
    value = row.get("wait_ms")
    return type(value) in (int, float) and math.isfinite(value) and value > 0


def run_empty_rounds(height, collect, meta, out, count, heartbeat_ms, sleep=time.sleep, clock=time.time):
    """Leave the network idle until the logs hold `count` distinct empty rounds with a
    valid round time, or the time allowed runs out. `height()` is the chain height;
    `collect()` returns the folder of collected logs. Succeeds only with all `count`."""
    from . import timeline
    check_count(count)
    out = Path(out)
    out.mkdir(parents=True, exist_ok=True)
    since_ms = int(clock() * 1000)
    first = height()
    deadline = clock() + count * heartbeat_ms / 1000 * 2 + 300

    def rounds():
        distinct = {}
        for row in timeline.empty_rounds(collect(), since_ms):
            if valid_round(row):
                distinct.setdefault(row["height"], row)
        return [distinct[key] for key in sorted(distinct)][:count]

    rows = []
    while clock() < deadline:
        if height() >= first + count:
            sleep(2)  # let the last proposer write its block line
            rows = rounds()
            if len(rows) >= count:
                break
        sleep(2)
    waits = [row["wait_ms"] for row in rows]
    samples = [{"step": "empty-round", "setup": False, "id": None, "height": row["height"],
                "proposer": row["proposer"], "wait_ms": row["wait_ms"], "accepted": True,
                "substeps_ms": row["interval_ms"]} for row in rows]
    line = measurement(meta, "empty-round", "empty-round", count, len(waits), waits,
                       f"Idle chain, one empty block each {heartbeat_ms} ms. wait_ms is the "
                       "proposer's round time. Only rounds with a valid round time are counted.")
    line["substeps"] = {
        key: wait_summary([row["interval_ms"][key] for row in rows if row["interval_ms"][key] is not None])
        for key in ("build", "votes", "post_cert")}
    write_lines(out / "samples.jsonl", samples)
    write_lines(out / "measurements.jsonl", [line])
    write_lines(out / "timeline.jsonl", rows)
    return 0 if len(rows) == count else 1


def shortfalls(folder, expected):
    """Steps of a series that confirmed fewer than asked for. `expected` maps a step to
    the number wanted. The combined line is used where a folder has one per lane."""
    confirmed = {}
    for row in read_lines(Path(folder) / "measurements.jsonl"):
        if "lane" not in row:
            confirmed[row["step"]] = row.get("confirmed", 0)
    return [f"{step}: confirmed {confirmed.get(step, 0)} of {wanted}"
            for step, wanted in expected.items() if confirmed.get(step, 0) != wanted]


def write_timeline(collected, folder, validators, phase):
    """timeline.jsonl beside a series' samples.jsonl."""
    from . import timeline
    folder = Path(folder)
    rows = timeline.payment_timeline(collected, read_lines(folder / "samples.jsonl"), validators, phase)
    write_lines(folder / "timeline.jsonl", rows)
    return len(rows)


def summary_lines(result):
    """Every measurement line under a result folder, shortened for the console."""
    lines = []
    for path in sorted(Path(result).glob("*/measurements.jsonl")):
        for row in read_lines(path):
            wait = row.get("wait_ms") or {}
            lane = f" lane {row['lane']}" if "lane" in row else ""
            # Each clock the benchmark timed: L1, APPLY and, with --cert, CERT.
            clocks = "".join(f" {name} p50 {clock.get('p50')} ms" for name, clock in
                             sorted((row.get("clocks_ms") or {}).items()) if isinstance(clock, dict))
            lines.append(f"{path.parent.name}{lane}: {row['step']} tries {row['tries']} confirmed "
                         f"{row['confirmed']} refused {row['refused']} p50 {wait.get('p50')} ms "
                         f"p95 {wait.get('p95')} ms max {wait.get('max')} ms{clocks}")
    return lines
