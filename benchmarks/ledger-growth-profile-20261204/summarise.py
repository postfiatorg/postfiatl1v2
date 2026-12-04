#!/usr/bin/env python3
"""Summarise a verify-blocks cost profile (blocks.tsv, fields.tsv, tip.tsv) as Markdown.

usage: summarise.py PROFILE_DIR [--runs BASELINE.json PROFILED.json] [--compare OTHER_blocks.tsv]
A run file holds {"wall_s": float, "report": {...}} of one verify-blocks run (runs.sh).
--compare sets the medians of blocks 100-150 and of the last 50 blocks beside another run's.
"""
import argparse
import csv
import json
import statistics
import sys
from pathlib import Path

RECORDS = ("ledger", "governance", "shielded", "bridge")
FIELD_HEIGHTS = (500, 1000, 1500, 2000)
MB = 1e6


def read_tsv(path):
    with open(path, newline="") as handle:
        return list(csv.DictReader(handle, delimiter="\t"))


def fit(xs, ys):
    """Least squares y = a + b x; returns (slope, intercept, r2)."""
    n = len(xs)
    mx, my = sum(xs) / n, sum(ys) / n
    sxx = sum((x - mx) ** 2 for x in xs)
    sxy = sum((x - mx) * (y - my) for x, y in zip(xs, ys))
    syy = sum((y - my) ** 2 for y in ys)
    slope = sxy / sxx if sxx else 0.0
    r2 = (sxy * sxy) / (sxx * syy) if sxx and syy else 0.0
    return slope, my - slope * mx, r2


def components(row):
    value = {name: float(row[f"{name}_ms"]) for name in ("execute", "state_root", "loop")}
    for kind in ("decode", "encode", "redb_write", "file_write"):
        value[f"ledger {kind}"] = float(row[f"ledger_{kind}_ms"])
        value[f"4 records {kind}"] = sum(float(row[f"{r}_{kind}_ms"]) for r in RECORDS)
    return value


def median(xs):
    xs = list(xs)
    return statistics.median(xs) if xs else float("nan")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("profile")
    parser.add_argument("--runs", nargs=2, metavar=("BASELINE", "PROFILED"))
    parser.add_argument("--compare", metavar="OTHER_BLOCKS_TSV")
    args = parser.parse_args()
    profile = Path(args.profile)
    blocks = [row for row in read_tsv(profile / "blocks.tsv") if row.get("ledger_bytes")]
    heights = [int(row["height"]) for row in blocks]
    ledger_mb = [int(row["ledger_bytes"]) / MB for row in blocks]
    values = [components(row) for row in blocks]
    names = list(values[0])
    early = [v for h, v in zip(heights, values) if 100 <= h <= 150]
    last = values[-50:]
    tip = blocks[-1]
    out = []
    say = out.append

    say(f"Rows: {len(blocks)} blocks, heights {heights[0]}..{heights[-1]}; "
        f"ledger {ledger_mb[0]:.2f} MB at {heights[0]}, {ledger_mb[-1]:.2f} MB at {heights[-1]}.")
    say("")
    say("### Components: fits and medians (all rows; ms)")
    say("")
    say("| component | ms per ledger MB | intercept ms | R² | ms per block | intercept ms | R² "
        "| median 100-150 | median last 50 | last/early |")
    say("|---|---|---|---|---|---|---|---|---|---|")
    fits = {}
    for name in names:
        ys = [v[name] for v in values]
        by_bytes = fit(ledger_mb, ys)
        by_height = fit(heights, ys)
        fits[name] = by_bytes
        m_early = median(v[name] for v in early)
        m_last = median(v[name] for v in last)
        ratio = m_last / m_early if m_early else float("nan")
        say(f"| {name} | {by_bytes[0]:.3f} | {by_bytes[1]:.2f} | {by_bytes[2]:.2f} "
            f"| {by_height[0]:.4f} | {by_height[1]:.2f} | {by_height[2]:.2f} "
            f"| {m_early:.2f} | {m_last:.2f} | {ratio:.1f}x |")
    say("")

    say("### Medians by 250-block range (ms; ledger MB is the range median)")
    say("")
    cols = ("execute", "state_root", "ledger decode", "ledger encode", "ledger redb_write",
            "ledger file_write", "4 records redb_write", "loop")
    say("| heights | ledger MB | " + " | ".join(cols) + " |")
    say("|---|---|" + "---|" * len(cols))
    for start in range(1, heights[-1] + 1, 250):
        rows = [(mb, v) for h, mb, v in zip(heights, ledger_mb, values) if start <= h < start + 250]
        if rows:
            say(f"| {start}-{min(start + 249, heights[-1])} | {median(mb for mb, _ in rows):.1f} | "
                + " | ".join(f"{median(v[c] for _, v in rows):.1f}" for c in cols) + " |")
    say("")

    v2 = [(mb, v) for row, mb, v in zip(blocks, ledger_mb, values) if row["root_version"] == "2"]
    if len(v2) > 2:
        say(f"Fits on the {len(v2)} rows with the v2 state root (ordered history active), against ledger MB:")
        say("")
        say("| component | ms per ledger MB | intercept ms | R² |")
        say("|---|---|---|---|")
        for name in names:
            slope, intercept, r2 = fit([mb for mb, _ in v2], [v[name] for _, v in v2])
            say(f"| {name} | {slope:.3f} | {intercept:.2f} | {r2:.2f} |")
        say("")

    say(f"### Records at the tip (one row, height {tip['height']})")
    say("")
    say("| record | bytes | encode ms | decode ms | redb write ms | file write ms |")
    say("|---|---|---|---|---|---|")
    for record in RECORDS:
        say(f"| {record} | {int(tip[record + '_bytes']):,} | {tip[record + '_encode_ms']} "
            f"| {tip[record + '_decode_ms']} | {tip[record + '_redb_write_ms']} | {tip[record + '_file_write_ms']} |")
    say("")

    say("### Sum decode + state root + encode + redb write")
    say("")
    tip_mb = ledger_mb[-1]
    sums = (("four records", ("4 records decode", "state_root", "4 records encode", "4 records redb_write")),
            ("ledger only, plus state root", ("ledger decode", "state_root", "ledger encode", "ledger redb_write")))
    for label, parts in sums:
        measured = median(sum(v[p] for p in parts) for v in last)
        fitted = [sum(fits[p][1] + fits[p][0] * tip_mb * k for p in parts) for k in (1, 10, 100)]
        say(f"- {label}: measured, median of the last 50 blocks: {measured:.0f} ms; "
            f"fit at the tip ({tip_mb:.1f} MB): {fitted[0]:.0f} ms; "
            f"arithmetic from the fit, not runs: {fitted[1] / 1e3:.1f} s at 10x ({10 * tip_mb:.0f} MB), "
            f"{fitted[2] / 1e3:.1f} s at 100x ({100 * tip_mb:.0f} MB)")
    say("")

    fields_path = profile / "fields.tsv"
    if fields_path.exists():
        by_height = {}
        for row in read_tsv(fields_path):
            by_height.setdefault(int(row["height"]), {})[row["field"]] = (int(row["count"]), int(row["bytes"]))
        sampled = sorted(by_height)
        top = sampled[-1]
        first = sampled[0]
        base = max((h for h in sampled if h <= top - 500), default=first)
        ledger_at = {int(r["height"]): int(r["ledger_bytes"]) for r in blocks}
        check = []
        for h in sampled:
            entries = by_height[h]
            framed = 2 + sum(len(f) + 3 + b for f, (_, b) in entries.items()) + len(entries) - 1
            if h in ledger_at:
                check.append(framed == ledger_at[h])
        say(f"### Ledger fields that grow (fields.tsv, samples {first}..{top}; field bytes plus JSON "
            f"framing equal the ledger record at {sum(check)} of {len(check)} samples)")
        say("")
        cols = [h for h in FIELD_HEIGHTS if h in by_height] + [top]
        say("| field | " + " | ".join(f"bytes @{h}" for h in cols) + " | "
            + " | ".join(f"count @{h}" for h in cols) + f" | bytes/block {base}->{top} | share @{top} |")
        say("|---|" + "---|" * (2 * len(cols) + 2))
        total_top = ledger_at.get(top) or sum(b for _, b in by_height[top].values())
        grown = []
        for field, (_, bytes_top) in by_height[top].items():
            if bytes_top > by_height[first].get(field, (0, 0))[1]:
                grown.append((bytes_top, field))
        for bytes_top, field in sorted(grown, reverse=True):
            get = lambda h: by_height[h].get(field, (0, 0))
            per_block = (bytes_top - get(base)[1]) / (top - base) if top > base else 0
            say(f"| {field} | " + " | ".join(f"{get(h)[1]:,}" for h in cols) + " | "
                + " | ".join(f"{get(h)[0]:,}" for h in cols)
                + f" | {per_block:,.0f} | {100 * bytes_top / total_top:.1f}% |")
        say("")

    tip_path = profile / "tip.tsv"
    if tip_path.exists():
        say("### Whole-ledger operations at the tip (tip.tsv; ms over the repeats)")
        say("")
        say("| operation | repeats | median | min | max | note |")
        say("|---|---|---|---|---|---|")
        for row in read_tsv(tip_path):
            say(f"| `{row['operation']}` | {row['repeats']} | {row['median_ms']} | {row['min_ms']} "
                f"| {row['max_ms']} | {row['note']} |")
        say("")

    if args.compare:
        other = [row for row in read_tsv(args.compare) if row.get("ledger_bytes")]
        other_values = [components(row) for row in other]
        other_early = [v for row, v in zip(other, other_values) if 100 <= int(row["height"]) <= 150]
        say(f"### This run against {Path(args.compare).name} (medians, ms; change = this / other - 1)")
        say("")
        say("| component | other 100-150 | this 100-150 | change | other last 50 | this last 50 | change |")
        say("|---|---|---|---|---|---|---|")
        for name in names:
            pairs = []
            for mine, theirs in ((early, other_early), (last, other_values[-50:])):
                a, b = median(v[name] for v in theirs), median(v[name] for v in mine)
                pairs.append(f"{a:.2f} | {b:.2f} | {100 * (b / a - 1):+.1f}%" if a else f"{a:.2f} | {b:.2f} | -")
            say(f"| {name} | " + " | ".join(pairs) + " |")
        say("")

    if args.runs:
        baseline = json.loads(Path(args.runs[0]).read_text())
        profiled = json.loads(Path(args.runs[1]).read_text())
        total = {name: sum(v[name] for v in values) / 1e3 for name in names}
        own = sum(float(row["profile_ms"]) for row in blocks) / 1e3
        say("### Baseline (no profile) against the profiled replay")
        say("")
        say(f"- baseline verify-blocks wall: {baseline['wall_s']:.1f} s; profiled wall: {profiled['wall_s']:.1f} s, "
            f"of which the profile's own steps {own:.1f} s, leaving {profiled['wall_s'] - own:.1f} s")
        say(f"- profiled sums over {len(blocks)} blocks: execute {total['execute']:.1f} s, state root "
            f"{total['state_root']:.1f} s, execute + state root {total['execute'] + total['state_root']:.1f} s, "
            f"whole loop body {total['loop']:.1f} s")
        say(f"- baseline wall minus the profiled loop body (store reads and checks outside the loop): "
            f"{baseline['wall_s'] - total['loop']:.1f} s")
        same = all(baseline["report"].get(k) == profiled["report"].get(k)
                   for k in ("verified", "block_count", "tip_hash", "state_root"))
        say(f"- reports identical: {same}")
    print("\n".join(out))


if __name__ == "__main__":
    main()
