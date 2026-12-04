"""The readable summary of a result file, and the comparison of two."""

from __future__ import annotations

from typing import Any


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


def triple(summary: dict[str, Any], unit: str = " s") -> str:
    if not summary or not summary.get("count"):
        return "not measured"
    return (f"{fmt(summary['median'])} / {fmt(summary['p95'])} / {fmt(summary['p99'])} / "
            f"{fmt(summary['max'])}{unit}")


def render_summary(result: dict[str, Any]) -> str:
    build = result["build"]
    lines = [
        f"# Performance simulation {result['run_id']}",
        "",
        f"**{result['label']}**",
        "",
        f"- Result: **{'PASS' if result['pass'] else 'FAIL'}**"
        + (f" (run error: {result['error']})" if result.get("error") else ""),
        f"- Counted: {fmt(result['counted'])}"
        + (f" (rehearsal: {result['rehearsal_reason']})" if result.get("rehearsal") else ""),
        f"- Build: commit `{build['commit']}`{' with uncommitted changes' if build['commit_dirty'] else ''}; "
        f"node binary sha256 `{build['node_binary_sha256']}`",
        f"- Template: `{result['template']['name']}`; validators: {result['chain']['validators']}; "
        f"mode: {result['mode']}; signatures: {result['chain']['signature_scheme']}",
        f"- Client machine: {result['client'].get('cpu_model')}, {result['client'].get('vcpus')} "
        f"CPUs, {fmt((result['client'].get('memory_kb') or 0) // 1024)} MB; load average at "
        f"start {result['client'].get('load_average_at_start')}, at end "
        f"{result['client'].get('load_average_at_end')}",
        f"- From {result['started_utc']} to {result['ended_utc']} ({fmt(result['duration_s'])} s)",
        "",
        "## Steps",
        "",
        "Times are median / 95th / 99th percentile / maximum, by nearest rank.",
        "",
        "| Step | Type | Senders | Confirmed of sent | Time to confirm (M1) | Time until final (M2) | Per second (M8) | Blocks | Gap between blocks | Time to make a block | Block record, median bytes |",
        "| --- | --- | ---: | ---: | --- | --- | ---: | ---: | --- | --- | ---: |",
    ]
    for step in result["steps"]:
        tx, blocks = step["transactions"], step["blocks"]
        lines.append(
            f"| {step['name']} | {step['benchmark_id']} {step['type']} | {step['senders']} | "
            f"{tx['confirmed']} of {tx['attempted']} | {triple(step['time_to_confirm_s'])} | "
            f"{triple(step['time_until_final_s'])} | {fmt(step['throughput_tps'])} | "
            f"{blocks['count']} | {triple(blocks['gap_s'])} | {triple(blocks['make_block_s'])} | "
            f"{fmt(blocks['record_bytes'].get('median'))} |")
    lines += ["", "## Transaction types", "",
              "| Id | Type | State | Note |", "| --- | --- | --- | --- |"]
    for key, info in result["transaction_types"].items():
        note = info.get("reason") or info.get("note") or ""
        lines.append(f"| {info['benchmark_id']} | {key} | {info['status']} | {note} |")
    memory = result["memory_per_validator_mb"]
    lines += ["", "## Validators", "",
              f"Memory per validator (both services, peak of the samples): median "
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
                f"slope {fmt(item['slope_ms_per_block'])} ms per block; verdict `{item['verdict']}`")
        lines.append(f"- Verdict (on the time to make a block, limit "
                     f"{fmt(long_run['make_block']['max_rise_pct'])} %): **{long_run['verdict']}**")
    lines += ["", "## Checks", "", "| Id | Rule | Pass |", "| --- | --- | --- |"]
    for check in result["checks"]:
        lines.append(f"| {check['id']} | {check['rule']} | {fmt(check['pass'])} |")
    lines += ["", "## Proposed budgets (not gating)", "",
              "| Id | Budget | Measured | Holds | Note |", "| --- | --- | --- | --- | --- |"]
    for budget in result["budgets_proposed"]:
        lines.append(f"| {budget['id']} | {budget['budget']} | "
                     f"{fmt(budget['measured'])} {budget['unit'] if budget['measured'] is not None else ''} | "
                     f"{fmt(budget['holds']) if budget['holds'] is not None else 'not measured'} | "
                     f"{budget['note'] or ''} |")
    lines += ["", "## Settings changed from the node's defaults", ""]
    for item in result["settings_changed_from_defaults"]:
        lines.append(f"- `{item['setting']}` = {item['value']} (default: {item['default']}): {item['reason']}")
    lines += ["", "## Not measured", ""]
    for item in result["not_measured"]:
        lines.append(f"- {item['measure']}: {item['reason']}")
    return "\n".join(lines) + "\n"


# name, path into a step, direction ("lower" is better or "higher" is better)
COMPARED = [
    ("time to confirm, median s", ("time_to_confirm_s", "median"), "lower"),
    ("time to confirm, p95 s", ("time_to_confirm_s", "p95"), "lower"),
    ("time until final, median s", ("time_until_final_s", "median"), "lower"),
    ("time until final, p95 s", ("time_until_final_s", "p95"), "lower"),
    ("transactions per second", ("throughput_tps",), "higher"),
    ("gap between blocks, median s", ("blocks", "gap_s", "median"), "lower"),
    ("time to make a block, median s", ("blocks", "make_block_s", "median"), "lower"),
    ("time to make a block, p95 s", ("blocks", "make_block_s", "p95"), "lower"),
    ("block record, median bytes", ("blocks", "record_bytes", "median"), "lower"),
    ("one-transaction block, bytes", ("blocks", "one_transaction_record_bytes"), "lower"),
]


def dig(value: Any, path: tuple[str, ...]) -> Any:
    for key in path:
        if not isinstance(value, dict):
            return None
        value = value.get(key)
    return value


def compare(new: dict[str, Any], old: dict[str, Any], *, tolerance_pct: float = 10.0
            ) -> dict[str, Any]:
    """Number by number, the new run against the old one.

    A number is `worse` when it moved in the bad direction by more than the
    tolerance. Two runs are comparable only with the same mode, template,
    validator count and, in LOCAL mode, the same client machine.
    """

    reasons = []
    for title, path in (("mode", ("mode",)), ("template", ("template", "sha256")),
                        ("validators", ("chain", "validators"))):
        if dig(new, path) != dig(old, path):
            reasons.append(f"{title} differs: {dig(new, path)} against {dig(old, path)}")
    if new.get("mode") == "local" and (
            dig(new, ("client", "cpu_model")) != dig(old, ("client", "cpu_model"))
            or dig(new, ("client", "vcpus")) != dig(old, ("client", "vcpus"))):
        reasons.append("the local runs were made on different machines")
    rows = []
    old_steps = {step["name"]: step for step in old.get("steps", [])}
    for step in new.get("steps", []):
        before = old_steps.get(step["name"])
        if before is None:
            continue
        for title, path, direction in COMPARED:
            a, b = dig(before, path), dig(step, path)
            rows.append(_row(f"{step['name']}: {title}", a, b, direction, tolerance_pct))
    rows.append(_row("memory per validator, median MB",
                     dig(old, ("memory_per_validator_mb", "median")),
                     dig(new, ("memory_per_validator_mb", "median")), "lower", tolerance_pct))
    rows.append(_row("long run: change of the time to make a block, %",
                     dig(old, ("long_run", "make_block", "rise_pct")),
                     dig(new, ("long_run", "make_block", "rise_pct")), "info", tolerance_pct))
    worse = [row for row in rows if row["verdict"] == "worse"]
    return {"comparable": not reasons, "not_comparable_because": reasons,
            "tolerance_pct": tolerance_pct, "old": old.get("run_id"), "new": new.get("run_id"),
            "old_commit": dig(old, ("build", "commit")), "new_commit": dig(new, ("build", "commit")),
            "rows": rows, "worse": len(worse),
            "new_passes": bool(new.get("pass")),
            "pass": not reasons and not worse and bool(new.get("pass"))}


def _row(name: str, old: Any, new: Any, direction: str, tolerance_pct: float) -> dict[str, Any]:
    change = None
    verdict = "not measured"
    if isinstance(old, (int, float)) and isinstance(new, (int, float)):
        change = round((new - old) / old * 100.0, 2) if old else None
        verdict = "same"
        if direction != "info" and change is not None and abs(change) > tolerance_pct:
            bad = change > 0 if direction == "lower" else change < 0
            verdict = "worse" if bad else "better"
        if direction == "info":
            verdict = "info"
    return {"number": name, "old": old, "new": new, "change_pct": change, "verdict": verdict}


def render_compare(report: dict[str, Any]) -> str:
    lines = [f"# {report['new']} against {report['old']}", "",
             f"- Commits: `{report['new_commit']}` against `{report['old_commit']}`",
             f"- Comparable: {fmt(report['comparable'])}"
             + ("" if report["comparable"] else " (" + "; ".join(report["not_comparable_because"]) + ")"),
             f"- Tolerance: {fmt(report['tolerance_pct'])} %; numbers worse: {report['worse']}; "
             f"result: **{'PASS' if report['pass'] else 'FAIL'}**", "",
             "| Number | Old | New | Change % | Verdict |", "| --- | ---: | ---: | ---: | --- |"]
    for row in report["rows"]:
        lines.append(f"| {row['number']} | {fmt(row['old'])} | {fmt(row['new'])} | "
                     f"{fmt(row['change_pct'])} | {row['verdict']} |")
    return "\n".join(lines) + "\n"
