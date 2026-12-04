"""The readable summary of a result file, and the comparison of runs."""

from __future__ import annotations

from typing import Any

from .stats import nearest_rank, relative_spread_pct

# Tolerances per kind of number, each justified by what two runs of the same
# code were measured to differ by (performance-simulator-v1, Section 11).
SIZE_TOLERANCE_PCT = 1.0      # blocks with the fewest votes repeat to the byte or within 0.1 %
MEMORY_TOLERANCE_PCT = 5.0    # memory per validator repeated within 2 %
TIME_FLOOR_PCT = 10.0         # a time decides at twice the measured spread, never under this
TIME_SPREAD_FACTOR = 2.0
GROSS_TIME_PCT = 100.0        # with no repeats, only a median time twice as slow fails

EXIT = {"PASS": 0, "FAIL": 1, "NOT DECIDED": 3, "NOT COMPARABLE": 4}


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
    line = (f"binary revision `{build.get('binary_reported_revision')}`, sha256 "
            f"`{build.get('node_binary_sha256')}`; checkout `{build.get('commit')}`"
            f"{' with uncommitted changes' if build.get('commit_dirty') else ''}")
    if build.get("identity_ok") is False:
        return "**THE BINARY IS NOT THE CHECKOUT'S BUILD** (" + "; ".join(
            build.get("identity_problems") or ["mismatch"]) + "): " + line
    return line


def render_summary(result: dict[str, Any]) -> str:
    build = result["build"]
    verdict = "PASS" if result["pass"] else "FAIL"
    if result.get("interrupted"):
        verdict = "INTERRUPTED (FAIL)"
    lines = [
        f"# Performance simulation {result['run_id']}",
        "",
        f"**{result['label']}**",
        "",
        f"- Result: **{verdict}**"
        + (f" (run error: {result['error']})" if result.get("error") else ""),
        f"- {result.get('types_headline') or types_headline(result['transaction_types'])}",
        f"- Counted: {fmt(result['counted'])}"
        + (f" (rehearsal: {result['rehearsal_reason']})" if result.get("rehearsal") else ""),
        f"- Build: {identity_line(build)}",
        f"- Template: `{result['template']['name']}`; validators: {result['chain']['validators']}; "
        f"mode: {result['mode']}; signatures: {result['chain']['signature_scheme']}",
        f"- Client machine: {result['client'].get('cpu_model')}, {result['client'].get('vcpus')} "
        f"CPUs, {fmt((result['client'].get('memory_kb') or 0) // 1024)} MB; load average at "
        f"start {result['client'].get('load_average_at_start')}, at end "
        f"{result['client'].get('load_average_at_end')}",
        f"- From {result['started_utc']} to {result['ended_utc']} ({fmt(result['duration_s'])} s)",
    ]
    failed = [c for c in result["checks"] if not c["pass"]]
    if failed:
        lines.append("- Failed checks: " + "; ".join(f"{c['id']} {c['rule']}" for c in failed))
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
        "| Step | Type | Senders | Confirmed of sent | Not confirmed | Time to confirm (M1) | Time until final (M2) | Per second (M8) | Blocks | Gap between blocks | Time to make a block | One-transfer block at the fewest votes, bytes |",
        "| --- | --- | ---: | ---: | ---: | --- | --- | ---: | ---: | --- | --- | ---: |",
    ]
    for step in result["steps"]:
        tx, blocks = step["transactions"], step["blocks"]
        lines.append(
            f"| {step['name']} | {step['benchmark_id']} {step['type']} | {step['senders']} | "
            f"{tx['confirmed']} of {tx['attempted']} | {tx.get('unconfirmed', 0)} | "
            f"{triple(step['time_to_confirm_s'])} | "
            f"{triple(step['time_until_final_s'])} | {fmt(step['throughput_tps'])} | "
            f"{blocks['count']} | {triple(blocks['gap_s'])} | {triple(blocks['make_block_s'])} | "
            f"{fmt(blocks.get('one_transaction_fewest_votes_record_bytes'))} |")
    lines += ["", "## Transaction types", "",
              "| Id | Type | State | Note |", "| --- | --- | --- | --- |"]
    for key, info in result["transaction_types"].items():
        note = info.get("reason") or info.get("note") or ""
        lines.append(f"| {info['benchmark_id']} | {key} | {info['status']} | {note} |")
    memory = result["memory_per_validator_mb"]
    lines += ["", "## Validators", "",
              f"Memory per validator (the two services' peaks added): median "
              f"{fmt(memory.get('median'))} MB, largest {fmt(memory.get('max'))} MB.", "",
              "| Validator | Memory peak, node MB | Memory peak, RPC MB | Threads peak, node | CPU s per block, node | Data folder growth per block, KB |",
              "| --- | ---: | ---: | ---: | ---: | ---: |"]
    for item in result["validators"]:
        peak = item["memory_peak_kb"]
        lines.append(
            f"| {item['name']} | {fmt(round(peak['node'] / 1024, 1) if peak['node'] else None)} | "
            f"{fmt(round(peak['rpc'] / 1024, 1) if peak['rpc'] else None)} | "
            f"{fmt(item['threads_peak']['node'])} | {fmt(item['cpu_s_per_block']['node'])} | "
            f"{fmt(item['data_dir_kb']['growth_per_block'])} |")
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
                f"(p {fmt(item.get('trend_p'))}); `{item['verdict']}`")
        failed_p = long_run.get("failed_proposals", {})
        growth = long_run.get("data_folder_growth", {})
        lines.append(f"- Failed proposals: {failed_p.get('first_half')} in the first half, "
                     f"{failed_p.get('second_half')} in the second.")
        lines.append(f"- Data folder growth per block: {fmt(growth.get('first_quarter_kb_per_block'))} KB "
                     f"in the first quarter, {fmt(growth.get('last_quarter_kb_per_block'))} KB in the last.")
        lines.append(f"- Verdict (any of the three series, or more failed proposals): "
                     f"**{long_run['verdict']}**"
                     + (f" ({', '.join(long_run.get('rising', []))})" if long_run.get("rising") else ""))
        lines.append(f"- {long_run.get('scope_note', '')}")
    lines += ["", "## Checks", "", "| Id | Rule | Pass |", "| --- | --- | --- |"]
    for check in result["checks"]:
        lines.append(f"| {check['id']} | {check['rule']} | {fmt(check['pass'])} |")
    lines += ["", "## Proposed budgets (not gating)", "",
              "| Id | Budget | Measured | Under | Holds | Note |", "| --- | --- | --- | --- | --- | --- |"]
    for budget in result["budgets_proposed"]:
        lines.append(f"| {budget['id']} | {budget['budget']} | "
                     f"{fmt(budget['measured'])} {budget['unit'] if budget['measured'] is not None else ''} | "
                     f"{budget.get('measured_under') or ''} | "
                     f"{fmt(budget['holds']) if budget['holds'] is not None else 'not measured'} | "
                     f"{budget['note'] or ''} |")
    lines += ["", "## Settings changed from the node's defaults", ""]
    for item in result["settings_changed_from_defaults"]:
        lines.append(f"- `{item['setting']}` = {item['value']} (default: {item['default']}): {item['reason']}")
    lines += ["", "## Not measured", ""]
    for item in result["not_measured"]:
        lines.append(f"- {item['measure']}: {item['reason']}")
    return "\n".join(lines) + "\n"


# name, path into a step, direction ("lower" or "higher" is better), kind.
#   size: decides at SIZE_TOLERANCE_PCT.   time: decides against a measured spread.
#   info: listed, never decides (it depends on how many votes or transactions a
#         block happened to hold, not on the code).
COMPARED = [
    ("time to confirm, median s", ("time_to_confirm_s", "median"), "lower", "time"),
    ("time to confirm, p95 s", ("time_to_confirm_s", "p95"), "lower", "time"),
    ("time until final, median s", ("time_until_final_s", "median"), "lower", "time"),
    ("time until final, p95 s", ("time_until_final_s", "p95"), "lower", "time"),
    ("transactions per second", ("throughput_tps",), "higher", "time"),
    ("gap between blocks, median s", ("blocks", "gap_s", "median"), "lower", "time"),
    ("time to make a block, median s", ("blocks", "make_block_s", "median"), "lower", "time"),
    ("time to make a block, p95 s", ("blocks", "make_block_s", "p95"), "lower", "time"),
    ("one-transaction block at the fewest votes, bytes",
     ("blocks", "one_transaction_fewest_votes_record_bytes"), "lower", "size"),
    ("block record, median bytes", ("blocks", "record_bytes", "median"), "lower", "info"),
]


def dig(value: Any, path: tuple[str, ...]) -> Any:
    for key in path:
        if not isinstance(value, dict):
            return None
        value = value.get(key)
    return value


def machines_of(result: dict[str, Any]) -> list[tuple[Any, Any, Any]]:
    """What identifies the validators' machines of a run, in order."""

    out = []
    for item in result.get("validators", []):
        machine = item.get("machine") or {}
        out.append((machine.get("machine_id_sha256"), machine.get("cpu_model"), machine.get("vcpus")))
    return out


def comparability(new_runs: list[dict[str, Any]], old_runs: list[dict[str, Any]]) -> list[str]:
    reasons = []
    first = new_runs[0]
    everything = new_runs + old_runs
    for title, path in (("mode", ("mode",)), ("template", ("template", "sha256")),
                        ("validators", ("chain", "validators"))):
        values = {str(dig(run, path)) for run in everything}
        if len(values) > 1:
            reasons.append(f"{title} differs: {sorted(values)}")
    for side, runs in (("new", new_runs), ("old", old_runs)):
        shas = {dig(run, ("build", "node_binary_sha256")) for run in runs}
        if len(shas) > 1:
            reasons.append(f"the {side} runs were not all made with one binary")
    for run in everything:
        if dig(run, ("build", "identity_ok")) is False:
            reasons.append(f"run {run.get('run_id')} was made with a binary that is not its "
                           "checkout's build; its numbers have no known source")
    for run in old_runs:
        if not run.get("pass") or run.get("interrupted"):
            reasons.append(f"the old run {run.get('run_id')} did not pass; a failed run is no reference")
    if first.get("mode") == "local":
        clients = {(dig(run, ("client", "machine_id_sha256")), dig(run, ("client", "cpu_model")),
                    dig(run, ("client", "vcpus"))) for run in everything}
        # A result made before the machine id was recorded has None there.
        ids = {c[0] for c in clients if c[0]}
        if len(ids) > 1 or len({c[1:] for c in clients}) > 1:
            reasons.append("the local runs were made on different machines")
    else:
        sets = {tuple(machines_of(run)) for run in everything}
        if len(sets) > 1:
            reasons.append("the runs did not use the same machines in the same order "
                           "(network-benchmark-v1 Section 5.2: only runs on the same mix are compared)")
    return reasons


def side_value(runs: list[dict[str, Any]], getter) -> tuple[Any, list[Any]]:
    """The value of one number on one side: the median of its runs, and each run's value."""

    values = [getter(run) for run in runs]
    present = [v for v in values if isinstance(v, (int, float))]
    if len(present) != len(values) or not present:
        return (None if not present or len(present) != len(values) else present[0]), values
    return nearest_rank(present, 50), values


def judge(name: str, kind: str, direction: str, old_runs, new_runs, getter) -> dict[str, Any]:
    old, old_values = side_value(old_runs, getter)
    new, new_values = side_value(new_runs, getter)
    row = {"number": name, "kind": kind, "old": old, "new": new, "change_pct": None,
           "limit_pct": None, "spread_pct": None, "verdict": "not measured", "decides": False}
    old_has = any(isinstance(v, (int, float)) for v in old_values)
    if old is None and not old_has:
        row["verdict"] = "not measured" if new is None else "new"
        return row
    if new is None:
        # The earlier run had this number and the new one does not: never a pass.
        row.update(verdict="missing", decides=True)
        return row
    if old is None:
        row.update(verdict="missing in an old run", decides=False)
        return row
    change = round((new - old) / old * 100.0, 2) if old else (0.0 if new == old else None)
    row["change_pct"] = change
    bad = None if change is None else (change if direction == "lower" else -change)
    if kind == "info":
        row["verdict"] = "info"
        return row
    if kind in ("size", "memory"):
        limit = SIZE_TOLERANCE_PCT if kind == "size" else MEMORY_TOLERANCE_PCT
        row.update(limit_pct=limit, decides=True)
        row["verdict"] = "same" if bad is None or abs(change) <= limit else ("worse" if bad > 0 else "better")
        return row
    if kind == "count":
        row["decides"] = True
        row["verdict"] = "worse" if (old == 0 and new > 0) else ("same" if new <= old else "more")
        return row
    # A time or a rate.
    spreads = [s for s in (relative_spread_pct([v for v in old_values if isinstance(v, (int, float))]),
                           relative_spread_pct([v for v in new_values if isinstance(v, (int, float))]))
               if s is not None]
    if len(old_runs) >= 2 and spreads:
        spread = max(spreads)
        limit = max(TIME_FLOOR_PCT, TIME_SPREAD_FACTOR * spread)
        row.update(spread_pct=spread, limit_pct=round(limit, 2), decides=True)
        row["verdict"] = "same" if bad is None or abs(change) <= limit else ("worse" if bad > 0 else "better")
        return row
    # No repeated runs: the spread of this number is unknown.
    row["limit_pct"] = GROSS_TIME_PCT
    if bad is not None and bad > GROSS_TIME_PCT and "median" in name:
        row.update(verdict="worse", decides=True)
    else:
        row["verdict"] = "not decided"
    return row


def compare(new: dict[str, Any] | list[dict[str, Any]], old: dict[str, Any] | list[dict[str, Any]]
            ) -> dict[str, Any]:
    """The new run or runs against the old run or runs, number by number.

    Verdicts: `PASS`, `FAIL`, `NOT DECIDED`, `NOT COMPARABLE`. A comparison is
    never PASS while a time was left unjudged.

    - Sizes decide at 1 %, taken on one-transaction blocks with the fewest votes.
    - Memory per validator decides at 5 %.
    - Failed proposals and view changes decide when they go from none to some.
    - A time or rate decides only against a measured spread: at least two old
      runs. Its limit is twice the spread of that number between the repeats,
      and at least 10 %. With one run on each side a time is `not decided`,
      except a median more than twice as slow, which fails.
    - A number the old run has and the new run lacks fails. A failed, interrupted
      or wrongly built run on either side makes the comparison NOT COMPARABLE.
    """

    new_runs = new if isinstance(new, list) else [new]
    old_runs = old if isinstance(old, list) else [old]
    reasons = comparability(new_runs, old_runs)
    rows = []
    step_names = [s["name"] for s in old_runs[0].get("steps", [])]
    for name in step_names:
        def step_of(run, name=name):
            return next((s for s in run.get("steps", []) if s["name"] == name), None)
        if any(step_of(run) is None for run in new_runs):
            rows.append({"number": f"{name}: the whole step", "kind": "step", "old": "present",
                         "new": None, "change_pct": None, "limit_pct": None, "spread_pct": None,
                         "verdict": "missing", "decides": True})
            continue
        for title, path, direction, kind in COMPARED:
            rows.append(judge(f"{name}: {title}", kind, direction, old_runs, new_runs,
                              lambda run, path=path: dig(step_of(run), path)))
    rows.append(judge("memory per validator, median MB", "memory", "lower", old_runs, new_runs,
                      lambda run: dig(run, ("memory_per_validator_mb", "median"))))
    for title, key in (("failed proposals in the run", "failed_proposals"),
                       ("view changes in the run", "view_changes")):
        rows.append(judge(title, "count", "lower", old_runs, new_runs,
                          lambda run, key=key: dig(run, ("chain_end", key))))
    new_passes = all(run.get("pass") and not run.get("interrupted") for run in new_runs)
    worse = [row for row in rows if row["verdict"] in ("worse", "missing")]
    deciding = [row for row in worse if row["decides"]]
    undecided = [row for row in rows if row["verdict"] == "not decided"]
    if reasons:
        verdict = "NOT COMPARABLE"
    elif deciding or not new_passes:
        verdict = "FAIL"
    elif undecided:
        verdict = "NOT DECIDED"
    else:
        verdict = "PASS"
    shas = {dig(run, ("build", "node_binary_sha256")) for run in new_runs + old_runs}
    return {
        "verdict": verdict, "exit_code": EXIT[verdict], "pass": verdict == "PASS",
        "comparable": not reasons, "not_comparable_because": reasons,
        "same_binary": len(shas) == 1,
        "new": [run.get("run_id") for run in new_runs],
        "old": [run.get("run_id") for run in old_runs],
        "new_binary": dig(new_runs[0], ("build", "node_binary_sha256")),
        "old_binary": dig(old_runs[0], ("build", "node_binary_sha256")),
        "new_revision": dig(new_runs[0], ("build", "binary_reported_revision")),
        "old_revision": dig(old_runs[0], ("build", "binary_reported_revision")),
        "label": new_runs[0].get("label"),
        "types_headline": types_headline(new_runs[0].get("transaction_types", {})),
        "tolerances": {"size_pct": SIZE_TOLERANCE_PCT, "memory_pct": MEMORY_TOLERANCE_PCT,
                       "time_floor_pct": TIME_FLOOR_PCT, "time_spread_factor": TIME_SPREAD_FACTOR,
                       "gross_time_pct": GROSS_TIME_PCT},
        "times_judged_against_a_measured_spread": len(old_runs) >= 2,
        "rows": rows, "worse_that_decide": len(deciding), "not_decided": len(undecided),
        "new_passes": new_passes,
    }


def headline(report: dict[str, Any]) -> str:
    verdict = report["verdict"]
    if verdict == "NOT COMPARABLE":
        return "NOT COMPARABLE: " + "; ".join(report["not_comparable_because"])
    if verdict == "FAIL":
        if not report["new_passes"]:
            return "FAIL: the new run itself did not pass"
        return f"FAIL: {report['worse_that_decide']} number(s) worse or missing"
    if verdict == "NOT DECIDED":
        return (f"NOT DECIDED: sizes, memory and counts hold, but {report['not_decided']} time and "
                "rate numbers were not judged, because the earlier side has one run and so no "
                "measured spread. Give at least two earlier runs of the same binary on the same "
                "machine (`--old-repeat`). This is not a pass.")
    return "PASS: every number judged, times against the measured spread"


def render_compare(report: dict[str, Any]) -> str:
    lines = [f"# {', '.join(report['new'])} against {', '.join(report['old'])}", "",
             f"**{report['label']}**", "",
             f"- Result: **{headline(report)}**",
             f"- {report['types_headline']}",
             f"- Binaries: new `{report['new_revision']}` sha256 `{report['new_binary']}`; "
             f"old `{report['old_revision']}` sha256 `{report['old_binary']}`"]
    if report["same_binary"]:
        lines.append("- **Both sides ran the same binary.** Every difference below is the "
                     "spread between runs, not the effect of a change.")
    tol = report["tolerances"]
    lines += [f"- Limits: sizes {fmt(tol['size_pct'])} %, memory {fmt(tol['memory_pct'])} %, a time "
              f"{fmt(tol['time_spread_factor'])} times its measured spread and at least "
              f"{fmt(tol['time_floor_pct'])} %; with no repeats only a median more than "
              f"{fmt(tol['gross_time_pct'])} % worse fails",
              "",
              "| Number | Old | New | Change % | Spread % | Limit % | Verdict | Decides |",
              "| --- | ---: | ---: | ---: | ---: | ---: | --- | --- |"]
    for row in report["rows"]:
        lines.append(f"| {row['number']} | {fmt(row['old'])} | {fmt(row['new'])} | "
                     f"{fmt(row['change_pct']) if row['change_pct'] is not None else ''} | "
                     f"{fmt(row['spread_pct']) if row['spread_pct'] is not None else ''} | "
                     f"{fmt(row['limit_pct']) if row['limit_pct'] is not None else ''} | "
                     f"{row['verdict']} | {fmt(row['decides'])} |")
    return "\n".join(lines) + "\n"
