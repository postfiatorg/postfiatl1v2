#!/usr/bin/env python3
"""Read-only post-roll check. B24 and BMNRC use the same issuer release gate."""

from pathlib import Path
import re
import shlex
import subprocess
import sys

import nav_issuer as nav
import release_pin as pin

JOBS = ("B24 b24-tee-nav-daily.service", "BMNRC bmnrc-nav.service")


def repair(found):
    """Use the operator's staged evidence, never guess a release number or hash."""
    matches = []
    for directory in nav.BASE.parent.glob("pq-testnet-1-r*/evidence"):
        if not re.fullmatch(r"pq-testnet-1-r[1-9][0-9]*", directory.parent.name):
            continue
        try:
            source = (directory / "source-revision").read_text().strip()
            digest = (directory / "binary.sha256").read_text().split()[0]
        except (OSError, IndexError):
            continue
        if (re.fullmatch("[a-f0-9]{40}", source) and pin.same(source, found["revision"])
                and re.fullmatch("[a-f0-9]{64}", digest) and digest == found["node_sha256"]):
            matches.append((directory.parent.name, source, digest))
    if len(matches) != 1:
        return "Verify staged source-revision and binary.sha256 for this fleet before building."
    repo = nav.WORK / "rehearsal-repo"
    root = Path(repo.read_text().strip()) if repo.is_file() else pin.HERE.parents[1]
    location = nav.WORK / "capture-root"
    if not location.is_file():
        return "Configure the private capture-root build directory first."
    scratch = Path(location.read_text().strip()) / "rehearsal"
    tool = root / "ops/b24-live/rehearsal_tool.sh"
    return shlex.join(["env", f"B23_BUILD_ROOT={scratch}", str(tool), *matches[0]])


def main():
    print("PFUSDC pq1-sol-reserve.service: no validator release pin")
    try:
        statuses = nav.fleet_statuses()
        found = pin.fleet(dict(zip(pin.VALIDATORS, statuses, strict=True)))
    except (OSError, RuntimeError, ValueError, KeyError, TypeError) as exc:
        print(f"Cannot verify {', '.join(JOBS)}. Check the six RPCs and rollout: {exc}")
        return 2
    print("Six validators:", found["revision"], found["node_sha256"])
    try:
        chosen = nav.pinned_release(found)
    except (OSError, RuntimeError, ValueError, subprocess.SubprocessError) as exc:
        print(f"Shared release check failed: {exc}")
        fix = repair(found)
        for job in JOBS:
            print(f"FAIL {job}\n  {fix}")
        print(f"Build once. Review and add or replace the printed row in {pin.KNOWN}, then rerun.")
        return 1
    for job in JOBS:
        print(f"OK {job} {chosen['name']} tool {chosen['tool_sha256']}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
