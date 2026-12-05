"""The phases of the proposer's round, window by window, read from a run folder.

Check C6 tests the time to make a block as one number. When that number moves through a long run, the
round's phases say which part moved: in two 1,800-block diagnostics of 5 December the whole round rose
by a sixth, and one phase of it, the outbox resume, went from about 55 ms to about 150 ms at block
1,200 while the others stayed. This reads them; it judges nothing.
"""
from __future__ import annotations

import json
import statistics
from pathlib import Path
from typing import Any

SCHEMA_PHASES = "postfiat-performance-simulator-round-phases-v1"


def phase_windows(run_folder: Path | str, blocks: int = 200, *, first_height: int | None = None,
                  last_height: int | None = None) -> dict[str, Any]:
    """Every window of `blocks` rounds, from the first round on: the median of `round_ms` and of each
    phase of `round_timings_ms`. Rounds outside [`first_height`, `last_height`] are left out first,
    so that the windows of two runs of one chain can be put side by side."""
    folder = Path(run_folder)
    rows = []
    for path in sorted((folder / "validators").glob("*/loop-events.jsonl")):
        with path.open() as handle:
            for line in handle:
                if '"round_ms"' not in line:
                    continue
                try:
                    event = json.loads(line)
                except ValueError:
                    continue
                height, timings = event.get("height"), event.get("round_timings_ms")
                if not isinstance(height, int) or not isinstance(timings, dict) or not is_number(event.get("round_ms")):
                    continue
                if (first_height is not None and height < first_height) or (last_height is not None and height > last_height):
                    continue
                rows.append((height, event["round_ms"], timings))
    rows.sort()
    phases = sorted({phase for _, _, timings in rows for phase, value in timings.items() if is_number(value)})
    windows = []
    for low in range(0, len(rows) - blocks + 1, blocks):
        chunk = rows[low:low + blocks]
        medians = {"round_ms": statistics.median(row[1] for row in chunk)}
        for phase in phases:
            medians[phase] = statistics.median(row[2][phase] for row in chunk)
        windows.append({"from_height": chunk[0][0], "to_height": chunk[-1][0], "rounds": len(chunk),
                        "median_ms": medians})
    return {"schema": SCHEMA_PHASES, "blocks": blocks, "first_height": first_height, "last_height": last_height,
            "rounds": len(rows), "phases": phases, "windows": windows}


def is_number(value: Any) -> bool:
    return isinstance(value, (int, float)) and not isinstance(value, bool)


def render_phase_windows(table: dict[str, Any]) -> str:
    names = ["round_ms"] + table["phases"]
    head = f"{table['rounds']} rounds, windows of {table['blocks']}; medians in ms"
    lines = [head, "heights".ljust(13) + " ".join(name.replace("_ms", "").rjust(max(9, len(name) - 3)) for name in names)]
    for window in table["windows"]:
        span = f"{window['from_height']}-{window['to_height']}"
        lines.append(span.ljust(13) + " ".join(f"{window['median_ms'][name]:.1f}".rjust(max(9, len(name) - 3)) for name in names))
    return "\n".join(lines)
