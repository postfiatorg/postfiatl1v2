#!/usr/bin/env python3
"""Chain watch: alert when a validator drops, tips diverge, or blocks stall.

Reads `status` from each validator's read service over SSH or direct TCP
JSON-RPC. Never opens the validator's store. Exits 1 only when an alert should
fire, so a systemd unit's OnFailure handler alerts once per problem and then
at most once per repeat window.
"""
import argparse
import json
import math
import os
import socket
import subprocess
import sys
import tempfile
import time
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

DEFAULT_STATE = Path.home() / ".local/state/postfiat-chain-watch/state.json"
DEFAULT_HEARTBEAT_SECONDS = 300.0
DEFAULT_STALL_HEARTBEATS = 2.0
DEFAULT_BAD_CHECKS = 2
DEFAULT_REPEAT_ALERT_SECONDS = 3600.0
RPC_BASE_PORT = 27650
RPC_CONNECT_TIMEOUT = 5.0
RPC_READ_TIMEOUT = 15.0
MAX_RPC_RESPONSE_BYTES = 1024 * 1024

RPC_STATUS_REQUEST = (
    json.dumps(
        {
            "version": "postfiat-local-rpc-v1",
            "id": "chain-watch",
            "method": "status",
            "params": {},
        }
    )
    + "\n"
).encode("utf-8")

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


def _is_int(value):
    return isinstance(value, int) and not isinstance(value, bool)


def _is_finite_number(value):
    return isinstance(value, (int, float)) and not isinstance(value, bool) and math.isfinite(value)


def _format_seconds(value):
    if float(value).is_integer():
        return f"{int(value)}s"
    return f"{value:.1f}s"


def _parse_status_dict(data):
    if not isinstance(data, dict):
        raise ValueError("status payload is not a JSON object")
    height = data.get("block_height")
    tip_hash = data.get("block_tip_hash")
    if not (_is_int(height) and height >= 0):
        raise ValueError("invalid block_height")
    if not (isinstance(tip_hash, str) and bool(tip_hash)):
        raise ValueError("invalid block_tip_hash")
    return {
        "block_height": height,
        "block_tip_hash": tip_hash,
        "state_root": data.get("state_root"),
    }


def _select_observed_height(up_heights, prev_height):
    if not up_heights:
        return None
    counts = Counter(up_heights)
    total = len(up_heights)
    for height, count in counts.items():
        if count * 2 > total:
            return height
    if prev_height is not None and prev_height in counts:
        return prev_height
    return max(counts)


def parse_rpc_endpoints(raw):
    """Parse comma-separated `[name=]host:port` endpoints."""
    if not raw or not raw.strip():
        raise ValueError("rpc endpoints must not be empty")
    endpoints = []
    for item in raw.split(","):
        token = item.strip()
        if not token:
            raise ValueError(f"empty endpoint in {raw!r}")
        if "=" in token:
            name, addr = token.split("=", 1)
            name = name.strip()
            addr = addr.strip()
            if not name:
                raise ValueError(f"empty endpoint name in {token!r}")
        else:
            addr = token
            name = addr
        if addr.startswith("["):
            closing = addr.find("]:")
            if closing == -1:
                raise ValueError(f"invalid IPv6 endpoint {token!r}")
            host = addr[1:closing]
            port_str = addr[closing + 2 :]
        else:
            if ":" not in addr:
                raise ValueError(f"missing port in endpoint {token!r}")
            host, port_str = addr.rsplit(":", 1)
            if ":" in host:
                raise ValueError(f"bracket IPv6 host in endpoint {token!r}")
        if not host or any(ch.isspace() for ch in host):
            raise ValueError(f"invalid host in endpoint {token!r}")
        if not (port_str.isascii() and port_str.isdigit()):
            raise ValueError(f"invalid port in endpoint {token!r}")
        port = int(port_str)
        if not (1 <= port <= 65535):
            raise ValueError(f"port out of range in endpoint {token!r}")
        endpoints.append((name, host, port))
    return endpoints


def read_rpc_endpoint(
    endpoint,
    *,
    connect_timeout=RPC_CONNECT_TIMEOUT,
    read_timeout=RPC_READ_TIMEOUT,
):
    """Read `status` directly over TCP JSON-RPC."""
    name, host, port = endpoint
    try:
        with socket.create_connection((host, port), connect_timeout) as sock:
            deadline = time.monotonic() + read_timeout
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                raise TimeoutError("RPC read timed out")
            sock.settimeout(remaining)
            sock.sendall(RPC_STATUS_REQUEST)
            buf = bytearray()
            while b"\n" not in buf:
                remaining = deadline - time.monotonic()
                if remaining <= 0:
                    raise TimeoutError("RPC read timed out")
                sock.settimeout(remaining)
                chunk = sock.recv(65536)
                if not chunk:
                    break
                buf.extend(chunk)
                if len(buf) > MAX_RPC_RESPONSE_BYTES:
                    raise ValueError("RPC response too large")
        line = bytes(buf).split(b"\n", 1)[0]
        if not line:
            raise ValueError("empty RPC response")
        payload = json.loads(line.decode("utf-8"))
        if not isinstance(payload, dict):
            raise ValueError("RPC response is not a JSON object")
        if payload.get("ok") is False or payload.get("error"):
            err = payload.get("error") or "ok=false"
            raise ValueError(f"rpc error: {err}")
        status = _parse_status_dict(payload.get("result"))
        return name, status, None
    except Exception as error:
        return name, None, str(error)[:160]


def read_one(validator):
    """Read `status` from a validator over SSH."""
    name = f"validator-{validator.index}"
    try:
        out = subprocess.run(
            [
                "ssh",
                "-oBatchMode=yes",
                "-oConnectTimeout=10",
                validator.user_host,
                "python3",
                "-c",
                "'" + PROBE.replace("'", "'\"'\"'") + "'",
                str(RPC_BASE_PORT + validator.index),
            ],
            capture_output=True,
            text=True,
            timeout=40,
        )
        if out.returncode != 0:
            return name, None, (out.stderr.strip().splitlines() or ["no answer"])[-1][:160]
        status = _parse_status_dict(json.loads(out.stdout))
        return name, status, None
    except Exception as error:  # timeout, bad JSON
        return name, None, str(error)[:160]


def load_state(path):
    """Load state JSON, returning an empty dict if missing or corrupt."""
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except Exception:
        return {}
    return data if isinstance(data, dict) else {}


def save_state(path, state):
    """Atomically write state JSON via a temp file in the same directory."""
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp_path = None
    try:
        with tempfile.NamedTemporaryFile(
            mode="w",
            encoding="utf-8",
            dir=path.parent,
            prefix=f".{path.name}.",
            suffix=".tmp",
            delete=False,
        ) as handle:
            tmp_path = Path(handle.name)
            json.dump(state, handle)
            handle.flush()
            os.fsync(handle.fileno())
        os.replace(tmp_path, path)
    except Exception:
        if tmp_path is not None:
            try:
                tmp_path.unlink(missing_ok=True)
            except OSError:
                pass
        raise


def evaluate_check(
    reads,
    prev_state,
    *,
    now,
    heartbeat_seconds=DEFAULT_HEARTBEAT_SECONDS,
    stall_heartbeats=DEFAULT_STALL_HEARTBEATS,
    bad_checks_before_alert=DEFAULT_BAD_CHECKS,
    repeat_alert_seconds=DEFAULT_REPEAT_ALERT_SECONDS,
):
    """Evaluate validator reads against previous state.

    Returns `(new_state, report, exit_code)`.
    """
    if not reads:
        raise ValueError("reads must not be empty")

    prev_state = prev_state if isinstance(prev_state, dict) else {}
    prev_height = prev_state.get("height")
    if not (_is_int(prev_height) and prev_height >= 0):
        prev_height = None
    prev_height_since = prev_state.get("height_since")
    if not _is_finite_number(prev_height_since):
        prev_height_since = None
    prev_bad_checks = prev_state.get("bad_checks", 0)
    if not _is_int(prev_bad_checks) or prev_bad_checks < 0:
        prev_bad_checks = 0
    prev_last_alert = prev_state.get("last_alert", 0)
    if not _is_finite_number(prev_last_alert) or prev_last_alert < 0:
        prev_last_alert = 0
    # Problem kinds named in an alert since the last healthy check. A state file
    # without the key (older versions) keeps the old rule: nothing new alerts
    # inside the cooldown.
    prev_alerted_kinds = prev_state.get("alerted_kinds")
    if isinstance(prev_alerted_kinds, list) and all(
        isinstance(kind, str) for kind in prev_alerted_kinds
    ):
        prev_alerted_kinds = set(prev_alerted_kinds)
    else:
        prev_alerted_kinds = None

    clamped_prev_height_since = (
        min(prev_height_since, now) if prev_height_since is not None else None
    )
    clamped_prev_last_alert = min(prev_last_alert, now) if prev_last_alert > 0 else 0

    down = [f"{name} ({error})" for name, status, error in reads if status is None]
    tips = {}
    up_heights = []
    for name, status, _ in reads:
        if status is not None:
            up_heights.append(status["block_height"])
            tips.setdefault((status["block_height"], status["block_tip_hash"]), []).append(name)

    observed_height = _select_observed_height(up_heights, prev_height)
    unanimous_reset = not down and len(tips) == 1

    if observed_height is None:
        tracked_height = prev_height
        height_since = clamped_prev_height_since
        stalled_seconds = None
    elif prev_height is None or clamped_prev_height_since is None:
        tracked_height = observed_height
        height_since = now
        stalled_seconds = 0.0
    elif observed_height > prev_height:
        tracked_height = observed_height
        height_since = now
        stalled_seconds = 0.0
    elif observed_height < prev_height:
        if unanimous_reset:
            tracked_height = observed_height
            height_since = now
            stalled_seconds = 0.0
        else:
            tracked_height = prev_height
            height_since = clamped_prev_height_since
            stalled_seconds = max(0.0, now - height_since)
    else:
        tracked_height = prev_height
        height_since = clamped_prev_height_since
        stalled_seconds = max(0.0, now - height_since)

    threshold = heartbeat_seconds * stall_heartbeats if heartbeat_seconds > 0 else None

    problems = []
    kinds = []
    if down:
        problems.append("not answering: " + "; ".join(down))
        kinds.append("not-answering")
    if len(tips) > 1:
        kinds.append("disagree")
        problems.append(
            "validators disagree: "
            + "; ".join(
                f"height {height} on {', '.join(names)}"
                for (height, _), names in sorted(tips.items(), key=lambda kv: str(kv[0]))
            )
        )

    stalled = (
        threshold is not None
        and observed_height is not None
        and stalled_seconds is not None
        and stalled_seconds >= threshold
    )
    if stalled:
        kinds.append("stall")
        problems.append(
            f"no new block for {_format_seconds(stalled_seconds)} "
            f"(stuck at height {tracked_height}, threshold {_format_seconds(threshold)})"
        )

    if not problems:
        recovered = prev_last_alert > 0
        bad_checks = 0
        last_alert = 0
        alert = False
        exit_code = 0
        new_state = {
            "bad_checks": 0,
            "last_alert": 0,
            "alerted_kinds": [],
            "kind_checks": {},
            "height": tracked_height,
            "height_since": height_since,
            "checked": now,
        }
        message = (
            f"ok: {len(reads)} validators at height {tracked_height}"
            + (" (recovered)" if recovered else "")
        )
    else:
        recovered = False
        bad_checks = prev_bad_checks + 1
        cooldown_elapsed = (
            clamped_prev_last_alert <= 0
            or (now - clamped_prev_last_alert) >= repeat_alert_seconds
        )
        should_alert = stalled or bad_checks >= bad_checks_before_alert
        # Consecutive checks per kind, so a new kind inside the cooldown meets
        # its own rule: a stall at once, not answering / disagree after
        # `bad_checks_before_alert` checks of that kind in a row.
        prev_kind_checks = prev_state.get("kind_checks")
        if not isinstance(prev_kind_checks, dict):
            prev_kind_checks = {}
        kind_checks = {}
        for kind in kinds:
            count = prev_kind_checks.get(kind, 0)
            kind_checks[kind] = (count if _is_int(count) and count > 0 else 0) + 1
        new_kind_due = prev_alerted_kinds is not None and any(
            kind not in prev_alerted_kinds
            and (stalled if kind == "stall" else kind_checks[kind] >= bad_checks_before_alert)
            for kind in kinds
        )
        # The cooldown limits repeats of kinds already alerted, not a new kind.
        alert = should_alert and (cooldown_elapsed or new_kind_due)
        last_alert = now if alert else clamped_prev_last_alert
        exit_code = 1 if alert else 0
        new_state = {
            "bad_checks": bad_checks,
            "last_alert": last_alert,
            "kind_checks": kind_checks,
            "height": tracked_height,
            "height_since": height_since,
            "checked": now,
            "problems": problems,
        }
        if alert:
            new_state["alerted_kinds"] = sorted((prev_alerted_kinds or set()) | set(kinds))
        elif prev_alerted_kinds is not None:
            new_state["alerted_kinds"] = sorted(prev_alerted_kinds)
        message = "Error: chain watch: " + " | ".join(problems)

    report = {
        "ok": not problems,
        "alert": alert,
        "recovered": recovered,
        "checked": now,
        "validators_total": len(reads),
        "validators_up": len(up_heights),
        "height": tracked_height,
        "height_since": height_since,
        "stalled_seconds": stalled_seconds,
        "stall_threshold_seconds": threshold,
        "bad_checks": bad_checks,
        "last_alert": last_alert,
        "problems": problems,
        "message": message,
    }
    return new_state, report, exit_code


def _env_float(environ, key, default, parser):
    raw = environ.get(key)
    if raw is None or raw == "":
        return default
    try:
        return float(raw)
    except ValueError:
        parser.error(f"invalid {key}={raw!r}: expected a number")


def parse_args(argv=None, environ=None):
    environ = os.environ if environ is None else environ
    parser = argparse.ArgumentParser(
        description="Alert when a validator drops, tips diverge, or blocks stall."
    )
    default_heartbeat = _env_float(
        environ, "CHAIN_WATCH_HEARTBEAT_SECONDS", DEFAULT_HEARTBEAT_SECONDS, parser
    )
    default_stall_heartbeats = _env_float(
        environ, "CHAIN_WATCH_STALL_HEARTBEATS", DEFAULT_STALL_HEARTBEATS, parser
    )
    env_state = environ.get("CHAIN_WATCH_STATE")
    default_state = str(DEFAULT_STATE) if (env_state is None or env_state == "") else env_state

    parser.add_argument(
        "--heartbeat-seconds",
        type=float,
        default=default_heartbeat,
        help="Expected heartbeat interval in seconds; 0 disables the stall check (default: 300).",
    )
    parser.add_argument(
        "--stall-heartbeats",
        type=float,
        default=default_stall_heartbeats,
        help="Missed heartbeat intervals before alerting (default: 2).",
    )
    parser.add_argument(
        "--state-file",
        type=str,
        default=default_state,
        help="Path to the chain watch state file.",
    )
    parser.add_argument(
        "--bad-checks",
        type=int,
        default=DEFAULT_BAD_CHECKS,
        help="Consecutive bad checks before alerting on unreachable or disagreeing validators (default: 2).",
    )
    parser.add_argument(
        "--repeat-alert-seconds",
        type=float,
        default=DEFAULT_REPEAT_ALERT_SECONDS,
        help="Minimum seconds between repeat alerts for an ongoing problem (default: 3600).",
    )
    parser.add_argument(
        "--rpc-endpoints",
        default=None,
        help="Comma-separated [name=]host:port list to probe directly over TCP JSON-RPC.",
    )
    parser.add_argument(
        "--json",
        action="store_true",
        help="Emit a JSON summary instead of one-line text.",
    )

    args = parser.parse_args(argv)

    if not math.isfinite(args.heartbeat_seconds) or args.heartbeat_seconds < 0:
        parser.error("--heartbeat-seconds must be finite and >= 0")
    if not math.isfinite(args.stall_heartbeats) or args.stall_heartbeats < 0:
        parser.error("--stall-heartbeats must be finite and >= 0")
    if args.heartbeat_seconds > 0 and args.stall_heartbeats <= 0:
        parser.error("--stall-heartbeats must be > 0 when --heartbeat-seconds > 0")
    if args.heartbeat_seconds > 0 and not math.isfinite(
        args.heartbeat_seconds * args.stall_heartbeats
    ):
        parser.error("--heartbeat-seconds * --stall-heartbeats must be finite")
    if args.bad_checks < 1:
        parser.error("--bad-checks must be >= 1")
    if not math.isfinite(args.repeat_alert_seconds) or args.repeat_alert_seconds < 0:
        parser.error("--repeat-alert-seconds must be finite and >= 0")
    if not args.state_file or not args.state_file.strip():
        parser.error("--state-file must not be empty")

    args.state_file = Path(args.state_file).expanduser()
    if args.rpc_endpoints is not None:
        try:
            args.parsed_rpc_endpoints = parse_rpc_endpoints(args.rpc_endpoints)
        except ValueError as error:
            parser.error(f"invalid --rpc-endpoints: {error}")
    else:
        args.parsed_rpc_endpoints = None

    return args


def _read_ce22_validators():
    from pft_wallet import ce22
    from pft_wallet.config import load_config

    validators = ce22.validators(load_config())
    if not validators:
        raise ValueError("no validators configured")
    with ThreadPoolExecutor(len(validators)) as pool:
        return list(pool.map(read_one, validators))


def main(argv=None, *, clock=None, environ=None):
    try:
        args = parse_args(argv, environ=environ)
    except SystemExit as exc:
        return int(exc.code) if isinstance(exc.code, int) else 2

    if args.parsed_rpc_endpoints is not None:
        with ThreadPoolExecutor(len(args.parsed_rpc_endpoints)) as pool:
            reads = list(pool.map(read_rpc_endpoint, args.parsed_rpc_endpoints))
    else:
        try:
            reads = _read_ce22_validators()
        except Exception as error:
            print(f"Error: chain watch config: {error}", file=sys.stderr)
            return 2

    prev_state = load_state(args.state_file)
    now = float(clock()) if clock is not None else time.time()
    new_state, report, exit_code = evaluate_check(
        reads,
        prev_state,
        now=now,
        heartbeat_seconds=args.heartbeat_seconds,
        stall_heartbeats=args.stall_heartbeats,
        bad_checks_before_alert=args.bad_checks,
        repeat_alert_seconds=args.repeat_alert_seconds,
    )
    try:
        save_state(args.state_file, new_state)
    except OSError as error:
        print(f"Error: chain watch state: {error}", file=sys.stderr)
        return 2

    if args.json:
        print(json.dumps(report))
    else:
        print(report["message"])
    return exit_code


if __name__ == "__main__":
    sys.exit(main())
