"""Command line of the rig."""

from __future__ import annotations

import argparse
import sys

from . import cloud, ledger, local, series, vultr
from .network import HERE, REPO, RigError

RELEASE = REPO / "target" / "release"
# A block made within a few seconds of a FastPay step, before every validator has taken
# the step in, left the step out of every later block on a 25-validator network with
# signed copies. Eight seconds was enough there; see the README.
DEFAULT_NUDGE_DELAY_MS = 8000


def positive(text):
    try:
        value = int(text)
    except ValueError:
        value = 0
    if value < 1:
        raise argparse.ArgumentTypeError("must be a whole number of at least 1")
    return value


def run_id(text):
    if not vultr.RUN_ID.fullmatch(text):
        raise argparse.ArgumentTypeError("not a run id")
    return text


def add_tool_arguments(parser):
    parser.add_argument("--node-bin", default=str(RELEASE / "postfiat-node"),
                        help="postfiat-node built with --features new-devnet-accounts")
    parser.add_argument("--root-account-bin", default=str(RELEASE / "postfiat-root-account"))
    parser.add_argument("--genesis-tool", default=str(
        HERE / "genesis-tool" / "target" / "release" / "perf-rig-genesis-tool"))
    parser.add_argument("--node", default="node", help="Node 22 program for the proxy and the series")


def add_network_arguments(parser):
    parser.add_argument("--validator-env", action="append", metavar="KEY=VALUE",
                        help="extra setting for every validator, for example a test-only switch")
    parser.add_argument("--proxy-env", action="append", metavar="KEY=VALUE",
                        help="extra setting for the wallet proxy")
    parser.add_argument("--heartbeat-ms", type=positive,
                        help="idle time before an empty block; the production value, 60000, is the default")


def add_series_arguments(parser):
    parser.add_argument("--count", type=positive, default=50,
                        help="payments of each kind, empty rounds, and payments over the five lanes")
    parser.add_argument("--gap-ms", type=int, default=1000, help="pause between payments")
    parser.add_argument("--nudge-delay-ms", type=int, default=DEFAULT_NUDGE_DELAY_MS,
                        help="pause between a FastPay step and the block nudge that follows it")
    parser.add_argument("--cert", action="store_true",
                        help="time the durable FastPay clock; the proxy needs FASTPAY_CERTIFY_ENABLED=true")


def argument_parser():
    parser = argparse.ArgumentParser(prog="rig", description=__doc__)
    parser.add_argument("--version", action="version", version=cloud.VERSION)
    kinds = parser.add_subparsers(dest="kind", required=True)

    local_parser = kinds.add_parser("local", help="a network on this machine, loopback only")
    actions = local_parser.add_subparsers(dest="action", required=True)
    up = actions.add_parser("up", help="generate and start a fresh network")
    up.add_argument("--validators", type=int, required=True)
    up.add_argument("--dir", help="new folder for all state; default a new folder under /tmp")
    add_tool_arguments(up)
    add_network_arguments(up)
    up.set_defaults(handler=local.up)
    run = actions.add_parser("run", help="run the payment series and collect the results")
    run.add_argument("--dir", required=True)
    add_series_arguments(run)
    run.add_argument("--node", default="node", help="Node 22 program for the series")
    run.set_defaults(handler=local.run)
    down = actions.add_parser("down", help="stop the processes this rig started in that folder")
    down.add_argument("--dir", required=True)
    down.set_defaults(handler=local.down)

    cloud_parser = kinds.add_parser("cloud", help="rented machines on Vultr")
    actions = cloud_parser.add_subparsers(dest="action", required=True)

    def add_layout_arguments(action):
        action.add_argument("--validators", type=int, default=25)
        action.add_argument("--plan", default=ledger.DEFAULT_PLAN)
        action.add_argument("--packed", action="store_true",
                            help="one large machine per region holding that region's validators, each "
                                 "pinned to two cores; 25 validators then need nine machines")
        action.add_argument("--host-plan",
                            help="plan of a packed host; default: the cheapest that is big enough and "
                                 "can be ordered in every region today")
        action.add_argument("--proxy-region", choices=sorted(ledger.REGIONS), default=ledger.PROXY_REGION,
                            help="region of the proxy host and the near client")
        action.add_argument("--max-account-machines", type=positive,
                            default=ledger.DEFAULT_ACCOUNT_MACHINES,
                            help="the account's ceiling on machines; cloud up refuses a run that would pass it")
        action.add_argument("--cap", type=float,
                            help="a lower spending cap in dollars; it cannot raise the 150 dollar cap")

    plan = actions.add_parser("plan", help="dry run: what would be rented and an estimate of its cost")
    add_layout_arguments(plan)
    plan.set_defaults(handler=cloud.plan)
    init = actions.add_parser("ledger-init", help="write the empty spending ledger, once")
    init.set_defaults(handler=cloud.ledger_init)
    up = actions.add_parser("up", help="rent the machines and prepare them")
    add_layout_arguments(up)
    up.add_argument("--operator-ip", required=True,
                    help="the public IPv4 address of this machine; SSH is admitted from it only")
    up.set_defaults(handler=cloud.up)
    resume = actions.add_parser("resume-up", help="finish a cloud up that was interrupted after renting")
    resume.add_argument("--wait-seconds", type=positive, default=1800,
                        help="how long to wait for the machines to become active")
    resume.set_defaults(handler=cloud.resume_up)
    run = actions.add_parser("run", help="install each build in turn and run the series")
    run.add_argument("--builds", required=True,
                     help="comma-separated folders, each holding postfiat-node and postfiat-root-account")
    run.add_argument("--out", help="result folder; default under the rig's state folder")
    run.add_argument("--genesis-tool", default=str(
        HERE / "genesis-tool" / "target" / "release" / "perf-rig-genesis-tool"))
    add_series_arguments(run)
    add_network_arguments(run)
    run.add_argument("--series", metavar="LIST",
                     help="comma-separated series to run: " + ", ".join(series.SERIES) + "; default all")
    run.add_argument("--fastpay-only", action="store_true",
                     help="payments series run the deposits, FastPay payments and withdrawals without "
                          "the normal payments")
    run.add_argument("--initial-window", type=positive, metavar="SEGMENTS",
                     help="initial TCP send and receive windows on the proxy host and every validator "
                          "host; without it the system's 10 segments")
    run.add_argument("--stock-tcp", action="store_true",
                     help="leave the machines' own TCP settings instead of the live network's")
    run.add_argument("--no-pin-cores", action="store_true",
                     help="packed layout only: let the validators of a host share all its cores "
                          "instead of two each; the memory limit stays")
    run.set_defaults(handler=cloud.run_series)
    down = actions.add_parser("down", help="delete the run's machines and check the account is clean")
    down.set_defaults(handler=cloud.down)
    sweep = actions.add_parser("sweep", help="delete every perf-rig machine; fails unless verified clean")
    sweep.add_argument("--watchdog", action="store_true", help=argparse.SUPPRESS)
    sweep.add_argument("--run", type=run_id, help=argparse.SUPPRESS)
    sweep.set_defaults(handler=cloud.sweep)
    resolve = actions.add_parser(
        "resolve", help="say what became of a create request whose outcome the rig never learned")
    resolve.add_argument("--run", type=run_id, required=True)
    resolve.add_argument("--instance", help="the id of the machine the request produced")
    resolve.add_argument("--none", action="store_true", help="the request produced no machine")
    resolve.set_defaults(handler=cloud.resolve)
    return parser


def main(argv=None):
    if sys.version_info < (3, 11) or not sys.platform.startswith("linux"):
        print("rig: needs Python 3.11 or later on Linux", file=sys.stderr)
        return 1
    args = argument_parser().parse_args(argv)
    if getattr(args, "watchdog", False) and not getattr(args, "run", None):
        print("rig: --watchdog needs --run", file=sys.stderr)
        return 1
    try:
        return args.handler(args)
    except RigError as error:
        print(f"rig: {error}", file=sys.stderr)
        return 1
