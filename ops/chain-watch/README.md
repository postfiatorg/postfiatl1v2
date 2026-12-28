# Chain watch (stall alarm)

Runs on the operator's machine every two minutes. It asks each validator's read
service for its status and checks three things:

1. Every validator answers.
2. Every validator reports the same block height and tip hash.
3. A new block arrives before two heartbeat intervals pass (default: 600 seconds
   for a 300-second heartbeat).

Unreachable or disagreeing validators raise the alarm after two bad checks in a
row (`--bad-checks`). A stalled chain has already missed two full heartbeats, so
it raises the alarm right away. The alarm goes out through the unit's
`OnFailure` handler when the script exits 1, once per problem and then at most
once an hour (`--repeat-alert-seconds`) while the problem lasts. A new kind of
problem (for example a stall while a validator is already down) raises its own
alarm without waiting for that hour.

## Pre-heartbeat chains

Chains without heartbeat blocks can stay at the same height while idle. Pass
`--heartbeat-seconds 0` or set `CHAIN_WATCH_HEARTBEAT_SECONDS=0` to disable the
stall-age check while keeping the reachability and tip-agreement checks active.

## Options

- `--heartbeat-seconds` (`CHAIN_WATCH_HEARTBEAT_SECONDS`): expected heartbeat
  interval in seconds (default `300`; `0` disables the stall-age check).
- `--stall-heartbeats` (`CHAIN_WATCH_STALL_HEARTBEATS`): missed heartbeat
  multiplier before alerting (default `2`).
- `--state-file` (`CHAIN_WATCH_STATE`): state file path (default
  `~/.local/state/postfiat-chain-watch/state.json`).
- `--bad-checks`: consecutive bad checks required for unreachable or disagreeing
  validators (default `2`).
- `--repeat-alert-seconds`: cooldown between repeat alerts (default `3600`).
- `--rpc-endpoints`: comma-separated `[name=]host:port` list to probe directly
  over TCP JSON-RPC without SSH or `pft_wallet`.
- `--json`: print a JSON summary instead of one-line text.

Exit codes: `0` when healthy, below `--bad-checks`, or inside the repeat-alert
cooldown; `1` when an alert fires; `2` on invalid arguments or config errors.

## Install

Copy `chain_watch.py` to `~/.local/share/postfiat-chain-watch/`, copy the two
unit files to `~/.config/systemd/user/`, then run:

```bash
systemctl --user enable --now postfiat-chain-watch.timer
```
