"""Print paired control/rerun timing tables from the individual blocks."""
import csv
from decimal import Decimal
from pathlib import Path
from statistics import median

ROOT = Path(__file__).resolve().parent
CONFIGS = {
    "main": (11_000, 110_000, 1_100_000, 11_000_000),
    "retain-1024-warm": (11_000_000,),
    "retain-1024-cold": (11_000_000,),
    "sha-384": (11_000, 110_000, 1_100_000),
    "in-place": (11_000, 110_000, 1_100_000),
}
PHASES = ("read_ms", "values_ms", "tree_ms", "prune_ms", "commit_ms")


def groups(path, stages):
    with path.open() as stream:
        reader = csv.DictReader(stream, delimiter="\t")
        for stage in stages:
            for updates in (10, 100, 1_000):
                rows = []
                for block in range(30):
                    row = next(reader)
                    assert int(row["block"]) == block and int(row["touched"]) == updates
                    rows.append(row)
                yield stage, updates, rows
        assert next(reader, None) is None, f"unexpected trailing samples in {path}"


def metrics(rows):
    blocks = [sum(Decimal(row[col]) for col in PHASES) for row in rows]
    prunes = [Decimal(row["prune_after_ms"]) for row in rows]
    return {
        "block": median(blocks),
        "worst": max(blocks),
        "prune": median(prunes),
        "paired": median(block + prune for block, prune in zip(blocks, prunes)),
    }


def print_comparison():
    print("| Configuration | Stage | Updates | Block median, old / new | Worst, old / new "
          "| Prune median, old / new | Paired block + prune, old / new | New read to durable |")
    print("|---|---:|---:|---:|---:|---:|---:|---:|")
    for config, stages in CONFIGS.items():
        old = groups(ROOT / config / "blocks.tsv", stages)
        new = groups(ROOT / "validated" / config / "blocks.tsv", stages)
        for (stage, updates, before), (stage2, updates2, after) in zip(old, new, strict=True):
            assert (stage, updates) == (stage2, updates2)
            for first, second in zip(before, after, strict=True):
                for key in ("entries", "touched", "block", "nodes_written",
                            "nodes_pruned", "prune_after_nodes"):
                    assert first[key] == second[key], (config, stage, updates, key)
            a, b = metrics(before), metrics(after)
            pairs = " | ".join(f'{a[key]:,.2f} / {b[key]:,.2f}' for key in a)
            elapsed = median(Decimal(row["read_to_durable_ms"]) for row in after)
            print(f"| {config} | {stage:,} | {updates:,} | {pairs} | {elapsed:,.2f} |")


if __name__ == "__main__":
    print_comparison()
