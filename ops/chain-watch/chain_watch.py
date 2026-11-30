#!/usr/bin/env python3
"""Stall alarm, part 1: is every validator reachable and on the same block?

Reads `status` from each validator's own read service (the same read the wallet
proxy makes all day), so it never opens the validator's store. It exits non-zero
only when the state changes from good to bad, or stays bad for another hour, so
the unit's OnFailure alert fires once per problem and not once per check.

Part 2 (no block for two heartbeats) waits for the heartbeat block.
"""
import json
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from pft_wallet import ce22
from pft_wallet.config import load_config

STATE = Path.home() / ".local/state/postfiat-chain-watch/state.json"
BAD_CHECKS_BEFORE_ALERT = 2      # two checks in a row, so one slow read is not an alert
REPEAT_ALERT_SECONDS = 3600
RPC_BASE_PORT = 27650
PROBE = (
    "import json,socket,sys;p=int(sys.argv[1]);s=socket.create_connection(('127.0.0.1',p),5);"
    "s.sendall((json.dumps({'version':'postfiat-local-rpc-v1','id':'chain-watch','method':'status','params':{}})+'\\n').encode());"
    "s.settimeout(15);b=b''\n"
    "while not b.endswith(b'\\n'):\n"
    "    c=s.recv(65536)\n"
    "    if not c: break\n"
    "    b+=c\n"
    "r=json.loads(b).get('result',{});print(json.dumps({k:r.get(k) for k in ('block_height','block_tip_hash','state_root')}))"
)


def read_one(validator):
    name = f"validator-{validator.index}"
    try:
        out = subprocess.run(
            ["ssh", "-oBatchMode=yes", "-oConnectTimeout=10", validator.user_host,
             "python3", "-c", "'" + PROBE.replace("'", "'\"'\"'") + "'", str(RPC_BASE_PORT + validator.index)],
            capture_output=True, text=True, timeout=40)
        if out.returncode != 0:
            return name, None, (out.stderr.strip().splitlines() or ["no answer"])[-1][:160]
        return name, json.loads(out.stdout), None
    except Exception as error:  # timeout, bad JSON
        return name, None, str(error)[:160]


def main():
    validators = ce22.validators(load_config())
    with ThreadPoolExecutor(len(validators)) as pool:
        reads = list(pool.map(read_one, validators))
    down = [f"{name} ({error})" for name, status, error in reads if status is None]
    tips = {}
    for name, status, _ in reads:
        if status is not None:
            tips.setdefault((status["block_height"], status["block_tip_hash"]), []).append(name)
    problems = []
    if down:
        problems.append("not answering: " + "; ".join(down))
    if len(tips) > 1:
        problems.append("validators disagree: " + "; ".join(
            f"height {height} on {', '.join(names)}" for (height, _), names in sorted(tips.items(), key=lambda kv: str(kv[0]))))
    STATE.parent.mkdir(parents=True, exist_ok=True)
    try:
        state = json.loads(STATE.read_text())
    except Exception:
        state = {"bad_checks": 0, "last_alert": 0}
    now = time.time()
    height = max((key[0] for key in tips), default=None)
    if not problems:
        recovered = state.get("bad_checks", 0) >= BAD_CHECKS_BEFORE_ALERT
        STATE.write_text(json.dumps({"bad_checks": 0, "last_alert": 0, "height": height, "checked": now}))
        print(f"ok: {len(reads)} validators at height {height}" + (" (recovered)" if recovered else ""))
        return 0
    state["bad_checks"] = state.get("bad_checks", 0) + 1
    message = "Error: chain watch: " + " | ".join(problems)
    alert = state["bad_checks"] >= BAD_CHECKS_BEFORE_ALERT and now - state.get("last_alert", 0) >= REPEAT_ALERT_SECONDS
    if alert:
        state["last_alert"] = now
    state.update(height=height, checked=now, problems=problems)
    STATE.write_text(json.dumps(state))
    print(message)
    return 1 if alert else 0


if __name__ == "__main__":
    sys.exit(main())
