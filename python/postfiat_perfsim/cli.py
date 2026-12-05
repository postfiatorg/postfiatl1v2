"""`scripts/performance-simulation`: run, summary, compare, stop, templates, plan."""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
from pathlib import Path

from . import SCHEMA_RESULT
from .hosts import known_hosts_text, load_inventory, ssh_hosts
from .report import compare, headline, render_compare, render_summary, result_problems
from .runner import (DEFAULT_TEMPLATE, REPO_ROOT, TEMPLATE_DIR, Run, build_binaries,
                     default_binary, load_template, service_limit_seconds, stop_run)
from .senders import STUBS


def load_result(path: str) -> dict:
    """A result file, read back and checked against itself. One that disagrees
    with its own counts, checks or workload is refused: a comparison must not
    read a number out of it as if it were a result."""

    target = Path(path)
    if target.is_dir():
        target = target / "result.json"
    result = json.loads(target.read_text())
    if not isinstance(result, dict) or result.get("schema") != SCHEMA_RESULT:
        raise SystemExit(f"{target} is not a {SCHEMA_RESULT} file")
    problems = result_problems(result)
    if problems:
        raise ValueError(f"{target} is not a consistent result file and cannot be compared: "
                         + "; ".join(problems))
    return result


def run_exit_code(result: dict) -> int:
    """0 PASS, 1 FAIL, 3 NOT DECIDED (a check could not be decided), 130 after an interrupt."""
    if result.get("interrupted"):
        return 130
    if result.get("outcome") in (None, "PASS", "FAIL"):
        return 0 if result.get("pass") is True and not result.get("error") else 1
    return 3


def cmd_run(args: argparse.Namespace) -> int:
    # No template named: the quick local one in LOCAL mode. A bare `run` never
    # starts 25 validators on the machine it is typed on.
    template = load_template(args.template or DEFAULT_TEMPLATE[args.mode])
    if args.build:
        build_binaries()
    node_bin = Path(args.bin) if args.bin else default_binary("postfiat-node")
    sdk_bin = Path(args.sdk_bin) if args.sdk_bin else node_bin.parent / "postfiat-rpc-sdk"
    if not node_bin.is_file() or not sdk_bin.is_file():
        raise SystemExit(
            f"missing {node_bin} or {sdk_bin}.\n"
            "Build them with `--build`. That is also the only way a run can show that the SDK "
            "is this checkout's build: the SDK reports no revision of its own, so binaries built "
            "by hand need --allow-mismatch and their results cannot be compared.\n"
            "  cargo build --locked --release -p postfiat-node -p postfiat-rpc-sdk\n"
            "and pass --bin when CARGO_TARGET_DIR is not set.")
    inventory = load_inventory(Path(args.inventory)) if args.inventory else None
    if args.mode == "machines" and inventory is None:
        raise SystemExit("--mode machines needs --inventory FILE")
    # The earlier runs are read and checked before anything starts: a reference
    # that is not a consistent result stops the run here, not after twenty minutes.
    against = [load_result(path) for path in args.against or []]
    run = Run(template=template, mode=args.mode, validators=args.validators, node_bin=node_bin,
              sdk_bin=sdk_bin, out_root=Path(args.out), inventory=inventory, label=args.label,
              keep_remote=args.keep_remote, keep_data=args.keep_data,
              allow_mismatch=args.allow_mismatch, force_template=args.force_template,
              against=against or None)
    if args.commit and not (run.build["commit"] or "").startswith(args.commit):
        raise SystemExit(f"the checkout is at {run.build['commit']}, not at {args.commit}")
    result = run.execute()
    code = run_exit_code(result)
    report = getattr(run, "comparison_report", None)
    if against and report is None and code in (0, 3):
        report = compare(result, against)
        run.record_comparison(report)
    if report is not None:
        sys.stdout.write(render_compare(report))
        print(f"COMPARE {headline(report)}")
        return report["exit_code"]
    if against:
        # The run failed or was interrupted, so there is nothing to compare: say so, and point at the result.
        print(f"COMPARE not made: the run itself ended {result.get('outcome', 'FAIL')}; its result "
              f"is in {run.run_dir / 'result.json'}", file=sys.stderr)
    return code


def cmd_summary(args: argparse.Namespace) -> int:
    sys.stdout.write(render_summary(load_result(args.result)))
    return 0


def cmd_compare(args: argparse.Namespace) -> int:
    new = [load_result(args.new)] + [load_result(p) for p in args.new_repeat or []]
    old = [load_result(args.old)] + [load_result(p) for p in args.old_repeat or []]
    report = compare(new, old)
    sys.stdout.write(json.dumps(report, indent=1, allow_nan=False) + "\n" if args.json else render_compare(report))
    print(f"COMPARE {headline(report)}", file=sys.stderr)
    return report["exit_code"]


def cmd_stop(args: argparse.Namespace) -> int:
    problems = stop_run(Path(args.run), remove_remote=args.remove_remote)
    for problem in problems:
        print(f"NOT DONE {problem['host']} {problem['phase']}: {problem['error']}", file=sys.stderr)
    return 1 if problems else 0


def cmd_templates(args: argparse.Namespace) -> int:
    for path in sorted(TEMPLATE_DIR.glob("*.json")):
        template = load_template(str(path))
        steps = ", ".join(step["name"] for step in template["steps"])
        print(f"{template['name']}: {template['validators']} validators, "
              f"{template['intended_mode']} mode\n  {template.get('description', '')}\n"
              f"  steps: {steps}")
    print(f"\ndefault template: {DEFAULT_TEMPLATE['local']} in LOCAL mode, "
          f"{DEFAULT_TEMPLATE['machines']} in MACHINES mode")
    print("\ntypes without a sender yet (listed as `stubbed` in every result):")
    for stub in STUBS.values():
        print(f"  {stub.benchmark_id} {stub.key}: {stub.reason}")
    return 0


def cmd_plan(args: argparse.Namespace) -> int:
    """Print every command MACHINES mode would send to each host, in the order
    it sends them. Contacts no machine."""

    from .chain import Chain, NodeSettings

    template = load_template(args.template or DEFAULT_TEMPLATE["machines"])
    inventory = load_inventory(Path(args.inventory))
    count = args.validators or template["validators"]
    hosts = ssh_hosts(inventory, count, "RUN_ID", known_hosts_file="runs/RUN_ID/known_hosts")
    chain = Chain(hosts=hosts, node_bin=Path("postfiat-node"), run_dir=Path("runs/RUN_ID"),
                  chain_id="postfiat-perfsim-RUN_ID",
                  settings=NodeSettings.from_template(template.get("node", {})),
                  p2p_base_port=inventory.p2p_base_port, rpc_base_port=inventory.rpc_base_port,
                  service_limit_s=service_limit_seconds(template))
    print(f"{count} validators, one per machine; nothing below is run by `plan`.\n"
          f"Every service runs under `timeout {chain.service_limit_s}` and ends by itself then.\n"
          "Host keys are pinned: runs/RUN_ID/known_hosts would hold\n")
    print(known_hosts_text(inventory, count))
    for index, host in enumerate(hosts):
        print(f"## {host.name} = {host.facts['inventory_name']} ({host.target})")
        for title, command in chain.plan_lines(index):
            print(f"{title}:\n  {command}")
        print()
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        prog="performance-simulation",
        description="The standing performance simulator of the Post Fiat L1 "
                    "(docs/specs/performance-simulator-v1.md).")
    sub = parser.add_subparsers(dest="command", required=True)

    run = sub.add_parser("run", help="make a new test chain, load it, write the result file")
    run.add_argument("--template", "--profile",
                     help="a template name or file (default: local-6 in LOCAL mode, "
                          "default-25 in MACHINES mode)")
    run.add_argument("--mode", choices=("local", "machines"), default="local",
                     help="local: validators as processes on this machine; machines: one per host of --inventory")
    run.add_argument("--validators", "--size", type=int, help="override the template's validator count")
    run.add_argument("--inventory", "--hosts", help="the ordered host list of MACHINES mode")
    run.add_argument("--bin", help="postfiat-node built from the commit under test")
    run.add_argument("--sdk-bin", help="postfiat-rpc-sdk (default: beside --bin)")
    run.add_argument("--build", action="store_true", help="build both binaries in release mode first")
    run.add_argument("--out", default=str(REPO_ROOT / "runs"), help="where run folders go (default: runs/)")
    run.add_argument("--commit", help="refuse to run unless the checkout is at this commit")
    run.add_argument("--allow-mismatch", action="store_true",
                     help="run although the binaries are not proven to be the checkout's build "
                          "(another revision, uncommitted changes, or no build record from --build); "
                          "the result says so in its first line and cannot be compared")
    run.add_argument("--force-template", action="store_true",
                     help="run a template in a mode it was not made for")
    run.add_argument("--against", action="append", metavar="RESULT",
                     help="after a passing run, compare it with this earlier result (a run folder "
                          "or a result.json); repeat the flag for separate earlier runs. The "
                          "verdict and the run ids are written into the run's result.json")
    run.add_argument("--label", help="text added after the fixed first line of the result")
    run.add_argument("--keep-remote", action="store_true",
                     help="MACHINES mode: leave the run's folder on the machines")
    run.add_argument("--keep-data", action="store_true",
                     help="keep the validators' data folders, the chain's keys and the wallet seeds")
    run.set_defaults(handler=cmd_run)

    summary = sub.add_parser("summary", help="print the readable summary of a result file")
    summary.add_argument("result")
    summary.set_defaults(handler=cmd_summary)

    comp = sub.add_parser(
        "compare", help="compare a run with an earlier one, number by number",
        description="Exit codes: 0 PASS, 1 FAIL (a regression, or the new run itself did not "
                    "pass), 3 NOT DECIDED (no regression, but not enough evidence to judge every "
                    "number), 4 NOT COMPARABLE.")
    comp.add_argument("new")
    comp.add_argument("old")
    comp.add_argument("--new-repeat", action="append", metavar="RESULT",
                      help="another run of the new binary")
    comp.add_argument("--old-repeat", action="append", metavar="RESULT",
                      help="a separate run of the old binary on the same machine; with at least "
                           "one, a time that rests on enough observations and whose earlier runs "
                           "agree closely enough is judged against their measured spread")
    comp.add_argument("--json", action="store_true")
    comp.set_defaults(handler=cmd_compare)

    stop = sub.add_parser("stop", help="stop every service of a run from its folder alone")
    stop.add_argument("run", help="the run folder (it holds run-state.json)")
    stop.add_argument("--remove-remote", action="store_true",
                      help="MACHINES mode: also delete the run's folder on each machine")
    stop.set_defaults(handler=cmd_stop)

    templates = sub.add_parser("templates", help="list the templates and the stubbed types")
    templates.set_defaults(handler=cmd_templates)

    plan = sub.add_parser("plan", help="print every command MACHINES mode would send; contacts nothing")
    plan.add_argument("--template")
    plan.add_argument("--inventory", required=True)
    plan.add_argument("--validators", type=int)
    plan.set_defaults(handler=cmd_plan)

    args = parser.parse_args(argv)
    try:
        return args.handler(args)
    except (subprocess.CalledProcessError, ValueError, RuntimeError, OSError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 2
