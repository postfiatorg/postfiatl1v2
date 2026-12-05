"""Percentiles, summaries and the long-run check. Standard library only.

Percentiles are by the nearest-rank method, the one method
network-benchmark-v1 Section 9.1 fixes.
"""

from __future__ import annotations

import math
from typing import Any, Sequence

# A percentile of too few values is the largest value or close to it, and moves
# by tens of percent between two runs of the same code. Under these counts the
# percentile is not reported (None), and `too_few_for` names it.
P95_MIN_COUNT = 40
P99_MIN_COUNT = 200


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
    """count, min, the two quartiles, median, p95, p99, max and mean. None for
    each when empty; p95 is None under 40 values and p99 under 200."""

    empty = {"count": 0, "min": None, "q1": None, "median": None, "q3": None, "p95": None,
             "p99": None, "max": None, "mean": None, "too_few_for": []}
    if not values:
        return empty

    def rounded(value: float) -> float:
        return round(float(value), digits)

    count = len(values)
    too_few = [name for name, need in (("p95", P95_MIN_COUNT), ("p99", P99_MIN_COUNT))
               if count < need]
    return {
        "count": count,
        "min": rounded(min(values)),
        "q1": rounded(nearest_rank(values, 25)),
        "median": rounded(nearest_rank(values, 50)),
        "q3": rounded(nearest_rank(values, 75)),
        "p95": None if "p95" in too_few else rounded(nearest_rank(values, 95)),
        "p99": None if "p99" in too_few else rounded(nearest_rank(values, 99)),
        "max": rounded(max(values)),
        "mean": rounded(sum(values) / count),
        "too_few_for": too_few,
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


def bucket_medians(xs: Sequence[float], ys: Sequence[float], buckets: int = 60
                   ) -> tuple[list[float], list[float]]:
    """At most `buckets` points: the middle x and the median y of each run of values."""

    size = max(1, math.ceil(len(ys) / buckets))
    out_x, out_y = [], []
    for start in range(0, len(ys), size):
        chunk_x, chunk_y = xs[start:start + size], ys[start:start + size]
        out_x.append(chunk_x[len(chunk_x) // 2])
        out_y.append(nearest_rank(chunk_y, 50))
    return out_x, out_y


def theil_sen_slope(xs: Sequence[float], ys: Sequence[float]) -> float | None:
    """The median of the slopes between every pair of points: a slope that one
    slow block cannot move."""

    slopes = [(ys[j] - ys[i]) / (xs[j] - xs[i])
              for i in range(len(xs)) for j in range(i + 1, len(xs)) if xs[j] != xs[i]]
    return nearest_rank(slopes, 50) if slopes else None


def mann_kendall_rising_p(ys: Sequence[float]) -> float | None:
    """One-sided p-value of the Mann-Kendall trend test for a rising series
    (normal approximation, no tie correction). Small means: it rises."""

    count = len(ys)
    if count < 8:
        return None
    score = 0
    for i in range(count):
        for j in range(i + 1, count):
            score += (ys[j] > ys[i]) - (ys[j] < ys[i])
    variance = count * (count - 1) * (2 * count + 5) / 18.0
    if score > 0:
        z = (score - 1) / math.sqrt(variance)
    elif score < 0:
        z = (score + 1) / math.sqrt(variance)
    else:
        z = 0.0
    return 0.5 * math.erfc(z / math.sqrt(2.0))


def long_run_check(heights: Sequence[int], block_ms: Sequence[float], *, min_blocks: int = 200,
                   max_rise_pct: float = 20.0, max_rise_pct_per_1000_blocks: float = 20.0,
                   trend_p: float = 0.01) -> dict[str, Any]:
    """Does a per-block time rise over a long run of blocks?

    Two tests; either one says `rises`:

    - **The step.** The median of the last quarter of the blocks is more than
      `max_rise_pct` percent above the median of the first quarter.
    - **The trend.** The series is split into at most 60 runs of blocks and the
      median of each is taken. The Mann-Kendall test finds a rising trend
      (p below `trend_p`), and the Theil-Sen slope, carried over 1,000 blocks,
      is more than `max_rise_pct_per_1000_blocks` percent of the first-quarter
      median. This limit is a rate, so it means the same for 300 blocks and
      for 3,000: a slow steady rise that stays under the step limit only
      because the run is short is still caught.

    Under `min_blocks` the verdict is `too_few_blocks`.
    """

    if len(heights) != len(block_ms):
        raise ValueError("heights and block_ms differ in length")
    count = len(block_ms)
    out: dict[str, Any] = {
        "blocks": count,
        "min_blocks": min_blocks,
        "max_rise_pct": max_rise_pct,
        "max_rise_pct_per_1000_blocks": max_rise_pct_per_1000_blocks,
        "trend_p_limit": trend_p,
        "first_height": heights[0] if count else None,
        "last_height": heights[-1] if count else None,
        "first_quarter_median_ms": None,
        "last_quarter_median_ms": None,
        "rise_pct": None,
        "trend_ms_per_block": None,
        "trend_pct_per_1000_blocks": None,
        "trend_p": None,
        "least_squares_ms_per_block": None,
        "deciles_median_ms": [],
        "rises_by": [],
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
    least = linear_slope(list(heights), list(block_ms))
    out["least_squares_ms_per_block"] = None if least is None else round(least, 5)
    bucket_x, bucket_y = bucket_medians(list(heights), list(block_ms))
    trend = theil_sen_slope(bucket_x, bucket_y)
    p_value = mann_kendall_rising_p(bucket_y)
    if trend is not None:
        out["trend_ms_per_block"] = round(trend, 5)
        if first:
            out["trend_pct_per_1000_blocks"] = round(trend * 1000.0 / first * 100.0, 2)
    out["trend_p"] = None if p_value is None else round(p_value, 6)
    tenth = max(1, count // 10)
    out["deciles_median_ms"] = [
        round(nearest_rank(block_ms[i:i + tenth], 50), 3)
        for i in range(0, tenth * 10, tenth) if block_ms[i:i + tenth]
    ]
    if count < min_blocks:
        return out
    if out["rise_pct"] is not None and out["rise_pct"] > max_rise_pct:
        out["rises_by"].append("step")
    if (p_value is not None and p_value < trend_p
            and out["trend_pct_per_1000_blocks"] is not None
            and out["trend_pct_per_1000_blocks"] > max_rise_pct_per_1000_blocks):
        out["rises_by"].append("trend")
    out["verdict"] = "rises" if out["rises_by"] else "holds"
    return out


def relative_spread_pct(values: Sequence[float]) -> float | None:
    """How far repeated runs of one number lie apart: (max - min) / median, in percent."""

    if len(values) < 2:
        return None
    middle = nearest_rank(values, 50)
    if not middle:
        return None
    return round((max(values) - min(values)) / abs(middle) * 100.0, 2)
