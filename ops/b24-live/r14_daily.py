"""B24 on postfiat-testnet-1. No validator shell, route transactions or backfill."""

import argparse
from datetime import datetime, timezone
from decimal import Decimal, ROUND_CEILING
import fcntl
import importlib.util
import json
import os
from pathlib import Path
import secrets
import shlex
import signal
import subprocess
import sys
import time

import nav_gpu
import nav_issuer as nav
from nav_issuer import load, require, save

ROOT = Path(__file__).resolve().parents[2]
TEE = nav_gpu.READER / "tools/nav-reserve-proof/schwab-tee"
REV = "73e34bebbc17c9bea4621129bb97e158ed1d95f4"
sys.path.insert(0, str(TEE / "operator"))
import nav_reading_run as runner

DEPLOY = nav.COORD / "evidence/now/deployment"
NATIVE = DEPLOY / "postfiat-b24-nav"
CUDA = DEPLOY / "postfiat-b24-nav-cuda"
ELF = DEPLOY / "b24-nav.elf"
LANE = nav.COORD / "evidence/tee"
DAILY = LANE / "b24-daily"
PRIOR = nav.BASE / "b24-epoch1"
spec = importlib.util.spec_from_file_location("budget", ROOT / "ops/b23-tee-nav/daily.py")
helpers = importlib.util.module_from_spec(spec)
spec.loader.exec_module(helpers)


def reserve(run, cost, month, write):
    with (LANE / "phase5/aws-budget.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        ledger = load(LANE / "phase5/aws-budget.json")
        charges = [
            Decimal(str(row["reserved_upper_usd"]))
            for row in ledger["prior_phase2"]["runs"] + ledger["runs"]
        ]
        require(all(v > 0 for v in charges), "invalid prior reservation")
        fixed = rounded(sum(charges, Decimal(0)))
        rows = []
        for path in (LANE / "daily/monthly-budget.json", DAILY / "monthly-budget.json"):
            if path.exists():
                rows.extend((m, r) for m, entries in load(path)["months"].items() for r in entries)
        # The December standalone testnet launch predates the scheduled ledger.
        prior = load(PRIOR / "capture/plan.json")["runId"]
        if not any(r["run_id"] == prior for _, r in rows):
            previous = load(PRIOR / "capture/cost-preflight.json")["resource_time_bound_usd"]
            rows.append(("2026-12", dict(run_id=prior, reserved_usd=str(rounded(previous)))))
        require(all(Decimal(r["reserved_usd"]) > 0 for _, r in rows), "invalid reservation")
        amount = rounded(cost)
        require(0 < amount <= 9, "per-capture limit")
        cumulative = fixed + sum(Decimal(r["reserved_usd"]) for _, r in rows) + amount
        monthly = sum(Decimal(r["reserved_usd"]) for m, r in rows if m == month) + amount
        require(cumulative <= 250 and monthly <= 250, "AWS lane or monthly cap exhausted")
        require(not any(r["run_id"] == run for _, r in rows), "already reserved")
        print("AWS reserved upper USD if run", amount, "month", monthly, "lane", cumulative, flush=True)
        if write:
            helpers.reserve_budget(DAILY / "monthly-budget.json", month, run, amount)
        return amount


def rounded(value):
    return Decimal(str(value)).quantize(Decimal(".01"), rounding=ROUND_CEILING)


def previous(coin, row):
    if not row or not row["finalized_epoch"]:
        return 0
    path = coin.path / ("epoch-" + str(row["finalized_epoch"]))
    require(
        load(path / "complete.json")["finalized_reserve_packet_hash"]
        == row["finalized_reserve_packet_hash"]
        == load(path / "nav_reserve_submit.intent")["reserve_packet_hash"],
        "previous finalized packet differs",
    )
    return load(path / "manifest.json")["cutoff_unix_ms"]


def prepare(coin, now, epoch, scheduled):
    require(
        ROOT == Path.home() / "repos/postfiatl1v2-live" and Path.cwd() == ROOT, "run from live checkout"
    )
    require(helpers.RECOVERY.is_file() and CUDA.is_file(), "deployment incomplete")
    identity = json.loads(
        subprocess.check_output([NATIVE, "identity", "--elf", ELF], stderr=subprocess.PIPE)
    )
    require(
        identity["elf_sha256"] == "0facb37ea5203ac0286e40529b2adee50f9b74b39b4668de3a8d374647db86fe",
        "unreviewed B24 program",
    )
    template = load(DEPLOY / "profile-template.json")
    require(identity["program_vkey"] == template["sp1_program_vkey"], "guest differs")
    template.update(
        registrant=coin.address,
        challenge_window_blocks=0,
        max_snapshot_age_blocks=4320,
        max_epoch_gap_blocks=4320,
        valuation_unit_id=nav.UNIT_ID,
    )
    run = "b23-tee-r14-" + now.strftime("%Y%m%d-%H%M%S")
    plan = runner.reviewed_plan(dict(load(PRIOR / "plan-input.json"), sourceRevision=REV, runId=run))
    daily = now.replace(hour=18, minute=15, second=0, microsecond=0)
    cutoff = int(daily.timestamp() * 1000) if scheduled else int(now.timestamp() * 1000) + 3600000
    if scheduled:
        require(0 < daily.timestamp() - time.time() <= 1800, "outside scheduled collection window")
    manifest = dict(
        load(PRIOR / "manifest-input.json"),
        pftl_genesis_hash=nav.GENESIS,
        nav_asset_id=coin.asset,
        valuation_unit_id=nav.UNIT_ID,
        observation_epoch=epoch,
        observation_height=nav.identity(nav.rpc.read("status"))["block_height"],
        challenge_sha256=secrets.token_hex(32),
        cutoff_unix_ms=cutoff,
        schedule=dict(
            opening_epoch=1,
            first_daily_epoch=2,
            opening_unix_ms=1797638400000,
            first_daily_unix_ms=1797790500000,
        ),
    )
    runner.check_inputs(plan, manifest, execution=True)
    nav_gpu.budget()
    choice = nav_gpu.offer()
    print("GPU offer only", choice["gpu_name"], "USD/h", choice["dph_total"], flush=True)
    return plan, manifest, template


def baseline(path):
    script = (
        "import hashlib,json,pathlib; "
        f"d=json.loads(pathlib.Path({str(runner.SCHWAB_TOKENS)!r}).read_bytes()); "
        "print(hashlib.sha256(d['refresh_token'].encode()).hexdigest())"
    )
    result = subprocess.run(
        ["ssh", "-o", "BatchMode=yes", runner.SCHWAB_REMOTE, "python3 -c " + shlex.quote(script)],
        capture_output=True,
        timeout=20,
        check=True,
    )
    digest = result.stdout.decode().strip()
    require(len(bytes.fromhex(digest)) == 32, "invalid credential commitment")
    save(path, dict(refresh_token_sha256=digest))


def capture(coin, directory, plan, manifest, template, scheduled):
    aws = runner.infra.session(runner.AWS_CREDENTIALS)
    require(aws.client("sts").get_caller_identity()["Account"] == plan["accountId"], "wrong AWS account")
    ec2 = runner.infra.client(aws, "ec2", plan)
    inventory = ec2.describe_instances(
        Filters=[
            {"Name": "tag:Project", "Values": ["yolo-nitro-qualification"]},
            {
                "Name": "instance-state-name",
                "Values": ["pending", "running", "stopping", "stopped", "shutting-down"],
            },
        ]
    )
    require(not any(r["Instances"] for r in inventory["Reservations"]), "collector already exists")
    cost = runner.cost_preflight(aws, plan)
    baseline(directory / "oauth-baseline.json")
    amount = reserve(
        plan["runId"], cost["resource_time_bound_usd"], time.strftime("%Y-%m", time.gmtime()), True
    )
    save(directory / "reservation.json", dict(run=plan["runId"], upper_usd=str(amount)))
    bind = runner.bind_measured_profile

    def register(measured, pcrs, der, op, cli, dest):
        # PCRs include genesis and the immutable schedule. Register after both
        # builds agree, before releasing credentials or fixing the observation.
        bound, policy = bind(measured, pcrs, der, op, cli, dest)
        registration = load(dest / "profile-operation.json")
        require(
            nav.offline(registration=registration)["profile_id"] == bound["proof_profile_id"],
            "profile derivations disagree",
        )
        row = coin.register(registration)
        require(row["finalized_epoch"] + 1 == bound["observation_epoch"], "epoch changed")
        if scheduled:
            time.sleep(max(0, bound["cutoff_unix_ms"] / 1000 - time.time() - 75))
        else:
            bound["cutoff_unix_ms"] = int(time.time() * 1000) + 75000
        s = nav.identity(nav.rpc.read("status"))
        require(
            nav.active(s, coin.asset) == row
            and bound["cutoff_unix_ms"] > max(previous(coin, row), int(time.time() * 1000) + 20000),
            "late or changed reading",
        )
        bound["observation_height"] = s["block_height"]
        require(runner.nav_source_policy(bound, pcrs, der) == policy, "measured policy changed")
        save(dest / "manifest.json", bound)
        save(directory / "manifest.json", bound)
        print(
            "bound observation height",
            s["block_height"],
            "epoch",
            bound["observation_epoch"],
            flush=True,
        )
        return bound, policy

    runner.bind_measured_profile = register
    dest = Path((nav.WORK / "capture-root").read_text().strip()) / plan["runId"]
    save(directory / "capture.json", dict(path=str(dest)))
    try:
        runner.execute(
            plan,
            manifest,
            dest,
            aws,
            profile_operation=template,
            profile_cli=NATIVE,
            on_demand=not scheduled,
        )
    finally:
        runner.bind_measured_profile = bind
    require(
        load(dest / "final-inventory.json")["noOwnedBillableComputeRemaining"] is True, "AWS cleanup"
    )
    subprocess.run(
        [
            sys.executable,
            TEE / "operator/verify_nav_archive.py",
            "--capture",
            dest,
            "--recovery-key",
            helpers.RECOVERY,
            "--oauth-baseline",
            directory / "oauth-baseline.json",
            "--output",
            directory / "archive-verification.json",
        ],
        check=True,
        capture_output=True,
        timeout=60,
    )
    subprocess.run(["systemctl", "--user", "disable", "--now", plan["cleanupTimer"]], check=True)
    subprocess.run(
        [
            sys.executable,
            nav_gpu.READER / "tools/b23-nav-canary/qualify_reading.py",
            "--capture",
            dest,
            "--collector-repo",
            TEE,
            "--native-cli",
            NATIVE,
            "--root-der",
            plan["rootDer"],
            "--output",
            directory / "negative",
        ],
        check=True,
    )
    return dest


def prove(coin, directory, dest):
    witness = dest / "witness.json"
    require(
        load(dest / "completion.json")["nativeVerified"]
        and load(directory / "negative/report.json")["all_rejected"]
        and load(dest / "manifest.json") == load(directory / "manifest.json"),
        "unqualified capture",
    )
    for mode in ("native", "execute"):
        args = [NATIVE, mode, "--witness", witness, "--output", directory / (mode + ".bin")]
        if mode == "execute":
            args += ["--elf", ELF]
        subprocess.run(args, check=True, capture_output=True, timeout=90)
    public = (directory / "native.bin").read_bytes()
    require(public == (directory / "execute.bin").read_bytes(), "native and guest disagree")
    manifest = load(directory / "manifest.json")
    height = nav.identity(nav.rpc.read("status"))["block_height"]
    require(0 <= height - manifest["observation_height"] <= 5, "insufficient proof window")
    out = directory / "proof"
    nav_gpu.prove(witness, ELF, CUDA, out)
    require(public == (out / "public-values.bin").read_bytes(), "prover returned different values")
    subprocess.run(
        [NATIVE, "verify", "--witness", witness, "--elf", ELF, "--proof", out / "proof.bin"],
        check=True,
        capture_output=True,
        timeout=60,
    )
    coin.publish(
        directory, manifest["observation_epoch"], (out / "proof-calldata.bin").read_bytes(), public
    )


def run(mode):
    coin = nav.Issuer("B24")
    now = datetime.now(timezone.utc)
    if mode == "check":
        prepare(coin, now, 1, False)
        reserve("review", "8.04", now.strftime("%Y-%m"), False)
        print("collector inputs OK, no rental, capture or chain write", flush=True)
    row = coin.check()
    if mode == "check":
        print("release confirmed on six, B24", row, "prior cutoff", previous(coin, row))
        return
    scheduled = mode == "execute"
    if mode in ("execute", "now"):
        require(row and row["finalized_epoch"] > 0, "first run requires explicit bootstrap")
        if previous(coin, row) >= int(
            now.replace(hour=0, minute=0, second=0, microsecond=0).timestamp() * 1000
        ):
            print("today already finalized")
            return
    else:
        require(not row or row["finalized_epoch"] == 0, "already bootstrapped")
    epoch = row["finalized_epoch"] + 1 if row else 1
    require(all(p["epoch"] < epoch for p in coin.proof_status()["packets"]), "pending packet")
    directory = coin.path / ("epoch-" + str(epoch))
    if directory.exists():
        require(not (directory / "nav_reserve_submit.intent").exists(), "reconcile prior submission")
        # A failed launch must not prevent a future scheduled day. No automatic
        # retry during the same day or for an outstanding issuer transaction.
        require(
            mode == "bootstrap"
            or directory.stat().st_mtime
            < now.replace(hour=0, minute=0, second=0, microsecond=0).timestamp(),
            "already attempted today",
        )
        directory.rename(coin.path / (directory.name + "-failed-" + str(time.time_ns())))
    if mode == "bootstrap":
        require(len(list(coin.path.glob("epoch-1*/reservation.json"))) < 2, "bootstrap capture limit")
    plan, manifest, template = prepare(coin, now, epoch, scheduled)
    require(previous(coin, row) < manifest["cutoff_unix_ms"], "cutoff replay")
    directory.mkdir(mode=0o700)
    dest = capture(coin, directory, plan, manifest, template, scheduled)
    prove(coin, directory, dest)


if __name__ == "__main__":
    os.umask(0o077)
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=("check", "bootstrap", "execute", "now"))
    args = parser.parse_args()

    def stop(sig, frame):
        raise SystemExit(128 + sig)

    signal.signal(signal.SIGTERM, stop)
    with (DAILY / "run.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        run(args.mode)
