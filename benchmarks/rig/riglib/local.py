"""A whole test network as child processes on this machine, loopback only.

A local network shares one processor and has no distance between validators.
It proves the tooling. It does not give payment times.

Every private key and the proxy token live under `<dir>/private`. `down`
deletes that folder, and so does a failed `up`. Results hold none of it.
"""

from __future__ import annotations

import json
import os
import secrets
import shutil
import subprocess
import tempfile
import time
from pathlib import Path

from . import machine, network, procs, series, timeline, wallets
from .network import REPO, RigError, Layout

STATE_FILE = "rig-state.json"
LOCAL_NOTE = ("Local network: every validator shares one machine and one processor, with no "
              "network distance. It proves the tooling is correct. It does not give payment times.")
LANES = 5
NUDGE_PAIRS = 3
PAIRS = 1 + LANES + NUDGE_PAIRS  # the serial series, five lanes, and pairs for the block nudge
WALLET_ATOMS = 1_000_000_000


def log(message):
    print(time.strftime("%H:%M:%S"), message, flush=True)


def read_state(folder):
    """The recorded network of `folder`, checked: it must be a local network recorded
    for this very folder, on a chain with a local test name."""
    folder = Path(folder).resolve()
    path = folder / STATE_FILE
    if not path.exists():
        raise RigError(f"no rig network recorded in {folder}")
    try:
        state = json.loads(path.read_text())
    except ValueError:
        raise RigError("the recorded network state cannot be read") from None
    if (not isinstance(state, dict) or state.get("kind") != "local"
            or not isinstance(state.get("root"), str) or Path(state["root"]).resolve() != folder):
        raise RigError("that folder does not hold a local rig network recorded for it")
    chain_id = (state.get("chain") or {}).get("chain_id", "")
    if not isinstance(chain_id, str) or not chain_id.startswith("local-"):
        raise RigError("the recorded chain is not a local test chain")
    procs.checked_group(state.get("group"))
    for record in state.get("services") or []:
        procs.checked(record)
    return state


def write_state(folder, state):
    path = Path(folder) / STATE_FILE
    scratch = path.with_suffix(".tmp")
    scratch.write_text(json.dumps(state, indent=2) + "\n")
    scratch.replace(path)


def build_commit():
    try:
        return subprocess.run(["git", "-C", str(REPO), "rev-parse", "HEAD"], capture_output=True,
                              text=True, check=True, env=network.safe_env()).stdout.strip()
    except (OSError, subprocess.CalledProcessError):
        return "unknown"


def remove_private(root):
    """Delete every private key and the proxy token, and prove they are gone."""
    private = Path(root) / "private"
    if private.exists():
        try:
            shutil.rmtree(private)
        except OSError:
            pass
    if private.exists():
        raise RigError(f"private keys could not be deleted: {private}. Delete that folder by hand")


def up(args):
    os.umask(0o077)  # the signer refuses a state folder others could replace
    count = args.validators
    network.check_validator_count(count)
    extra_validator_env = network.parse_env(args.validator_env)
    extra_proxy_env = network.parse_env(args.proxy_env)
    tools = network.Tools(args.node_bin, args.root_account_bin, args.genesis_tool)
    if args.dir:
        root = Path(args.dir).resolve()
        root.mkdir(parents=True, exist_ok=False)
    else:
        root = Path(tempfile.mkdtemp(prefix="perf-rig-local-", dir="/tmp"))
    run_id = time.strftime("%Y%m%d-%H%M%S") + "-" + secrets.token_hex(2)
    chain_id = f"local-rig-{count}-{run_id}"
    group = procs.start_group()
    state, logs = {"group": group}, root / "logs"
    try:
        ports = procs.reserve_ports(count, group)
        log(f"folder {root}; chain {chain_id}; ports from {ports['base']}")
        chain = network.generate_network(root, tools, chain_id, ["127.0.0.1"] * count,
                                         ports["p2p"][0], ports["rpc"][0])
        layout = Layout(root, tools.node)
        validators = network.validator_ids(count)
        roots = {network.init_validator(layout, validator) for validator in validators}
        if len(roots) != 1:
            raise RigError("the validators did not start from one state root")
        log(f"genesis {chain['genesis_hash'][:16]}…; {count} stores made")
        token_file = root / "private" / "proxy-token"
        token_file.write_text(secrets.token_hex(24))  # the proxy asks for it before a payment
        timers = {"heartbeat-ms": args.heartbeat_ms} if args.heartbeat_ms else {}
        state.update({
            "kind": "local", "note": LOCAL_NOTE, "run_id": run_id, "root": str(root), "chain": chain,
            "ports": ports, "build_commit": build_commit(), "started_unix": int(time.time()),
            "tools": {"node": str(tools.node), "root_account": str(tools.root_account)},
            "settings": {"timers_ms": {**network.TIMERS, **timers},
                         "validator_env": {**network.VALIDATOR_ENV, **extra_validator_env},
                         "rpc_env": network.rpc_env(extra_validator_env),
                         "proxy_env": {**network.PROXY_ENV, **extra_proxy_env}},
            "services": [],
        })
        write_state(root, state)

        def start(name, command, env, cwd=None):
            state["services"].append(procs.spawn(state["group"], name, command, env, logs, cwd))
            write_state(root, state)
            return state["services"][-1]

        def running(record, what):
            if not procs.alive(record):
                raise RigError(f"{what} stopped; see {logs / (record['name'] + '.stderr.log')}")

        uid = os.getuid()
        for validator in validators:
            layout.signer_dir(validator).mkdir(parents=True)
            layout.logs(validator).mkdir(parents=True)
            # First use of a fresh signer store, done once and never in the routine command.
            first = procs.spawn(state["group"], f"{validator}-signer-first-use",
                                network.signer_command(layout, validator, chain, uid, True), {}, logs)
            network.wait_for(lambda: (layout.signer_dir(validator) / "guard" / "state.json").exists()
                             and layout.socket(validator).exists(), 60, f"{validator} signer store")
            if not procs.stop_one(first):
                raise RigError(f"the first-use signer of {validator} could not be stopped")
            layout.socket(validator).unlink(missing_ok=True)
        for validator in validators:
            start(f"{validator}-signer", network.signer_command(layout, validator, chain, uid), {})
        for validator in validators:
            network.wait_for(lambda: layout.socket(validator).exists(), 60, f"{validator} signer")
        log("signers up")

        def start_validator(validator):
            return start(validator,
                         network.validator_command(layout, validator, "127.0.0.1", timers),
                         network.validator_env(layout, validator, extra_validator_env))

        def wait_ready(records, service, seconds):
            for validator, record in records.items():
                def ready():
                    running(record, f"{validator} {service}")
                    return layout.ready(validator, service).exists()
                network.wait_for(ready, seconds, f"{validator} {service}")

        proposer = chain["fastpay_proposer"]
        nodes = {v: start_validator(v) for v in validators if v != proposer}
        wait_ready(nodes, "transport-validator", 600)
        log(f"{len(nodes)} validators up; {proposer} files the FastPay committee at height 1")
        network.run_tool(
            network.governance_round_command(layout, proposer, chain["fastpay_batch"],
                                             root / "fastpay-bootstrap" / "round", 1),
            env={**network.VALIDATOR_ENV, **network.ROUND_ENV}, timeout=600)
        nodes[proposer] = start_validator(proposer)
        wait_ready({proposer: nodes[proposer]}, "transport-validator", 600)
        rpcs = {v: start(f"{v}-rpc",
                         network.rpc_command(layout, v, "127.0.0.1", ports["rpc"][index]),
                         network.rpc_env(extra_validator_env))
                for index, v in enumerate(validators)}
        wait_ready(rpcs, "rpc", 600)
        first_rpc = ("127.0.0.1", ports["rpc"][0])

        def active_committee():
            # Refused until the block after the filing: the committee starts at height 2.
            try:
                report = network.rpc_call(*first_rpc, "fastpay_recovery_committee")
            except RigError:
                return None
            return report if report.get("active") else None
        committee = network.wait_for(active_committee, 600, "an active FastPay committee", poll=1)
        if len(committee["committee"]["validators"]) != count:
            raise RigError("the FastPay committee does not hold every validator")
        log("all validators and RPC ports up; FastPay committee active")

        fleet = {v: ("127.0.0.1", ports["rpc"][index]) for index, v in enumerate(validators)}
        proxy_dir = root / "proxy"
        proxy_dir.mkdir()
        proxy = start("wallet-proxy", [args.node, "server.js"],
                      {**network.proxy_env(ports["proxy"], fleet, proxy_dir / "fastpay-outbox.json",
                                           extra_proxy_env),
                       "WALLET_PROXY_API_TOKEN": token_file.read_text(),
                       "HOME": str(proxy_dir), "POSTFIAT_NODE_BIN": str(tools.node)},
                      cwd=REPO / "wallet-proxy")

        def proxy_ready():
            running(proxy, "wallet proxy")
            return not network.loopback_port_free(ports["proxy"])
        network.wait_for(proxy_ready, 60, "the wallet proxy")
        state["proxy_url"] = f"ws://127.0.0.1:{ports['proxy']}"
        log(f"wallet proxy at {state['proxy_url']}")

        folder = root / "private" / "wallets"
        proposer = None
        if network.no_tx_share(extra_validator_env):
            # No copies between validators: every funding payment goes to the next proposer.
            proposer = lambda height: fleet[network.next_proposer(tools.node, root / "draft", height)]  # noqa: E731
            state["funding_route"] = "each submission to the validator proposing the next block"
        faucet = wallets.Faucet(tools, chain, chain["faucet_root"], list(fleet.values()),
                                folder / "faucet-work", proposer=proposer)
        faucet.appoint()
        pairs = wallets.create_pairs(PAIRS, lambda name: wallets.create_pair(tools, chain, folder, name))
        for lane, pair in enumerate(pairs):
            for wallet in pair:
                faucet.pay(wallet["address"], WALLET_ATOMS)
            log(f"wallet pair {lane} funded")
        state["wallet_pairs"] = pairs
        state["ready"] = True
        write_state(root, state)
    except BaseException:
        # One handler for the whole start. The keys go whatever the stop does.
        log(f"start failed; stopping what was started. Logs stay in {logs}")
        try:
            _, skipped = procs.stop_group(group)
            if skipped:
                log(f"processes {skipped} could not be stopped and may still run")
        finally:
            try:
                remove_private(root)
            finally:
                if "root" in state:
                    state["stopped"] = True
                    write_state(root, state)
        raise
    log(f"network ready. Next: rig local run --dir {root}")
    return 0


def down(args):
    state = read_state(args.dir)
    root = Path(state["root"])
    try:
        stopped, skipped = procs.stop_group(state["group"])
        # A service that left the group is stopped by its own record. Every result is checked.
        left = [record["name"] for record in state["services"] if not procs.stop_one(record)]
        if left or skipped:
            raise RigError(f"still running: {', '.join(left) or 'processes ' + str(skipped)}")
    finally:
        remove_private(root)  # keys and token go whether or not the stop succeeded
    state["stopped"] = True
    write_state(root, state)
    log(f"stopped {stopped} processes of group {state['group']['pgid']}; private keys deleted; "
        f"results stay in {root}")
    return 0


class LocalRunner:
    """Runs the payment benchmark as a child process of the rig."""

    def __init__(self, state, node, result):
        self.proxy_url = state["proxy_url"]
        self.node = node
        self.token = (Path(state["root"]) / "private" / "proxy-token").read_text()
        self.console = Path(result) / "console"
        self.console.mkdir(parents=True, exist_ok=True)

    def path(self, out):
        return str(out)

    def fastpay_rows(self, out):
        """FastPay rows recorded so far. No file yet is zero rows; a file that cannot
        be read is an error."""
        try:
            text = (Path(out) / "samples.jsonl").read_text()
        except FileNotFoundError:
            return 0
        except OSError as error:
            raise RigError(f"the samples file could not be read: {error}") from None
        return series.fastpay_rows(text)

    def execute(self, arguments, out, fetch=True):
        out = Path(out)
        out.mkdir(parents=True, exist_ok=True)
        name = "-".join(out.parts[-2:]) if out.name.startswith(("lane-", "nudge-")) else out.name
        with open(self.console / f"{name}.log", "ab") as console:
            return subprocess.run([self.node, series.RUNNER, *arguments], cwd=REPO, stdout=console,
                                  stderr=console, stdin=subprocess.DEVNULL,
                                  env=network.safe_env({"WALLET_PROXY_API_TOKEN": self.token})).returncode


def run(args):
    series.check_count(args.count)
    state = read_state(args.dir)
    if not state.get("ready") or state.get("stopped"):
        raise RigError("that folder does not hold a running local rig network")

    def stopped_services():
        return [record["name"] for record in state["services"] if not procs.alive(record)]
    if stopped_services():
        raise RigError(f"services have stopped: {', '.join(stopped_services()[:5])}")
    root = Path(state["root"])
    chain = state["chain"]
    validators = network.validator_ids(chain["validators"])
    result = root / "results" / time.strftime("%Y%m%d-%H%M%S")
    result.mkdir(parents=True)
    heartbeat_ms = state["settings"]["timers_ms"]["heartbeat-ms"]
    meta = {"release": "local-rig", "commit": state["build_commit"][:9], "machines": "one machine",
            "network": chain["chain_id"], "validators": chain["validators"]}
    facts = {
        "schema": "perf-rig-result-v1", "kind": "local", "note": LOCAL_NOTE,
        "chain_id": chain["chain_id"], "genesis_hash": chain["genesis_hash"],
        "validators": chain["validators"], "build_commit": state["build_commit"],
        "node_binary_sha256": machine.sha256(state["tools"]["node"]),
        "machine": machine.facts(root), "settings": state["settings"],
        "series": {"count": args.count, "gap_ms": args.gap_ms, "cert": args.cert,
                   "nudge_delay_ms": args.nudge_delay_ms},
        "started": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()), "outcome": {},
        "attempts": {},  # runs of the benchmark per series; above 1 it failed and was resumed
    }

    def save():
        (result / "meta.json").write_text(json.dumps(facts, indent=2) + "\n")

    save()
    runner = LocalRunner(state, args.node, result)
    pairs = [[(wallet["root"], wallet["everyday"]) for wallet in pair] for pair in state["wallet_pairs"]]
    first_rpc = ("127.0.0.1", state["ports"]["rpc"][0])

    def collect():
        return timeline.collect_logs(root / "logs", validators, result / "validator-logs",
                                     data=root / "data")

    def check_short(name, expected):
        """A series that confirmed fewer than asked for has failed, whatever its exit code."""
        short = series.shortfalls(result / name, expected)
        if short:
            facts["outcome"][name] = 1
            facts.setdefault("short", {})[name] = short
            log(f"SHORT SERIES {name}: {'; '.join(short)}")

    log(f"results in {result}")
    log(f"payments: {args.count} normal and {args.count} FastPay, one at a time, with block nudges")
    facts["outcome"]["payments"], facts["attempts"]["payments"], nudges = series.run_payments(
        runner, pairs[0], pairs[1 + LANES:], meta, result / "payments", args.count, args.gap_ms, args.cert,
        nudge_delay=args.nudge_delay_ms / 1000)
    facts["block_nudge"] = {"used": True, **nudges, "note": series.NUDGE_NOTE}
    per_cycle, cycle_count = series.cycles(args.count)
    check_short("payments", {"normal-payment": args.count, "fast-payment": args.count,
                             "into-fastpay": cycle_count, "out-of-fastpay": cycle_count})
    save()
    if network.no_tx_share(state["settings"]["validator_env"]):
        facts.setdefault("skipped", {})["five-at-once"] = network.LANES_SKIPPED
        log(f"five-at-once: {network.LANES_SKIPPED}")
    else:
        log(f"five-at-once: {args.count} normal payments over five lanes")
        facts["outcome"]["five-at-once"], facts["attempts"]["five-at-once"] = series.run_lanes(
            runner, pairs[1:1 + LANES], meta, result / "five-at-once", args.count, args.gap_ms)
        check_short("five-at-once", {"normal-payment": args.count})
    save()
    log(f"empty-rounds: {args.count} empty blocks, one each {heartbeat_ms} ms")
    facts["outcome"]["empty-rounds"] = series.run_empty_rounds(
        lambda: network.rpc_call(*first_rpc, "status")["block_height"], collect, meta,
        result / "empty-rounds", args.count, heartbeat_ms)
    collected = collect()
    for name in ("payments", "five-at-once"):
        if not (result / name).is_dir():
            continue
        facts.setdefault("timeline_rows", {})[name] = series.write_timeline(
            collected, result / name, validators, "baseline")
    facts["finished"] = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())
    # A service that died during the run spoils it, even when every payment arrived.
    facts["stopped_services"] = stopped_services()
    if facts["stopped_services"]:
        facts["outcome"]["services"] = 1
    save()
    for line in series.summary_lines(result):
        print(line)
    failed = [name for name, code in facts["outcome"].items() if code != 0]
    if failed:
        log(f"FAILED series: {', '.join(failed)}; see {result / 'console'}")
        return 1
    log(f"all series finished; result folder {result}")
    return 0
