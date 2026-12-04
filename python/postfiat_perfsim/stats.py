"""Percentiles, summaries and the long-run check. Standard library only.

Percentiles are by the nearest-rank method, the one method
network-benchmark-v1 Section 9.1 fixes.
"""

from __future__ import annotations

import math
from typing import Any, Sequence


def nearest_rank(values: Sequence[float], pct: float) -> float | None:
    """The smallest value with at least `pct` percent of the values at or below it."""

    if not values:
        return None
    if not 0 < pct <= 100:
        raise ValueError("pct must be in (0, 100]")
    ordered = sorted(values)
    rank = max(1, math.ceil(pct / 100.0 * len(ordered)))
    return ordered[rank - 1]


def summarize(values: Sequence[float], *, digits: int = 3) -> dict[str, Any]:
    """count, min, median, p95, p99, max and mean; None for each when empty."""

    if not values:
        return {"count": 0, "min": None, "median": None, "p95": None, "p99": None,
                "max": None, "mean": None}

    def rounded(value: float) -> float:
        return round(float(value), digits)

    return {
        "count": len(values),
        "min": rounded(min(values)),
        "median": rounded(nearest_rank(values, 50)),
        "p95": rounded(nearest_rank(values, 95)),
        "p99": rounded(nearest_rank(values, 99)),
        "max": rounded(max(values)),
        "mean": rounded(sum(values) / len(values)),
    }


def linear_slope(xs: Sequence[float], ys: Sequence[float]) -> float | None:
    """Least-squares slope of ys over xs; None with fewer than two distinct xs."""

    if len(xs) != len(ys):
        raise ValueError("xs and ys differ in length")
    count = len(xs)
    if count < 2:
        return None
    mean_x = sum(xs) / count
    mean_y = sum(ys) / count
    spread = sum((x - mean_x) ** 2 for x in xs)
    if spread == 0:
        return None
    return sum((x - mean_x) * (y - mean_y) for x, y in zip(xs, ys)) / spread


def long_run_check(heights: Sequence[int], block_ms: Sequence[float], *, min_blocks: int = 200,
                   max_rise_pct: float = 20.0) -> dict[str, Any]:
    """Does the per-block time rise over a long run of blocks?

    Compares the median of the last quarter of the blocks with the median of
    the first quarter. The verdict is `rises` when the last quarter is more
    than `max_rise_pct` percent above the first, `holds` otherwise, and
    `too_few_blocks` under `min_blocks`. The least-squares slope is reported
    beside it, per block and as percent of the first-quarter median per 100
    blocks; it does not decide the verdict, because one slow block moves it.
    """

    if len(heights) != len(block_ms):
        raise ValueError("heights and block_ms differ in length")
    count = len(block_ms)
    out: dict[str, Any] = {
        "blocks": count,
        "min_blocks": min_blocks,
        "max_rise_pct": max_rise_pct,
        "first_height": heights[0] if count else None,
        "last_height": heights[-1] if count else None,
        "first_quarter_median_ms": None,
        "last_quarter_median_ms": None,
        "rise_pct": None,
        "slope_ms_per_block": None,
        "slope_pct_per_100_blocks": None,
        "deciles_median_ms": [],
        "verdict": "too_few_blocks",
    }
    if count < 8:
        return out
    quarter = count // 4
    first = nearest_rank(block_ms[:quarter], 50)
    last = nearest_rank(block_ms[-quarter:], 50)
    out["first_quarter_median_ms"] = round(first, 3)
    out["last_quarter_median_ms"] = round(last, 3)
    out["rise_pct"] = round((last - first) / first * 100.0, 2) if first else None
    slope = linear_slope(list(heights), list(block_ms))
    if slope is not None:
        out["slope_ms_per_block"] = round(slope, 5)
        if first:
            out["slope_pct_per_100_blocks"] = round(slope * 100.0 / first * 100.0, 3)
    tenth = max(1, count // 10)
    out["deciles_median_ms"] = [
        round(nearest_rank(block_ms[i:i + tenth], 50), 3)
        for i in range(0, tenth * 10, tenth) if block_ms[i:i + tenth]
    ]
    if count < min_blocks:
        return out
    out["verdict"] = "rises" if (out["rise_pct"] is not None and out["rise_pct"] > max_rise_pct) else "holds"
    return out
