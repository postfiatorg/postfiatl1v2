"""What the probe saw of FastPay: each validator's vote and apply time as the proxy
saw it, and the sizes on the wire.

The proxy's probe (`probe.cjs`) writes one line for every request the proxy sent to
a validator. The client's probe writes one line for every write to the proxy. This
module joins them to the benchmark's samples and trace. Nothing here holds an
address, a key or any request text.
"""

from __future__ import annotations

import calendar
import json
import re
import time
from pathlib import Path

from .series import nearest_rank, read_lines, write_lines

VOTE, APPLY = "owned_sign_v3", "owned_apply_v3"
# The probe's clock is the proxy's and a sample's is the client's: allow them to differ by this.
SKEW_MS = 500
ADDRESS = re.compile(r"\b\d{1,3}(?:\.\d{1,3}){3}(?::\d{1,5})?\b")


def scrub(text, secrets=()):
    """Log text with every IPv4 address, and each given secret, replaced."""
    for secret in secrets:
        if secret:
            text = text.replace(secret, "<removed>")
    return ADDRESS.sub("<address>", text)


def epoch_ms(stamp):
    """Milliseconds since 1970 of the benchmark's `measured_at`."""
    whole, _, fraction = stamp.rstrip("Z").partition(".")
    return calendar.timegm(time.strptime(whole, "%Y-%m-%dT%H:%M:%S")) * 1000 + int((fraction or "0")[:3].ljust(3, "0"))


def spread(values):
    values = [value for value in values if value is not None]
    if not values:
        return None
    return {"samples": len(values), "min": min(values), "p50": nearest_rank(values, 50), "max": max(values)}


def per_validator(samples, probe):
    """One row for each confirmed FastPay payment: every validator's vote and apply time
    as the proxy saw it, in ms from the proxy's send to that validator's reply line."""
    fast = [row for row in samples if row.get("step") == "fast-payment" and row.get("accepted")
            and row.get("wait_ms") is not None]
    rows = []
    for index, sample in enumerate(fast):
        start = epoch_ms(sample["measured_at"]) - SKEW_MS
        end = epoch_ms(sample["measured_at"]) + sample["wait_ms"] + SKEW_MS
        seen = {VOTE: {}, APPLY: {}}
        sizes = {VOTE: [], APPLY: []}
        fresh = {VOTE: 0, APPLY: 0}
        for line in probe:
            if line.get("m") in seen and start <= line.get("t", 0) <= end and line["v"] not in seen[line["m"]]:
                seen[line["m"]][line["v"]] = line["ms"]
                sizes[line["m"]].append((line["out"], line["in"]))
                fresh[line["m"]] += 1 if line.get("new") else 0
        rows.append({"payment": index + 1, "id": sample.get("id"), "wait_ms": sample["wait_ms"],
                     "clocks_ms": sample.get("clocks_ms"), "substeps_ms": sample.get("substeps_ms"),
                     "vote_ms": seen[VOTE], "apply_ms": seen[APPLY],
                     "vote_request_bytes": spread([out for out, _ in sizes[VOTE]]),
                     "vote_reply_bytes": spread([back for _, back in sizes[VOTE]]),
                     "apply_request_bytes": spread([out for out, _ in sizes[APPLY]]),
                     "apply_reply_bytes": spread([back for _, back in sizes[APPLY]]),
                     "new_connections": fresh})
    return rows


def by_region(rows, regions):
    """Median over the payments of each validator's time, then the median over a region's
    validators. `regions` maps a validator to its region."""
    table = {}
    for field in ("vote_ms", "apply_ms"):
        times = {}
        for row in rows:
            for validator, value in row[field].items():
                times.setdefault(validator, []).append(value)
        grouped = {}
        for validator, values in times.items():
            grouped.setdefault(regions.get(validator, "unknown"), []).append(nearest_rank(values, 50))
        for region, medians in grouped.items():
            table.setdefault(region, {})[field] = nearest_rank(medians, 50)
            table[region]["validators"] = max(table[region].get("validators", 0), len(medians))
    return table


def uploads(trace, writes):
    """Bytes the client wrote to the proxy for each FastPay payment: its vote requests and
    its certificate. `trace` is the benchmark's trace, `writes` the client probe's lines;
    both use the benchmark process's own clock."""
    totals, first_vote, apply_rows = [], None, []

    def close():
        if first_vote is not None and apply_rows:
            end = max(row["end_ms"] for row in apply_rows)
            totals.append(sum(line["n"] for line in writes if first_vote - 1 <= line["t"] <= end))
    for row in sorted(trace, key=lambda row: row.get("start_ms", 0)):
        if row.get("method") == VOTE:
            if apply_rows:  # the votes of the next payment
                close()
                first_vote, apply_rows = None, []
            if first_vote is None:
                first_vote = row["start_ms"]
        elif row.get("method") == APPLY and first_vote is not None and "end_ms" in row:
            apply_rows.append(row)
    close()
    return totals


def write(result, names, regions, log=None):
    """Write, for each payments series in a result folder, `fastpay-validators.jsonl`, and
    for the folder `fastpay-regions.json` and `sizes.json`. Returns the sizes."""
    result = Path(result)
    probe = read_lines(result / "proxy-logs" / "probe.jsonl")
    table, vote_out, vote_in, apply_out, apply_in, uploaded = {}, [], [], [], [], {}
    for name in names:
        folder = result / name
        if not (folder / "samples.jsonl").exists():
            continue
        rows = per_validator(read_lines(folder / "samples.jsonl"), probe)
        write_lines(folder / "fastpay-validators.jsonl", rows)
        table[name] = by_region(rows, regions)
        sent = []
        for trace in sorted(folder.glob("trace*.jsonl")):
            probe_file = folder / trace.name.replace("trace", "upload", 1)
            sent += uploads(read_lines(trace), read_lines(probe_file))
        uploaded[name] = spread(sent)
    for line in probe:
        if line.get("m") == VOTE:
            vote_out.append(line["out"])
            vote_in.append(line["in"])
        elif line.get("m") == APPLY:
            apply_out.append(line["out"])
            apply_in.append(line["in"])
    sizes = {
        "note": "Bytes of application data in one request line and one reply line between the proxy "
                "and a validator, and written by the client to the proxy for one FastPay payment "
                "(its vote requests and its certificate, as WebSocket frames). TCP, WireGuard and SSH "
                "overheads are not included.",
        "owned_sign_v3": {"request_bytes": spread(vote_out), "reply_bytes": spread(vote_in)},
        "owned_apply_v3": {"request_bytes": spread(apply_out), "reply_bytes": spread(apply_in)},
        "client_upload_bytes_per_fastpay_payment": uploaded,
    }
    (result / "fastpay-regions.json").write_text(json.dumps(table, indent=2) + "\n")
    (result / "sizes.json").write_text(json.dumps(sizes, indent=2) + "\n")
    return sizes
