"""`scripts/performance-simulation`: run, summary, compare, templates, plan."""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
from pathlib import Path

from . import SCHEMA_RESULT
from .hosts import load_inventory, ssh_hosts
from .report import compare, render_compare, render_summary
from .runner import (REPO_ROOT, TEMPLATE_DIR, Run, build_binaries, default_binary, load_template)
from .senders import STUBS


def load_result(path: str) -> dict:
    target = Path(path)
    if target.is_dir():
        target = target / "result.json"
    result = json.loads(target.read_text())
    if result.get("schema") != SCHEMA_RESULT:
        raise SystemExit(f"{target} is not a {SCHEMA_RESULT} file")
    return result


def cmd_run(args: argparse.Namespace) -> int:
    template = load_template(args.template)
    if args.build:
        build_binaries()
    node_bin = Path(args.bin) if args.bin else default_binary("postfiat-node")
    sdk_bin = Path(args.sdk_bin) if args.sdk_bin else node_bin.parent / "postfiat-rpc-sdk"
    if not node_bin.is_file() or not sdk_bin.is_file():
        raise SystemExit(
            f"missing {node_bin} or {sdk_bin}.\nBuild them with `--build`, or run\n"
            "  cargo build --release -p postfiat-node -p postfiat-rpc-sdk\n"
            "and pass --bin when CARGO_TARGET_DIR is not set.")
    inventory = load_inventory(Path(args.inventory)) if args.inventory else None
    if args.mode == "machines" and inventory is None:
        raise SystemExit("--mode machines needs --inventory FILE")
    run = Run(template=template, mode=args.mode, validators=args.validators, node_bin=node_bin,
              sdk_bin=sdk_bin, out_root=Path(args.out), inventory=inventory, label=args.label,
              keep_remote=args.keep_remote, keep_data=args.keep_data)
    if args.commit and not (run.build["commit"] or "").startswith(args.commit):
        raise SystemExit(f"the checkout is at {run.build['commit']}, not at {args.commit}")
    result = run.execute()
    return 0 if result["pass"] else 1


def cmd_summary(args: argparse.Namespace) -> int:
    sys.stdout.write(render_summary(load_result(args.result)))
    return 0


def cmd_compare(args: argparse.Namespace) -> int:
    report = compare(load_result(args.new), load_result(args.old),
                     tolerance_pct=args.tolerance_pct, gate_times=args.gate_times)
    sys.stdout.write(json.dumps(report, indent=1) + "\n" if args.json else render_compare(report))
    return 0 if report["pass"] else 1


def cmd_templates(args: argparse.Namespace) -> int:
    for path in sorted(TEMPLATE_DIR.glob("*.json")):
        template = load_template(str(path))
        steps = ", ".join(step["name"] for step in template["steps"])
        print(f"{template['name']}: {template['validators']} validators, "
              f"{template.get('intended_mode', 'any')} mode\n  {template.get('description', '')}\n"
              f"  steps: {steps}")
    print("\ntypes without a sender yet (listed as `stubbed` in every result):")
    for stub in STUBS.values():
        print(f"  {stub.benchmark_id} {stub.key}: {stub.reason}")
    return 0


def cmd_plan(args: argparse.Namespace) -> int:
    """Print what MACHINES mode would run on each host. Contacts no machine."""

    from .chain import Chain, NodeSettings

    template = load_template(args.template)
    inventory = load_inventory(Path(args.inventory))
    count = args.validators or template["validators"]
    hosts = ssh_hosts(inventory, count, "RUN_ID")
    chain = Chain(hosts=hosts, node_bin=Path("postfiat-node"), run_dir=Path("runs/RUN_ID"),
                  chain_id="postfiat-perfsim-RUN_ID",
                  settings=NodeSettings.from_template(template.get("node", {})),
                  p2p_base_port=inventory.p2p_base_port, rpc_base_port=inventory.rpc_base_port)
    print(f"{count} validators, one per machine; nothing below is run by `plan`.\n")
    for index, host in enumerate(hosts):
        print(f"## {host.name} = {host.facts['inventory_name']} ({host.target})")
        print("copy:", " ".join(host.scp_argv("postfiat-node", f"{host.target}:{chain.remote_bin(host)}")))
        print("prepare:", " ".join(host.argv_for(chain.prepare_script(index, "<sha256>"))))
        print("node:", " ".join(chain.node_argv(index)))
        print("rpc:", " ".join(chain.rpc_argv(index)))
        if chain.settings.storage == "transactional":
            print("store (after block 1, services stopped):",
                  " ".join(host.argv_for(chain.rebuild_script(index, "<tip hash>", "<state root>"))))
        print("rpc tunnel:", " ".join(host.tunnel_argv(20000 + index, chain.rpc_port(index))))
        print()
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        prog="performance-simulation",
        description="The standing performance simulator of the Post Fiat L1 "
                    "(docs/specs/performance-simulator-v1.md).")
    sub = parser.add_subparsers(dest="command", required=True)

    run = sub.add_parser("run", help="make a new test chain, load it, write the result file")
    run.add_argument("--template", "--profile", default="default-25",
                     help="a template name or file (default: default-25)")
    run.add_argument("--mode", choices=("local", "machines"), default="local",
                     help="local: validators as processes on this machine; machines: one per host of --inventory")
    run.add_argument("--validators", "--size", type=int, help="override the template's validator count")
    run.add_argument("--inventory", "--hosts", help="the ordered host list of MACHINES mode")
    run.add_argument("--bin", help="postfiat-node built from the commit under test")
    run.add_argument("--sdk-bin", help="postfiat-rpc-sdk (default: beside --bin)")
    run.add_argument("--build", action="store_true", help="build both binaries in release mode first")
    run.add_argument("--out", default=str(REPO_ROOT / "runs"), help="where run folders go (default: runs/)")
    run.add_argument("--commit", help="refuse to run unless the checkout is at this commit")
    run.add_argument("--label", help="replaces the default first line of the result")
    run.add_argument("--keep-remote", action="store_true",
                     help="MACHINES mode: leave the run's folder on the machines")
    run.add_argument("--keep-data", action="store_true",
                     help="LOCAL mode: keep the validators' data folders after a passing run")
    run.set_defaults(handler=cmd_run)

    summary = sub.add_parser("summary", help="print the readable summary of a result file")
    summary.add_argument("result")
    summary.set_defaults(handler=cmd_summary)

    comp = sub.add_parser("compare", help="compare a run with an earlier one, number by number")
    comp.add_argument("new")
    comp.add_argument("old")
    comp.add_argument("--tolerance-pct", type=float, default=10.0)
    comp.add_argument("--gate-times", action=argparse.BooleanOptionalAction, default=None,
                      help="let times and rates decide the result (default: in MACHINES mode "
                           "only; in LOCAL mode pass it when both runs used an idle machine)")
    comp.add_argument("--json", action="store_true")
    comp.set_defaults(handler=cmd_compare)

    templates = sub.add_parser("templates", help="list the templates and the stubbed types")
    templates.set_defaults(handler=cmd_templates)

    plan = sub.add_parser("plan", help="print the commands MACHINES mode would run; contacts nothing")
    plan.add_argument("--template", default="default-25")
    plan.add_argument("--inventory", required=True)
    plan.add_argument("--validators", type=int)
    plan.set_defaults(handler=cmd_plan)

    args = parser.parse_args(argv)
    try:
        return args.handler(args)
    except (subprocess.CalledProcessError, ValueError, RuntimeError, OSError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 2
