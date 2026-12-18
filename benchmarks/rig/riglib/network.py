"""How a test network is described and started. Shared by local and cloud runs.

The genesis settings, service flags and timers are those of the live test
network's r12 release (`ops/testnet-1/r12-fee-v1-reset-runbook.md`). Only the
chain name, the keys and the addresses differ.
"""

from __future__ import annotations

import json
import os
import shutil
import socket
import subprocess
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent.parent
REPO = HERE.parent.parent
PROFILE_FILE = HERE / "r12-profile.json"
RPC_VERSION = "postfiat-local-rpc-v1"
TEST_PREFIXES = ("perf-rig-", "local-")
MAX_VALIDATORS = 25

# Production timers of the r12 validator unit, in milliseconds.
TIMERS = {
    "timeout-ms": 90000,
    "heartbeat-ms": 60000,
    "view-timeout-ms": 120000,
    "max-view-timeout-ms": 300000,
    "poll-ms": 250,
    "round-timeout-ms": 60000,
}
VALIDATOR_ENV = {
    "POSTFIAT_PREWARM_SHIELDED_VERIFIER": "1",
    "POSTFIAT_PREWARM_ASSET_ORCHARD_SWAP_VERIFIER": "1",
    "POSTFIAT_PREWARM_ASSET_ORCHARD_PRIVATE_EGRESS_VERIFIER": "1",
    "POSTFIAT_VALIDATOR_FAST_FORWARD": "1",
    "POSTFIAT_VALIDATOR_SESSION_HELLO": "v2",
    "POSTFIAT_VALIDATOR_ATTENDANCE_RELAY": "session",
}
RPC_ENV = {"POSTFIAT_FASTPAY_HOT_PATH": "1"}
# Settings given for the validators that their RPC service must share.
SEND_TIMERS = "POSTFIAT_VALIDATOR_SEND_TIMERS"
NO_TX_SHARE = "POSTFIAT_TEST_VALIDATOR_NO_TX_SHARE"
PROXY_ENV = {
    "FASTPAY_ROUTE_WARMUP_ENABLED": "true",
    "ENABLE_UPSTREAM_KEEPALIVE": "true",
    "FASTPAY_CERTIFICATE_FINALITY_ENABLED": "true",
}
# The one governance round the rig drives itself, before the proposer starts.
ROUND_ENV = {
    "POSTFIAT_VALIDATOR_SIGNER_DEADLINE_MS": "120000",
    "POSTFIAT_VALIDATOR_SIGNER_PATIENCE_MS": "120000",
}
FASTPAY_BOOTSTRAP_HEIGHT = 1


class RigError(Exception):
    """A step failed. The message is safe to show."""


# What a child process may inherit. The provider key is never among them.
ENV_ALLOWED = ("PATH", "HOME", "USER", "LOGNAME", "LANG", "LC_ALL", "TMPDIR",
               "XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS")
# Settings the rig owns. `--validator-env` and `--proxy-env` may not set them.
RESERVED_ENV = frozenset((
    "PATH", "HOME", "USER", "LOGNAME", "TMPDIR", "XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS",
    "POSTFIAT_TRANSPORT_VALIDATOR_READY_FILE", "POSTFIAT_TRANSPORT_BLOCK_VOTE_READY_FILE",
    "POSTFIAT_DATA_DIR", "POSTFIAT_NODE_BIN", "POSTFIAT_CHAIN_ID", "POSTFIAT_GENESIS_HASH",
    "LISTEN_HOST", "LISTEN_PORT", "RPC_HOST", "RPC_PORT", "RPC_FLEET", "RPC_READ_REPLICAS",
    "ALLOWED_ORIGINS", "FASTPAY_CERTIFICATE_OUTBOX_PATH", "WALLET_STATIC_DIR", "TRUST_PROXY",
    "TRUST_PROXY_IPS", "NAVSWAP_RUN_STORE_PATH", "NAVSWAP_IDEMPOTENCY_STORE_PATH",
))
RESERVED_ENV_PREFIXES = ("LD_", "PYTHON", "NODE_", "SSH_", "VULTR_", "WALLET_PROXY_", "POSTFIAT_DEPLOYMENT_",
                         "PERF_RIG_")


def safe_env(extra=None):
    """The environment for a child process: a short allow-list plus what the rig sets."""
    env = {name: os.environ[name] for name in ENV_ALLOWED if name in os.environ}
    env["PYTHONDONTWRITEBYTECODE"] = "1"
    env.update(extra or {})
    return env


def validator_ids(count):
    return [f"validator-{index}" for index in range(count)]


def check_chain_id(chain_id):
    if not chain_id.startswith(TEST_PREFIXES):
        raise RigError("the chain name must start with perf-rig- or local-")


def check_validator_count(count):
    if not 4 <= count <= MAX_VALIDATORS:
        raise RigError(f"choose between 4 and {MAX_VALIDATORS} validators")


def genesis_template(chain_id, count):
    check_chain_id(chain_id)
    check_validator_count(count)
    profile = json.loads(PROFILE_FILE.read_text())
    if not isinstance(profile, dict) or {"chain_id", "validator_count", "validator_profile",
                                         "account_governance"} & set(profile):
        raise RigError("the profile file may hold activation settings only")
    return {**profile, "chain_id": chain_id, "validator_count": count}


def parse_env(pairs):
    """KEY=VALUE settings given on the command line."""
    env = {}
    for pair in pairs or []:
        key, sep, value = pair.partition("=")
        if not sep or not key.replace("_", "").isalnum() or not key[0].isalpha():
            raise RigError(f"expected KEY=VALUE, not {pair!r}")
        if key in RESERVED_ENV or key.startswith(RESERVED_ENV_PREFIXES):
            raise RigError(f"{key} is set by the rig and cannot be overridden")
        if any(ord(char) < 32 for char in value):
            raise RigError(f"the value of {key} holds a control character")
        env[key] = value
    return env


class Layout:
    """Where one validator's files live. The same shape locally and on a rented machine."""

    def __init__(self, root, node_bin):
        self.root = Path(root)
        self.node_bin = str(node_bin)
        self.genesis = self.root / "genesis.json"
        self.topology = self.root / "topology.json"
        self.faucet_public = self.root / "faucet-public.json"

    def keys(self, validator, role):
        return self.root / "private" / "keys" / f"{validator}-{role}.json"

    def data(self, validator):
        return self.root / "data" / validator

    def logs(self, validator):
        return self.root / "logs" / validator

    def signer_dir(self, validator):
        return self.root / "signer" / validator

    def socket(self, validator):
        return self.signer_dir(validator) / "signer.sock"

    def transport_events(self, validator):
        return self.logs(validator) / "transport-validator-events.ndjson"

    def rpc_events(self, validator):
        return self.logs(validator) / "rpc-events.ndjson"

    def ready(self, validator, service):
        return self.data(validator) / "readiness" / f"{service}.ready.json"


def signer_command(layout, validator, chain, uid, initialize=False):
    command = [
        layout.node_bin, "validator-signer-serve",
        "--key-file", str(layout.keys(validator, "active")),
        "--link-key-file", str(layout.keys(validator, "link")),
        "--deadline-ms", "15000",
        "--state-dir", str(layout.signer_dir(validator) / "guard"),
        "--chain-id", chain["chain_id"], "--genesis-hash", chain["genesis_hash"],
        "--socket", str(layout.socket(validator)),
        "--allow-peer-uid", str(uid),
    ]
    return command + (["--initialize-state"] if initialize else [])


def validator_command(layout, validator, bind_host, timers=None):
    timers = {**TIMERS, **(timers or {})}
    command = [
        layout.node_bin, "transport-validator-node",
        "--data-dir", str(layout.data(validator)),
        "--topology", str(layout.topology),
        "--finality-signer-socket", str(layout.socket(validator)),
        "--vote-dir", str(layout.data(validator) / "transport_votes"),
        "--bind-host", bind_host, "--max-connections", "10000",
    ]
    for name, value in timers.items():
        command += [f"--{name}", str(value)]
    return command + ["--event-log", str(layout.transport_events(validator))]


def validator_env(layout, validator, extra=None):
    return {
        **VALIDATOR_ENV,
        **(extra or {}),
        "POSTFIAT_TRANSPORT_VALIDATOR_READY_FILE": str(layout.ready(validator, "transport-validator")),
    }


def rpc_env(extra_validator_env=None):
    """The RPC service's settings. It is a separate process from the validator and reads
    the timer setting for itself: without it the wait for the receipt is never timed."""
    env = dict(RPC_ENV)
    if SEND_TIMERS in (extra_validator_env or {}):
        env[SEND_TIMERS] = extra_validator_env[SEND_TIMERS]
    return env


def no_tx_share(extra_validator_env=None):
    return (extra_validator_env or {}).get(NO_TX_SHARE, "").strip() == "1"


LANES_SKIPPED = ("not run: with copies between validators switched off, payments sent together reach "
                 "one proposer, which takes the first into its block and keeps the others until its "
                 "next turn, so they cannot be confirmed in the time a client waits")


def next_proposer(node_bin, store, height):
    """The validator that proposes block `height` at view 0, by the node's own rule."""
    report = json.loads(run_tool([node_bin, "block-proposer", "--data-dir", store,
                                  "--height", str(height), "--view", "0"]))
    return report["proposer"]


def rpc_command(layout, validator, bind_host, port):
    data = layout.data(validator)
    return [
        layout.node_bin, "rpc-serve",
        "--data-dir", str(data),
        "--spool-dir", str(data / "runtime" / "rpc-spool"),
        "--ready-file", str(layout.ready(validator, "rpc")),
        "--bind-host", bind_host, "--port", str(port),
        "--max-requests", "100000", "--timeout-ms", "30000", "--child-timeout-ms", "30000",
        "--event-log", str(layout.rpc_events(validator)),
        "--allow-owned-lane", "--allow-mempool-submit-finality",
        "--finality-topology", str(layout.topology),
        "--finality-signer-socket", str(layout.socket(validator)),
        "--finality-artifact-root", str(data / "finality-artifacts"),
        "--finality-timeout-ms", "30000", "--finality-send-retries", "16",
        "--finality-retry-backoff-ms", "250", "--finality-vote-phase-deadline-ms", "20000",
        "--finality-quorum-early-full-propagation", "--keep-alive",
    ]


def governance_round_command(layout, validator, batch_file, artifact_dir, height):
    return [
        layout.node_bin, "transport-peer-certified-batch-round",
        "--data-dir", str(layout.data(validator)),
        "--topology", str(layout.topology),
        "--batch-kind", "governance", "--batch-file", str(batch_file),
        "--finality-signer-socket", str(layout.socket(validator)),
        "--require-local-proposer", "--local-apply-before-certified-send",
        "--artifact-dir", str(artifact_dir),
        "--height", str(height), "--view", "0",
        "--timeout-ms", "120000", "--send-retries", "8", "--retry-backoff-ms", "500",
    ]


def proxy_env(listen_port, fleet, outbox, extra=None):
    """`fleet` maps validator id to (host, rpc port), in validator order."""
    first_host, first_port = next(iter(fleet.values()))
    return {  # the rig's own settings come last, so nothing given on the command line replaces them
        **PROXY_ENV,
        **(extra or {}),
        "LISTEN_HOST": "127.0.0.1",
        "LISTEN_PORT": str(listen_port),
        "RPC_HOST": first_host,
        "RPC_PORT": str(first_port),
        "RPC_FLEET": ",".join(f"{name}={host}:{port}" for name, (host, port) in fleet.items()),
        "FASTPAY_CERTIFICATE_OUTBOX_PATH": str(outbox),
        "ALLOWED_ORIGINS": f"http://127.0.0.1:{listen_port}",
    }


def run_tool(command, env=None, timeout=900, cwd=None):
    """Run a short helper to the end and return its standard output."""
    result = subprocess.run(
        [str(part) for part in command], capture_output=True, text=True, timeout=timeout,
        env=safe_env(env), cwd=cwd,
    )
    if result.returncode != 0:
        lines = [line for line in result.stderr.strip().splitlines() if line.startswith("error")]
        detail = (lines or result.stderr.strip().splitlines()[-1:] or ["no error text"])[0]
        raise RigError(f"{Path(str(command[0])).name} {command[1]} failed: {detail[:600]}")
    return result.stdout


def rpc_call(host, port, method, params=None, timeout=30):
    """One request to a validator's line-based RPC port."""
    frame = {"version": RPC_VERSION, "id": method, "method": method, "params": params or {}}
    with socket.create_connection((host, port), timeout=timeout) as connection:
        connection.settimeout(timeout)
        connection.sendall((json.dumps(frame) + "\n").encode())
        line = connection.makefile().readline()
    reply = json.loads(line)
    if not reply.get("ok", "result" in reply) or "result" not in reply:
        raise RigError(f"{method} was refused: {json.dumps(reply.get('error', reply))[:400]}")
    return reply["result"]


def wait_for(condition, seconds, what, poll=0.25):
    deadline = time.monotonic() + seconds
    while True:
        value = condition()
        if value:
            return value
        if time.monotonic() > deadline:
            raise RigError(f"timed out after {seconds} s waiting for {what}")
        time.sleep(poll)


PORT_BLOCK = 200


def spread_ports(count, probe, start=23000, stop=32000, step=PORT_BLOCK):
    """A block of free loopback ports: P2P at base + 2i, RPC at base + 100 + i, proxy at base + 199.

    `probe(port)` says whether a port is free. The node's topology command
    fixes the P2P spacing at two.
    """
    check_validator_count(count)
    for base in range(start, stop - step + 1, step):
        p2p = [base + 2 * index for index in range(count)]
        rpc = [base + 100 + index for index in range(count)]
        proxy = base + 199
        if all(probe(port) for port in (*p2p, *rpc, proxy)):
            return {"base": base, "p2p": p2p, "rpc": rpc, "proxy": proxy}
    raise RigError("no free block of loopback ports")


def loopback_port_free(port):
    with socket.socket() as probe:
        try:
            probe.bind(("127.0.0.1", port))
        except OSError:
            return False
    return True


class Tools:
    """The three programs a network is made with."""

    def __init__(self, node_bin, root_account_bin, genesis_tool):
        self.node = Path(node_bin).resolve()
        self.root_account = Path(root_account_bin).resolve()
        self.genesis_tool = Path(genesis_tool).resolve()
        for path in (self.node, self.root_account, self.genesis_tool):
            if not os.access(path, os.X_OK):
                raise RigError(f"missing program {path}; see benchmarks/rig/README.md for the build commands")


def generate_network(root, tools, chain_id, hosts, p2p_base, rpc_base):
    """Write genesis, topology and the signed FastPay batch under `root`, and every
    private key under `root/private`, which the caller deletes when the network goes.

    Returns the chain facts every later step needs.
    """
    root = Path(root)
    count = len(hosts)
    private = root / "private"
    private.mkdir(mode=0o700)
    template = root / "genesis-template.json"
    template.write_text(json.dumps(genesis_template(chain_id, count), indent=2) + "\n")
    run_tool([tools.genesis_tool, "register", template, private / "keys"])
    layout = Layout(root, tools.node)
    (private / "keys" / "genesis.json").rename(layout.genesis)
    run_tool([tools.node, "topology", "--genesis-file", layout.genesis, "--hosts", ",".join(hosts),
              "--base-port", str(p2p_base), "--rpc-base-port", str(rpc_base),
              "--output", layout.topology])
    topology = json.loads(layout.topology.read_text())
    chain = {key: topology[key] for key in ("chain_id", "genesis_hash", "protocol_version")}
    if chain["chain_id"] != chain_id or json.loads(layout.genesis.read_text())["chain_id"] != chain_id:
        raise RigError("the generated network does not carry the requested chain name")
    # The peer list comes out in name order; hosts and ports follow the validator's number.
    expected = {name: (hosts[index], p2p_base + 2 * index, rpc_base + index)
                for index, name in enumerate(validator_ids(count))}
    listed = {peer["node_id"]: (peer["host"], peer["p2p_port"], peer["rpc_port"])
              for peer in topology["peers"]}
    if listed != expected:
        raise RigError("the topology does not give each validator its own host and ports")

    # A draft store gives the faucet account and builds the governance batch.
    draft = root / "draft"
    faucet_root = private / "wallets" / "faucet-root.json"
    faucet_root.parent.mkdir()
    run_tool([tools.node, "init", "--genesis-file", layout.genesis, "--data-dir", draft,
              "--node-id", "validator-0", "--faucet-key-output", faucet_root])
    shutil.copyfile(draft / "faucet_account.json", layout.faucet_public)
    height = FASTPAY_BOOTSTRAP_HEIGHT
    proposer = json.loads(run_tool([tools.node, "block-proposer", "--data-dir", draft,
                                    "--height", str(height), "--view", "0"]))["proposer"]
    gov = root / "fastpay-bootstrap"
    gov.mkdir()
    run_tool([tools.genesis_tool, "fastpay-payload", layout.genesis, chain["genesis_hash"],
              str(height + 1), gov / "payload.json"])
    everyone = ",".join(validator_ids(count))
    run_tool([tools.node, "fastpay-recovery-governance-bootstrap", "--data-dir", draft,
              "--validators", everyone, "--support", everyone, "--veto-until-height", "0",
              "--payload-file", gov / "payload.json", "--amendment-file", gov / "amendment.json",
              "--batch-file", gov / "unsigned.json"])
    run_tool([tools.genesis_tool, "approve", layout.genesis, chain["genesis_hash"],
              private / "keys" / "council-0-governance.json", gov / "unsigned.json", "1", str(height),
              gov / "signed.json"])
    return {**chain, "validators": count,
            "fastpay_proposer": proposer, "fastpay_batch": str(gov / "signed.json"),
            "faucet_root": str(faucet_root)}


def init_validator(layout, validator):
    """A fresh store for one validator. Returns its starting state root."""
    report = json.loads(run_tool([
        layout.node_bin, "init", "--genesis-file", layout.genesis, "--node-id", validator,
        "--data-dir", layout.data(validator), "--faucet-account-file", layout.faucet_public]))
    return report["state_root"]
