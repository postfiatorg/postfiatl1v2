#!/usr/bin/env bash
# Run from the standalone crate on the target filesystem. Use fresh scratch and output paths.
set -euo pipefail
scratch=${1:?scratch directory}
out=${2:?output directory}
mkdir "$scratch" "$out"
tree="${CARGO_TARGET_DIR:?}/release/tree"
python3 quiet/sync_probe.py "$scratch" > "$out/sync.tsv"
for entries in 1000000 11000000 21000000; do
    data="$scratch/$entries"
    mkdir "$data"
    RAYON_NUM_THREADS=24 "$tree" "$data" "$entries" checkpoint
    for digest in sha3 sha256; do
        counts=1000
        if [[ $entries == 21000000 && $digest == sha3 ]]; then
            counts=1000,4100,10000
        fi
        base="$out/$entries-$digest"
        RAYON_NUM_THREADS=4 taskset -c "${BENCH_CPUS:?}" "$tree" "$data" "$entries" \
            binary "$digest" cold,warm 30 "$counts" > "$base.blocks" 2> "$base.detail"
    done
done
# Confirm the largest passing single-block cap in a fresh process for 30 cold blocks.
mkdir "$out/cap-results"
RAYON_NUM_THREADS=4 taskset -c "$BENCH_CPUS" "$tree" "$scratch/21000000" 21000000 \
    binary sha3 cold 30 4100 > "$out/cap-results/cap.blocks" 2> "$out/cap-results/cap.detail"
