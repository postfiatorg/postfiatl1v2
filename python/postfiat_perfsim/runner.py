"""One run from start to result file.

Whatever ends a run (its last step, an error, Ctrl-C, SIGTERM, a closed
terminal), the same three things happen: every process the run started is
stopped on every host, the records that exist are fetched, and a result file is
written that says how the run ended.
"""

from __future__ import annotations

import datetime as dt
import hashlib
import json
import math
import os
import platform
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path
from typing import Any, Callable

from postfiat_rpc.client import PostFiatRpcClient

from . import SCHEMA_RESULT, SCHEMA_TEMPLATE
from . import metrics
from .chain import Chain, ChainError, NodeSettings, reserve_base_port, sha256_file
from .driver import run_closed_loop
from .hosts import (Host, Inventory, LocalHost, default_runner, host_from_state, known_hosts_text,
                    ssh_hosts)
from .report import types_headline
from .senders import ALL_KEYS, MEASURED_KEYS, STUBS, Context, fresh_address, make_type
from .txkit import Binaries, Sender, load_key_wallet

REPO_ROOT = Path(__file__).resolve().parents[2]
TEMPLATE_DIR = REPO_ROOT / "benchmarks" / "performance-simulator" / "templates"
STEP_KEYS = {"name", "type", "load", "senders", "transactions", "blocks", "max_seconds",
             "options", "long_run"}
TEMPLATE_KEYS = {"schema", "name", "description", "validators", "intended_mode", "node", "steps",
                 "long_run", "tx_deadline_seconds", "max_unconfirmed_pct", "warm_up_transactions"}
LONG_RUN_KEYS = {"min_blocks", "max_rise_pct", "max_rise_pct_per_1000_blocks",
                 "max_more_failed_proposals"}
DEFAULT_TEMPLATE = {"local": "local-6", "machines": "default-25"}
CLOCK_LIMIT_MS = 50.0   # network-benchmark-v1, Section 5.3

NOT_MEASURED = [
    {"measure": "M5 data sent", "reason": "needs per-peer packet counters on each validator; "
     "on one machine every byte crosses loopback"},
    {"measure": "M7 vote spread", "reason": "the proposer's round files are pruned by the loop "
     "and are not copied by version 1"},
    {"measure": "M11 recovery and worst cases W1 to W5 and W7", "reason": "version 1 switches no "
     "validator off; the long run (W6) is the one worst case it runs"},
    {"measure": "the wallet proxy's part of M1", "reason": "senders talk straight to a "
     "validator's RPC; no wallet proxy is started"},
    {"measure": "loads L2 to L5", "reason": "the templates run L0, L1 and the long run"},
    {"measure": "capacity (M8's highest rate within budget)", "reason": "every load here is a "
     "closed loop, so transactions per second is senders divided by the time to confirm, not "
     "what the chain can carry; capacity needs the open-loop load L3"},
    {"measure": "fast-payment state in the long run", "reason": "no fast payment is sent, so "
     "the long-run verdict does not cover the measured cause of the live slowdown (#506)"},
]


class TemplateError(ValueError):
    pass


class IdentityError(RuntimeError):
    """The binary is not the build of the checkout."""


class Interrupted(BaseException):
    """A signal asked the run to end. Not an `Exception`: nothing in the run
    swallows it, and it reaches the one place that cleans up."""

    def __init__(self, signal_name: str) -> None:
        super().__init__(signal_name)
        self.signal_name = signal_name


def load_template(name_or_path: str) -> dict[str, Any]:
    path = Path(name_or_path)
    if not path.is_file():
        path = TEMPLATE_DIR / f"{name_or_path}.json"
    if not path.is_file():
        raise TemplateError(f"no template `{name_or_path}`; see `performance-simulation templates`")
    template = json.loads(path.read_text())
    validate_template(template)
    template["_sha256"] = hashlib.sha256(path.read_bytes()).hexdigest()
    template["_path"] = str(path)
    return template


def validate_template(template: Any) -> None:
    if not isinstance(template, dict) or template.get("schema") != SCHEMA_TEMPLATE:
        raise TemplateError(f"a template is a JSON object with schema {SCHEMA_TEMPLATE}")
    unknown = set(template) - TEMPLATE_KEYS
    if unknown:
        raise TemplateError(f"unknown template keys: {sorted(unknown)}")
    validators = template.get("validators")
    if not isinstance(validators, int) or validators < 4:
        raise TemplateError("`validators` must be an integer of at least 4")
    if template.get("intended_mode") not in ("local", "machines"):
        raise TemplateError("`intended_mode` must be `local` or `machines`")
    unknown = set(template.get("long_run", {})) - LONG_RUN_KEYS
    if unknown:
        raise TemplateError(f"unknown long_run keys: {sorted(unknown)}")
    steps = template.get("steps")
    if not isinstance(steps, list) or not steps:
        raise TemplateError("a template needs at least one step")
    names = set()
    long_runs = 0
    for step in steps:
        unknown = set(step) - STEP_KEYS
        if unknown:
            raise TemplateError(f"step {step.get('name')}: unknown keys {sorted(unknown)}")
        if step.get("name") in names or not step.get("name"):
            raise TemplateError("every step needs a name of its own")
        names.add(step["name"])
        if step.get("type") in STUBS:
            raise TemplateError(
                f"step {step['name']}: type `{step['type']}` has no sender yet: "
                f"{STUBS[step['type']].reason}")
        if step.get("type") not in MEASURED_KEYS:
            raise TemplateError(f"step {step['name']}: unknown type `{step.get('type')}`")
        if not isinstance(step.get("senders"), int) or step["senders"] < 1:
            raise TemplateError(f"step {step['name']}: `senders` must be a positive integer")
        if not any(step.get(key) for key in ("transactions", "blocks", "max_seconds")):
            raise TemplateError(
                f"step {step['name']}: give `transactions`, `blocks` or `max_seconds`")
        long_runs += 1 if step.get("long_run") else 0
    if long_runs > 1:
        raise TemplateError("at most one step may be the long run")


def check_mode(template: dict[str, Any], mode: str, validators: int | None, *,
               force: bool = False) -> None:
    """A template made for machines does not start on a developer's machine by
    accident (25 validators for more than 90 minutes), and the other way round."""

    if force:
        return
    if template["intended_mode"] != mode:
        raise TemplateError(
            f"template `{template['name']}` is meant for {template['intended_mode'].upper()} "
            f"mode ({template['validators']} validators) and this is {mode.upper()} mode. "
            "Pass --force-template if you mean it.")


def git_build_info(repo: Path = REPO_ROOT) -> dict[str, Any]:
    def git(*args: str) -> str:
        result = subprocess.run(["git", "-C", str(repo), *args], capture_output=True, text=True)
        return result.stdout.strip() if result.returncode == 0 else ""

    return {"commit": git("rev-parse", "HEAD") or None,
            "commit_dirty": bool(git("status", "--porcelain", "--untracked-files=no")),
            "branch": git("rev-parse", "--abbrev-ref", "HEAD") or None}


def binary_identity(node_bin: Path) -> dict[str, Any]:
    """What the binary says about itself: the revision it was built from and
    its profile. Read by letting it make a throwaway genesis."""

    with tempfile.TemporaryDirectory(prefix="perfsim-identity-") as folder:
        result = subprocess.run(
            [str(node_bin), "init-consensus-v2", "--data-dir", f"{folder}/d", "--chain-id",
             "postfiat-perfsim-identity", "--node-id", "validator-0", "--validators", "4",
             "--activation-height", "1", "--faucet-key-output", f"{folder}/faucet.json"],
            capture_output=True, text=True, timeout=300)
    if result.returncode != 0:
        raise ChainError(f"the binary {node_bin} could not report its revision: "
                         f"{result.stderr.strip()[-400:]}")
    report = json.loads(result.stdout)
    return {"revision": report.get("build_git_revision"), "profile": report.get("build_profile")}


def identity_problems(build: dict[str, Any], revision: str | None) -> list[str]:
    """Why the binary cannot be called the build of the checkout. Empty when it can."""

    problems = []
    commit = build.get("commit")
    if not revision:
        problems.append("the binary reports no revision")
    if not commit:
        problems.append("the checkout has no git commit")
    if revision and commit and not commit.startswith(revision):
        problems.append(f"the binary was built from {revision}, the checkout is at {commit[:9]}")
    if build.get("commit_dirty"):
        problems.append("the checkout has uncommitted changes to tracked files")
    return problems


def default_binary(name: str) -> Path:
    target = os.environ.get("CARGO_TARGET_DIR") or str(REPO_ROOT / "target")
    return Path(target) / "release" / name


def build_binaries() -> None:
    subprocess.run(["cargo", "build", "--locked", "--release", "-p", "postfiat-node", "--bin",
                    "postfiat-node", "-p", "postfiat-rpc-sdk", "--bin", "postfiat-rpc-sdk"],
                   cwd=REPO_ROOT, check=True)


def load_average() -> list[float] | None:
    try:
        return [round(value, 2) for value in os.getloadavg()]
    except OSError:
        return None


def client_facts() -> dict[str, Any]:
    try:
        facts = LocalHost(name="client", address="127.0.0.1", work_dir="/tmp").read_facts()
    except Exception:  # noqa: BLE001 - a result is written even when the facts cannot be read
        facts = {}
    facts["python"] = platform.python_version()
    return facts


def utc(ms: int | None = None) -> str:
    moment = (dt.datetime.now(dt.timezone.utc) if ms is None
              else dt.datetime.fromtimestamp(ms / 1000.0, dt.timezone.utc))
    return moment.strftime("%Y-%m-%dT%H:%M:%SZ")


def per_sender_budget(step: dict[str, Any]) -> int:
    senders = step["senders"]
    if step.get("transactions"):
        return math.ceil(step["transactions"] / senders) + 5
    if step.get("blocks"):
        return step["blocks"] + 50
    return int(step["max_seconds"] * 4) + 50


def service_limit_seconds(template: dict[str, Any]) -> int:
    """How long any service of a run may live at most. Services run under
    `timeout` with this limit, so they end even if the simulator is killed
    outright and nobody runs `stop`."""

    explicit = template.get("node", {}).get("max_run_seconds")
    if explicit:
        return int(explicit)
    return sum(int(step.get("max_seconds") or 900) for step in template["steps"]) + 1800


def base_label(mode: str, validators: int) -> str:
    if mode == "local":
        return (f"LOCAL run: {validators} validators as processes on one machine. "
                "Not the 25-machine baseline; compare only with local runs on the same machine.")
    return (f"MACHINES run, REHEARSAL: {validators} validators, one per machine of the "
            "inventory. Not a counted benchmark result.")


def m2_withheld_reason(clocks: list[dict[str, Any]]) -> str | None:
    """M2 mixes the client's clock with each proposer's. It is given only when
    every validator's clock is known to be within 50 ms of the client's, at the
    start and at the end of the run."""

    worst = None
    for entry in clocks:
        for moment in ("start", "end"):
            reading = entry.get(moment) or {}
            if reading.get("offset_ms") is None:
                return (f"the clock of {entry['host']} could not be read at the {moment} of the "
                        "run, so times that mix two machines' clocks are withheld")
            bound = abs(reading["offset_ms"]) + (reading.get("uncertainty_ms") or 0.0)
            if worst is None or bound > worst[0]:
                worst = (bound, entry["host"], moment)
    if worst and worst[0] > CLOCK_LIMIT_MS:
        return (f"the clock of {worst[1]} is not known to be within {CLOCK_LIMIT_MS:.0f} ms of "
                f"the client's at the {worst[2]} of the run (offset plus its uncertainty: "
                f"{worst[0]:.1f} ms), so times that mix two machines' clocks are withheld")
    return None


class Run:
    def __init__(self, *, template: dict[str, Any], mode: str, validators: int | None,
                 node_bin: Path, sdk_bin: Path, out_root: Path, inventory: Inventory | None = None,
                 label: str | None = None, keep_remote: bool = False, keep_data: bool = False,
                 allow_mismatch: bool = False, force_template: bool = False,
                 log: Callable[[str], None] | None = None,
                 chain_factory: Callable[["Run", list[Host]], Chain] | None = None,
                 steps_runner: Callable[["Run"], None] | None = None,
                 identity_probe: Callable[[Path], dict[str, Any]] = binary_identity,
                 build_info: Callable[[], dict[str, Any]] = git_build_info) -> None:
        if mode not in ("local", "machines"):
            raise ValueError("mode must be `local` or `machines`")
        if mode == "machines" and inventory is None:
            raise ValueError("MACHINES mode needs an inventory file")
        check_mode(template, mode, validators, force=force_template)
        self.template = template
        self.mode = mode
        self.validators = validators or template["validators"]
        self.node_bin = Path(node_bin).resolve()
        self.sdk_bin = Path(sdk_bin).resolve()
        self.inventory = inventory
        self.keep_remote = keep_remote
        self.keep_data = keep_data
        self.allow_mismatch = allow_mismatch
        self.extra_label = label
        self.log = log or (lambda message: print(message, flush=True))
        self.chain_factory = chain_factory
        self.steps_runner = steps_runner
        self.identity_probe = identity_probe
        self.build = build_info()
        self.out_root = Path(out_root).resolve()
        self.run_id = ""
        self.run_dir = self.out_root
        self.label = base_label(mode, self.validators)
        self.tx_records: list[dict[str, Any]] = []
        self.steps: list[dict[str, Any]] = []
        self.type_checks: list[dict[str, Any]] = []
        self.sequence_check: list[dict[str, Any]] = []
        self.chain: Chain | None = None
        self.block_facts: list[dict[str, Any]] = []
        self.storage_activation: dict[str, Any] | None = None
        self.clocks: list[dict[str, Any]] = []
        self.clean_up: dict[str, Any] = {"problems": [], "hosts_not_cleaned": []}
        self.identity: dict[str, Any] = {}
        self.interrupted: str | None = None
        self._signals_seen: list[str] = []
        self._cleaning = False

    # -- identity ---------------------------------------------------------

    def establish_identity(self) -> None:
        """Name the run after the binary that will run, and refuse a binary that
        is not the checkout's build unless that was explicitly allowed."""

        told = self.identity_probe(self.node_bin)
        revision = told.get("revision")
        problems = identity_problems(self.build, revision)
        self.identity = {"binary_reported_revision": revision, "build_profile": told.get("profile"),
                         "identity_ok": not problems, "identity_problems": problems,
                         "mismatch_allowed": bool(problems) and self.allow_mismatch}
        stamp = dt.datetime.now(dt.timezone.utc).strftime("%Y%m%dT%H%M%SZ")
        self.run_id = f"{stamp}-{self.mode}-{self.validators}-{revision or 'unknown'}"
        self.run_dir = self.out_root / self.run_id
        parts = []
        if problems:
            parts.append("THE BINARY IS NOT THE CHECKOUT'S BUILD (" + "; ".join(problems)
                         + "). Its numbers belong to the binary named below, not to the checkout.")
        parts.append(base_label(self.mode, self.validators))
        if self.extra_label:
            parts.append(self.extra_label)   # added after the fixed line, never in its place
        self.label = " ".join(parts)
        if problems and not self.allow_mismatch:
            raise IdentityError(
                "the binary is not the build of this checkout: " + "; ".join(problems)
                + ". Build it (`--build`) and commit your changes, or pass --allow-mismatch to "
                "run anyway; the result will say so in its first line.")

    # -- set-up -----------------------------------------------------------

    def make_hosts(self) -> list[Host]:
        if self.mode == "local":
            return [LocalHost(name=f"validator-{i}", address="127.0.0.1",
                              work_dir=str(self.run_dir / "hosts" / f"validator-{i}"))
                    for i in range(self.validators)]
        assert self.inventory is not None
        known = self.run_dir / "known_hosts"
        known.write_text(known_hosts_text(self.inventory, self.validators))
        return list(ssh_hosts(self.inventory, self.validators, self.run_id,
                              known_hosts_file=str(known)))

    def make_chain(self, hosts: list[Host]) -> Chain:
        if self.chain_factory is not None:
            return self.chain_factory(self, hosts)
        settings = NodeSettings.from_template(self.template.get("node", {}))
        if self.mode == "local":
            self._ports = reserve_base_port(self.validators)
            p2p, rpc = self._ports.base, self._ports.base + 1000
        else:
            assert self.inventory is not None
            p2p, rpc = self.inventory.p2p_base_port, self.inventory.rpc_base_port
        return Chain(hosts=hosts, node_bin=self.node_bin, run_dir=self.run_dir,
                     chain_id=f"postfiat-perfsim-{self.run_id.lower()}", settings=settings,
                     p2p_base_port=p2p, rpc_base_port=rpc,
                     service_limit_s=service_limit_seconds(self.template))

    # -- the steps --------------------------------------------------------

    def chain_height(self, endpoint: str) -> int:
        return int(PostFiatRpcClient(endpoint, timeout_seconds=30).status()["block_height"])

    def sequences(self, senders: list[Sender]) -> list[int | None]:
        values: list[int | None] = []
        for sender in senders:
            value = None
            for _ in range(3):
                try:
                    value = int(sender.client.account(sender.wallet.address).get("sequence", 0))
                    break
                except Exception:  # noqa: BLE001 - asked again; a sender left unread fails C2
                    time.sleep(0.5)
            values.append(value)
        return values

    def run_step(self, ctx: Context, step: dict[str, Any]) -> None:
        assert self.chain is not None
        tx_type = make_type(step["type"], step.get("options"))
        self.log(f"[{utc()}] step {step['name']}: preparing {step['senders']} sender(s) "
                 f"for {tx_type.key}")
        senders = tx_type.prepare(ctx, step["senders"], per_sender_budget(step))
        time.sleep(1.0)  # let the last set-up block reach every validator
        before = self.sequences(senders)
        stop_when = None
        if step.get("blocks"):
            endpoint = self.chain.endpoints[0]
            target = self.chain_height(endpoint) + step["blocks"]
            last = {"at": 0.0, "done": False}

            def stop_when() -> bool:
                if not last["done"] and time.monotonic() - last["at"] >= 1.0:
                    last["at"] = time.monotonic()
                    try:
                        last["done"] = self.chain_height(endpoint) >= target
                    except Exception:  # noqa: BLE001 - a busy RPC is asked again
                        pass
                return last["done"]

        self.log(f"[{utc()}] step {step['name']}: load starts")
        outcome = {"step": step["name"], "type": tx_type.key, "senders": step["senders"],
                   "load": step.get("load"), "long_run": bool(step.get("long_run")),
                   "note": tx_type.note, "benchmark_id": tx_type.benchmark_id,
                   "started_unix_ms": time.time_ns() // 1_000_000, "stopped_early": True}

        def keep(record) -> None:
            # Kept as they arrive: an interrupted step still leaves its records.
            self.tx_records.append(record.to_json())

        self.steps.append(outcome)
        try:
            done = run_closed_loop(tx_type, senders, step=step["name"],
                                   transactions=step.get("transactions"),
                                   max_seconds=step.get("max_seconds"), stop_when=stop_when,
                                   on_record=keep)
            outcome.update({"started_unix_ms": done["started_unix_ms"],
                            "stopped_early": done["stopped_early"]})
        finally:
            outcome["ended_unix_ms"] = time.time_ns() // 1_000_000
        confirmed = sum(1 for r in self.tx_records
                        if r["step"] == step["name"] and r["status"] == "confirmed")
        attempted = sum(1 for r in self.tx_records if r["step"] == step["name"])
        time.sleep(1.0)
        after = self.sequences(senders)
        self.sequence_check.append(sequence_cross_check(step["name"], confirmed, before, after))
        verdict = tx_type.verify(ctx, confirmed)
        if verdict is not None:
            verdict["check"] = f"{step['name']}: {verdict['check']}"
            self.type_checks.append(verdict)
        self.log(f"[{utc()}] step {step['name']}: {confirmed} of {attempted} confirmed in "
                 f"{(outcome['ended_unix_ms'] - outcome['started_unix_ms']) / 1000:.1f} s")

    def statuses(self) -> list[dict[str, Any]]:
        assert self.chain is not None
        out = []
        for endpoint in self.chain.endpoints:
            try:
                out.append(PostFiatRpcClient(endpoint, timeout_seconds=30).status())
            except Exception as error:  # noqa: BLE001 - a validator that does not answer has no state
                out.append({"error": str(error)[:200]})
        return out

    def read_blocks(self, tip: int, *, page: int = 4) -> None:
        """Every block of the run, read from one validator's RPC: its size as a
        stored record, the votes it keeps and its receipt ids. One block per
        step is kept whole."""

        assert self.chain is not None
        client = PostFiatRpcClient(self.chain.endpoints[0], timeout_seconds=120,
                                   response_byte_cap=256 * 1024 * 1024)
        folder = self.run_dir / "blocks"
        folder.mkdir(parents=True, exist_ok=True)
        wanted = {}
        for step in self.steps:
            heights = sorted({r["height"] for r in self.tx_records
                              if r["step"] == step["step"] and r.get("height")})
            if heights:
                wanted[heights[0]] = step["step"]
        height = 1
        while height <= tip:
            blocks = client.blocks(from_height=height, limit=page)
            if not blocks:
                break
            for record in blocks:
                facts = metrics.block_facts(record)
                self.block_facts.append(facts)
                if facts["height"] in wanted:
                    name = wanted[facts["height"]]
                    (folder / f"{name}.block.json").write_text(json.dumps(record))
                    account = subprocess.run(
                        [sys.executable, str(REPO_ROOT / "scripts" / "block-byte-account"),
                         str(folder / f"{name}.block.json")], capture_output=True, text=True)
                    if account.returncode == 0:
                        (folder / f"{name}.block-byte-account.md").write_text(account.stdout)
            height = max(f["height"] for f in self.block_facts) + 1
        with open(folder / "blocks.jsonl", "w") as handle:
            for facts in self.block_facts:
                handle.write(json.dumps(facts, separators=(",", ":")) + "\n")

    def end_state(self) -> dict[str, Any]:
        deadline = time.monotonic() + 90.0
        while True:
            states = self.statuses()
            heights = [s.get("block_height") for s in states]
            roots = {s.get("state_root") for s in states}
            equal = len(set(heights)) == 1 and None not in heights
            if (equal and len(roots) == 1) or time.monotonic() > deadline:
                return {"heights": heights, "heights_equal": equal,
                        "state_roots_equal": equal and len(roots) == 1,
                        "distinct_state_roots": len(roots), "height": max(
                            (h for h in heights if h is not None), default=None),
                        "state_root": states[0].get("state_root") if len(roots) == 1 else None}
            time.sleep(1.0)

    def read_clocks(self, moment: str) -> None:
        assert self.chain is not None
        for index, host in enumerate(self.chain.hosts):
            if len(self.clocks) <= index:
                self.clocks.append({"host": host.name})
            self.clocks[index][moment] = host.clock_offset_ms()

    def run_all_steps(self) -> None:
        """Everything between "the validators are up" and "stop them"."""

        chain = self.chain
        assert chain is not None
        binaries = Binaries(node=str(self.node_bin), sdk=str(self.sdk_bin))
        deadline = float(self.template.get("tx_deadline_seconds", 180))
        faucet = Sender(binaries=binaries, wallet=load_key_wallet(chain.faucet_key_file),
                        endpoint=chain.endpoints[0], work_dir=self.run_dir / "client" / "faucet",
                        name="faucet", tx_deadline_seconds=deadline)
        ctx = Context(chain_id=chain.chain_id, binaries=binaries, endpoints=chain.endpoints,
                      work_dir=self.run_dir / "client", faucet=faucet,
                      tx_deadline_seconds=deadline)

        def one_block() -> None:
            faucet.must_send("setup_block", "transfer", {"to": fresh_address(), "amount": 100})

        if chain.settings.storage == "transactional":
            self.log(f"[{utc()}] moving every validator to the transactional store")
            self.storage_activation = chain.activate_transactional_store(one_block, self.statuses)
        # A few blocks before anything is measured: the first step is not the
        # one that finds every service cold after its start.
        for _ in range(int(self.template.get("warm_up_transactions", 5))):
            one_block()
        self.read_clocks("start")
        chain.start_samplers()
        for step in self.template["steps"]:
            self.run_step(ctx, step)

    # -- signals ----------------------------------------------------------

    def _on_signal(self, number: int, _frame: Any) -> None:
        name = signal.Signals(number).name
        self._signals_seen.append(name)
        if self._cleaning or len(self._signals_seen) > 1:
            return   # the clean-up is already on its way and is not cut short
        raise Interrupted(name)

    def _install_signals(self) -> dict[int, Any]:
        if threading.current_thread() is not threading.main_thread():
            return {}
        previous = {}
        for number in (signal.SIGINT, signal.SIGTERM, signal.SIGHUP):
            previous[number] = signal.signal(number, self._on_signal)
        return previous

    # -- the whole run ----------------------------------------------------

    def execute(self) -> dict[str, Any]:
        previous = self._install_signals()
        started = time.time_ns() // 1_000_000
        # A provisional name, replaced once the binary has said what it is.
        stamp = dt.datetime.now(dt.timezone.utc).strftime("%Y%m%dT%H%M%SZ")
        self.run_id = f"{stamp}-{self.mode}-{self.validators}-unknown"
        self.run_dir = self.out_root / self.run_id
        self.load_at_start = load_average()
        node_sha = None
        end_state: dict[str, Any] = {}
        alive: dict[str, dict[str, bool]] = {}
        error: str | None = None
        try:
            for binary in (self.node_bin, self.sdk_bin):
                if not binary.is_file():
                    raise ChainError(f"{binary} does not exist; build it or pass --build")
            node_sha = sha256_file(self.node_bin)
            self.establish_identity()
            self.run_dir.mkdir(parents=True, exist_ok=False)
            hosts = self.make_hosts()
            self.chain = chain = self.make_chain(hosts)
            # Written before anything starts: `stop RUN` works from this alone.
            (self.run_dir / "run-state.json").write_text(json.dumps(chain.state(), indent=1) + "\n")
            self.log(f"run {self.run_id}\nfolder {self.run_dir}\n{self.label}\nbinary "
                     f"{self.node_bin} revision {self.identity['binary_reported_revision']} "
                     f"sha256 {node_sha}")
            if self.mode == "machines":
                problems = chain.preflight()
                if problems:
                    raise ChainError("the machines are not fit for a run:\n  " + "\n  ".join(problems))
            chain.create_genesis()
            self.log(f"[{utc()}] deploying {self.validators} validators ({self.mode})")
            chain.deploy(node_sha)
            chain.start()
            if self.mode == "machines":
                unreachable = chain.unreachable_pairs()
                if unreachable:
                    raise ChainError("validators cannot reach each other: " + "; ".join(unreachable[:10]))
            self.log(f"[{utc()}] all validators ready")
            (self.steps_runner or Run.run_all_steps)(self)
            end_state = self.end_state()
            alive = chain.services_alive()
            self.read_clocks("end")
            chain.stop_samplers()   # the block read below is the tool's own load
            self.log(f"[{utc()}] reading {end_state.get('height')} blocks over RPC")
            self.read_blocks(end_state.get("height") or 0)
        except BaseException as failure:  # noqa: BLE001 - every end of a run leaves its record
            if isinstance(failure, (Interrupted, KeyboardInterrupt)):
                self.interrupted = getattr(failure, "signal_name", "SIGINT")
                error = f"interrupted by {self.interrupted}"
            else:
                error = f"{type(failure).__name__}: {failure}"
            self.log(f"RUN {'INTERRUPTED' if self.interrupted else 'FAILED'}: {error}")
        self._cleaning = True
        result = None
        try:
            if self.chain is not None:
                try:
                    self.clean_up = self.chain.clean_up(
                        self.run_dir / "validators",
                        remove_remote=self.mode == "machines" and not self.keep_remote)
                except BaseException as failure:  # noqa: BLE001
                    self.clean_up = {"problems": [{"host": "*", "phase": "clean-up",
                                                   "error": f"{type(failure).__name__}: {failure}"[:300]}],
                                     "hosts_not_cleaned": [h.name for h in self.chain.hosts]}
                if self.clean_up["problems"]:
                    self.log("CLEAN-UP NOT COMPLETE: " + json.dumps(self.clean_up)[:1500]
                             + f"\n  to try again: scripts/performance-simulation stop {self.run_dir}")
            if getattr(self, "_ports", None) is not None:
                self._ports.release()
            try:
                result = self.build_result(started, node_sha, end_state, alive, error)
                self.write(result)
            except BaseException as failure:  # noqa: BLE001 - a result file is always written
                result = self.minimal_result(started, node_sha, error,
                                             f"{type(failure).__name__}: {failure}")
                self.write(result, summary=False)
            if not self.keep_data and self.run_dir.is_dir() and self.run_id:
                self.remove_secrets(result["pass"])
        finally:
            for number, handler in previous.items():
                signal.signal(number, handler)
        return result

    def remove_secrets(self, passed: bool) -> None:
        """After the run: the keys of the throwaway chain and every wallet seed
        are deleted. A passing LOCAL run also loses its validators' data folders
        (most of a run's size); a failed one keeps them for a look."""

        shutil.rmtree(self.run_dir / "client" / "wallets", ignore_errors=True)
        shutil.rmtree(self.run_dir / "client" / "signing", ignore_errors=True)
        shutil.rmtree(self.run_dir / "client" / "faucet", ignore_errors=True)
        genesis = self.run_dir / "genesis"
        for path in (genesis / "faucet_key.json", genesis / "validator-0" / "validator_keys.json"):
            path.unlink(missing_ok=True)
        if self.mode == "local" and passed:
            shutil.rmtree(self.run_dir / "hosts", ignore_errors=True)
        for path in (self.run_dir / "hosts").glob("*/**/validator_keys.json"):
            path.unlink(missing_ok=True)
        for path in (self.run_dir / "hosts").glob("*/validator_keys.json"):
            path.unlink(missing_ok=True)

    def collected(self) -> dict[str, Any]:
        chain = self.chain
        assert chain is not None
        folder = self.run_dir / "validators"
        names = [host.name for host in chain.hosts]
        return {
            "names": names,
            "loop_events": {n: metrics.read_jsonl(folder / n / "loop-events.jsonl") for n in names},
            "samples": {n: metrics.read_jsonl(folder / n / "samples.jsonl") for n in names},
        }

    def types_table(self) -> dict[str, Any]:
        types = {}
        ran = {s["type"] for s in self.steps}
        for key in ALL_KEYS:
            if key in STUBS:
                stub = STUBS[key]
                types[key] = {"benchmark_id": stub.benchmark_id, "title": stub.title,
                              "status": "stubbed", "reason": stub.reason, "needs": stub.needs}
            else:
                tx_type = make_type(key)
                types[key] = {"benchmark_id": tx_type.benchmark_id, "title": tx_type.title,
                              "status": tx_type.measured_status if key in ran else "not_in_template",
                              "note": tx_type.note}
        return types

    def header(self, started_ms: int, node_sha: str | None, error: str | None) -> dict[str, Any]:
        template = {k: v for k, v in self.template.items() if not k.startswith("_")}
        ended = time.time_ns() // 1_000_000
        types = self.types_table()
        return {
            "schema": SCHEMA_RESULT,
            "run_id": self.run_id or "not-started",
            "label": self.label,
            "types_headline": types_headline(types),
            "mode": self.mode,
            "counted": False,
            "rehearsal": True,
            "rehearsal_reason": (
                "a LOCAL run never counts: every validator shares one machine and loopback"
                if self.mode == "local" else
                "a run counts only when repairs R1 to R5 of network-benchmark-v1 are merged and "
                "the owner has accepted the simulator as R5"),
            "error": error,
            "interrupted": self.interrupted,
            "signals_received": list(self._signals_seen),
            "started_utc": utc(started_ms),
            "ended_utc": utc(ended),
            "duration_s": round((ended - started_ms) / 1000.0, 1),
            "build": {**self.build, "node_binary_sha256": node_sha,
                      "sdk_binary_sha256": sha256_file(self.sdk_bin) if self.sdk_bin.is_file() else None,
                      **self.identity},
            "template": {"name": template["name"], "sha256": self.template.get("_sha256"),
                         "content": template},
            # Other work on the client machine moves a LOCAL run's numbers.
            "client": {**client_facts(), "load_average_at_start": getattr(self, "load_at_start", None),
                       "load_average_at_end": load_average()},
            "transaction_types": types,
            "clean_up": self.clean_up,
            "not_measured": NOT_MEASURED,
        }

    def minimal_result(self, started_ms: int, node_sha: str | None, error: str | None,
                       build_error: str) -> dict[str, Any]:
        result = self.header(started_ms, node_sha, error or build_error)
        result.update({"result_incomplete": build_error, "steps": [], "validators": [],
                       "checks": [], "pass": False})
        return result

    def build_result(self, started_ms: int, node_sha: str | None, end_state: dict[str, Any],
                     alive: dict[str, dict[str, bool]], error: str | None) -> dict[str, Any]:
        result = self.header(started_ms, node_sha, error)
        chain = self.chain
        if chain is None:
            result.update({"steps": [], "validators": [], "checks": [], "long_run": None,
                           "memory_per_validator_mb": {}, "chain": {"validators": self.validators},
                           "chain_end": {}, "budgets_proposed": [],
                           "settings_changed_from_defaults": [], "pass": False})
            return result
        collected = self.collected()
        m2_withheld = m2_withheld_reason(self.clocks) if self.mode == "machines" else None
        numbers = metrics.evaluate(
            validator_names=collected["names"], steps_raw=self.steps, tx_records=self.tx_records,
            loop_events=collected["loop_events"], block_facts_list=self.block_facts,
            samples=collected["samples"], end_state=end_state, alive=alive,
            sequence_check=self.sequence_check, type_checks=self.type_checks,
            rules={"long_run": self.template.get("long_run", {}),
                   "max_unconfirmed_pct": self.template.get("max_unconfirmed_pct", 1.0)},
            expected_loop_starts=(self.storage_activation or {}).get("expected_loop_starts", 1),
            m2_withheld=m2_withheld)
        for item, host in zip(numbers["validators"], chain.hosts):
            item["machine"] = {key: value for key, value in host.facts.items()
                               if key != "p2p_address"}
        checks = numbers["checks"]
        if self.clean_up["problems"]:
            checks.append({"id": "C10", "rule": "everything the run started was stopped and removed",
                           "pass": not self.clean_up["hosts_not_cleaned"],
                           "detail": self.clean_up})
        result.update({
            "chain": {"chain_id": chain.chain_id, "genesis_hash": chain.genesis_hash,
                      "validators": chain.count, "faults_tolerated": (chain.count - 1) // 3,
                      "signature_scheme": "ML-DSA-65", "edition": 1,
                      "storage": chain.settings.storage,
                      "storage_activation": self.storage_activation,
                      "service_limit_s": chain.service_limit_s},
            "settings_changed_from_defaults": chain.settings.changed_from_defaults(),
            "clocks": {"limit_ms": CLOCK_LIMIT_MS, "validators": self.clocks,
                       "m2_withheld": m2_withheld},
            "steps": numbers["steps"],
            "long_run": numbers["long_run"],
            "validators": numbers["validators"],
            "memory_per_validator_mb": numbers["memory_per_validator_mb"],
            "chain_end": {**end_state, "blocks_made": numbers["blocks_made"],
                          "failed_proposals": numbers["failed_proposals"],
                          "view_changes": numbers["view_changes"]},
            "checks": checks,
            "budgets_proposed": metrics.budget_table(numbers["steps"], chain.count),
            "pass": (error is None and self.interrupted is None
                     and all(check["pass"] for check in checks)),
        })
        return result

    def write(self, result: dict[str, Any], *, summary: bool = True) -> None:
        from .report import render_summary

        self.run_dir.mkdir(parents=True, exist_ok=True)
        (self.run_dir / "result.json").write_text(json.dumps(result, indent=1, sort_keys=False) + "\n")
        with open(self.run_dir / "tx.jsonl", "w") as handle:
            for record in self.tx_records:
                handle.write(json.dumps(record, separators=(",", ":")) + "\n")
        if summary:
            manifest_keys = ("schema", "run_id", "label", "types_headline", "mode", "counted",
                             "rehearsal", "rehearsal_reason", "interrupted", "started_utc",
                             "ended_utc", "build", "template", "chain",
                             "settings_changed_from_defaults", "client", "clocks", "clean_up")
            manifest = {key: result.get(key) for key in manifest_keys}
            manifest["machines"] = [{"name": v["name"], **v.get("machine", {})}
                                    for v in result["validators"]]
            manifest["steps"] = [{"name": s["name"], "started_utc": utc(s["started_unix_ms"]),
                                  "ended_utc": utc(s["ended_unix_ms"])} for s in result["steps"]]
            (self.run_dir / "manifest.json").write_text(json.dumps(manifest, indent=1) + "\n")
            (self.run_dir / "summary.md").write_text(render_summary(result))
        verdict = "INTERRUPTED" if result.get("interrupted") else ("PASS" if result["pass"] else "FAIL")
        failed = [c["id"] for c in result.get("checks", []) if not c["pass"]]
        self.log(f"result {self.run_dir / 'result.json'}\n{result['label']}\n"
                 f"{result['types_headline']}\n"
                 f"RESULT {verdict}" + (f" (failed checks: {', '.join(failed)})" if failed else "")
                 + (f" ({result['error']})" if result.get("error") else ""))


def sequence_cross_check(step: str, confirmed: int, before: list[int | None],
                         after: list[int | None]) -> dict[str, Any]:
    """Each sender's sequence on the chain against what the driver saw confirmed.
    A sender whose sequence could not be read is counted: it is not skipped."""

    unread = sum(1 for a, b in zip(before, after) if a is None or b is None)
    on_chain = sum(b - a for a, b in zip(before, after) if a is not None and b is not None)
    return {"step": step, "confirmed_by_driver": confirmed,
            "sequence_advance_on_chain": on_chain, "senders_unread": unread,
            "unseen_on_chain": max(0, on_chain - confirmed) if not unread else 0}


def stop_run(run_dir: Path, *, remove_remote: bool = False, runner=default_runner,
             log: Callable[[str], None] = print) -> list[dict[str, Any]]:
    """Stop every service of a run, from its folder alone (`run-state.json`).

    For a run whose simulator died without cleaning up (kill -9, power loss).
    It signals only the sessions whose pid files the run wrote in its own
    folders; nothing else on the machine is touched.
    """

    state = json.loads((Path(run_dir) / "run-state.json").read_text())
    problems: list[dict[str, Any]] = []
    for entry in state["hosts"]:
        host = host_from_state(entry, runner=runner)
        for name in state.get("services", ["sampler", "rpc", "node"]):
            for signal_name in ("TERM", "KILL"):
                try:
                    host.sh(host.stop_script(name, signal_name), timeout=30.0)
                except Exception as error:  # noqa: BLE001 - the other hosts are still stopped
                    problems.append({"host": host.name, "phase": f"{signal_name} {name}",
                                     "error": str(error)[:200]})
                if signal_name == "TERM":
                    deadline = time.monotonic() + 10.0
                    while time.monotonic() < deadline and host.alive(name):
                        time.sleep(0.3)
        if remove_remote and host.kind != "local":
            try:
                host.sh(host.remove_script(), timeout=120.0)
            except Exception as error:  # noqa: BLE001
                problems.append({"host": host.name, "phase": "remove", "error": str(error)[:200]})
        log(f"{host.name}: stopped" + (" and removed" if remove_remote and host.kind != "local" else ""))
    return problems
