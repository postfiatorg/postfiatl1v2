"""One run from start to result file."""

from __future__ import annotations

import datetime as dt
import hashlib
import json
import math
import os
import platform
import shutil
import subprocess
import sys
import time
from pathlib import Path
from typing import Any, Callable

from postfiat_rpc.client import PostFiatRpcClient

from . import SCHEMA_RESULT, SCHEMA_TEMPLATE
from . import metrics
from .chain import Chain, ChainError, NodeSettings, free_base_port, sha256_file
from .driver import run_closed_loop
from .hosts import Host, Inventory, LocalHost, ssh_hosts
from .senders import ALL_KEYS, MEASURED_KEYS, STUBS, Context, fresh_address, make_type
from .stats import summarize
from .txkit import Binaries, Sender, load_key_wallet

REPO_ROOT = Path(__file__).resolve().parents[2]
TEMPLATE_DIR = REPO_ROOT / "benchmarks" / "performance-simulator" / "templates"
STEP_KEYS = {"name", "type", "load", "senders", "transactions", "blocks", "max_seconds",
             "options", "long_run"}
TEMPLATE_KEYS = {"schema", "name", "description", "validators", "intended_mode", "node", "steps",
                 "long_run", "tx_deadline_seconds", "compare"}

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
]


class TemplateError(ValueError):
    pass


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


def git_build_info() -> dict[str, Any]:
    def git(*args: str) -> str:
        result = subprocess.run(["git", "-C", str(REPO_ROOT), *args], capture_output=True, text=True)
        return result.stdout.strip() if result.returncode == 0 else ""

    return {"commit": git("rev-parse", "HEAD") or None,
            "commit_dirty": bool(git("status", "--porcelain", "--untracked-files=no")),
            "branch": git("rev-parse", "--abbrev-ref", "HEAD") or None}


def default_binary(name: str) -> Path:
    target = os.environ.get("CARGO_TARGET_DIR") or str(REPO_ROOT / "target")
    return Path(target) / "release" / name


def build_binaries() -> None:
    subprocess.run(["cargo", "build", "--release", "-p", "postfiat-node", "--bin", "postfiat-node",
                    "-p", "postfiat-rpc-sdk", "--bin", "postfiat-rpc-sdk"],
                   cwd=REPO_ROOT, check=True)


def load_average() -> list[float] | None:
    try:
        return [round(value, 2) for value in os.getloadavg()]
    except OSError:
        return None


def client_facts() -> dict[str, Any]:
    facts = LocalHost(name="client", address="127.0.0.1", work_dir="/tmp").read_facts()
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


class Run:
    def __init__(self, *, template: dict[str, Any], mode: str, validators: int | None,
                 node_bin: Path, sdk_bin: Path, out_root: Path, inventory: Inventory | None = None,
                 label: str | None = None, keep_remote: bool = False, keep_data: bool = False,
                 log: Callable[[str], None] | None = None) -> None:
        if mode not in ("local", "machines"):
            raise ValueError("mode must be `local` or `machines`")
        if mode == "machines" and inventory is None:
            raise ValueError("MACHINES mode needs an inventory file")
        self.template = template
        self.mode = mode
        self.validators = validators or template["validators"]
        self.node_bin = Path(node_bin).resolve()
        self.sdk_bin = Path(sdk_bin).resolve()
        self.inventory = inventory
        self.keep_remote = keep_remote
        self.keep_data = keep_data
        self.log = log or (lambda message: print(message, flush=True))
        self.build = git_build_info()
        stamp = dt.datetime.now(dt.timezone.utc).strftime("%Y%m%dT%H%M%SZ")
        commit = (self.build["commit"] or "unknown")[:9]
        self.run_id = f"{stamp}-{mode}-{self.validators}-{commit}"
        self.run_dir = Path(out_root).resolve() / self.run_id
        self.label = label or (
            f"LOCAL run: {self.validators} validators as processes on one machine. "
            "Not the 25-machine baseline; compare only with local runs on the same machine."
            if mode == "local" else
            f"MACHINES run: {self.validators} validators, one per machine of the inventory.")
        self.tx_records: list[dict[str, Any]] = []
        self.steps: list[dict[str, Any]] = []
        self.type_checks: list[dict[str, Any]] = []
        self.sequence_check: list[dict[str, Any]] = []
        self.chain: Chain | None = None
        self.block_facts: list[dict[str, Any]] = []
        self.storage_activation: dict[str, Any] | None = None

    # -- set-up -----------------------------------------------------------

    def make_hosts(self) -> list[Host]:
        if self.mode == "local":
            return [LocalHost(name=f"validator-{i}", address="127.0.0.1",
                              work_dir=str(self.run_dir / "hosts" / f"validator-{i}"))
                    for i in range(self.validators)]
        assert self.inventory is not None
        return list(ssh_hosts(self.inventory, self.validators, self.run_id))

    def make_chain(self, hosts: list[Host]) -> Chain:
        settings = NodeSettings.from_template(self.template.get("node", {}))
        if self.mode == "local":
            base = free_base_port(self.validators)
            p2p, rpc = base, base + 1000
        else:
            assert self.inventory is not None
            p2p, rpc = self.inventory.p2p_base_port, self.inventory.rpc_base_port
        return Chain(hosts=hosts, node_bin=self.node_bin, run_dir=self.run_dir,
                     chain_id=f"postfiat-perfsim-{self.run_id.lower()}", settings=settings,
                     p2p_base_port=p2p, rpc_base_port=rpc)

    # -- the steps --------------------------------------------------------

    def chain_height(self, endpoint: str) -> int:
        return int(PostFiatRpcClient(endpoint, timeout_seconds=30).status()["block_height"])

    def sequences(self, senders: list[Sender]) -> list[int | None]:
        values: list[int | None] = []
        for sender in senders:
            try:
                values.append(int(sender.client.account(sender.wallet.address).get("sequence", 0)))
            except Exception:  # noqa: BLE001 - the cross-check is skipped for this sender
                values.append(None)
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
        outcome = run_closed_loop(tx_type, senders, step=step["name"],
                                  transactions=step.get("transactions"),
                                  max_seconds=step.get("max_seconds"), stop_when=stop_when)
        records = [record.to_json() for record in outcome.pop("records")]
        outcome.update({"load": step.get("load"), "long_run": bool(step.get("long_run")),
                        "note": tx_type.note, "benchmark_id": tx_type.benchmark_id})
        confirmed = sum(1 for r in records if r["status"] == "confirmed")
        time.sleep(1.0)
        after = self.sequences(senders)
        on_chain = sum(b - a for a, b in zip(before, after) if a is not None and b is not None)
        self.sequence_check.append({"step": step["name"], "confirmed_by_driver": confirmed,
                                    "sequence_advance_on_chain": on_chain,
                                    "unseen_on_chain": max(0, on_chain - confirmed)})
        verdict = tx_type.verify(ctx, confirmed)
        if verdict is not None:
            verdict["check"] = f"{step['name']}: {verdict['check']}"
            self.type_checks.append(verdict)
        self.tx_records.extend(records)
        self.steps.append(outcome)
        self.log(f"[{utc()}] step {step['name']}: {confirmed} of {len(records)} confirmed in "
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
        stored record and its receipt ids. One block per step is kept whole."""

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
        assert self.chain is not None
        deadline = time.monotonic() + 90.0
        while True:
            states = []
            for endpoint in self.chain.endpoints:
                try:
                    status = PostFiatRpcClient(endpoint, timeout_seconds=30).status()
                    states.append({"height": status.get("block_height"),
                                   "state_root": status.get("state_root")})
                except Exception as error:  # noqa: BLE001
                    states.append({"height": None, "state_root": None, "error": str(error)[:200]})
            heights = [s["height"] for s in states]
            roots = {s["state_root"] for s in states}
            equal = len(set(heights)) == 1 and None not in heights
            if (equal and len(roots) == 1) or time.monotonic() > deadline:
                return {"heights": heights, "heights_equal": equal,
                        "state_roots_equal": equal and len(roots) == 1,
                        "distinct_state_roots": len(roots), "height": max(
                            (h for h in heights if h is not None), default=None),
                        "state_root": states[0]["state_root"] if len(roots) == 1 else None}
            time.sleep(1.0)

    # -- the whole run ----------------------------------------------------

    def execute(self) -> dict[str, Any]:
        for binary in (self.node_bin, self.sdk_bin):
            if not binary.is_file():
                raise ChainError(f"{binary} does not exist; build it or pass --build")
        self.run_dir.mkdir(parents=True, exist_ok=False)
        started = time.time_ns() // 1_000_000
        self.load_at_start = load_average()
        node_sha = sha256_file(self.node_bin)
        hosts = self.make_hosts()
        self.chain = chain = self.make_chain(hosts)
        self.log(f"run {self.run_id}\nfolder {self.run_dir}\nbinary {self.node_bin} "
                 f"sha256 {node_sha[:16]}…")
        end_state: dict[str, Any] = {}
        alive: dict[str, dict[str, bool]] = {}
        error: str | None = None
        try:
            chain.create_genesis()
            self.log(f"[{utc()}] deploying {self.validators} validators ({self.mode})")
            chain.deploy(node_sha)
            chain.start()
            self.log(f"[{utc()}] all validators ready")
            binaries = Binaries(node=str(self.node_bin), sdk=str(self.sdk_bin))
            deadline = float(self.template.get("tx_deadline_seconds", 180))
            faucet = Sender(binaries=binaries, wallet=load_key_wallet(chain.faucet_key_file),
                            endpoint=chain.endpoints[0], work_dir=self.run_dir / "client" / "faucet",
                            name="faucet", tx_deadline_seconds=deadline)
            ctx = Context(chain_id=chain.chain_id, binaries=binaries, endpoints=chain.endpoints,
                          work_dir=self.run_dir / "client", faucet=faucet,
                          tx_deadline_seconds=deadline)
            if chain.settings.storage == "transactional":
                self.log(f"[{utc()}] moving every validator to the transactional store")
                self.storage_activation = chain.activate_transactional_store(
                    lambda: faucet.must_send("setup_block", "transfer",
                                             {"to": fresh_address(), "amount": 100}),
                    self.statuses)
            chain.start_samplers()
            for step in self.template["steps"]:
                self.run_step(ctx, step)
            end_state = self.end_state()
            alive = chain.services_alive()
            self.log(f"[{utc()}] reading {end_state.get('height')} blocks over RPC")
            self.read_blocks(end_state.get("height") or 0)
        except Exception as failure:  # noqa: BLE001 - a failed run still leaves its record
            error = f"{type(failure).__name__}: {failure}"
            self.log(f"RUN FAILED: {error}")
        finally:
            try:
                chain.stop()
                chain.collect(self.run_dir / "validators")
                if self.mode == "machines" and not self.keep_remote:
                    chain.remove_remote()
            except Exception as failure:  # noqa: BLE001
                error = error or f"collect failed: {failure}"
        result = self.build_result(started, node_sha, end_state, alive, error)
        self.write(result)
        if self.mode == "local" and not self.keep_data and result["pass"]:
            # The validators' data folders are most of a run's size and hold
            # nothing the record needs. A failed run keeps them for a look.
            shutil.rmtree(self.run_dir / "hosts", ignore_errors=True)
        return result

    def build_result(self, started_ms: int, node_sha: str, end_state: dict[str, Any],
                     alive: dict[str, dict[str, bool]], error: str | None) -> dict[str, Any]:
        chain = self.chain
        assert chain is not None
        folder = self.run_dir / "validators"
        events = {host.name: metrics.read_jsonl(folder / host.name / "loop-events.jsonl")
                  for host in chain.hosts}
        loop = metrics.parse_loop_events(events)
        stored = metrics.index_blocks(self.block_facts)
        placement = metrics.receipt_placement(stored, self.tx_records)
        twice = placement["confirmed_twice"]
        by_step: dict[str, list[dict[str, Any]]] = {}
        for record in self.tx_records:
            by_step.setdefault(record["step"], []).append(record)
        steps = []
        for step in self.steps:
            numbers = metrics.step_numbers(step, by_step.get(step["step"], []), loop["blocks"], stored)
            numbers.update({"benchmark_id": step["benchmark_id"], "note": step["note"],
                            "long_run": step["long_run"], "stopped_early": step["stopped_early"]})
            steps.append(numbers)
        total_blocks = len(loop["blocks"])
        validators = []
        crashed = []
        for host in chain.hosts:
            samples = metrics.read_jsonl(folder / host.name / "samples.jsonl")
            numbers = metrics.validator_numbers(host.name, samples, total_blocks,
                                                loop["starts"].get(host.name, 0))
            numbers["machine"] = {key: value for key, value in host.facts.items()
                                  if key != "p2p_address"}
            validators.append(numbers)
            state = alive.get(host.name)
            expected_starts = (self.storage_activation or {}).get("expected_loop_starts", 1)
            if (state is not None and not all(state.values())) \
                    or numbers["loop_starts"] > expected_starts or numbers["node_down_samples"] > 0:
                crashed.append(host.name)
        long_step = next((s for s in self.steps if s["long_run"]), None)
        rule = self.template.get("long_run", {})
        long_run = None if long_step is None else metrics.long_run_numbers(
            long_step, loop["blocks"], stored, min_blocks=int(rule.get("min_blocks", 200)),
            max_rise_pct=float(rule.get("max_rise_pct", 20.0)))
        no_answer = sum(1 for r in self.tx_records
                        if r["status"] == "failed" and r.get("submit_unix_ms") is not None)
        unseen = sum(item["unseen_on_chain"] for item in self.sequence_check)
        no_stop = metrics.no_stop_check(loop["blocks"], self.steps)
        checks = metrics.build_checks(
            steps=steps, end_state=end_state, loop=loop, no_stop=no_stop,
            lost=no_answer + unseen + len(placement["confirmed_but_not_on_chain"]),
            twice=twice, crashed=crashed, long_run=long_run,
            type_checks=self.type_checks)
        next(c for c in checks if c["id"] == "C2")["detail"].update({
            "submitted_without_an_answer": no_answer,
            "confirmed_but_not_on_chain": placement["confirmed_but_not_on_chain"][:10],
            "confirmed_at_another_height": placement["confirmed_at_another_height"][:10],
            "blocks_read": len(stored), "sequence_cross_check": self.sequence_check})
        memory = [v["memory_peak_kb"]["both"] / 1024.0 for v in validators
                  if v["memory_peak_kb"]["both"]]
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
                              "status": "measured" if key in ran else "not_in_template",
                              "note": tx_type.note}
        counted = False
        template = {k: v for k, v in self.template.items() if not k.startswith("_")}
        ended = time.time_ns() // 1_000_000
        return {
            "schema": SCHEMA_RESULT,
            "run_id": self.run_id,
            "label": self.label,
            "mode": self.mode,
            "counted": counted,
            "rehearsal": True,
            "rehearsal_reason": (
                "a LOCAL run never counts: every validator shares one machine and loopback"
                if self.mode == "local" else
                "a run counts only when repairs R1 to R5 of network-benchmark-v1 are merged and "
                "the owner has accepted the simulator as R5"),
            "error": error,
            "started_utc": utc(started_ms),
            "ended_utc": utc(ended),
            "duration_s": round((ended - started_ms) / 1000.0, 1),
            "build": {**self.build, "node_binary_sha256": node_sha,
                      "sdk_binary_sha256": sha256_file(self.sdk_bin),
                      "binary_reported_revision": chain.binary_revision,
                      "build_profile": chain.build_profile,
                      "revision_matches_commit": bool(
                          chain.binary_revision and self.build["commit"]
                          and self.build["commit"].startswith(chain.binary_revision))},
            "template": {"name": template["name"], "sha256": self.template.get("_sha256"),
                         "content": template},
            "chain": {"chain_id": chain.chain_id, "genesis_hash": chain.genesis_hash,
                      "validators": chain.count, "faults_tolerated": (chain.count - 1) // 3,
                      "signature_scheme": "ML-DSA-65", "edition": 1,
                      "storage": chain.settings.storage,
                      "storage_activation": self.storage_activation},
            "settings_changed_from_defaults": chain.settings.changed_from_defaults(),
            # Other work on the client machine moves a LOCAL run's numbers.
            "client": {**client_facts(), "load_average_at_start": getattr(self, "load_at_start", None),
                       "load_average_at_end": load_average()},
            "transaction_types": types,
            "steps": steps,
            "long_run": long_run,
            "validators": validators,
            "memory_per_validator_mb": summarize(memory, digits=1),
            "chain_end": {**end_state, "blocks_made": total_blocks,
                          "failed_proposals": loop["failed_proposals"],
                          "view_changes": loop["view_changes"]},
            "checks": checks,
            "budgets_proposed": metrics.budget_table(steps, chain.count),
            "not_measured": NOT_MEASURED,
            "pass": error is None and all(check["pass"] for check in checks),
        }

    def write(self, result: dict[str, Any]) -> None:
        from .report import render_summary

        (self.run_dir / "result.json").write_text(json.dumps(result, indent=1, sort_keys=False) + "\n")
        with open(self.run_dir / "tx.jsonl", "w") as handle:
            for record in self.tx_records:
                handle.write(json.dumps(record, separators=(",", ":")) + "\n")
        manifest_keys = ("schema", "run_id", "label", "mode", "counted", "rehearsal",
                         "rehearsal_reason", "started_utc", "ended_utc", "build", "template",
                         "chain", "settings_changed_from_defaults", "client")
        manifest = {key: result[key] for key in manifest_keys}
        manifest["machines"] = [{"name": v["name"], **v["machine"]} for v in result["validators"]]
        manifest["steps"] = [{"name": s["name"], "started_utc": utc(s["started_unix_ms"]),
                              "ended_utc": utc(s["ended_unix_ms"])} for s in result["steps"]]
        (self.run_dir / "manifest.json").write_text(json.dumps(manifest, indent=1) + "\n")
        (self.run_dir / "summary.md").write_text(render_summary(result))
        self.log(f"result {self.run_dir / 'result.json'}\nsummary {self.run_dir / 'summary.md'}\n"
                 f"RESULT {'PASS' if result['pass'] else 'FAIL'}")
