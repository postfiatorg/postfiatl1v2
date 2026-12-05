"""Join each block to its untimed counters and check cohort coverage and historical roots."""
import csv
from pathlib import Path
import sys

source, dest = map(Path, sys.argv[1:])
historical = Path(__file__).resolve().parents[1] / "results"
dest.mkdir(exist_ok=True, parents=True)

def rows(path):
    with path.open() as f:
        return list(csv.DictReader(f, delimiter="\t"))

tree_columns = (historical / "trees.tsv").open().readline().strip().split("\t")
extra = ["changes", "unique_keys", "tagged_bytes_read", "os_write_bytes", "rss_kib"]
def read_blocks(block_file):
    with block_file.open() as f:
        records = list(csv.DictReader(f, tree_columns, delimiter="\t"))
    lines = block_file.with_suffix(".detail").read_text().splitlines()
    detail = [line.split("\t") for line in lines if line.startswith("io\t")]
    for r, (_, size, digest, mode, count, block, unique, tag_bytes, written, rss) in zip(records, detail, strict=True):
        assert (size, digest, mode, block) == tuple(r[k] for k in ("entries", "digest_bytes", "mode", "block"))
        assert r["shape"] == "Binary" and int(written) > 0 and int(rss) > 0
        assert 0 < int(unique) <= int(count)
        if count != "1000":
            assert unique == count
        reads = int(r["physical_read_bytes"])
        assert (mode == "cold" and reads > 0) or (mode == "warm" and reads == 0)
        r.update(zip(extra, [count, unique, tag_bytes, written, rss]))
    setup = [line for line in lines if line.startswith(("ready ", "resident "))]
    return records, setup

def save_blocks(path, records):
    with path.open("w") as f:
        w = csv.DictWriter(f, tree_columns + extra, delimiter="\t", lineterminator="\n")
        w.writeheader()
        w.writerows(records)

all_rows = []
setup = []
for block_file in sorted(source.glob("*.blocks")):
    records, groups = read_blocks(block_file)
    all_rows.extend(records)
    setup.extend(groups)

def cohort(rs, size, digest, mode, changes="1000"):
    return [r for r in rs if (r["entries"], r["digest_bytes"], r["mode"], r.get("changes", "1000"), r["shape"])
            == (size, digest, mode, changes, "Binary")]

def roots(rs):
    return [r["root"] for r in rs]

prior = rows(historical / "trees.tsv")
native = rows(historical / "profile-roots.tsv")
for size in ("1000000", "11000000", "21000000"):
    for digest in ("48", "32"):
        for mode in ("cold", "warm"):
            group = cohort(all_rows, size, digest, mode)
            assert [int(r["block"]) for r in group] == list(range(30))
            assert roots(group) == roots(cohort(all_rows, size, digest, "warm"))
            if size == "21000000":
                assert roots(group) == roots(cohort(prior, size, digest, mode))
            if size == "11000000" and digest == "48":
                assert roots(group) == roots(native)
for changes in ("4100", "10000"):
    cold = cohort(all_rows, "21000000", "48", "cold", changes)
    warm = cohort(all_rows, "21000000", "48", "warm", changes)
    assert len(cold) == len(warm) == 1 and roots(cold) == roots(warm)
assert len(all_rows) == 364
save_blocks(dest / "blocks.tsv", all_rows)
for path in sorted((source / "cap-results").glob("*.blocks")):
    records, _ = read_blocks(path)
    assert len(records) == 30
    assert [int(r["block"]) for r in records] == list(range(30))
    count = records[0]["changes"]
    assert records == cohort(records, "21000000", "48", "cold", count)
    initial_probe = cohort(all_rows, "21000000", "48", "cold", count)
    if initial_probe:
        assert records[0]["root"] == initial_probe[0]["root"]
    save_blocks(dest / f"cap-{count}.tsv", records)
(dest / "setup.txt").write_text("\n".join(setup) + "\n")
sync = rows(source / "sync.tsv")
for size in (4096, 16384, 1500000, 7000000):
    for mode in ("fsync", "fdatasync", "O_DSYNC", "buffered"):
        assert sorted(int(r["sample"]) for r in sync if int(r["bytes"]) == size and r["mode"] == mode) == list(range(30))
assert len(sync) == 480
(dest / "sync.tsv").write_bytes((source / "sync.tsv").read_bytes())
