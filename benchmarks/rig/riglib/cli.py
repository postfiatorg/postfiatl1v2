"""Command line of the rig."""

from __future__ import annotations

import argparse
import sys

from . import cloud, ledger, local, remote
from .network import HERE, REPO, RigError

RELEASE = REPO / "target" / "release"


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
    parser.add_argument("--heartbeat-ms", type=int,
                        help="idle time before an empty block; the production value is 60000")


def add_series_arguments(parser):
    parser.add_argument("--count", type=int, default=50,
                        help="payments of each kind, empty rounds, and payments over the five lanes")
    parser.add_argument("--gap-ms", type=int, default=1000, help="pause between payments")
    parser.add_argument("--cert", action="store_true",
                        help="time the durable FastPay clock; the proxy needs FASTPAY_CERTIFY_ENABLED=true")


def argument_parser():
    parser = argparse.ArgumentParser(prog="rig", description=__doc__)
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

    def cloud_action(name, handler, text):
        action = actions.add_parser(name, help=text)
        action.add_argument("--ledger", default=str(ledger.DEFAULT_LEDGER),
                            help="spending record; run state is kept beside it")
        action.set_defaults(handler=handler)
        return action

    def add_layout_arguments(action):
        action.add_argument("--validators", type=int, default=25)
        action.add_argument("--plan", default=ledger.DEFAULT_PLAN)
        action.add_argument("--cap", type=float,
                            help="a lower spending cap in dollars; it cannot raise the 150 dollar cap")

    add_layout_arguments(cloud_action("plan", cloud.plan, "dry run: what would be rented and its cost"))
    add_layout_arguments(cloud_action("up", cloud.up, "rent the machines and prepare them"))
    run = cloud_action("run", lambda args: remote.run_builds(args, cloud.read_current(args)),
                       "install each build in turn and run the series")
    run.add_argument("--builds", required=True,
                     help="comma-separated folders, each holding postfiat-node and postfiat-root-account")
    run.add_argument("--out", help="result folder; default beside the ledger")
    run.add_argument("--genesis-tool", default=str(
        HERE / "genesis-tool" / "target" / "release" / "perf-rig-genesis-tool"))
    add_series_arguments(run)
    add_network_arguments(run)
    cloud_action("down", cloud.down, "delete the run's machines and check the account is clean")
    cloud_action("sweep", cloud.sweep, "delete every perf-rig machine; fails while one remains")
    watchdog = cloud_action("watchdog", cloud.watchdog, argparse.SUPPRESS)
    watchdog.add_argument("--deadline-unix", type=int, required=True)
    return parser


def main(argv=None):
    args = argument_parser().parse_args(argv)
    try:
        return args.handler(args)
    except RigError as error:
        print(f"rig: {error}", file=sys.stderr)
        return 1
