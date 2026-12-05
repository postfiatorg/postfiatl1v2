"""The readable summary of a result file, and the comparison of runs."""

from __future__ import annotations

from collections import Counter
import math
from typing import Any

from . import SCHEMA_RESULT
from .stats import P95_MIN_COUNT, nearest_rank, relative_spread_pct

SCHEMA_BUILD_RECORD = "postfiat-performance-simulator-build-record-v1"
CORE_REQUIRED_CHECKS = ("C1", "C2", "C3", "C4", "C5", "C8", "C9")
UNIQUE_CHECK_IDS = frozenset({"C1", "C2", "C3", "C4", "C5", "C6", "C8", "C9", "C10", "I1"})
CROSS_CLOCK_FACTORS: dict[tuple[str, ...], float] = {
    ("blocks", "gap_s"): 2.0,
    ("time_until_final_s",): 1.0,
    ("answer_return_s",): 1.0,
}

# Tolerances per kind of number, each justified by what two runs of the same
# code were measured to differ by (performance-simulator-v1, Section 11).
SIZE_TOLERANCE_PCT = 1.0      # blocks with the same votes repeat to the byte or within 0.1 %
MEMORY_TOLERANCE_PCT = 5.0    # memory per validator repeated within 2 %
TIME_FLOOR_PCT = 10.0         # a time decides at a multiple of the measured spread, never under this
TIME_SPREAD_FACTOR = 4.0      # four times the spread of the earlier runs
# The mean range of k draws of one code, in units of their own spread: the
# range of two runs is 1.13 of it, of three 1.69. A number's range between the
# earlier runs is divided by this to read the spread of a run.
RANGE_OF_ONE_RUN = {2: 1.128, 3: 1.693, 4: 2.059, 5: 2.326, 6: 2.534, 7: 2.704, 8: 2.847,
                    9: 2.970, 10: 3.078}
# When is a time judged at all? Only where the comparison can see a change of
# the size its limit names. The number must rest on enough observations in
# every run, and the earlier runs must agree closely enough. Where they do
# not, a small change is "not enough evidence": never FAIL and never PASS.
# Only a gross change is called a regression there.
TIME_MIN_OBSERVATIONS = 40         # the count from which a 95th percentile is given
TIME_RESOLVABLE_MAX_PCT = 50.0     # a limit wider than this sees no change under it
GROSS_TIME_PCT = 100.0             # twice as slow
# Below this count a time is never judged, not even for a gross change: its
# median is one or two observations. Three runs of one binary on a busy machine
# moved the median of a six-transaction step by 149 %.
GROSS_MIN_OBSERVATIONS = 10

EXIT = {"PASS": 0, "FAIL": 1, "NOT DECIDED": 3, "NOT COMPARABLE": 4}

WHY_UNJUDGED = "fewer than ten observations"
WHY_TOO_FEW = "too few observations"
WHY_ONE_REFERENCE = "one earlier run"
WHY_NOISY = "earlier runs too far apart"
WHY_SIZE = "a block that is not the same in every run"
WHY_WITHHELD = "withheld in the new run"
WHY_ABSENT = "absent from an earlier run"
WHY_CLOCK = "clock uncertainty too large"

# A row is judged when a verdict was reached on it. Rows that only list a value,
# or that neither run measured, are not numbers "that could be judged": the
# headline of a comparison counts them apart, so that it never says more was
# judged than was.
JUDGED_VERDICTS = ("same", "more", "better", "new")
LISTED_VERDICTS = ("info", "not measured")


def fmt(value: Any, unit: str = "") -> str:
    if value is None:
        return "not measured"
    if isinstance(value, bool):
        return "yes" if value else "no"
    if isinstance(value, float):
        return f"{value:,.3f}".rstrip("0").rstrip(".") + unit
    if isinstance(value, int):
        return f"{value:,}{unit}"
    return f"{value}{unit}"


def cell(value: Any, summary: dict[str, Any], name: str) -> str:
    if value is None and name in (summary.get("too_few_for") or []):
        return "too few"
    return fmt(value)


def triple(summary: dict[str, Any], unit: str = " s") -> str:
    if not summary:
        return "not measured"
    if summary.get("withheld"):
        return "withheld"
    if not summary.get("count"):
        return "not measured"
    return (f"{fmt(summary['median'])} / {cell(summary.get('p95'), summary, 'p95')} / "
            f"{cell(summary.get('p99'), summary, 'p99')} / {fmt(summary['max'])}{unit}")


def types_headline(types: dict[str, Any]) -> str:
    """One line that cannot be missed: how many of the transaction types a run measured."""

    total = len(types)
    full = [k for k, v in types.items() if v.get("status") == "measured"]
    partial = [k for k, v in types.items() if str(v.get("status", "")).startswith("measured_")]
    stubbed = [k for k, v in types.items() if v.get("status") == "stubbed"]
    absent = [k for k, v in types.items() if v.get("status") == "not_in_template"]
    parts = [f"{len(full) + len(partial)} of {total} transaction types measured"]
    notes = []
    if stubbed:
        notes.append(f"{len(stubbed)} stubbed: {', '.join(stubbed)}")
    for key in partial:
        notes.append(f"{key} {types[key]['status'].removeprefix('measured_').replace('_', ' ')}")
    if absent:
        notes.append(f"not in this template: {', '.join(absent)}")
    return parts[0] + (" (" + "; ".join(notes) + ")" if notes else "")


def identity_line(build: dict[str, Any]) -> str:
    binaries = build.get("binaries") or {}
    node, sdk = binaries.get("node") or {}, binaries.get("sdk") or {}
    line = (f"binary revision `{build.get('binary_reported_revision')}`, sha256 "
            f"`{build.get('node_binary_sha256')}`; checkout `{build.get('commit')}`"
            f"{' with uncommitted changes' if build.get('commit_dirty') else ''}; SDK sha256 "
            f"`{build.get('sdk_binary_sha256')}`"
            + (" (both binaries named by the build record of `run --build`)"
               if node.get("verified") and sdk.get("verified") else
               " (NOT both proven to be this checkout's build)"))
    if build.get("identity_ok") is False:
        return ("**THE BINARY IS NOT SHOWN TO BE THE CHECKOUT'S BUILD** (" + "; ".join(
            build.get("identity_problems") or ["mismatch"]) + "): " + line)
    if build.get("identity_ok") is not True:
        return "**THE RESULT DOES NOT SAY THAT ITS BINARIES ARE THE CHECKOUT'S BUILD**: " + line
    return line


def outcome_of(result: dict[str, Any]) -> str:
    """PASS, FAIL, NOT DECIDED or INTERRUPTED, as the run and its comparison stand.

    `outcome` is what a gate should read. It is in the file when the simulator
    wrote one; for a file without it the run's own flags are read: a run that
    passed its checks and was compared is held to the comparison too.
    """

    if result.get("interrupted"):
        return "INTERRUPTED"
    if result.get("outcome"):
        return result["outcome"]
    if result.get("pass") is not True:
        return "FAIL"
    comparison = result.get("comparison") or {}
    return comparison.get("verdict", "PASS")


def render_summary(result: dict[str, Any]) -> str:
    build = result.get("build") or {}
    outcome = outcome_of(result)
    comparison = result.get("comparison")
    lines = [
        f"# Performance simulation {result.get('run_id')}",
        "",
        f"**{result.get('label')}**",
        "",
        f"- Result: **{outcome}** (the run's own checks: {'PASS' if result.get('pass') else 'FAIL'})"
        + (f" (run error: {result['error']})" if result.get("error") else "")
        + (f" (undecidable, neither passed nor failed: {', '.join(result['undecidable'])})"
           if result.get("undecidable") else ""),
    ]
    if comparison:
        lines.append(f"- Comparison with {len(comparison.get('reference_run_ids') or [])} earlier run(s) "
                     f"({', '.join(map(str, comparison.get('reference_run_ids') or []))}): "
                     f"**{comparison.get('verdict')}**. {comparison.get('headline')}")
    lines += [
        f"- {result.get('types_headline') or types_headline(result.get('transaction_types') or {})}",
        f"- Counted: {fmt(result.get('counted'))}"
        + (f" (rehearsal: {result['rehearsal_reason']})" if result.get("rehearsal") else ""),
        f"- Build: {identity_line(build)}",
        f"- Template: `{(result.get('template') or {}).get('name')}`; validators: "
        f"{(result.get('chain') or {}).get('validators')}; mode: {result.get('mode')}; signatures: "
        f"{(result.get('chain') or {}).get('signature_scheme')} (read from the blocks' votes; "
        f"benchmark edition {(result.get('chain') or {}).get('benchmark_edition')})",
        f"- Client machine: {result.get('client', {}).get('cpu_model')}, "
        f"{result.get('client', {}).get('vcpus')} CPUs, "
        f"{fmt((result.get('client', {}).get('memory_kb') or 0) // 1024)} MB; load average at "
        f"start {result.get('client', {}).get('load_average_at_start')}, at end "
        f"{result.get('client', {}).get('load_average_at_end')}",
        f"- From {result.get('started_utc')} to {result.get('ended_utc')} ({fmt(result.get('duration_s'))} s)",
    ]
    failed = [c for c in result.get("checks", []) if not c["pass"]]
    if failed:
        lines.append("- Failed checks: " + "; ".join(
            f"{c['id']} {c['rule']}" + (" (undecidable: " + str(c.get("reason")) + ")"
                                        if c.get("undecidable") else "") for c in failed))
    if result.get("clean_up", {}).get("problems"):
        lines.append("- **Clean-up was not complete:** " + "; ".join(
            f"{p['host']} {p['phase']}: {p['error']}" for p in result["clean_up"]["problems"][:10]))
    lines += [
        "",
        "## Steps",
        "",
        "Times are median / 95th / 99th percentile / maximum, by nearest rank; a percentile of "
        "too few values (under 40 for the 95th, under 200 for the 99th) is not given. The time "
        "to confirm is over every transaction sent: one that was refused or abandoned enters at "
        "the time the sender gave up. Every load is a closed loop: under one sender the gap "
        "between blocks is the sender's pace, not the chain's, and transactions per second is "
        "senders divided by the time to confirm, not capacity; under many senders a stall is "
        "seen once per sender, so the percentiles understate it.",
        "",
        "| Step | Type | Senders | Workload | Confirmed of sent | Not confirmed | Time to confirm (M1) | Time until final (M2) | Per second (M8) | Blocks | Gap between blocks | Time to make a block | One-transaction block at the fewest votes, bytes |",
        "| --- | --- | ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |",
    ]
    for step in result.get("steps", []):
        tx, blocks = step["transactions"], step["blocks"]
        workload = step.get("workload") or {}
        lines.append(
            f"| {step['name']} | {step.get('benchmark_id')} {step['type']} | {step['senders']} | "
            f"{workload_text(workload)} | "
            f"{tx['confirmed']} of {tx['attempted']} | {tx.get('unconfirmed', 0)} | "
            f"{triple(step['time_to_confirm_s'])} | "
            f"{triple(step['time_until_final_s'])} | "
            f"{fmt(step['throughput_tps'])} | "
            f"{blocks['count']} | {triple(blocks['gap_s'])} | {triple(blocks['make_block_s'])} | "
            f"{fmt(blocks.get('one_transaction_fewest_votes_record_bytes'))} |")
    lines += ["", "## Transaction types", "",
              "| Id | Type | State | Note |", "| --- | --- | --- | --- |"]
    for key, info in (result.get("transaction_types") or {}).items():
        note = info.get("reason") or info.get("note") or ""
        lines.append(f"| {info['benchmark_id']} | {key} | {info['status']} | {note} |")
    memory = result.get("memory_per_validator_mb") or {}
    simultaneous = [v["memory_peak_kb"]["both_at_one_sample"] / 1024.0 for v in result.get("validators", [])
                    if (v.get("memory_peak_kb") or {}).get("both_at_one_sample")]
    lines += ["", "## Validators", "",
              f"Memory per validator: the two services' peaks added, each at its own moment (not a "
              f"simultaneous peak): median {fmt(memory.get('median'))} MB, largest {fmt(memory.get('max'))} MB. "
              + (f"Both services at one and the same sample: largest "
                 f"{fmt(max(simultaneous)) if simultaneous else None} MB." if simultaneous else ""),
              "",
              "| Validator | Memory peak, node MB | Memory peak, RPC MB | Both at one sample, MB | Threads peak, node | CPU s per block, node | Data folder growth per block, KB |",
              "| --- | ---: | ---: | ---: | ---: | ---: | ---: |"]
    for item in result.get("validators", []):
        peak = item["memory_peak_kb"]
        lines.append(
            f"| {item['name']} | {fmt(round(peak['node'] / 1024, 1) if peak['node'] else None)} | "
            f"{fmt(round(peak['rpc'] / 1024, 1) if peak['rpc'] else None)} | "
            f"{fmt(round(peak['both_at_one_sample'] / 1024, 1) if peak.get('both_at_one_sample') else None)} | "
            f"{fmt(item['threads_peak']['node'])} | {fmt(item['cpu_s_per_block']['node'])} | "
            f"{fmt(item['data_dir_kb']['growth_per_block'])} |")
    lines.append("")
    lines.append("CPU per block and data growth are each divided by the blocks made between the "
                 "validator's own first and last sample (`validators[].cpu_window` and "
                 "`data_dir_kb.window` say which).")
    long_run = result.get("long_run")
    lines += ["", "## Long run", ""]
    if long_run is None:
        lines.append("The template has no long-run step.")
    else:
        for key, title in (("make_block", "Time to make a block"), ("apply", "Apply time"),
                           ("gap", "Gap between blocks")):
            item = long_run[key]
            lines.append(
                f"- {title}: {item['blocks']} blocks; first quarter median "
                f"{fmt(item['first_quarter_median_ms'])} ms, last quarter "
                f"{fmt(item['last_quarter_median_ms'])} ms, change {fmt(item['rise_pct'])} %; "
                f"trend {fmt(item.get('trend_pct_per_1000_blocks'))} % per 1,000 blocks "
                f"(p {fmt(item.get('trend_p'))}); `{item['verdict']}`"
                + (f" ({item.get('undecidable_because')})" if item.get("undecidable_because") else ""))
        failed_p = long_run.get("failed_proposals", {})
        growth = long_run.get("data_folder_growth", {})
        lines.append(f"- Failed proposals: {failed_p.get('first_half')} in the first half, "
                     f"{failed_p.get('second_half')} in the second.")
        lines.append(f"- Data folder growth per block: {fmt(growth.get('first_quarter_kb_per_block'))} KB "
                     f"in the first quarter, {fmt(growth.get('last_quarter_kb_per_block'))} in the last."
                     + (f" Withheld: {growth.get('withheld')}" if growth.get("withheld") else ""))
        lines.append(f"- Verdict (any of the three series, or more failed proposals): "
                     f"**{long_run['verdict']}**"
                     + (f" ({', '.join(long_run.get('rising', []))})" if long_run.get("rising") else ""))
        lines.append(f"- {long_run.get('scope_note', '')}")
    lines += ["", "## Checks", "", "| Id | Rule | Pass |", "| --- | --- | --- |"]
    for check in result.get("checks", []):
        lines.append(f"| {check['id']} | {check['rule']} | "
                     f"{'undecidable' if check.get('undecidable') else fmt(check['pass'])} |")
    lines += ["", "## Proposed budgets (not gating)", "",
              "| Id | Budget | Measured | Under | Holds | Note |", "| --- | --- | --- | --- | --- | --- |"]
    for budget in result.get("budgets_proposed", []):
        lines.append(f"| {budget['id']} | {budget['budget']} | "
                     f"{fmt(budget['measured'])} {budget['unit'] if budget['measured'] is not None else ''} | "
                     f"{budget.get('measured_under') or ''} | "
                     f"{fmt(budget['holds']) if budget['holds'] is not None else 'not measured'} | "
                     f"{budget['note'] or ''} |")
    lines += ["", "## Settings changed from the node's defaults", ""]
    for item in result.get("settings_changed_from_defaults", []):
        lines.append(f"- `{item['setting']}` = {item['value']} (default: {item['default']}): {item['reason']}")
    lines += ["", "## Not measured", ""]
    for item in result.get("not_measured", []):
        lines.append(f"- {item['measure']}: {item['reason']}")
    if comparison and comparison.get("rows"):
        lines += ["", "## Comparison, number by number", "",
                  "| Number | Old | New | Change % | Limit % | Verdict | Why not judged |",
                  "| --- | ---: | ---: | ---: | ---: | --- | --- |"]
        for row in comparison["rows"]:
            lines.append(f"| {row['number']} | {fmt(row.get('old'))} | {fmt(row.get('new'))} | "
                         f"{fmt(row.get('change_pct')) if row.get('change_pct') is not None else ''} | "
                         f"{fmt(row.get('limit_pct')) if row.get('limit_pct') is not None else ''} | "
                         f"{row['verdict']} | {row.get('reason') or ''} |")
    return "\n".join(lines) + "\n"


def workload_text(workload: dict[str, Any]) -> str:
    """What the step was asked to do and whether it did: `16 of 16 sent` or
    `24 blocks, ended by the time limit`."""

    if not workload:
        return "not recorded"
    target = workload.get("target") or {}
    if isinstance(target.get("transactions"), int):
        return f"{target['transactions']} sent" if workload.get("complete") else (
            f"{workload.get('recorded', '?')} of {target['transactions']} sent, incomplete")
    if isinstance(target.get("blocks"), int):
        return (f"{target['blocks']} blocks" if workload.get("complete") else
                f"{target['blocks']} blocks asked, ended by {workload.get('stop_reason')}")
    return (f"{target.get('max_seconds')} s" if workload.get("complete") else
            f"incomplete ({workload.get('stop_reason')})")


# -- comparing runs -------------------------------------------------------------

# What is compared in every step: a number's name, the series it is read from
# and which of its statistics (a median or a 95th percentile).
COMPARED = [
    ("time to confirm, median s", ("time_to_confirm_s",), "median"),
    ("time to confirm, p95 s", ("time_to_confirm_s",), "p95"),
    ("time until final, median s", ("time_until_final_s",), "median"),
    ("time until final, p95 s", ("time_until_final_s",), "p95"),
    ("gap between blocks, median s", ("blocks", "gap_s"), "median"),
    ("time to make a block, median s", ("blocks", "make_block_s"), "median"),
    ("time to make a block, p95 s", ("blocks", "make_block_s"), "p95"),
]
RATE = "transactions per second"     # higher is better; its observations are the confirmations


def dig(value: Any, path: tuple[str, ...]) -> Any:
    for key in path:
        if not isinstance(value, dict):
            return None
        value = value.get(key)
    return value


def is_number(value: Any) -> bool:
    return isinstance(value, (int, float)) and not isinstance(value, bool) and math.isfinite(value)


def _is_int(value: Any) -> bool:
    return isinstance(value, int) and not isinstance(value, bool)


def _is_nonempty_str(value: Any) -> bool:
    return isinstance(value, str) and bool(value.strip())


def _series_problems(series: Any, label: str, *, require_present: bool = False) -> list[str]:
    """Validate one summary-statistic series object read by comparison."""
    if not isinstance(series, dict):
        return [f"{label} is missing or not an object"]
    problems: list[str] = []
    count = series.get("count")
    if not _is_int(count) or count < 0:
        return [f"{label}: `count` is missing or not a non-negative integer"]
    if "too_few_for" in series:
        too_few = series.get("too_few_for")
        if not isinstance(too_few, list) or not all(isinstance(x, str) for x in too_few):
            problems.append(f"{label}: `too_few_for` must be a list of strings")
        elif len(set(too_few)) != len(too_few):
            problems.append(f"{label}: `too_few_for` lists a percentile more than once")
    else:
        too_few = []
    if "clock_error_ms_at_most" in series and series["clock_error_ms_at_most"] is not None:
        bound = series["clock_error_ms_at_most"]
        if not is_number(bound) or bound < 0:
            problems.append(f"{label}: `clock_error_ms_at_most` must be null or a non-negative number")
    withheld_reason = series.get("withheld")
    if withheld_reason is not None:
        if not _is_nonempty_str(withheld_reason):
            problems.append(f"{label}: `withheld` must be a non-empty reason string")
        if series.get("median") is not None:
            problems.append(f"{label}: withheld series must not carry a numeric median")
        return problems
    if require_present and count == 0:
        problems.append(f"{label}: has no observations")
        return problems
    if count == 0:
        if series.get("median") is not None:
            problems.append(f"{label}: count is 0 yet median is {series.get('median')}")
        return problems
    stat_values: dict[str, float] = {}
    for key in ("min", "q1", "median", "q3", "max", "mean"):
        val = series.get(key)
        if not is_number(val):
            problems.append(f"{label}: `{key}` is missing or not a finite number")
        else:
            stat_values[key] = float(val)
    if len(stat_values) == 6:
        ordered = (stat_values["min"], stat_values["q1"], stat_values["median"],
                   stat_values["q3"], stat_values["max"])
        if any(a > b + 1e-9 for a, b in zip(ordered, ordered[1:])):
            problems.append(f"{label}: summary quantiles are out of order ({ordered})")
    p95 = series.get("p95")
    if count >= P95_MIN_COUNT:
        if not is_number(p95):
            problems.append(f"{label}: `p95` is required when count is {count} (>= {P95_MIN_COUNT})")
        elif "median" in stat_values and "max" in stat_values:
            if float(p95) < stat_values["median"] - 1e-9 or float(p95) > stat_values["max"] + 1e-9:
                problems.append(f"{label}: `p95` ({p95}) lies outside [median, max]")
        if isinstance(too_few, list) and "p95" in too_few:
            problems.append(f"{label}: `too_few_for` names p95 even though count is {count}")
    else:
        if p95 is not None:
            problems.append(f"{label}: `p95` must be null when count is {count} (< {P95_MIN_COUNT})")
        if isinstance(too_few, list) and "p95" not in too_few:
            problems.append(f"{label}: `too_few_for` must list p95 when count is {count} (< {P95_MIN_COUNT})")
    return problems


def _vote_entries_problems(entries: Any, label: str) -> list[str]:
    if not isinstance(entries, list):
        return [f"{label}: `one_transaction_record_bytes_by_votes` is missing or not a list"]
    problems: list[str] = []
    seen: set[tuple[int, ...]] = set()
    for idx, entry in enumerate(entries):
        if not isinstance(entry, dict):
            problems.append(f"{label}: vote size entry {idx} is not an object")
            continue
        votes = entry.get("votes")
        if not isinstance(votes, list) or len(votes) != 3 or not all(_is_int(v) and v >= 0 for v in votes):
            problems.append(f"{label}: vote size entry {idx} has invalid `votes`")
            continue
        key = tuple(votes)
        if key in seen:
            problems.append(f"{label}: duplicate vote tuple {list(key)}")
        seen.add(key)
        blocks = entry.get("blocks")
        median_bytes = entry.get("median_bytes")
        if not _is_int(blocks) or blocks <= 0:
            problems.append(f"{label}: vote tuple {list(key)} has invalid `blocks` count")
        if not is_number(median_bytes) or median_bytes <= 0:
            problems.append(f"{label}: vote tuple {list(key)} has invalid `median_bytes`")
    return problems


def _template_step_names(result: dict[str, Any]) -> list[str] | None:
    """The ordered step names declared by the result's embedded template.

    Returns None only when `template.content` is absent. Returns [] when
    `template.content` is present without a valid non-empty `steps` list.
    """
    template = result.get("template")
    if not isinstance(template, dict) or "content" not in template:
        return None
    content = template.get("content")
    if not isinstance(content, dict):
        return []
    steps = content.get("steps")
    if not isinstance(steps, list) or not steps:
        return []
    names = []
    for step in steps:
        if not isinstance(step, dict) or not _is_nonempty_str(step.get("name")):
            return []
        names.append(step["name"])
    return names


def _step_coverage_problems(run: dict[str, Any], expected_steps: list[str] | None, *,
                            require_complete: bool, label: str = "") -> list[str]:
    """Validate that a run's `steps` match the template step set and coverage."""
    prefix = f"{label}: " if label else ""
    problems: list[str] = []
    steps = run.get("steps")
    if not isinstance(steps, list):
        return [f"{prefix}`steps` is missing"]
    actual_names: list[str] = []
    for step in steps:
        if not isinstance(step, dict) or not _is_nonempty_str(step.get("name")):
            problems.append(f"{prefix}a step is not an object with a name")
            continue
        actual_names.append(step["name"])
    if len(set(actual_names)) != len(actual_names):
        dupes = sorted(name for name, count in Counter(actual_names).items() if count > 1)
        problems.append(f"{prefix}lists step(s) more than once: {dupes}")
    if expected_steps is not None:
        if not expected_steps:
            problems.append(f"{prefix}template step list is missing or empty")
        else:
            if len(set(expected_steps)) != len(expected_steps):
                problems.append(f"{prefix}template lists a step name more than once")
            extra = [name for name in actual_names if name not in expected_steps]
            if extra:
                problems.append(f"{prefix}contains step(s) not in the template: {extra}")
            if require_complete:
                missing = [name for name in expected_steps if name not in set(actual_names)]
                if missing:
                    problems.append(f"{prefix}lacks template step(s) {missing}")
    elif require_complete and not actual_names:
        problems.append(f"{prefix}has no steps")
    template_map = {
        step.get("name"): step for step in (dig(run, ("template", "content", "steps")) or [])
        if isinstance(step, dict)
    }
    for step in steps:
        if not isinstance(step, dict) or not _is_nonempty_str(step.get("name")):
            continue
        name = step["name"]
        workload = step.get("workload")
        if not isinstance(workload, dict):
            problems.append(f"{prefix}step {name}: `workload` is missing")
        tx = step.get("transactions")
        if not isinstance(tx, dict):
            problems.append(f"{prefix}step {name}: its transaction counts are missing")
            continue
        attempted = tx.get("attempted")
        confirmed = tx.get("confirmed")
        if require_complete:
            if not _is_int(attempted) or not _is_int(confirmed) or attempted <= 0 or confirmed <= 0:
                problems.append(f"{prefix}step {name}: has no confirmed transactions")
            if isinstance(workload, dict):
                if workload.get("complete") is not True:
                    problems.append(f"{prefix}step {name}: workload is not complete "
                                    f"(ended by {workload.get('stop_reason')})")
                if not _is_int(workload.get("recorded")) or (_is_int(attempted) and workload["recorded"] != attempted):
                    problems.append(f"{prefix}step {name}: recorded {workload.get('recorded')} != attempted {attempted}")
                if not _is_int(workload.get("claimed")) or (_is_int(workload.get("recorded"))
                                                            and workload["claimed"] != workload["recorded"]):
                    problems.append(f"{prefix}step {name}: claimed {workload.get('claimed')} != recorded {workload.get('recorded')}")
            fixed = template_map.get(name, {}).get("transactions")
            if not _is_int(fixed):
                asked = dig(step, ("workload", "target", "transactions"))
                fixed = asked if _is_int(asked) else None
            if fixed is not None and _is_int(attempted) and attempted != fixed:
                problems.append(f"{prefix}step {name}: {fixed} transactions are asked for; ran {attempted}")
            blocks = step.get("blocks")
            if not isinstance(blocks, dict):
                problems.append(f"{prefix}step {name}: `blocks` is missing")
            else:
                bcount = blocks.get("count")
                if not _is_int(bcount) or bcount <= 0:
                    problems.append(f"{prefix}step {name}: has no blocks recorded")
    return problems


def machines_of(result: dict[str, Any]) -> list[tuple[Any, Any, Any]]:
    """What identifies the validators' machines of a run, in order."""

    out = []
    for item in result.get("validators", []):
        if not isinstance(item, dict):
            out.append((None, None, None))
            continue
        machine = item.get("machine") or {}
        if not isinstance(machine, dict):
            out.append((None, None, None))
            continue
        preflight = machine.get("preflight") or {}
        if not isinstance(preflight, dict):
            preflight = {}
        machine_id = machine.get("machine_id_sha256") or preflight.get("machine_id_sha256")
        out.append((machine_id, machine.get("cpu_model"), machine.get("vcpus")))
    return out


def identity_problem(run: dict[str, Any]) -> str | None:
    """Why a result does not prove which build made it. None when it does: both
    binaries verified against a clean checkout and a complete build record."""

    build = run.get("build")
    name = run.get("run_id")
    if not isinstance(build, dict):
        return f"run {name} has no build record"
    if build.get("identity_ok") is not True:
        if build.get("identity_ok") is False:
            return (f"run {name} was made with a binary that is not its checkout's build; its "
                    "numbers have no known source")
        return (f"run {name} does not say that both its binaries are proven to be its checkout's "
                "build (an older simulator wrote it, or the flag is missing)")
    if build.get("commit_dirty") is not False:
        return f"run {name} was made from a checkout with uncommitted changes"
    revision, commit = build.get("binary_reported_revision"), build.get("commit")
    if not _is_nonempty_str(revision) or not _is_nonempty_str(commit) or not commit.startswith(revision):
        return f"run {name} names a binary revision that is not its checkout's commit"
    node_sha = build.get("node_binary_sha256")
    sdk_sha = build.get("sdk_binary_sha256")
    if not _is_nonempty_str(node_sha) or not _is_nonempty_str(sdk_sha):
        return f"run {name} is missing node or sdk binary SHA-256"
    binaries = build.get("binaries")
    if not isinstance(binaries, dict):
        return f"run {name} does not prove where its binaries came from (no binaries table)"
    for binary, expected_sha in (("node", node_sha), ("sdk", sdk_sha)):
        entry = binaries.get(binary)
        if not isinstance(entry, dict) or entry.get("verified") is not True:
            return (f"run {name} does not prove where its {binary} binary came from "
                    "(no verified build record)")
        if not _is_nonempty_str(entry.get("sha256")) or entry.get("sha256") != expected_sha:
            return (f"run {name} has a missing or mismatched nested {binary} binary SHA-256")
    if binaries["node"].get("reported_revision") != revision:
        return f"run {name} has mismatched nested node reported_revision"
    record = build.get("build_record")
    if not isinstance(record, dict):
        return f"run {name} does not include its serialized build_record"
    if record.get("schema") != SCHEMA_BUILD_RECORD:
        return f"run {name} has an invalid build_record schema"
    if record.get("commit") != commit:
        return f"run {name} build_record commit does not match build commit"
    if record.get("commit_dirty") is not False:
        return f"run {name} build_record says the binaries were built from a dirty checkout"
    if record.get("checkout_changed_during_the_build") is not False:
        return f"run {name} build_record says the checkout changed during the build"
    for binary, expected_sha in (("node", node_sha), ("sdk", sdk_sha)):
        rec_sha = record.get(f"{binary}_binary_sha256")
        if not _is_nonempty_str(rec_sha) or rec_sha != expected_sha:
            return (f"run {name} build_record is missing or disagrees on {binary}_binary_sha256")
    return None


def _validators_and_memory_problems(result: dict[str, Any], *, require_memory_present: bool,
                                    prefix: str = "") -> list[str]:
    """Validate `validators` and `memory_per_validator_mb` and their agreement."""
    problems: list[str] = []
    declared_validators = dig(result, ("chain", "validators"))
    validators = result.get("validators")
    if not isinstance(validators, list):
        return [f"{prefix}`validators` is missing"]
    if _is_int(declared_validators) and len(validators) != declared_validators:
        problems.append(f"{prefix}`validators` has {len(validators)} entries where chain declares {declared_validators}")
    seen_names: set[str] = set()
    validator_mems_mb: list[float] = []
    for idx, item in enumerate(validators):
        if not isinstance(item, dict) or not _is_nonempty_str(item.get("name")):
            problems.append(f"{prefix}validator {idx} is not an object with a name")
            continue
        vname = item["name"]
        if vname in seen_names:
            problems.append(f"{prefix}validator `{vname}` is listed more than once")
        seen_names.add(vname)
        peak = item.get("memory_peak_kb")
        if not isinstance(peak, dict):
            problems.append(f"{prefix}validator `{vname}` lacks `memory_peak_kb`")
            continue
        node_kb, rpc_kb, both_kb = peak.get("node"), peak.get("rpc"), peak.get("both")
        sim_kb = peak.get("both_at_one_sample")
        if is_number(node_kb) and is_number(rpc_kb) and is_number(both_kb):
            if abs(float(both_kb) - (float(node_kb) + float(rpc_kb))) > 1e-6:
                problems.append(f"{prefix}validator `{vname}` memory_peak_kb.both ({both_kb}) "
                                f"!= node ({node_kb}) + rpc ({rpc_kb})")
        if is_number(both_kb) and float(both_kb) > 0:
            validator_mems_mb.append(float(both_kb) / 1024.0)
        elif require_memory_present:
            problems.append(f"{prefix}validator `{vname}` lacks positive memory_peak_kb.both")
        if require_memory_present:
            if not (is_number(node_kb) and float(node_kb) > 0 and is_number(rpc_kb) and float(rpc_kb) > 0):
                problems.append(f"{prefix}validator `{vname}` lacks positive node/rpc memory peaks")
            if not (is_number(sim_kb) and float(sim_kb) > 0):
                problems.append(f"{prefix}validator `{vname}` lacks positive simultaneous memory peak")
    memory = result.get("memory_per_validator_mb")
    if not isinstance(memory, dict):
        problems.append(f"{prefix}`memory_per_validator_mb` is missing")
        return problems
    mem_median = memory.get("median")
    mem_max = memory.get("max")
    mem_count = memory.get("count")
    if require_memory_present:
        if not is_number(mem_median) or float(mem_median) <= 0:
            problems.append(f"{prefix}`memory_per_validator_mb.median` is missing or not positive")
        if not is_number(mem_max) or float(mem_max) <= 0:
            problems.append(f"{prefix}`memory_per_validator_mb.max` is missing or not positive")
    if mem_count is not None:
        if not _is_int(mem_count) or mem_count < 0:
            problems.append(f"{prefix}`memory_per_validator_mb.count` is not a non-negative integer")
        elif validator_mems_mb and mem_count != len(validator_mems_mb):
            problems.append(f"{prefix}`memory_per_validator_mb.count` ({mem_count}) != "
                            f"validators with memory ({len(validator_mems_mb)})")
    if validator_mems_mb and is_number(mem_median):
        expected_med = round(nearest_rank(validator_mems_mb, 50), 1)
        if abs(float(mem_median) - expected_med) > 0.15:
            problems.append(f"{prefix}`memory_per_validator_mb.median` ({mem_median}) disagrees "
                            f"with validators' peaks ({expected_med})")
    if validator_mems_mb and is_number(mem_max):
        expected_max = round(max(validator_mems_mb), 1)
        if abs(float(mem_max) - expected_max) > 0.15:
            problems.append(f"{prefix}`memory_per_validator_mb.max` ({mem_max}) disagrees "
                            f"with validators' peaks ({expected_max})")
    return problems


def comparability(new_runs: list[dict[str, Any]], old_runs: list[dict[str, Any]]) -> list[str]:
    reasons: list[str] = []
    everything = new_runs + old_runs
    for title, path in (("mode", ("mode",)), ("template", ("template", "sha256")),
                        ("validators", ("chain", "validators"))):
        values = {str(dig(run, path)) for run in everything}
        if len(values) > 1:
            reasons.append(f"{title} differs: {sorted(values)}")
    # Every run must identify a real, distinct execution: distinct run_id,
    # distinct started_utc, distinct chain_id, and (when present) distinct genesis_hash.
    seen_side: dict[str, dict[str, set[str]]] = {
        side: {"run_id": set(), "started_utc": set(), "chain_id": set(), "genesis_hash": set()}
        for side in ("new", "old")
    }
    for side, runs in (("new", new_runs), ("old", old_runs)):
        for run in runs:
            run_id = run.get("run_id")
            started_utc = run.get("started_utc")
            chain_id = dig(run, ("chain", "chain_id"))
            genesis_hash = dig(run, ("chain", "genesis_hash"))
            if not _is_nonempty_str(run_id):
                reasons.append(f"a run on the {side} side lacks `run_id`")
            if not _is_nonempty_str(started_utc):
                reasons.append(f"the {side} run {run_id} lacks `started_utc`")
            if not _is_nonempty_str(chain_id):
                reasons.append(f"the {side} run {run_id} lacks `chain.chain_id`")
            checks_fields = [("run_id", run_id), ("started_utc", started_utc), ("chain_id", chain_id)]
            if _is_nonempty_str(genesis_hash):
                checks_fields.append(("genesis_hash", genesis_hash))
            dup_same = [k for k, v in checks_fields if _is_nonempty_str(v) and v in seen_side[side][k]]
            if dup_same:
                reasons.append(
                    f"the same run is given twice on the {side} side ({run_id}; shared {', '.join(dup_same)}): "
                    "repeats must be distinct real runs; of one file the spread is zero by construction")
            for k, v in checks_fields:
                if _is_nonempty_str(v):
                    seen_side[side][k].add(v)
    for run in new_runs:
        run_id = run.get("run_id")
        started_utc = run.get("started_utc")
        chain_id = dig(run, ("chain", "chain_id"))
        genesis_hash = dig(run, ("chain", "genesis_hash"))
        checks_fields = [("run_id", run_id), ("started_utc", started_utc), ("chain_id", chain_id)]
        if _is_nonempty_str(genesis_hash):
            checks_fields.append(("genesis_hash", genesis_hash))
        dup_cross = [k for k, v in checks_fields if _is_nonempty_str(v) and v in seen_side["old"][k]]
        if dup_cross:
            reasons.append(
                f"the new run {run_id} is also given as an earlier reference (shared {', '.join(dup_cross)}): "
                "a candidate cannot be its own reference")
    for side, runs in (("new", new_runs), ("old", old_runs)):
        binaries = {(dig(run, ("build", "node_binary_sha256")), dig(run, ("build", "sdk_binary_sha256")),
                     dig(run, ("build", "binary_reported_revision"))) for run in runs}
        if len(binaries) > 1:
            reasons.append(f"the {side} runs were not all made with the same two binaries")
    for run in everything:
        problem = identity_problem(run)
        if problem:
            reasons.append(problem)
    for run in old_runs:
        if run.get("pass") is not True or run.get("interrupted"):
            reasons.append(f"the old run {run.get('run_id')} did not pass; a failed run is no reference")
        # Every reference must be a strict, complete, self-consistent result record.
        for prob in result_problems(run):
            reasons.append(f"the old run {run.get('run_id')}: {prob}")
    # Every run (new AND old) MUST embed its template step list and agree on it.
    expected_steps: list[str] | None = None
    template_step_sets: list[list[str]] = []
    for side_label, runs in (("old", old_runs), ("new", new_runs)):
        for run in runs:
            names = _template_step_names(run)
            if names is None or not names:
                reasons.append(f"the {side_label} run {run.get('run_id')}: embedded template step list is missing or empty")
            else:
                template_step_sets.append(names)
    if template_step_sets:
        if len({tuple(names) for names in template_step_sets}) > 1:
            reasons.append("the runs do not declare the same template steps")
        else:
            expected_steps = template_step_sets[0]
    for run in old_runs:
        reasons.extend(_step_coverage_problems(
            run, expected_steps, require_complete=True,
            label=f"the old run {run.get('run_id')}"))
    for run in new_runs:
        reasons.extend(_step_coverage_problems(
            run, expected_steps, require_complete=False,
            label=f"the new run {run.get('run_id')}"))
        # Structural integrity on candidate: never let missing checks, missing/forged
        # validators/memory summaries, or missing MACHINES clocks masquerade as PASS.
        if not run.get("error") and not run.get("interrupted"):
            checks = run.get("checks")
            if not isinstance(checks, list) or not checks:
                reasons.append(f"the new run {run.get('run_id')}: `checks` is missing")
            else:
                check_ids = [c.get("id") for c in checks if isinstance(c, dict) and _is_nonempty_str(c.get("id"))]
                missing_checks = [cid for cid in CORE_REQUIRED_CHECKS if cid not in set(check_ids)]
                if missing_checks:
                    reasons.append(f"the new run {run.get('run_id')}: missing required check(s) {missing_checks}")
                dupes = sorted(cid for cid, cnt in Counter(check_ids).items() if cnt > 1 and cid in UNIQUE_CHECK_IDS)
                if dupes:
                    reasons.append(f"the new run {run.get('run_id')}: duplicate check(s) {dupes}")
            reasons.extend(_validators_and_memory_problems(
                run, require_memory_present=False, prefix=f"the new run {run.get('run_id')}: "))
            if run.get("mode") == "machines":
                clocks = run.get("clocks")
                if not isinstance(clocks, dict) or "error_ms_at_most" not in clocks:
                    reasons.append(f"the new run {run.get('run_id')}: MACHINES run lacks `clocks.error_ms_at_most`")
    if everything and everything[0].get("mode") == "local":
        clients = [(run.get("run_id"), dig(run, ("client", "machine_id_sha256")),
                    dig(run, ("client", "cpu_model")), dig(run, ("client", "vcpus")))
                   for run in everything]
        missing_local = [rid for rid, mid, cpu, vcpus in clients
                         if not _is_nonempty_str(mid) or not _is_nonempty_str(cpu) or not _is_int(vcpus) or vcpus <= 0]
        if missing_local:
            reasons.append(f"LOCAL run(s) {missing_local} lack client machine identity (`machine_id_sha256`, `cpu_model`, `vcpus`)")
        elif len({(mid, cpu, vcpus) for _rid, mid, cpu, vcpus in clients}) > 1:
            reasons.append("the local runs were made on different machines")
    elif everything:
        all_machines = [machines_of(run) for run in everything]
        declared = dig(everything[0], ("chain", "validators"))
        if any(not entries or (_is_int(declared) and len(entries) != declared)
               or any(not _is_nonempty_str(entry[0]) for entry in entries)
               for entries in all_machines):
            reasons.append("a MACHINES run lacks a machine id for one or more validators, so the "
                           "machines cannot be shown to be the same")
        elif len({tuple(entries) for entries in all_machines}) > 1:
            reasons.append("the runs did not use the same machines in the same order "
                           "(network-benchmark-v1 Section 5.2: only runs on the same mix are compared)")
    return reasons


def side_value(runs: list[dict[str, Any]], getter, *, allow_partial: bool = False) -> tuple[Any, list[Any]]:
    """The value of one number on one side: the median of its runs, and each run's value.

    By default strict: if ANY run on that side lacks a finite number, returns
    `(None, values)` rather than silently computing a median over the survivors.
    """

    values = [getter(run) for run in runs]
    present = [v for v in values if is_number(v)]
    if not present or (not allow_partial and len(present) != len(values)):
        return None, values
    return nearest_rank(present, 50), values


def describe_votes(entries: dict[tuple[int, ...], dict[str, Any]]) -> str:
    if not entries:
        return "no one-transaction block"
    return ", ".join(f"{'/'.join(map(str, votes))} x {entry['blocks']}"
                     for votes, entry in sorted(entries.items()))


def vote_tables(runs, step_of) -> list[dict[tuple[int, ...], dict[str, Any]]]:
    return [{tuple(entry["votes"]): entry for entry in
             (dig(step_of(run), ("blocks", "one_transaction_record_bytes_by_votes")) or [])}
            for run in runs]


def judge_size(name: str, old_runs, new_runs, step_of) -> dict[str, Any]:
    """The size of a one-transaction block, compared where it repeats: at one
    vote tuple (the votes each of the three vote sets kept) that every run has.

    A run's own smallest block may have kept other votes than another run's,
    and then the two are not the same block: the first smoke comparison failed
    a run of unchanged code on 11 % more bytes that were one more vote.

    A step with several senders holds a one-transaction block by chance or
    not: in one run of 5 December the step of twenty senders had one, in four
    others none. Its absence is no loss of data and no pass, so its size is
    listed only, not judged: were it "not decided", no template with a step of
    several senders could ever compare PASS, whatever its counts. A step with
    one sender makes such a block with every transaction; there its absence is
    not decided. A step with no block at all is a loss, and fails."""

    new_tables, old_tables = vote_tables(new_runs, step_of), vote_tables(old_runs, step_of)
    tables = new_tables + old_tables
    row = {"number": name, "kind": "size", "old": None, "new": None, "change_pct": None,
           "limit_pct": SIZE_TOLERANCE_PCT, "spread_pct": None, "verdict": "not measured",
           "decides": False, "reason": None, "votes": None, "judged": False}
    several = any((dig(step_of(run), ("senders",)) or 1) > 1 for run in new_runs + old_runs)
    absent = "info" if several else "not decided"

    def blocks_of(run):
        return dig(step_of(run), ("blocks", "count")) or 0

    if any(old_tables) and not any(new_tables):
        if all(blocks_of(run) > 0 for run in new_runs):
            row.update(verdict=absent, reason=(
                "the new run made no one-transaction block in this step ("
                + ", ".join(f"{blocks_of(run)} blocks" for run in new_runs)
                + "): nothing here to compare the earlier runs' block with"))
            return row
        # The earlier runs have such blocks and the new one has none, nor any other: never a pass.
        row.update(verdict="missing", decides=True)
        return row
    if not tables or not all(tables):
        # A run with blocks but none with one transaction (chance, in a step of several senders), or
        # one written by an older simulator that does not list them by votes.
        row.update(verdict=absent, reason=(
            f"{sum(1 for table in tables if not table)} of the runs made no one-transaction block in "
            "this step, or do not list them by votes, so no two of these blocks are known to be the "
            "same block"))
        return row
    common = set.intersection(*(set(entries) for entries in tables))
    if not common:
        row.update(verdict=absent, reason=(
            "no vote tuple is common to every run, so no two of these blocks are the same block: "
            f"the new run(s) have {describe_votes(new_tables[0])}; "
            f"the earlier run(s) have {describe_votes(old_tables[0])}"))
        return row
    # The tuple the earlier runs hold most of; ties go to the fewer votes.
    votes = max(common, key=lambda v: (sum(t[v]["blocks"] for t in old_tables), -sum(v), tuple(-x for x in v)))
    old, _old_values = side_value(old_runs, lambda run: vote_tables([run], step_of)[0][votes]["median_bytes"])
    new, _new_values = side_value(new_runs, lambda run: vote_tables([run], step_of)[0][votes]["median_bytes"])
    change = round((new - old) / old * 100.0, 2) if old else None
    row.update(old=old, new=new, change_pct=change, votes=list(votes), decides=True, judged=True)
    row["verdict"] = ("same" if change is None or abs(change) <= SIZE_TOLERANCE_PCT
                      else ("worse" if change > 0 else "better"))
    return row


def lower_quartile(series: dict[str, Any] | None) -> float:
    """The lower quartile of a series, or its minimum where a result has none."""

    series = series or {}
    if is_number(series.get("q1")):
        return series["q1"]
    return series["min"] if is_number(series.get("min")) else float("inf")


def time_numbers(step: dict[str, Any]) -> list[tuple[str, Any, int]]:
    """The time and rate numbers of one step with the observations behind each:
    (title, value or None, observations)."""

    out = []
    for title, path, stat in COMPARED:
        series = dig(step, path) or {}
        out.append((title, series.get(stat), int(series.get("count") or 0)))
    transactions = step.get("transactions") or {}
    out.append((RATE, step.get("throughput_tps"), int(transactions.get("confirmed") or 0)))
    return out


def reference_spread(old_runs, step_names: list[str] | None = None) -> float | None:
    """How far apart the earlier runs are, over all their time and rate numbers
    of 40 or more observations: the median, over those numbers, of the number's
    range between the earlier runs divided by the mean range of that many runs
    of one code. None with one earlier run. Two runs can agree on one number by
    chance; over all their numbers they cannot."""
    if len(old_runs) < 2:
        return None
    readings = []
    names = step_names if step_names is not None else [s["name"] for s in old_runs[0].get("steps", [])]
    for name in names:
        tables = [dict((title, (value, count)) for title, value, count in time_numbers(
            next((s for s in run.get("steps", []) if s["name"] == name), {}) or {})) for run in old_runs]
        for title in tables[0]:
            values = [tables[i][title][0] for i in range(len(tables))]
            counts = [tables[i][title][1] for i in range(len(tables))]
            if any(not is_number(value) for value in values) or min(counts) < TIME_MIN_OBSERVATIONS:
                continue
            spread = relative_spread_pct(values)
            if spread is not None:
                readings.append(spread / RANGE_OF_ONE_RUN.get(len(values), RANGE_OF_ONE_RUN[10]))
    readings.sort()
    return round(nearest_rank(readings, 50), 2) if readings else None


def _series_clock_error_s(runs: list[dict[str, Any]], series_list: list[Any],
                          path: tuple[str, ...]) -> tuple[float | None, bool]:
    """Maximum clock error (in seconds) for a list of series dicts and runs.

    For cross-clock series (`time_until_final_s`: 1x validator clock error,
    `blocks.gap_s`: 2x), a missing per-series `clock_error_ms_at_most` is never
    assumed to be zero: it falls back to `factor * run["clocks"]["error_ms_at_most"]`,
    and returns `(None, True)` (unknown) if that bound is missing or null on a
    MACHINES run (or explicitly null on any run).
    """
    factor = CROSS_CLOCK_FACTORS.get(path, 0.0)
    worst_ms = 0.0
    for run, entry in zip(runs, series_list):
        explicit_present = isinstance(entry, dict) and "clock_error_ms_at_most" in entry
        explicit_ms: float | None = None
        if explicit_present:
            bound = entry.get("clock_error_ms_at_most")
            if not is_number(bound) or bound < 0:
                return None, True
            explicit_ms = float(bound)
            if explicit_ms > worst_ms:
                worst_ms = explicit_ms
        if factor > 0.0:
            clocks = run.get("clocks") if isinstance(run, dict) else None
            if isinstance(clocks, dict) and "error_ms_at_most" in clocks:
                run_bound = clocks.get("error_ms_at_most")
                if run_bound is None or not is_number(run_bound) or run_bound < 0:
                    if not explicit_present or run.get("mode") == "machines":
                        return None, True
                else:
                    derived = factor * float(run_bound)
                    if derived > worst_ms:
                        worst_ms = derived
            elif not explicit_present and isinstance(run, dict) and run.get("mode") == "machines":
                return None, True
    return worst_ms / 1000.0, False


def judge_time(title: str, path: tuple[str, ...], stat: str, direction: str, old_runs, new_runs,
               step_of, noise: float | None = None) -> dict[str, Any]:
    """A median, a 95th percentile or the rate of one step.

    Decided by a limit only with enough evidence: two or more separate earlier
    runs, the number resting on at least `TIME_MIN_OBSERVATIONS` observations in
    every run, and earlier runs close enough that the limit is
    `TIME_RESOLVABLE_MAX_PCT` or less. The spread is the earlier runs' own: the
    new run cannot widen the limit it is judged by. Without that evidence the
    row is `not decided` and the comparison says so, and only a gross change is
    a regression. Under `GROSS_MIN_OBSERVATIONS` observations in any run the
    number is never judged: its median is one or two observations, and between
    two runs of one code it moves as far as a regression would. A number the
    earlier runs have and the new one lacks is `missing` and fails; a number
    withheld for a stated reason or unavailable due to `too_few_for` is not decided.
    Clock uncertainty (`clock_error_ms_at_most`) is carried into the decision.
    """

    kind = "rate" if stat == "rate" else "time"

    def series(run):
        return dig(step_of(run), path)

    def value(run, entry):
        return dig(step_of(run), ("throughput_tps",)) if kind == "rate" else (entry or {}).get(stat)

    def missing_kind(entry) -> str:
        if isinstance(entry, dict) and entry.get("withheld"):
            return "withheld"
        if isinstance(entry, dict) and stat in (entry.get("too_few_for") or []):
            return "too_few"
        return "missing"

    old_series = [series(run) for run in old_runs]
    new_series = [series(run) for run in new_runs]
    old_values = [value(run, entry) for run, entry in zip(old_runs, old_series)]
    new_values = [value(run, entry) for run, entry in zip(new_runs, new_series)]
    row = {"number": title, "kind": kind, "old": None, "new": None, "change_pct": None,
           "limit_pct": None, "spread_pct": None, "verdict": "not measured", "decides": False,
           "reason": None, "observations": None, "judged": False, "evidence": None}
    old_has = [is_number(v) for v in old_values]
    new_has = [is_number(v) for v in new_values]
    if any(old_has) and not any(new_has):
        kinds = [missing_kind(entry) for entry in new_series]
        if "missing" in kinds:
            row.update(verdict="missing", decides=True)      # never a pass
        elif "withheld" in kinds:
            withheld = [entry.get("withheld") for entry in new_series
                        if isinstance(entry, dict) and entry.get("withheld")]
            row.update(verdict="not decided", reason=f"withheld in the new run: {withheld[0]}")
        else:
            row.update(verdict="not decided", reason=(
                f"too few observations for a small change (the new run has too few observations "
                f"for {stat}; {TIME_MIN_OBSERVATIONS} are needed)"))
        return row
    if not any(old_has):
        old_withheld = [entry.get("withheld") for entry in old_series
                        if isinstance(entry, dict) and entry.get("withheld")]
        new_withheld = [entry.get("withheld") for entry in new_series
                        if isinstance(entry, dict) and entry.get("withheld")]
        if new_withheld:
            row.update(verdict="not decided", reason=f"withheld in the new run: {new_withheld[0]}")
        elif old_withheld:
            row.update(verdict="not decided", reason=f"withheld in an earlier run: {old_withheld[0]}")
        elif any(new_has):
            row.update(verdict="not decided", reason="the earlier runs do not have this number")
        return row
    if not all(old_has):
        # One earlier run has the number and another lacks it: not judged, and not a pass.
        old_withheld = [entry.get("withheld") for entry, has in zip(old_series, old_has)
                        if not has and isinstance(entry, dict) and entry.get("withheld")]
        if old_withheld:
            row.update(verdict="not decided", reason=f"withheld in an earlier run: {old_withheld[0]}")
        else:
            row.update(verdict="not decided", reason="an earlier run lacks this number")
        return row
    if not all(new_has):
        # Partial candidate repeats: handle cleanly without raising TypeError in nearest_rank.
        missing_entries = [entry for entry, has in zip(new_series, new_has) if not has]
        kinds = [missing_kind(entry) for entry in missing_entries]
        if "missing" in kinds:
            row.update(verdict="missing", decides=True, reason="a new run lacks this number")
        elif "withheld" in kinds:
            withheld = [entry.get("withheld") for entry in missing_entries
                        if isinstance(entry, dict) and entry.get("withheld")]
            row.update(verdict="not decided", reason=f"withheld in the new run: {withheld[0]}")
        else:
            row.update(verdict="not decided", reason=(
                f"too few observations for a small change (a new run has too few observations "
                f"for {stat}; {TIME_MIN_OBSERVATIONS} are needed)"))
        return row
    old = nearest_rank(old_values, 50)
    new = nearest_rank(new_values, 50)
    change = round((new - old) / old * 100.0, 2) if old else (0.0 if new == old else None)
    bad = None if change is None else (change if direction == "lower" else -change)
    if kind == "rate":
        observations = [int((entry or {}).get("confirmed") or 0) for entry in old_series + new_series]
    else:
        observations = [int((entry or {}).get("count") or 0) for entry in old_series + new_series]
    fewest = min(observations)
    spread = relative_spread_pct(old_values)
    # This number's own range between the earlier runs, never taken as less than their typical
    # range over all their numbers: two runs can agree on one number by chance.
    own = (None if spread is None
           else spread / RANGE_OF_ONE_RUN.get(len(old_values), RANGE_OF_ONE_RUN[10]))
    typical = own if noise is None else max(own, noise)
    limit = TIME_FLOOR_PCT if typical is None else max(TIME_FLOOR_PCT, TIME_SPREAD_FACTOR * typical)
    row.update(old=old, new=new, change_pct=change, spread_pct=spread, noise_pct=noise,
               limit_pct=round(limit, 2), observations=fewest)
    # Carry clock uncertainty into the decision whenever a series depends on two clocks.
    old_err_s, old_err_unknown = _series_clock_error_s(old_runs, old_series, path)
    new_err_s, new_err_unknown = _series_clock_error_s(new_runs, new_series, path)
    if old_err_unknown or new_err_unknown:
        row.update(verdict="not decided",
                   reason="clock uncertainty is unknown (a validator's clock could not be read)")
        return row
    clock_diff_s = (old_err_s or 0.0) + (new_err_s or 0.0)
    clock_uncertainty_pct = (round(clock_diff_s / old * 100.0, 2)
                             if clock_diff_s > 0 and old and old > 0 else 0.0)
    if clock_uncertainty_pct > 0:
        row["clock_uncertainty_pct"] = clock_uncertainty_pct
    if fewest < GROSS_MIN_OBSERVATIONS:
        row.update(verdict="not decided", reason=(
            f"never judged: it rests on {fewest} observations and needs {GROSS_MIN_OBSERVATIONS} "
            "for any judgement at all (its median is one or two observations)"))
        return row
    lacking = []
    if len(old_runs) < 2:
        lacking.append(WHY_ONE_REFERENCE)
    if fewest < TIME_MIN_OBSERVATIONS:
        lacking.append(WHY_TOO_FEW)
    if limit > TIME_RESOLVABLE_MAX_PCT:
        lacking.append(WHY_NOISY)
    if not lacking:
        if (old_err_s or 0.0) > 0 or (new_err_s or 0.0) > 0:
            # Exact interval decision over old_true in [old - old_err_s, old + old_err_s]
            # and new_true in [new - new_err_s, new + new_err_s]: a verdict holds only
            # when EVERY allowed pair (old_true, new_true) satisfies it.
            limit_ratio = round(limit, 2) / 100.0
            old_lo = old - (old_err_s or 0.0)
            old_hi = old + (old_err_s or 0.0)
            new_lo = new - (new_err_s or 0.0)
            new_hi = new + (new_err_s or 0.0)
            eps = 1e-12
            if direction == "lower":
                proven_worse = old_hi > 0 and new_lo > old_hi * (1.0 + limit_ratio) + eps
                proven_better = old_lo > 0 and new_hi < old_lo * (1.0 - limit_ratio) - eps
                proven_same = (old_lo > 0
                               and new_hi <= old_lo * (1.0 + limit_ratio) + eps
                               and new_lo >= old_hi * (1.0 - limit_ratio) - eps)
            else:
                proven_worse = old_lo > 0 and new_hi < old_lo * (1.0 - limit_ratio) - eps
                proven_better = old_hi > 0 and new_lo > old_hi * (1.0 + limit_ratio) + eps
                proven_same = (old_lo > 0
                               and new_hi <= old_lo * (1.0 + limit_ratio) + eps
                               and new_lo >= old_hi * (1.0 - limit_ratio) - eps)
            if proven_worse:
                row.update(judged=True, decides=True, verdict="worse",
                           evidence="the measured spread of the earlier runs (beyond clock uncertainty)")
            elif proven_better:
                row.update(judged=True, decides=True, verdict="better",
                           evidence="the measured spread of the earlier runs (beyond clock uncertainty)")
            elif proven_same:
                row.update(judged=True, decides=True, verdict="same",
                           evidence="the measured spread of the earlier runs (within clock uncertainty)")
            else:
                row.update(verdict="not decided", reason=(
                    f"clock uncertainty (±{clock_uncertainty_pct} %) is too large for the "
                    f"{round(limit, 2)} % limit"))
            return row
        row.update(judged=True, decides=True, evidence="the measured spread of the earlier runs")
        row["verdict"] = ("same" if bad is None or abs(change) <= limit
                          else ("worse" if bad > 0 else "better"))
        return row
    # Not enough evidence for a small change. A gross one is still called what it
    # is, and it is measured against the worst of the earlier runs: with earlier
    # runs far apart, the new run must be beyond the slowest of them, by twice.
    worst = min(old_values) if kind == "rate" else max(old_values)
    eff_worst = worst + (old_err_s or 0.0) if kind != "rate" else worst
    eff_new = new - (new_err_s or 0.0) if kind != "rate" else new
    beyond = None if not eff_worst else (eff_new - eff_worst) / eff_worst * 100.0
    if kind == "rate":
        gross = worst > 0 and new <= worst / (1.0 + GROSS_TIME_PCT / 100.0)
        how = f"at or below 1/{1.0 + GROSS_TIME_PCT / 100.0:g} of the lowest earlier rate"
    elif stat == "median":
        gross = (beyond is not None and beyond > GROSS_TIME_PCT
                 and min(lower_quartile(entry) for entry in new_series) - (new_err_s or 0.0) > eff_worst)
        how = ("more than twice as slow as the slowest earlier run, and the new run's lower "
               "quartile slower than its median")
    else:
        medians = [(entry or {}).get("median") for entry in new_series]
        medians = [m for m in medians if is_number(m)]
        gross = (beyond is not None and beyond > GROSS_TIME_PCT and bool(medians)
                 and min(medians) - (new_err_s or 0.0) > eff_worst)
        how = ("more than twice as high as the slowest earlier run's percentile, and the new run's "
               "median beyond it")
    if gross:
        row.update(verdict="worse", decides=True, evidence="a gross change: " + how)
        return row
    why = {WHY_ONE_REFERENCE: "one earlier run, so the spread of this number between runs is not known",
           WHY_TOO_FEW: f"too few observations for a small change (it rests on {fewest}; "
                        f"{TIME_MIN_OBSERVATIONS} are needed)",
           WHY_NOISY: f"the earlier runs differ by {spread} % here and by {noise} % over all their "
                      f"numbers, so a change under {limit:.0f} % cannot be seen here"}
    row.update(verdict="not decided", reason="; ".join(why[name] for name in lacking)
               + "; here only a gross change is called a regression")
    return row


def judge_memory(name: str, old_runs, new_runs, getter) -> dict[str, Any]:
    old, old_values = side_value(old_runs, getter)
    new, new_values = side_value(new_runs, getter)
    old_has = [is_number(v) for v in old_values]
    new_has = [is_number(v) for v in new_values]
    row = {"number": name, "kind": "memory", "old": old, "new": new, "change_pct": None,
           "limit_pct": MEMORY_TOLERANCE_PCT, "spread_pct": None, "verdict": "not measured",
           "decides": False, "reason": None, "judged": False}
    if not any(old_has) and not any(new_has):
        return row
    if any(old_has) and not all(new_has):
        row.update(verdict="missing", decides=True,
                   reason=None if not any(new_has) else "a new run lacks this number")
        return row
    if not all(old_has):
        row.update(verdict="not decided",
                   reason=("the earlier runs do not have this number" if not any(old_has)
                           else "an earlier run lacks this number"))
        return row
    change = round((new - old) / old * 100.0, 2) if old else (0.0 if new == old else None)
    row.update(change_pct=change, judged=True, decides=True)
    row["verdict"] = ("same" if change is None or abs(change) <= MEMORY_TOLERANCE_PCT
                      else ("worse" if change > 0 else "better"))
    return row


def judge_count(name: str, old_runs, new_runs, getter) -> dict[str, Any]:
    """Something that should be none (failed proposals, view changes, transactions
    not confirmed): from none to some is a regression; a rise from some is listed."""

    old, old_values = side_value(old_runs, getter)
    new, new_values = side_value(new_runs, getter)
    old_has = [is_number(v) for v in old_values]
    new_has = [is_number(v) for v in new_values]
    row = {"number": name, "kind": "count", "old": old, "new": new, "change_pct": None,
           "limit_pct": None, "spread_pct": None, "verdict": "not measured", "decides": False,
           "reason": None, "judged": True}
    if not any(old_has) and not any(new_has):
        return row
    if not all(old_has) or not all(new_has):
        row.update(verdict="not decided", judged=False,
                   reason=("an earlier run lacks this number" if not all(old_has)
                           else "a run does not give this count"))
        return row
    row["verdict"] = "worse" if (old == 0 and new > 0) else ("same" if new <= old else "more")
    row["decides"] = row["verdict"] == "worse"
    return row


def judge_workload(name: str, old_runs, new_runs, step_of) -> dict[str, Any]:
    """A step with a fixed number of transactions must have sent it in every
    run. Otherwise the runs measured different work, and no time of the step
    means the same thing in them."""

    def sent(run):
        return dig(step_of(run), ("transactions", "attempted"))

    old, old_values = side_value(old_runs, sent)
    new, new_values = side_value(new_runs, sent)
    workloads = [dig(step_of(run), ("workload",)) for run in old_runs + new_runs]
    asked = [dig(step_of(run), ("workload", "target", "transactions")) for run in old_runs + new_runs]
    row = {"number": name, "kind": "workload", "old": old, "new": new, "change_pct": None,
           "limit_pct": None, "spread_pct": None, "verdict": "info", "decides": False,
           "reason": None, "judged": True}
    if any(not isinstance(w, dict) for w in workloads):
        row.update(verdict="not decided", decides=False, judged=False,
                   reason="a run lacks workload metadata for this step")
        return row
    if any(dig(step_of(run), ("workload", "complete")) is False for run in new_runs):
        row.update(verdict="different workload", decides=True,
                   reason="the new run did not complete the step's workload")
        return row
    if any(not _is_int(count) for count in asked):
        row["reason"] = "the step has no fixed count of transactions"
        return row
    if not all(is_number(v) for v in old_values + new_values):
        row.update(verdict="different workload", decides=True,
                   reason="a run lacks its transaction count for this step")
        return row
    sent_values = [v for v in old_values + new_values if is_number(v)]
    if len(set(sent_values)) > 1 or (sent_values and sent_values[0] != asked[0]):
        row.update(verdict="different workload", decides=True,
                   reason=f"{asked[0]} transactions are asked for; the runs sent {sorted(set(sent_values))}")
    else:
        row.update(verdict="same")
    return row


def brief(row: dict[str, Any]) -> dict[str, Any]:
    return {"number": row["number"], "old": row.get("old"), "new": row.get("new"),
            "change_pct": row.get("change_pct"), "limit_pct": row.get("limit_pct"),
            "verdict": row["verdict"]}


def why_key(row: dict[str, Any]) -> str:
    """The kind of "not enough evidence" a row rests on. Every reason a row can
    give has a kind of its own: nothing falls into an unnamed rest."""
    if row.get("kind") == "size":
        return WHY_SIZE
    reason = row.get("reason") or ""
    for key, text in ((WHY_UNJUDGED, "never judged"), (WHY_TOO_FEW, "too few observations"),
                      (WHY_NOISY, "earlier runs differ by"), (WHY_ONE_REFERENCE, "one earlier run"),
                      (WHY_CLOCK, "clock uncertainty"),
                      (WHY_WITHHELD, "withheld in the new run"), (WHY_ABSENT, "withheld in an earlier run"),
                      (WHY_ABSENT, "do not have this number"), (WHY_ABSENT, "lacks this number")):
        if text in reason:
            return key
    return "other"


def _candidate_check_state(run: dict[str, Any]) -> tuple[bool, list[str]]:
    """Return (failed, undecidable_ids) for a candidate run's own checks only.

    A prior comparison (and the combined `outcome` derived from it) never
    contaminates a fresh comparison: only the run's own checks, error,
    interrupted flag, and `pass` flag decide its own health.
    """
    if run.get("interrupted") or run.get("error"):
        return True, []
    checks = [c for c in run.get("checks") or [] if isinstance(c, dict)]
    undecidable = [str(c.get("id")) for c in checks if c.get("undecidable")]
    if not undecidable and run.get("undecidable"):
        undecidable = [str(x) for x in run.get("undecidable") or []]
    decidable_failed = any(not c.get("pass") and not c.get("undecidable") for c in checks)
    if decidable_failed:
        return True, undecidable
    if undecidable:
        return False, undecidable
    if run.get("pass") is not True:
        return True, []
    return False, []


def compare(new: dict[str, Any] | list[dict[str, Any]], old: dict[str, Any] | list[dict[str, Any]]
            ) -> dict[str, Any]:
    """The new run or runs against the old run or runs, number by number.

    Verdicts: `PASS`, `FAIL`, `NOT DECIDED`, `NOT COMPARABLE`.

    - FAIL: a regression, a number missing on the new side, a different
      workload, or a new run that did not itself pass.
    - NOT DECIDED: no regression, and at least one number could not be judged.
      That is "not enough evidence": neither a pass nor a failure, and the
      report lists which numbers and why (`not_enough_evidence`).
    - PASS: every number was judged and none is worse.
    - NOT COMPARABLE: the runs cannot be compared at all (mode, template,
      machines, a failed or unproven reference, one file given twice).

    - Sizes decide at 1 %, at one vote tuple that every run has.
    - Memory per validator decides at 5 %.
    - Failed proposals, view changes and transactions not confirmed decide when
      they go from none to some.
    - A time or a rate is judged by a limit only with enough evidence (see
      `judge_time`). Elsewhere, with ten or more observations behind it, only a
      gross change is a regression; under ten it is never judged.
    """

    new_runs = new if isinstance(new, list) else [new]
    old_runs = old if isinstance(old, list) else [old]
    reasons = comparability(new_runs, old_runs)
    rows = []
    # Never trust the first reference's own `steps` list alone: read the canonical
    # step list from the template, falling back to the union across references only
    # if a non-comparable input omitted template content.
    template_steps = next((names for names in (_template_step_names(run) for run in old_runs + new_runs)
                           if names), None)
    if template_steps:
        step_names = list(template_steps)
    else:
        seen_names: list[str] = []
        for run in old_runs + new_runs:
            for s in run.get("steps", []):
                if isinstance(s, dict) and s.get("name") and s["name"] not in seen_names:
                    seen_names.append(s["name"])
        step_names = seen_names

    noise = None if reasons else reference_spread(old_runs, step_names)
    for name in step_names:
        def step_of(run, name=name):
            return next((s for s in run.get("steps", []) if s["name"] == name), None)

        if any(step_of(run) is None for run in new_runs):
            rows.append({"number": f"{name}: the whole step", "kind": "step", "old": "present",
                         "new": None, "change_pct": None, "limit_pct": None, "spread_pct": None,
                         "verdict": "missing", "decides": True, "reason": None})
            continue
        rows.append(judge_workload(f"{name}: transactions sent (the workload)", old_runs, new_runs, step_of))
        for title, path, stat in COMPARED:
            rows.append(judge_time(f"{name}: {title}", path, stat, "lower", old_runs, new_runs,
                                   step_of, noise))
        rows.append(judge_time(f"{name}: {RATE}", ("transactions",), "rate", "higher", old_runs,
                               new_runs, step_of, noise))
        size = judge_size(f"{name}: one-transaction block at a vote tuple every run has, bytes",
                          old_runs, new_runs, step_of)
        if size.get("votes"):
            size["number"] = (f"{name}: one-transaction block at votes "
                              f"{'/'.join(map(str, size['votes']))}, bytes")
        rows.append(size)
        new_tables, old_tables = vote_tables(new_runs, step_of), vote_tables(old_runs, step_of)
        rows.append({"number": f"{name}: one-transaction block at the fewest votes, bytes (listed; "
                                "the size that decides is the row above)", "kind": "info",
                     "old": side_value(old_runs, lambda run: dig(
                         step_of(run), ("blocks", "one_transaction_fewest_votes_record_bytes")),
                         allow_partial=True)[0],
                     "new": side_value(new_runs, lambda run: dig(
                         step_of(run), ("blocks", "one_transaction_fewest_votes_record_bytes")),
                         allow_partial=True)[0],
                     "change_pct": None, "limit_pct": None, "spread_pct": None,
                     "verdict": "info", "decides": False, "reason": None})
        rows.append({"number": f"{name}: one-transaction block vote tuples (listed)", "kind": "info",
                     "old": describe_votes(old_tables[0]) if all(old_tables) else None,
                     "new": describe_votes(new_tables[0]) if all(new_tables) else None,
                     "change_pct": None, "limit_pct": None, "spread_pct": None,
                     "verdict": "info", "decides": False, "reason": None})
        rows.append(judge_count(f"{name}: transactions not confirmed", old_runs, new_runs,
                                lambda run: dig(step_of(run), ("transactions", "unconfirmed"))))
    rows.append(judge_memory("memory per validator, median MB", old_runs, new_runs,
                             lambda run: dig(run, ("memory_per_validator_mb", "median"))))
    for title, key in (("failed proposals in the run", "failed_proposals"),
                       ("view changes in the run", "view_changes")):
        rows.append(judge_count(title, old_runs, new_runs, lambda run, key=key: dig(run, ("chain_end", key))))
    candidate_states = [_candidate_check_state(run) for run in new_runs]
    new_failed = any(failed for failed, _ in candidate_states)
    new_undecidable = sorted({cid for _, ids in candidate_states for cid in ids})
    new_undecided = not new_failed and bool(new_undecidable)
    new_passes = not new_failed and not new_undecided
    regressions = [row for row in rows
                   if row["verdict"] in ("worse", "missing", "different workload") and row["decides"]]
    unjudged = [row for row in rows if row["verdict"] == "not decided"]
    times_judged = not reasons and any(
        row.get("judged") and row["kind"] in ("time", "rate") for row in rows)
    if reasons:
        verdict = "NOT COMPARABLE"
    elif regressions or new_failed:
        verdict = "FAIL"
    elif unjudged or new_undecided or not times_judged:
        verdict = "NOT DECIDED"
    else:
        verdict = "PASS"
    binaries = {(dig(run, ("build", "node_binary_sha256")), dig(run, ("build", "sdk_binary_sha256")))
                for run in new_runs + old_runs}
    judged = [row for row in rows if row["verdict"] in JUDGED_VERDICTS]
    listed = [row for row in rows if row["verdict"] in LISTED_VERDICTS]
    return {
        "verdict": verdict, "exit_code": EXIT[verdict], "pass": verdict == "PASS",
        "comparable": not reasons, "not_comparable_because": reasons,
        "same_binary": len(binaries) == 1,
        "new": [run.get("run_id") for run in new_runs],
        "old": [run.get("run_id") for run in old_runs],
        "new_binary": dig(new_runs[0], ("build", "node_binary_sha256")),
        "old_binary": dig(old_runs[0], ("build", "node_binary_sha256")),
        "new_revision": dig(new_runs[0], ("build", "binary_reported_revision")),
        "old_revision": dig(old_runs[0], ("build", "binary_reported_revision")),
        "new_signature_scheme": dig(new_runs[0], ("chain", "signature_scheme")),
        "old_signature_scheme": dig(old_runs[0], ("chain", "signature_scheme")),
        "label": new_runs[0].get("label"),
        "types_headline": types_headline(new_runs[0].get("transaction_types") or {}),
        "tolerances": {"size_pct": SIZE_TOLERANCE_PCT, "memory_pct": MEMORY_TOLERANCE_PCT,
                       "time_floor_pct": TIME_FLOOR_PCT, "time_spread_factor": TIME_SPREAD_FACTOR,
                       "time_min_observations": TIME_MIN_OBSERVATIONS,
                       "reference_spread_pct": noise,
                       "time_resolvable_max_pct": TIME_RESOLVABLE_MAX_PCT,
                       "gross_min_observations": GROSS_MIN_OBSERVATIONS,
                       "gross_time_pct": GROSS_TIME_PCT},
        "times_judged_against_a_measured_spread": times_judged,
        "rows": rows, "worse_that_decide": len(regressions), "not_decided": len(unjudged),
        "rows_judged": len(judged), "rows_listed": len(listed),
        "regressions": [dict(brief(row), evidence=row.get("evidence"), reason=row.get("reason"))
                        for row in regressions],
        "not_enough_evidence": [dict(brief(row), reason=row.get("reason")) for row in unjudged],
        "not_enough_evidence_by_kind": dict(sorted(Counter(why_key(row) for row in unjudged).items())),
        "new_passes": new_passes,
        "new_failed": new_failed,
        "new_undecidable": new_undecidable,
    }


def headline(report: dict[str, Any]) -> str:
    verdict = report["verdict"]
    if verdict == "NOT COMPARABLE":
        return "NOT COMPARABLE: " + "; ".join(report["not_comparable_because"])
    if verdict == "FAIL":
        if report.get("new_failed", not report["new_passes"]):
            return "FAIL: the new run itself did not pass"
        return (f"FAIL: {report['worse_that_decide']} number(s) worse, missing or a different workload "
                "(a regression)" + (f"; {report['not_decided']} could not be judged (not enough evidence)"
                                    if report["not_decided"] else ""))
    if verdict == "NOT DECIDED":
        # How many numbers were judged, how many rows were only listed, and why each number that was
        # not judged was not. A reader must not take a listed row for a judged number.
        kinds = report.get("not_enough_evidence_by_kind") or {}
        words = {WHY_UNJUDGED: ("is never judged", "are never judged"),
                 WHY_TOO_FEW: ("rests on fewer than", "rest on fewer than"),
                 WHY_NOISY: ("has earlier runs too far apart to see a small change",
                             "have earlier runs too far apart to see a small change"),
                 WHY_ONE_REFERENCE: ("has one earlier run only", "have one earlier run only"),
                 WHY_SIZE: ("is the size of a block that not every run has",
                            "are sizes of a block that not every run has"),
                 WHY_CLOCK: ("has clock uncertainty too large for its limit",
                             "have clock uncertainty too large for their limits"),
                 WHY_WITHHELD: ("is withheld in the new run for a stated reason",
                                "are withheld in the new run for a stated reason"),
                 WHY_ABSENT: ("is absent from an earlier run", "are absent from an earlier run")}
        parts = []
        for key, count in kinds.items():
            if key not in words:
                parts.append(f"{count} ({key})")
                continue
            text = f"{count} {words[key][0 if count == 1 else 1]}"
            if key == WHY_UNJUDGED:
                text += f" (fewer than {GROSS_MIN_OBSERVATIONS} observations)"
            elif key == WHY_TOO_FEW:
                text += f" {TIME_MIN_OBSERVATIONS} observations"
            parts.append(text)
        listed = ("" if not report.get("rows_listed") else
                  f" ({report['rows_listed']} {'row' if report['rows_listed'] == 1 else 'rows'} "
                  "are listed only or not measured)")
        numbers = "number" if report["rows_judged"] == 1 else "numbers"
        extras = []
        if report.get("new_undecidable"):
            extras.append("the new run had undecidable check(s): " + ", ".join(report["new_undecidable"]))
        elif not report.get("new_passes") and not report.get("new_failed"):
            extras.append("the new run's own outcome is NOT DECIDED")
        if not report.get("times_judged_against_a_measured_spread") and not report.get("not_decided"):
            extras.append("no time or rate was judged against a measured spread")
        if report.get("not_decided"):
            detail = f"and {report['not_decided']} could not be judged: " + "; ".join(parts)
            if extras:
                detail += "; " + "; ".join(extras)
        else:
            detail = "and " + "; ".join(extras) if extras else "and not enough evidence for PASS"
        return (f"NOT DECIDED (not enough evidence): no regression in the {report['rows_judged']} {numbers} "
                f"judged{listed}, {detail}. This is not a pass, and not a regression.")
    return "PASS: every number judged, times against the measured spread"


def render_compare(report: dict[str, Any]) -> str:
    lines = [f"# {', '.join(map(str, report['new']))} against {', '.join(map(str, report['old']))}", "",
             f"**{report['label']}**", "",
             f"- Result: **{headline(report)}**",
             f"- {report['types_headline']}",
             f"- Binaries: new `{report['new_revision']}` sha256 `{report['new_binary']}`; "
             f"old `{report['old_revision']}` sha256 `{report['old_binary']}`"]
    if report.get("new_signature_scheme") or report.get("old_signature_scheme"):
        lines.append(f"- Signatures the chain used (read from the blocks' votes): new "
                     f"{report.get('new_signature_scheme')}, old {report.get('old_signature_scheme')}")
    if report["same_binary"]:
        lines.append("- **Both sides ran the same binary.** Every difference below is the "
                     "spread between runs, not the effect of a change.")
    tol = report["tolerances"]
    lines += [f"- Limits: sizes {fmt(tol['size_pct'])} % at one vote tuple every run has; memory "
              f"{fmt(tol['memory_pct'])} %; a time {fmt(tol['time_spread_factor'])} times the spread "
              f"of the earlier runs (over all their numbers: {fmt(tol['reference_spread_pct'])} %) "
              f"and at least {fmt(tol['time_floor_pct'])} %, judged only where "
              f"the number rests on {tol['time_min_observations']} or more observations in every run and "
              f"that limit is {fmt(tol['time_resolvable_max_pct'])} % or less; with fewer observations a "
              f"change is a regression only when gross (more than {fmt(tol['gross_time_pct'])} % worse "
              f"than the slowest earlier run), and under {tol['gross_min_observations']} observations "
              "a number is never judged",
              "",
              "| Number | Old | New | Change % | Spread % | Limit % | Verdict | Decides | Why not judged |",
              "| --- | ---: | ---: | ---: | ---: | ---: | --- | --- | --- |"]
    for row in report["rows"]:
        verdict = row["verdict"] + (f" ({row['evidence']})" if row.get("evidence") and row["decides"] else "")
        lines.append(f"| {row['number']} | {fmt(row.get('old'))} | {fmt(row.get('new'))} | "
                     f"{fmt(row['change_pct']) if row.get('change_pct') is not None else ''} | "
                     f"{fmt(row['spread_pct']) if row.get('spread_pct') is not None else ''} | "
                     f"{fmt(row['limit_pct']) if row.get('limit_pct') is not None else ''} | "
                     f"{verdict} | {fmt(row['decides'])} | {row.get('reason') or ''} |")
    return "\n".join(lines) + "\n"


# -- reading a result file back -------------------------------------------------

def result_problems(result: Any) -> list[str]:
    """Strict validation of a result file. Every field that comparison or
    summary relies on is required and checked for internal consistency when the
    file is loaded; anything missing, duplicated, or contradictory is refused."""

    if not isinstance(result, dict):
        return ["not a JSON object"]
    problems: list[str] = []
    if result.get("schema") != SCHEMA_RESULT:
        problems.append(f"`schema` must be {SCHEMA_RESULT}")
    if not _is_nonempty_str(result.get("run_id")):
        problems.append("`run_id` is missing")
    mode = result.get("mode")
    if mode not in ("local", "machines"):
        problems.append("`mode` must be `local` or `machines`")
    if not _is_nonempty_str(result.get("started_utc")):
        problems.append("`started_utc` is missing")
    if not _is_nonempty_str(result.get("ended_utc")):
        problems.append("`ended_utc` is missing")
    if not isinstance(result.get("pass"), bool):
        problems.append("`pass` must be a boolean")
    passed = result.get("pass") is True
    if result.get("error") is not None and not isinstance(result.get("error"), str):
        problems.append("`error` must be null or a string")
    if result.get("interrupted") is not None and not isinstance(result.get("interrupted"), str):
        problems.append("`interrupted` must be null or a string")

    # Template (always required, including embedded `content.steps`).
    template = result.get("template")
    if not isinstance(template, dict):
        problems.append("`template` is missing")
    else:
        if not _is_nonempty_str(template.get("name")):
            problems.append("`template.name` is missing")
        if not _is_nonempty_str(template.get("sha256")):
            problems.append("`template.sha256` is missing")
    expected_steps = _template_step_names(result)
    if expected_steps is None or not expected_steps:
        problems.append("the embedded template step list is missing or empty")
    elif len(set(expected_steps)) != len(expected_steps):
        problems.append("the embedded template lists a step name more than once")
    template_steps = {step.get("name"): step for step in (dig(result, ("template", "content", "steps")) or [])
                      if isinstance(step, dict)}
    has_long_run_step = any(bool(step.get("long_run")) for step in template_steps.values())

    # Chain section.
    chain = result.get("chain")
    if not isinstance(chain, dict):
        problems.append("`chain` is missing")
    else:
        validators_count = chain.get("validators")
        if not _is_int(validators_count) or validators_count < 1:
            problems.append("`chain.validators` must be a positive integer")

    # Build provenance: whenever the file claims `identity_ok == True`, every nested
    # binary hash and serialized build_record field must be present and consistent.
    build = result.get("build")
    if not isinstance(build, dict):
        problems.append("`build` is missing")
    elif build.get("identity_ok") is True:
        id_prob = identity_problem(result)
        if id_prob:
            problems.append(id_prob)

    steps = result.get("steps")
    if not isinstance(steps, list):
        problems.append("`steps` is missing")
        return problems
    checks_raw = result.get("checks")
    early_abort = (
        not passed
        and bool(result.get("error") or result.get("interrupted"))
        and not steps
        and isinstance(checks_raw, list) and not checks_raw
        and isinstance(result.get("validators"), list) and not result.get("validators")
    )

    if not early_abort:
        if isinstance(chain, dict) and not _is_nonempty_str(chain.get("chain_id")):
            problems.append("`chain.chain_id` is missing")
        client = result.get("client")
        if not isinstance(client, dict):
            problems.append("`client` is missing")
        elif mode == "local":
            if not _is_nonempty_str(client.get("machine_id_sha256")):
                problems.append("LOCAL result lacks `client.machine_id_sha256`")
            if not _is_nonempty_str(client.get("cpu_model")):
                problems.append("LOCAL result lacks `client.cpu_model`")
            if not _is_int(client.get("vcpus")) or client["vcpus"] <= 0:
                problems.append("LOCAL result lacks positive `client.vcpus`")
        if mode == "machines":
            clocks = result.get("clocks")
            if not isinstance(clocks, dict) or "error_ms_at_most" not in clocks:
                problems.append("MACHINES result lacks `clocks.error_ms_at_most`")
            elif clocks["error_ms_at_most"] is not None and (
                    not is_number(clocks["error_ms_at_most"]) or clocks["error_ms_at_most"] < 0):
                problems.append("`clocks.error_ms_at_most` must be null or a non-negative number")
            for idx, v in enumerate(result.get("validators") or []):
                if isinstance(v, dict):
                    machine = v.get("machine") if isinstance(v.get("machine"), dict) else {}
                    preflight = machine.get("preflight") if isinstance(machine.get("preflight"), dict) else {}
                    mid = machine.get("machine_id_sha256") or preflight.get("machine_id_sha256")
                    if not _is_nonempty_str(mid):
                        problems.append(f"MACHINES validator {idx} lacks `machine_id_sha256`")
        problems.extend(_validators_and_memory_problems(result, require_memory_present=passed))
        chain_end = result.get("chain_end")
        if not isinstance(chain_end, dict):
            problems.append("`chain_end` is missing")
        else:
            for key in ("failed_proposals", "view_changes"):
                if not _is_int(chain_end.get(key)) or chain_end[key] < 0:
                    problems.append(f"`chain_end.{key}` is missing or not a non-negative integer")

    actual_step_names = [s.get("name") for s in steps if isinstance(s, dict) and _is_nonempty_str(s.get("name"))]
    if len(set(actual_step_names)) != len(actual_step_names):
        problems.append("`steps` lists a step more than once")
    if expected_steps:
        extra = [name for name in actual_step_names if name not in expected_steps]
        if extra:
            problems.append(f"`steps` contains step(s) not in the template: {extra}")
        if passed:
            missing = [name for name in expected_steps if name not in set(actual_step_names)]
            if missing:
                problems.append(f"a passing run lacks template step(s) {missing}")
    elif passed and not actual_step_names:
        problems.append("a passing run has no steps")

    for step in steps:
        if not isinstance(step, dict):
            problems.append("a step is not an object")
            continue
        name = step.get("name")
        if not _is_nonempty_str(name):
            problems.append("a step lacks a name")
            continue
        if not _is_int(step.get("senders")) or step["senders"] <= 0:
            problems.append(f"step {name}: `senders` must be a positive integer")
        tx = step.get("transactions")
        if not isinstance(tx, dict):
            problems.append(f"step {name}: its transaction counts are missing")
            continue
        counts = {key: tx.get(key) for key in ("attempted", "confirmed", "unconfirmed", "refused", "abandoned", "not_sent")}
        if not all(_is_int(value) and value >= 0 for value in counts.values()):
            problems.append(f"step {name}: its transaction counts are missing or not numbers")
            continue
        if counts["confirmed"] + counts["unconfirmed"] != counts["attempted"] or \
                counts["unconfirmed"] != counts["refused"] + counts["abandoned"] + counts["not_sent"]:
            problems.append(f"step {name}: {counts['attempted']} attempted is not {counts['confirmed']} "
                            "confirmed plus the refused, abandoned and unsent ones "
                            f"({counts['refused']} + {counts['abandoned']} + {counts['not_sent']} = "
                            f"{counts['unconfirmed']} not confirmed)")
        if counts["attempted"] and is_number(tx.get("unconfirmed_pct")) and abs(
                tx["unconfirmed_pct"] - counts["unconfirmed"] / counts["attempted"] * 100.0) > 0.01:
            problems.append(f"step {name}: not confirmed {tx['unconfirmed_pct']} %, counted "
                            f"{counts['unconfirmed'] / counts['attempted'] * 100.0:.3f} %")
        workload = step.get("workload")
        if not isinstance(workload, dict):
            problems.append(f"step {name}: `workload` is missing")
        else:
            if not isinstance(workload.get("target"), dict):
                problems.append(f"step {name}: `workload.target` is missing")
            if not isinstance(workload.get("complete"), bool):
                problems.append(f"step {name}: `workload.complete` must be a boolean")
            if not _is_int(workload.get("recorded")) or workload["recorded"] < 0:
                problems.append(f"step {name}: `workload.recorded` is missing")
            elif workload["recorded"] != counts["attempted"]:
                problems.append(f"step {name}: {counts['attempted']} transactions are counted; its workload "
                                f"records {workload['recorded']}")
            if not _is_int(workload.get("claimed")) or workload["claimed"] < 0:
                problems.append(f"step {name}: `workload.claimed` is missing")
            elif passed and _is_int(workload.get("recorded")) and workload["claimed"] != workload["recorded"]:
                problems.append(f"step {name}: claimed {workload['claimed']} != recorded {workload['recorded']}")
        if counts["confirmed"] > 0 and (not is_number(step.get("throughput_tps")) or step["throughput_tps"] < 0):
            problems.append(f"step {name}: `throughput_tps` is missing or not a non-negative number")
        problems.extend(_series_problems(step.get("time_to_confirm_s"), f"step {name}.time_to_confirm_s",
                                         require_present=passed))
        problems.extend(_series_problems(step.get("time_until_final_s"), f"step {name}.time_until_final_s",
                                         require_present=False))
        blocks = step.get("blocks")
        if not isinstance(blocks, dict):
            problems.append(f"step {name}: `blocks` is missing")
        else:
            bcount = blocks.get("count")
            if not _is_int(bcount) or bcount < 0:
                problems.append(f"step {name}: `blocks.count` is missing")
            elif passed and bcount <= 0:
                problems.append(f"step {name}: a passing run recorded no blocks there")
            problems.extend(_series_problems(blocks.get("gap_s"), f"step {name}.blocks.gap_s",
                                             require_present=False))
            problems.extend(_series_problems(blocks.get("make_block_s"), f"step {name}.blocks.make_block_s",
                                             require_present=passed))
            problems.extend(_vote_entries_problems(blocks.get("one_transaction_record_bytes_by_votes"),
                                                   f"step {name}.blocks"))
        asked = dig(step, ("workload", "target", "transactions"))
        fixed = template_steps.get(name, {}).get("transactions")
        fixed = fixed if _is_int(fixed) else (asked if _is_int(asked) else None)
        if passed:
            limit = tx.get("unconfirmed_limit_pct")
            if counts["attempted"] == 0 or counts["confirmed"] == 0:
                problems.append(f"step {name}: a passing run confirmed nothing there")
            if is_number(limit) and counts["attempted"] and \
                    counts["unconfirmed"] / counts["attempted"] * 100.0 > limit + 1e-9:
                problems.append(f"step {name}: a passing run with {counts['unconfirmed']} of "
                                f"{counts['attempted']} not confirmed, over its limit of {limit} %")
            if isinstance(workload, dict) and workload.get("complete") is not True:
                problems.append(f"step {name}: a passing run whose workload is not complete "
                                f"(ended by {workload.get('stop_reason')})")
            if fixed is not None and counts["attempted"] != fixed:
                problems.append(f"step {name}: {fixed} transactions are asked for; this passing run "
                                f"sent {counts['attempted']}")

    checks = checks_raw
    if not isinstance(checks, list) or (not early_abort and not checks):
        problems.append("`checks` is missing")
        checks = []
    elif checks:
        check_ids: list[str] = []
        for idx, c in enumerate(checks):
            if not isinstance(c, dict) or not _is_nonempty_str(c.get("id")) or not isinstance(c.get("pass"), bool):
                problems.append(f"check {idx} is malformed (requires string `id` and boolean `pass`)")
                continue
            check_ids.append(c["id"])
            if c.get("undecidable") and c["pass"] is True:
                problems.append(f"check {c['id']} is marked both undecidable and pass=True")
        dupes = sorted(cid for cid, cnt in Counter(check_ids).items() if cnt > 1 and cid in UNIQUE_CHECK_IDS)
        if dupes:
            problems.append(f"`checks` lists check(s) more than once: {dupes}")
        if not early_abort:
            missing_checks = [cid for cid in CORE_REQUIRED_CHECKS if cid not in set(check_ids)]
            if missing_checks:
                problems.append(f"`checks` is missing required check(s) {missing_checks}")
            if (has_long_run_step or result.get("long_run") is not None) and "C6" not in set(check_ids):
                problems.append("`checks` is missing C6 for a template with a long_run step")
        failed = [c.get("id") for c in checks if isinstance(c, dict) and not c.get("pass")]
        if passed and (failed or result.get("error") or result.get("interrupted")):
            problems.append("the file says PASS while " + (
                f"check {', '.join(map(str, failed))} failed" if failed
                else "it carries an error or was interrupted"))
        if passed is False and result.get("error") is None and not result.get("interrupted") and not failed \
                and isinstance(checks, list) and checks:
            problems.append("the file says FAIL while every check passed and it carries no error")
        if passed:
            c5 = next((c for c in checks if isinstance(c, dict) and c.get("id") == "C5"), None)
            c5_steps = (c5.get("detail") or {}).get("steps") if isinstance(c5, dict) else None
            if isinstance(c5_steps, list):
                c5_names = [item.get("step") for item in c5_steps
                            if isinstance(item, dict) and isinstance(item.get("step"), str)]
                if c5_names and set(c5_names) != set(actual_step_names):
                    problems.append(f"check C5 lists steps {sorted(set(c5_names))} where `steps` has "
                                    f"{sorted(set(actual_step_names))}")
            if has_long_run_step:
                lr = result.get("long_run")
                if not isinstance(lr, dict) or lr.get("verdict") != "holds":
                    problems.append("a passing long-run result must record `long_run.verdict == 'holds'`")
        clean_up = result.get("clean_up")
        if isinstance(clean_up, dict) and clean_up.get("problems"):
            c10 = next((c for c in checks if isinstance(c, dict) and c.get("id") == "C10"), None)
            if c10 is None or c10.get("pass") is not False:
                problems.append("`clean_up.problems` is non-empty without a failing C10 check")

    # A run that was compared is held to its comparison: `outcome` is the stricter of the two.
    comparison = result.get("comparison")
    if comparison is not None and not isinstance(comparison, dict):
        problems.append("`comparison` is not an object")
    elif isinstance(comparison, dict):
        for key in ("verdict", "reference_run_ids", "headline"):
            if key not in comparison:
                problems.append(f"its comparison does not record {key}")
        if comparison.get("verdict") == "PASS" and comparison.get("times_judged_against_a_measured_spread") is False:
            problems.append("its comparison says PASS without judging any time against a measured spread")
    if "outcome" in result and result["outcome"] != expected_outcome(result):
        problems.append(f"the file says outcome {result.get('outcome')} where its own checks and its "
                        f"comparison give {expected_outcome(result)}")
    return problems


def expected_outcome(result: dict[str, Any]) -> str:
    """PASS, FAIL, NOT DECIDED or INTERRUPTED, from a file's own checks and its recorded
    comparison: what `outcome` must say. The rule is the one `Run.outcome_of` and
    `run --against` write."""

    if result.get("interrupted"):
        return "INTERRUPTED"
    checks = [c for c in result.get("checks") or [] if isinstance(c, dict)]
    if result.get("error") or any(not c.get("pass") and not c.get("undecidable") for c in checks):
        return "FAIL"
    if (result.get("comparison") or {}).get("verdict") == "FAIL":
        return "FAIL"
    if any(c.get("undecidable") for c in checks) or result.get("pass") is not True \
            or (result.get("comparison") or {}).get("verdict") in ("NOT DECIDED", "NOT COMPARABLE"):
        return "NOT DECIDED"
    return "PASS"
