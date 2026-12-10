"""Write the per-height table only after both complete archived histories agree."""

import argparse
import csv
from pathlib import Path


def read_samples(log):
    timings, roots, reversed_roots = {}, {}, {}
    tips = []
    orders = {}
    for line in log.splitlines():
        prefix, _, data = line.partition(" ")
        if prefix == "LEDGER_ARCHIVE_TIP":
            tips.append(data.split())
            continue
        if prefix not in ("LEDGER_PHASE_US", "LEDGER_ROOT", "LEDGER_REVERSE", "LEDGER_ORDER"):
            continue
        height, *fields = data.split(",")
        if prefix == "LEDGER_PHASE_US":
            dest, sample = timings, tuple(map(int, fields))
            if len(sample) != 10 or min(sample) < 0:
                raise ValueError(f"invalid timing at {height}")
        elif prefix == "LEDGER_ROOT":
            effects, root = fields
            dest, sample = roots, (int(effects), root)
        elif prefix == "LEDGER_ORDER":
            (changed,) = fields
            if changed not in ("0","1"):
                raise ValueError(f"invalid order flag at {height}")
            dest, sample = orders, int(changed)
        else:
            (root,) = fields
            dest, sample = reversed_roots, root
        height = int(height)
        if height in dest:
            raise ValueError(f"duplicate {prefix} at {height}")
        dest[height] = sample
    heights = set(range(1, 2260))
    if any(set(series) != heights for series in (timings, roots, reversed_roots)):
        raise ValueError("incomplete archive histories")
    if len(tips) != 2 or tips[0] != tips[1] or tips[0][0] != "2259":
        raise ValueError("different or missing archive producer tip")
    if tips[0][2] != roots[2259][1] or "test result: ok. 1 passed;" not in log:
        raise ValueError("archive test or tip check failed")
    if set(orders) != {h for h, (effects, _) in roots.items() if effects > 1} or not any(orders.values()):
        raise ValueError("missing execution-order comparison or no changed application order")
    for h in sorted(heights):
        effects, root = roots[h]
        if root != reversed_roots[h] or len(bytes.fromhex(root)) != 48:
            raise ValueError(f"different or invalid post-block root at {h}")
    return ((h, *timings[h], *roots[h], reversed_roots[h], orders.get(h,0)) for h in sorted(heights))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("log", type=Path)
    parser.add_argument("csv", type=Path)
    args = parser.parse_args()
    samples = read_samples(args.log.read_text())
    with args.csv.open("w", newline="") as output:
        writer = csv.writer(output, lineterminator="\n")
        writer.writerow([
            "height", "net_writes", "projection_us", "interpreter_us", "paths_us",
            "old_values_us", "record_us", "tree_us", "append_us", "sync_us",
            "total_us", "fastpay_effects", "bare_root", "reversed_bare_root", "application_order_changed",
        ])
        writer.writerows(samples)


if __name__ == "__main__":
    main()
