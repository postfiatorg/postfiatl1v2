"""Count observed payment kinds in the published archive replay without inferring eligibility."""
import csv
import subprocess
from collections import Counter
from io import StringIO
from run import HERE, REV


def main():
    text = subprocess.check_output(
        ["git", "show", REV + ":benchmarks/ledger-engine/blocks.csv"],
        cwd=HERE.parents[1], text=True)
    rows = list(csv.DictReader(StringIO(text)))
    if [int(r["height"]) for r in rows] != list(range(1, 2260)):
        raise ValueError("unexpected block range")
    for sample in (rows, rows[-1000:]):
        kinds = [r["kinds"].split("|") for r in sample]
        counts = [k.count("issued_payment") for k in kinds]
        changed = Counter(row["changed_fields"] for row, c in zip(sample, counts) if c)
        print(f'heights {sample[0]["height"]}-{sample[-1]["height"]}   '
              f'{sum(counts)} issued payments in {sum(c > 0 for c in counts)}/{len(sample)} blocks')
        print(dict(changed))
        print("with route changes:", [row["height"] for row, c in zip(sample, counts)
                                      if c and "pftl_uniswap_routes" in row["changed_fields"].split("|")])


if __name__ == "__main__":
    main()
