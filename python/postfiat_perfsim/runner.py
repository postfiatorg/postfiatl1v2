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
import secrets
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path
from collections import Counter
from typing import Any, Callable

from postfiat_rpc.client import PostFiatRpcClient

from . import SCHEMA_RESULT, SCHEMA_TEMPLATE
from . import metrics
from .chain import (Chain, ChainError, NodeSettings, SCHEMA_RUN_STATE, close_tunnel_entry,
                    process_starttime as chain_process_starttime, reserve_base_port, sha256_file)
from .driver import LoadError, run_closed_loop
from .hosts import (Host, Inventory, LocalHost, default_runner, host_from_state, known_hosts_text,
                    ssh_hosts)
from .report import compare, expected_outcome, headline, types_headline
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


SCHEMA_BUILD_RECORD = "postfiat-performance-simulator-build-record-v1"
BUILD_RECORD_NAME = "postfiat-perfsim-build.json"
# Which benchmark edition (network-benchmark-v1, Section 1) a chain's formats
# belong to, read from the votes of the blocks the run made. None: a format
# this version of the simulator does not know.
EDITION_BY_ALGORITHM = {"ML-DSA-65": 1, "ML-DSA-87": 2}
TODAYS_VOTE_FORMAT = "postfiat-consensus-vote-v2"     # the schema of a vote in a block's quorum certificates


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


def short(commit: str | None) -> str:
    return (commit or "none")[:9]


def record_problems(build: dict[str, Any], binaries: dict[str, dict[str, Any]],
                    record: Any) -> list[str]:
    """Why the build record beside the binaries does not prove that they are
    the checkout's build. The record is written by `--build` and names the
    checkout it built from and the two files it made; anything else is none."""

    if not isinstance(record, dict) or record.get("schema") != SCHEMA_BUILD_RECORD:
        return ["the binaries have no build record beside them (they were built by hand, or by "
                "an older simulator), so the SDK cannot be shown to be the checkout's build: it "
                "reports no revision of its own"]
    problems = []
    if record.get("commit") != build.get("commit"):
        problems.append(f"the binaries were built from {short(record.get('commit'))}, the checkout "
                         f"is at {short(build.get('commit'))}")
    if record.get("commit_dirty"):
        problems.append("the binaries were built from a checkout with uncommitted changes to "
                        "tracked files")
    if record.get("checkout_changed_during_the_build"):
        problems.append("the checkout changed while the binaries were being built")
    for name, binary in binaries.items():
        if record.get(f"{name}_binary_sha256") != binary.get("sha256"):
            problems.append(f"the {name} binary at {binary.get('path')} is not the one the build "
                             "record names: something built it again since")
    return problems


def identity_problems(build: dict[str, Any], revision: str | None, *,
                      binaries: dict[str, dict[str, Any]] | None = None,
                      record: Any = None) -> list[str]:
    """Why the binaries cannot be called the build of the checkout. Empty when they can.

    The node is asked which revision it was built from. That is an eight-character
    git HEAD: a binary built from a modified checkout of that commit, or an SDK
    built from anywhere, still passes that check. So both binaries must also be
    named by the build record `--build` writes (see `record_problems`).
    Without `binaries` and `record` only the node's own answer is checked.
    """

    problems = []
    commit = build.get("commit")
    if not revision:
        problems.append("the binary reports no revision")
    if not commit:
        problems.append("the checkout has no git commit")
    if revision and commit and not commit.startswith(revision):
        problems.append(f"the binary was built from {revision}, the checkout is at {short(commit)}")
    if build.get("commit_dirty"):
        problems.append("the checkout has uncommitted changes to tracked files")
    if binaries is not None:
        problems += record_problems(build, binaries, record)
    return problems


def build_record_path(node_bin: Path) -> Path:
    return Path(node_bin).resolve().parent / BUILD_RECORD_NAME


def read_build_record(node_bin: Path) -> dict[str, Any] | None:
    """The record `--build` wrote beside the binaries, or None when there is none."""

    try:
        record = json.loads(build_record_path(node_bin).read_text())
    except (OSError, ValueError):
        return None
    return record if isinstance(record, dict) else None


def default_binary(name: str) -> Path:
    target = os.environ.get("CARGO_TARGET_DIR") or str(REPO_ROOT / "target")
    return Path(target) / "release" / name


def build_binaries() -> dict[str, Any]:
    """Build both binaries from the checkout in release mode, and write down
    what was built: the commit, whether the checkout was clean, and the SHA-256
    of the two files. A later run reads that record back, so it can say of the
    SDK, which reports nothing about itself, that it is the checkout's build."""

    before = git_build_info()
    subprocess.run(["cargo", "build", "--locked", "--release", "-p", "postfiat-node", "--bin",
                    "postfiat-node", "-p", "postfiat-rpc-sdk", "--bin", "postfiat-rpc-sdk"],
                   cwd=REPO_ROOT, check=True)
    after = git_build_info()
    node, sdk = default_binary("postfiat-node"), default_binary("postfiat-rpc-sdk")
    record = {"schema": SCHEMA_BUILD_RECORD, **before,
              "checkout_changed_during_the_build": before != after,
              "node_binary_sha256": sha256_file(node), "sdk_binary_sha256": sha256_file(sdk),
              "built_unix_ms": time.time_ns() // 1_000_000}
    build_record_path(node).write_text(json.dumps(record, indent=1, sort_keys=True) + "\n")
    return record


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


def utc_stamp() -> str:
    """The name of the present second in UTC."""
    return dt.datetime.now(dt.timezone.utc).strftime("%Y%m%dT%H%M%SZ")


def wait_for_next_second() -> None:
    now = time.time()
    time.sleep(1.0 - (now % 1.0) + 0.01)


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


def chain_formats(block_facts_list: list[dict[str, Any]]) -> dict[str, Any]:
    """The signature scheme and the vote format the chain actually used, read
    from the votes of the blocks the run made, with the benchmark edition they
    belong to. Nothing here is assumed: a new signature type shows up by name."""

    algorithms: Counter[str] = Counter()
    formats: Counter[str] = Counter()
    commits: Counter[str] = Counter()
    for facts in block_facts_list:
        algorithms.update(facts.get("signature_algorithms") or {})
        formats.update(facts.get("vote_schemas") or {})
        commits[facts.get("commit_schema") or "unknown"] += 1
    scheme = (next(iter(algorithms)) if len(algorithms) == 1 else
              (None if not algorithms else "mixed: " + ", ".join(f"{k} ({v})" for k, v in sorted(algorithms.items()))))
    vote_format = (None if not formats else next(iter(formats)) if len(formats) == 1
                   else "mixed: " + ", ".join(sorted(formats)))
    edition = None
    if scheme in EDITION_BY_ALGORITHM and vote_format == TODAYS_VOTE_FORMAT:
        edition = EDITION_BY_ALGORITHM[scheme]
    return {"signature_scheme": scheme, "signature_algorithms": dict(sorted(algorithms.items())),
            "vote_format": vote_format, "vote_schemas": dict(sorted(formats.items())),
            "commit_format": next(iter(commits)) if len(commits) == 1 else "mixed: " + ", ".join(sorted(commits)),
            "benchmark_edition": edition,
            "formats_read_from": "the votes of the blocks this run made; nothing is assumed"}


def end_state_of(states: list[dict[str, Any]]) -> dict[str, Any]:
    """Do the validators report one height and one state root? Every validator
    must give both: equal heights with no root are not one state."""

    heights = [s.get("block_height") for s in states]
    roots = {s.get("state_root") for s in states}
    equal = bool(heights) and len(set(heights)) == 1 and None not in heights
    real_roots = {root for root in roots if root}
    one_root = bool(states) and len(real_roots) == 1 and not (roots - real_roots)
    return {"heights": heights, "heights_equal": equal,
            "state_roots_equal": equal and one_root,
            "distinct_state_roots": len(real_roots),
            "height": max((h for h in heights if h is not None), default=None),
            "state_root": next(iter(real_roots)) if one_root else None}


def sequence_cross_check(step: str, senders: list[dict[str, Any]] | int, before: list[int | None],
                         after: list[int | None]) -> dict[str, Any]:
    """Each sender's sequence on the chain against what the driver saw that
    same sender confirm.

    Sender by sender and never as one sum: one sender that is a transaction
    short would hide behind another that is one ahead. A sender whose sequence
    could not be read is counted: it is not skipped. `senders` is a list of
    `{sender, confirmed}` in the order of `before` and `after`; a plain number
    is taken as one sender's confirmations.
    """

    if isinstance(senders, int):
        senders = [{"sender": None, "confirmed": senders}]
    rows, out_of_step = [], []
    unread = unseen = missing = 0
    for sender, was, now in zip(senders, before, after):
        advance = None if was is None or now is None else now - was
        confirmed = int(sender.get("confirmed") or 0)
        matches = None if advance is None else advance == confirmed
        rows.append({"sender": sender.get("sender"), "confirmed": confirmed,
                     "sequence_before": was, "sequence_after": now,
                     "sequence_advance": advance, "matches": matches})
        if advance is None:
            unread += 1
        elif advance > confirmed:
            unseen += advance - confirmed
            out_of_step.append({"sender": sender.get("sender"), "confirmed": confirmed,
                                "sequence_advance": advance})
        elif advance < confirmed:
            missing += confirmed - advance
            out_of_step.append({"sender": sender.get("sender"), "confirmed": confirmed,
                                "sequence_advance": advance})
    return {"step": step, "senders": rows, "unread": unread,
            "confirmed_by_driver": sum(row["confirmed"] for row in rows),
            "sequence_advance_on_chain": (None if unread else sum(r["sequence_advance"] for r in rows)),
            # Kept for readers of the first version: what the whole step advanced beyond its confirmations.
            "unseen_on_chain": unseen if not unread else 0, "missing_on_chain": missing,
            "senders_out_of_step": out_of_step}


def write_atomic(path: Path, text: str) -> None:
    """Write a file whole or not at all: a run killed midway leaves the old one.
    The temporary file is this call's own, so two writers never share one."""

    fd, name = tempfile.mkstemp(dir=str(path.parent), prefix=path.name + ".", suffix=".tmp")
    try:
        with os.fdopen(fd, "w") as handle:
            handle.write(text)
        os.replace(name, path)
    except BaseException:
        Path(name).unlink(missing_ok=True)
        raise


class Run:
    def __init__(self, *, template: dict[str, Any], mode: str, validators: int | None,
                 node_bin: Path, sdk_bin: Path, out_root: Path, inventory: Inventory | None = None,
                 label: str | None = None, keep_remote: bool = False, keep_data: bool = False,
                 allow_mismatch: bool = False, force_template: bool = False,
                 against: list[dict[str, Any]] | None = None,
                 log: Callable[[str], None] | None = None,
                 chain_factory: Callable[["Run", list[Host]], Chain] | None = None,
                 steps_runner: Callable[["Run"], None] | None = None,
                 identity_probe: Callable[[Path], dict[str, Any]] = binary_identity,
                 build_info: Callable[[], dict[str, Any]] = git_build_info,
                 build_record: Callable[[Path], dict[str, Any] | None] | None = None,
                 runner: Callable[..., Any] | None = None) -> None:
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
        self.against = list(against) if against else None
        self.comparison_report: dict[str, Any] | None = None
        self.extra_label = label
        self.log = log or (lambda message: print(message, flush=True))
        self.chain_factory = chain_factory
        self.steps_runner = steps_runner
        self.identity_probe = identity_probe
        self.build_record = build_record or read_build_record
        # How commands reach a host; the real ssh unless a test records them.
        self.runner = runner or default_runner
        self.build = build_info()
        self.out_root = Path(out_root).resolve()
        self.run_id = ""
        self.run_dir = self.out_root
        self.owns_dir = False        # true only once this run created its folder, and nothing is written elsewhere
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
        self._name_prefix = f"{self.mode}-{self.validators}-unknown"
        self._signals_seen: list[str] = []
        self._cleaning = False
        self._state_lock = threading.Lock()

    # -- identity ---------------------------------------------------------

    def establish_identity(self) -> None:
        """Name the run after the binary that will run, and refuse binaries that
        are not proven to be the checkout's build unless that was explicitly
        allowed."""

        told = self.identity_probe(self.node_bin)
        revision = told.get("revision")
        binaries = {
            "node": {"path": str(self.node_bin), "sha256": sha256_file(self.node_bin),
                     "reported_revision": revision, "reported_profile": told.get("profile")},
            # The SDK has no build script and reports nothing about where it came from.
            "sdk": {"path": str(self.sdk_bin), "sha256": sha256_file(self.sdk_bin),
                    "reported_revision": None},
        }
        record = self.build_record(self.node_bin)
        problems = identity_problems(self.build, revision, binaries=binaries, record=record)
        proven = not record_problems(self.build, binaries, record)
        for name, binary in binaries.items():
            binary["verified"] = (proven and not self.build.get("commit_dirty")
                                  and bool(revision) and (self.build["commit"] or "").startswith(revision)
                                  ) if name == "node" else proven
            binary["how"] = ("named by the build record of `performance-simulation run --build` "
                             "from this checkout, clean" if proven else
                             "no build record names it; its own reported revision is all there is")
        self.build.update({"node_binary_sha256": binaries["node"]["sha256"],
                           "sdk_binary_sha256": binaries["sdk"]["sha256"]})
        self.identity = {"binary_reported_revision": revision, "build_profile": told.get("profile"),
                         "identity_ok": not problems, "identity_problems": problems,
                         "mismatch_allowed": bool(problems) and self.allow_mismatch,
                         "build_record": record if isinstance(record, dict) else None,
                         "binaries": binaries}
        self._name_prefix = f"{self.mode}-{self.validators}-{revision or 'unknown'}"
        # A provisional name; the folder is this run's only once `claim_run_dir` made it.
        self.run_id = f"{utc_stamp()}-{self._name_prefix}"
        self.run_dir = self.out_root / self.run_id
        parts = []
        if problems:
            parts.append("THE BINARY IS NOT THE CHECKOUT'S BUILD (" + "; ".join(problems)
                         + "). Its numbers belong to the binaries named below, not to the checkout.")
        parts.append(base_label(self.mode, self.validators))
        if self.extra_label:
            parts.append(self.extra_label)   # added after the fixed line, never in its place
        self.label = " ".join(parts)
        if problems and not self.allow_mismatch:
            raise IdentityError(
                "the binaries are not proven to be the build of this checkout: " + "; ".join(problems)
                + ". Build them with `scripts/performance-simulation run --build` and commit your "
                "changes, or pass --allow-mismatch to run anyway; the result will say so in its "
                "first line.")

    def claim_run_dir(self) -> None:
        """Make the run's folder, and only ever write inside a folder made here.

        Exclusive: two runs of one second do not share a name, because the
        second one waits for the next second. A run that cannot make a folder
        of its own writes nothing into anybody else's."""

        for _ in range(30):
            self.run_id = f"{utc_stamp()}-{self._name_prefix}"
            self.run_dir = self.out_root / self.run_id
            try:
                self.run_dir.mkdir(parents=True, exist_ok=False)
            except FileExistsError:
                wait_for_next_second()
                continue
            self.owns_dir = True
            return
        raise ChainError(f"no run folder of its own could be made under {self.out_root}: "
                         f"{self.run_dir} is there and is not this run's")

    # -- set-up -----------------------------------------------------------

    def make_hosts(self) -> list[Host]:
        if self.mode == "local":
            return [LocalHost(name=f"validator-{i}", address="127.0.0.1",
                              work_dir=str(self.run_dir / "hosts" / f"validator-{i}"))
                    for i in range(self.validators)]
        assert self.inventory is not None
        known = self.run_dir / "known_hosts"
        known.write_text(known_hosts_text(self.inventory, self.validators))
        return list(ssh_hosts(self.inventory, self.validators, self.run_id, runner=self.runner,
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
        chain_id = f"postfiat-perfsim-{self.run_id.lower()}"
        return Chain(hosts=hosts, node_bin=self.node_bin, run_dir=self.run_dir,
                     chain_id=chain_id, settings=settings,
                     p2p_base_port=p2p, rpc_base_port=rpc,
                     service_limit_s=service_limit_seconds(self.template),
                     owner_token=f"{chain_id}:{secrets.token_hex(8)}")

    def write_state(self) -> None:
        """`stop RUN` works from this file alone, so it is whole at every moment."""

        if self.chain is not None and self.owns_dir:
            with self._state_lock:      # hosts are served in parallel and each change rewrites the file
                write_atomic(self.run_dir / "run-state.json",
                             json.dumps(self.chain.state(), indent=1) + "\n")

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

    def one_block(self) -> None:
        self.faucet.must_send("setup_block", "transfer", {"to": fresh_address(), "amount": 100})

    def run_step(self, ctx: Context, step: dict[str, Any]) -> None:
        assert self.chain is not None
        tx_type = make_type(step["type"], step.get("options"))
        self.log(f"[{utc()}] step {step['name']}: preparing {step['senders']} sender(s) "
                 f"for {tx_type.key}")
        senders = tx_type.prepare(ctx, step["senders"], per_sender_budget(step))
        time.sleep(1.0)  # let the last set-up block reach every validator
        before = self.sequences(senders)
        stop_when = None
        # A step that ends at a block count asks the chain's height about once a
        # second. What it asked and what it saw are kept: a step that ran into
        # its time limit while the RPC would not answer says so.
        watch = {"start_height": None, "target_height": None, "last_height_seen": None,
                 "polls": 0, "failed_polls": 0, "last_error": None}
        if step.get("blocks"):
            endpoint = self.chain.endpoints[0]
            watch["start_height"] = self.chain_height(endpoint)
            target = watch["start_height"] + step["blocks"]
            watch["target_height"] = target
            last = {"at": 0.0, "done": False}

            def stop_when() -> bool:
                if not last["done"] and time.monotonic() - last["at"] >= 1.0:
                    last["at"] = time.monotonic()
                    try:
                        watch["last_height_seen"] = self.chain_height(endpoint)
                        watch["polls"] += 1
                        last["done"] = watch["last_height_seen"] >= target
                    except Exception as error:  # noqa: BLE001 - a busy RPC is asked again, and it is counted
                        watch["failed_polls"] += 1
                        watch["last_error"] = f"{type(error).__name__}: {error}"[:200]
                return last["done"]

        self.log(f"[{utc()}] step {step['name']}: load starts")
        # What the step was asked for (not the block target of `stop_when` above: that one is a height).
        asked = {"transactions": step.get("transactions"), "blocks": step.get("blocks"),
                 "max_seconds": step.get("max_seconds")}
        outcome = {"step": step["name"], "type": tx_type.key, "senders": step["senders"],
                   "load": step.get("load"), "long_run": bool(step.get("long_run")),
                   "note": tx_type.note, "benchmark_id": tx_type.benchmark_id,
                   "started_unix_ms": time.time_ns() // 1_000_000, "stopped_early": True,
                   "workload": {"target": asked, "claimed": None, "recorded": None,
                                "complete": False, "stop_reason": "not_started", "worker_errors": 0}}

        def keep(record) -> None:
            # Kept as they arrive: an interrupted step still leaves its records.
            self.tx_records.append(record.to_json())

        self.steps.append(outcome)
        try:
            done = run_closed_loop(tx_type, senders, step=step["name"],
                                   transactions=step.get("transactions"),
                                   max_seconds=step.get("max_seconds"), stop_when=stop_when,
                                   blocks=step.get("blocks"), on_record=keep)
            outcome.update({"started_unix_ms": done["started_unix_ms"],
                            "stopped_early": done["stopped_early"], "workload": done["workload"]})
        except LoadError as error:
            # A sender broke off. Every claim it had is recorded above; the run fails here.
            outcome["stopped_early"] = True
            outcome["workload"].update({"claimed": error.claimed, "recorded": error.recorded,
                                        "complete": False, "stop_reason": "worker_error",
                                        "worker_errors": len(error.errors)})
            raise
        finally:
            outcome["ended_unix_ms"] = time.time_ns() // 1_000_000
            if watch["start_height"] is not None:
                outcome["block_target"] = watch
        confirmed = sum(1 for r in self.tx_records
                        if r["step"] == step["name"] and r["status"] == "confirmed")
        attempted = sum(1 for r in self.tx_records if r["step"] == step["name"])
        time.sleep(1.0)
        after = self.sequences(senders)
        per_sender = Counter(r["sender"] for r in self.tx_records
                             if r["step"] == step["name"] and r["status"] == "confirmed")
        self.sequence_check.append(sequence_cross_check(
            step["name"], [{"sender": sender.wallet.address, "confirmed": per_sender[sender.wallet.address]}
                           for sender in senders], before, after))
        verdict = tx_type.verify(ctx, confirmed)
        if verdict is not None:
            verdict["check"] = f"{step['name']}: {verdict['check']}"
            self.type_checks.append(verdict)
        workload = outcome["workload"]
        note = ""
        if not workload["complete"]:
            note = (f"; WORKLOAD NOT COMPLETE ({workload['claimed']} claimed, "
                    f"{workload['recorded']} recorded, ended by {workload['stop_reason']})")
            if "block_target" in outcome:
                watch = outcome["block_target"]
                note += (f"; block target {watch['target_height']} from {watch['start_height']}: "
                         f"{watch['polls']} height polls, {watch['failed_polls']} failed, last height "
                         f"seen {watch['last_height_seen']}"
                         + (f", last error {watch['last_error']}" if watch["last_error"] else ""))
        self.log(f"[{utc()}] step {step['name']}: {confirmed} of {attempted} confirmed in "
                 f"{(outcome['ended_unix_ms'] - outcome['started_unix_ms']) / 1000:.1f} s{note}")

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
            state = end_state_of(self.statuses())
            if (state["heights_equal"] and state["state_roots_equal"]) or time.monotonic() > deadline:
                return state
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
        self.faucet = faucet = Sender(
            binaries=binaries, wallet=load_key_wallet(chain.faucet_key_file),
            endpoint=chain.endpoints[0], work_dir=self.run_dir / "client" / "faucet",
            name="faucet", tx_deadline_seconds=deadline)
        ctx = Context(chain_id=chain.chain_id, binaries=binaries, endpoints=chain.endpoints,
                      work_dir=self.run_dir / "client", faucet=faucet,
                      tx_deadline_seconds=deadline)

        if chain.settings.storage == "transactional":
            self.log(f"[{utc()}] moving every validator to the transactional store")
            self.storage_activation = chain.activate_transactional_store(self.one_block, self.statuses)
        # A few blocks before anything is measured: the first step is not the
        # one that finds every service cold after its start.
        for _ in range(int(self.template.get("warm_up_transactions", 5))):
            self.one_block()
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
        self.run_id = f"{utc_stamp()}-{self.mode}-{self.validators}-unknown"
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
            self.claim_run_dir()
            hosts = self.make_hosts()
            self.chain = chain = self.make_chain(hosts)
            chain.on_change = self.write_state
            # Written before anything starts: `stop RUN` works from this alone.
            self.write_state()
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
            if not self.owns_dir:
                # Refused before it had a folder of its own: it gets one now for its result, and
                # writes nothing into a folder that is another run's.
                try:
                    self.claim_run_dir()
                except Exception:  # noqa: BLE001 - reported below with the original error
                    error += f"; and no run folder could be made under {self.out_root}"
            self.log(f"RUN {'INTERRUPTED' if self.interrupted else 'FAILED'}: {error}")
        self._cleaning = True
        result = None
        try:
            # Only what this run made itself is collected, stopped or removed: a run refused
            # before its deploy has made nothing on any host and changes nothing there.
            if self.chain is not None and self.owns_dir:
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
                comparison_report = None
                if self.against and result.get("outcome") in ("PASS", "NOT DECIDED"):
                    comparison_report = compare(result, self.against)
                    self.comparison_report = comparison_report
                    self._attach_comparison(result, comparison_report)
                self.write(result, comparison=comparison_report)
            except BaseException as failure:  # noqa: BLE001 - a result file is always written
                result = self.minimal_result(started, node_sha, error,
                                             f"{type(failure).__name__}: {failure}")
                self.write(result, summary=False)
            if not self.keep_data and self.owns_dir:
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
                      "sdk_binary_sha256": self.build.get("sdk_binary_sha256"), **self.identity},
            "template": {"name": template["name"], "sha256": self.template.get("_sha256"),
                         "content": template},
            # Other work on the client machine moves a LOCAL run's numbers.
            "client": {**client_facts(), "load_average_at_start": getattr(self, "load_at_start", None),
                       "load_average_at_end": load_average()},
            "transaction_types": types,
            "clean_up": self.clean_up,
            "not_measured": NOT_MEASURED,
        }

    @staticmethod
    def outcome_of(result: dict[str, Any]) -> tuple[str, list[str]]:
        """PASS, FAIL, NOT DECIDED or INTERRUPTED, and the checks that could not be decided."""

        if result.get("interrupted"):
            return "INTERRUPTED", []
        undecidable = [c["id"] for c in result.get("checks", []) if c.get("undecidable")]
        if result.get("error") or any(not c["pass"] and not c.get("undecidable") for c in result.get("checks", [])):
            return "FAIL", undecidable
        if undecidable or not result["pass"]:
            return "NOT DECIDED", undecidable
        return "PASS", []

    def minimal_result(self, started_ms: int, node_sha: str | None, error: str | None,
                       build_error: str) -> dict[str, Any]:
        result = self.header(started_ms, node_sha, error or build_error)
        result.update({"result_incomplete": build_error, "steps": [], "validators": [],
                       "checks": [], "pass": False, "outcome": "FAIL", "undecidable": []})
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
            outcome, undecidable = self.outcome_of(result)
            result.update(outcome=outcome, undecidable=undecidable)
            return result
        collected = self.collected()
        m2_withheld = m2_withheld_reason(self.clocks) if self.mode == "machines" else None
        numbers = metrics.evaluate(
            validator_names=collected["names"], steps_raw=self.steps, tx_records=self.tx_records,
            loop_events=collected["loop_events"], block_facts_list=self.block_facts,
            samples=collected["samples"], end_state=end_state, alive=alive,
            sequence_check=self.sequence_check, type_checks=self.type_checks,
            rules={"long_run": self.template.get("long_run", {}),
                   "max_unconfirmed_pct": self.template.get("max_unconfirmed_pct", 1.0),
                   "sample_interval_s": chain.settings.sample_interval_s},
            expected_loop_starts=(self.storage_activation or {}).get("expected_loop_starts", 1),
            m2_withheld=m2_withheld,
            clocks=({entry["host"]: entry for entry in self.clocks} if self.mode == "machines" else None))
        for item, host in zip(numbers["validators"], chain.hosts):
            item["machine"] = {key: value for key, value in host.facts.items()
                               if key != "p2p_address"}
        checks = numbers["checks"]
        if self.clean_up["problems"]:
            checks.append({"id": "C10", "rule": "everything the run started was stopped, collected and removed",
                           "pass": False,
                           "detail": self.clean_up})
        result.update({
            "chain": {"chain_id": chain.chain_id, "genesis_hash": chain.genesis_hash,
                      "validators": chain.count, "faults_tolerated": (chain.count - 1) // 3,
                      "storage": chain.settings.storage,
                      "storage_activation": self.storage_activation,
                      "service_limit_s": chain.service_limit_s,
                      "protocol_version": getattr(chain, "protocol_version", None),
                      **chain_formats(self.block_facts)},
            "settings_changed_from_defaults": chain.settings.changed_from_defaults(),
            "clocks": {"limit_ms": CLOCK_LIMIT_MS, "validators": self.clocks,
                       "m2_withheld": m2_withheld,
                       "error_ms_at_most": numbers["clock_error_ms_at_most"]},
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
        outcome, undecidable = self.outcome_of(result)
        result.update(outcome=outcome, undecidable=undecidable)
        return result

    def write(self, result: dict[str, Any], *, summary: bool = True,
              comparison: dict[str, Any] | None = None) -> None:
        from .report import render_summary

        if not self.owns_dir:
            self.claim_run_dir()
        write_atomic(self.run_dir / "result.json",
                     json.dumps(result, indent=1, sort_keys=False, allow_nan=False) + "\n")
        with open(self.run_dir / "tx.jsonl", "w") as handle:
            for record in self.tx_records:
                handle.write(json.dumps(record, separators=(",", ":"), allow_nan=False) + "\n")
        if comparison is not None:
            write_atomic(self.run_dir / "comparison.json",
                         json.dumps(comparison, indent=1, allow_nan=False) + "\n")
        if summary:
            manifest_keys = ("schema", "run_id", "label", "types_headline", "mode", "counted",
                             "rehearsal", "rehearsal_reason", "interrupted", "outcome", "pass",
                             "started_utc", "ended_utc", "build", "template", "chain",
                             "settings_changed_from_defaults", "client", "clocks", "clean_up")
            manifest = {key: result.get(key) for key in manifest_keys}
            if result.get("comparison"):
                manifest["comparison"] = {k: v for k, v in result["comparison"].items() if k != "rows"}
            manifest["machines"] = [{"name": v["name"], **v.get("machine", {})}
                                    for v in result["validators"]]
            manifest["steps"] = [{"name": s["name"], "started_utc": utc(s["started_unix_ms"]),
                                  "ended_utc": utc(s["ended_unix_ms"])} for s in result["steps"]]
            write_atomic(self.run_dir / "manifest.json",
                         json.dumps(manifest, indent=1, allow_nan=False) + "\n")
            write_atomic(self.run_dir / "summary.md", render_summary(result))
        outcome = result.get("outcome") or ("INTERRUPTED" if result.get("interrupted")
                                            else ("PASS" if result["pass"] else "FAIL"))
        failed = [c["id"] for c in result.get("checks", []) if not c["pass"]]
        if outcome == "INTERRUPTED":
            verdict = "INTERRUPTED (FAIL)"
        elif outcome == "NOT DECIDED":
            verdict = "NOT DECIDED (neither passed nor failed: not a pass)"
        else:
            verdict = outcome
        self.log(f"result {self.run_dir / 'result.json'}\n{result['label']}\n"
                 f"{result['types_headline']}\n"
                 f"RESULT {verdict}" + (f" (failed checks: {', '.join(failed)})" if failed else "")
                 + (f" ({result['error']})" if result.get("error") else ""))

    @staticmethod
    def _attach_comparison(result: dict[str, Any], report: dict[str, Any]) -> None:
        result["comparison"] = {
            "verdict": report["verdict"], "exit_code": report["exit_code"],
            "headline": headline(report), "compared_utc": utc(),
            "reference_run_ids": report["old"], "new_run_ids": report["new"],
            "same_binary": report["same_binary"],
            "times_judged_against_a_measured_spread": report.get("times_judged_against_a_measured_spread"),
            "regressions": [row for row in report["rows"]
                            if row["verdict"] in ("worse", "missing", "different workload") and row["decides"]],
            "not_judged": [{"number": row["number"], "reason": row.get("reason")} for row in report["rows"]
                           if row["verdict"] == "not decided"],
            "rows_not_judged": report["not_decided"], "rows_worse": report["worse_that_decide"],
            "rows_judged": report["rows_judged"], "rows_listed": report.get("rows_listed", 0),
            "not_judged_by_kind": report.get("not_enough_evidence_by_kind") or {},
            "rows": report["rows"],
        }
        # The outcome is the stricter of the run's own result and the comparison (the one rule
        # `result_problems` holds a result file to when it is read back).
        result["outcome"] = expected_outcome(result)

    def record_comparison(self, report: dict[str, Any]) -> dict[str, Any]:
        """Put what the comparison said into the result file, the summary and the
        manifest, so that whatever reads `result.json` sees the comparison and
        not only the run's own checks."""

        result = json.loads((self.run_dir / "result.json").read_text())
        self._attach_comparison(result, report)
        self.write(result, comparison=report)
        return result


def _valid_saved_service_identity(ident: Any, owner_token: str) -> bool:
    if not isinstance(ident, dict):
        return False
    pid, start, sid = ident.get("pid"), ident.get("starttime"), ident.get("session")
    boot_id, saved_tok = ident.get("boot_id"), ident.get("owner_token")
    if not (isinstance(pid, int) and not isinstance(pid, bool) and pid > 0):
        return False
    if not (isinstance(start, int) and not isinstance(start, bool) and start >= 0):
        return False
    if sid != pid:
        return False
    if not isinstance(boot_id, str) or not boot_id.strip():
        return False
    if saved_tok is not None and saved_tok != owner_token:
        return False
    return True


def stop_run(run_dir: Path, *, remove_remote: bool = False, runner=default_runner,
             log: Callable[[str], None] = print) -> list[dict[str, Any]]:
    """Stop every service of a run, from its folder alone (`run-state.json`).

    For a run whose simulator died without cleaning up (kill -9, power loss).
    Every stop, signal, tunnel close and folder removal verifies the saved
    identity tokens written when this run started the thing (`owner_token`,
    `boot_id`, saved `(pid, starttime, session)`, `POSTFIAT_PERFSIM_OWNER`,
    `POSTFIAT_PERFSIM_TUNNEL_OWNER`, and `.perfsim-owner`). A host is reported
    `stopped` ONLY after confirming every tracked service is gone; otherwise
    recovery reports failure, retains the service entry in `run-state.json`,
    and preserves logs and remote folders.
    """

    state_path = Path(run_dir) / "run-state.json"
    state = json.loads(state_path.read_text())
    if state.get("schema") != SCHEMA_RUN_STATE:
        raise ValueError(
            f"{run_dir}/run-state.json uses schema {state.get('schema')!r} (expected {SCHEMA_RUN_STATE}), "
            "which was written before per-run identity tokens and boot IDs were saved, so "
            "nothing can tell these services from any other process. Nothing is signalled; every "
            "service of a run ends by itself at its time limit.")
    owner_token = state.get("owner_token")
    if not isinstance(owner_token, str) or not owner_token.strip():
        raise ValueError(f"{run_dir}/run-state.json lacks a valid `owner_token`; refusing recovery")

    def save_state() -> None:
        write_atomic(state_path, json.dumps(state, indent=1, allow_nan=False) + "\n")

    problems: list[dict[str, Any]] = []
    for entry in state["hosts"]:
        host = host_from_state(entry, runner=runner, owner_token=owner_token)
        uncertain_services = set(entry.get("services_uncertain") or ())
        identities = entry.get("service_identities")
        if not isinstance(identities, dict):
            identities = {}
        remaining_services: list[str] = []
        host_stop_failed = False
        for name in list(entry.get("services", [])):
            allow_absent = name in uncertain_services
            saved_ident = identities.get(name)
            if not allow_absent and not _valid_saved_service_identity(saved_ident, owner_token):
                host_stop_failed = True
                remaining_services.append(name)
                problems.append({
                    "host": host.name, "phase": f"stop {name}",
                    "error": "missing or invalid saved service identity in run-state.json; refusing to trust path",
                })
                continue
            expected_ident = saved_ident if _valid_saved_service_identity(saved_ident, owner_token) else None
            term_ok = True
            refused = False
            try:
                host.sh(host.stop_script(name, "TERM", allow_absent=allow_absent,
                                         expected_identity=expected_ident, owner_token=owner_token),
                        timeout=60.0)
            except Exception as error:  # noqa: BLE001 - the other hosts are still stopped
                term_ok = False
                err_text = str(error)[:200]
                problems.append({"host": host.name, "phase": f"term {name}", "error": err_text})
                if "command failed (4)" in err_text or "command failed (5)" in err_text:
                    refused = True
            if refused:
                host_stop_failed = True
                remaining_services.append(name)
                continue
            deadline = time.monotonic() + 30.0
            while term_ok and time.monotonic() < deadline and host.alive(
                    name, expected_identity=expected_ident, owner_token=owner_token):
                time.sleep(0.3)
            try:
                host.sh(host.stop_script(name, "KILL", allow_absent=allow_absent,
                                         expected_identity=expected_ident, owner_token=owner_token),
                        timeout=60.0)
            except Exception as error:  # noqa: BLE001
                host_stop_failed = True
                remaining_services.append(name)
                problems.append({"host": host.name, "phase": f"kill {name}",
                                 "error": str(error)[:200]})
            else:
                uncertain_services.discard(name)
                if isinstance(entry.get("service_identities"), dict):
                    entry["service_identities"].pop(name, None)
        entry["services"] = remaining_services
        if "services_uncertain" in entry:
            entry["services_uncertain"] = sorted(uncertain_services)
        save_state()
        if host_stop_failed or remaining_services:
            if remove_remote and host.kind != "local" and (entry.get("created") or entry.get("created_uncertain")):
                problems.append({
                    "host": host.name, "phase": "remove",
                    "error": "skipped removal to preserve identity files and logs because a service could not be stopped",
                })
                log(f"{host.name}: stop failed; remote folder and logs preserved for retry")
            else:
                log(f"{host.name}: stop failed; logs and state preserved for retry")
        elif remove_remote and host.kind != "local" and (entry.get("created") or entry.get("created_uncertain")):
            script = host.remove_script(owner_token=owner_token)
            try:
                host.sh(script, timeout=120.0)
            except Exception as error:  # noqa: BLE001
                problems.append({"host": host.name, "phase": "remove", "error": str(error)[:200]})
                log(f"{host.name}: stop verified, removal failed; remote folder preserved")
            else:
                entry["created"] = False
                if "created_uncertain" in entry:
                    entry["created_uncertain"] = False
                save_state()
                log(f"{host.name}: stopped and removed")
        else:
            log(f"{host.name}: stopped")
    remaining_tunnels: list[dict[str, Any]] = []
    for entry in list(state.get("tunnels", [])):
        problem = close_tunnel_entry(entry)
        if problem is not None:
            remaining_tunnels.append(entry)
            problems.append({"host": entry.get("host"), "phase": "close the RPC forward",
                             "error": problem})
    state["tunnels"] = remaining_tunnels
    save_state()
    return problems
