"""Perimeter A testnet NAV. Public source reads require a separate explicit flag."""

import argparse
import fcntl
from datetime import datetime, timezone
from decimal import Decimal, ROUND_DOWN
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from stakehub import tokenized_equity as te
import nav_issuer as nav

TEMPLATE = nav.BASE / "bmnrc-epoch1"
ELF = Path(__file__).resolve().parents[2] / "tools/nav-reserve-proof/elf/postfiat-reserve-proof-guest"


def tool(*args, prover="mock"):
    result = subprocess.run(
        [os.environ["RESERVE_PROOF_CLI"], *map(str, args)],
        capture_output=True,
        text=True,
        timeout=1800,
        env=dict(os.environ, SP1_PROVER=prover),
    )
    nav.require(result.returncode == 0, "reserve tool failed at " + args[0])
    return result.stdout.strip()


def inputs(coin):
    policy = te.validate_policy(nav.load(TEMPLATE / "collection-policy.json"))
    profile = nav.load(TEMPLATE / "profile-registration.json")
    nav.require(
        te.digest(profile) == "4ddf7e78e8ccb5f856accac6afed7b7e9832dfd70b8920da2533ea223f0a7c78"
        and profile["registrant"] == coin.address
        and profile["valuation_policy_hash"] == te.digest(policy),
        "unreviewed BMNRC policy or profile",
    )
    manifest = TEMPLATE / "manifest.json"
    nav.require(
        json.loads(tool("manifest", "validate", manifest))["source_manifest_hash"]
        == profile["source_manifest_hash"],
        "source manifest changed",
    )
    nav.require(
        json.loads(tool("program-info", "--elf", ELF))["program_vkey"] == profile["sp1_program_vkey"],
        "unexpected guest",
    )
    public = nav.load(nav.BASE / "accounts/addresses.json")["bmnrc_attestors"]
    for source, role in zip(nav.load(manifest)["sources"], ("valuation", "hedge"), strict=True):
        commitment = tool("adapter", "ed25519-verifier-commitment", "--public-key", public[role])
        nav.require(
            commitment
            == source["quantity_verifier_commitment"]
            == source["valuation_verifier_commitment"],
            "wrong attestor",
        )
    profile.update(
        valuation_unit_id=nav.UNIT_ID, max_snapshot_age_blocks=4320, max_epoch_gap_blocks=4320
    )
    return policy, profile, public


class Client(te.PublicClient):
    def request(self, url, body=None):
        data = super().request(url, body)
        if url.startswith(te.FELIX + "/"):
            pm = data["primaryMarket"]
            price = Decimal(str(pm["price"])).quantize(Decimal("0.00000001"), rounding=ROUND_DOWN)
            data = dict(data, primaryMarket=dict(pm, price=format(price, "f")))
        return data


def price_check(policy, *, scheduled=False):
    (token,) = [t for t in policy["tokens"] if t["symbol"] == "BMNRon"]
    data = Client(te.FELIX).request(te.FELIX + "/v1/market/prices/BMNRon")
    now = int(time.time() * 1000)
    print(
        "Felix age_ms",
        now - int(data["timestamp"]),
        "limit_s",
        policy["max_price_age_seconds"],
        flush=True,
    )
    if scheduled and now - int(data["timestamp"]) > policy["max_price_age_seconds"] * 1000:
        print("BMNRC deferred, stale Felix quote. Waiting for next timer tick.")
        return False
    te.price_row(token, data, now, policy["max_price_age_seconds"])
    return True


def collect(policy):
    for url in ("https://ethereum-rpc.publicnode.com", "https://eth.drpc.org"):
        try:
            return te.collect(policy, Client(url))
        except ValueError as error:
            print("public collection refused", type(error).__name__)
    raise ValueError("no valid finalized Perimeter A bundle")


def prove(coin, folder, profile, public, bundle, height, epoch):
    report = bundle["report"]
    te.write_bundle(bundle, folder / "collection")
    totals = report["candidate_totals"]
    values = [
        (int(totals["spot_total_usd_e8"]) + int(totals["cash_unlocked_usd_e8"])) // 100,
        int(totals["cash_locked_usd_e8"]) // 100,
    ]
    nav.require(all(v >= 0 for v in values) and sum(values) > 0, "invalid attested balances")
    disclosure = {k: report[k] for k in ("evidence_sha256", "policy_sha256", "positions", "hedge")}
    nav.require(
        disclosure["policy_sha256"] == profile["valuation_policy_hash"], "collection policy changed"
    )
    (folder / "disclosure.json").write_bytes(te.canonical(dict(disclosure, totals=totals)))
    evidence = tool(
        "commitment",
        "derive",
        "--label",
        "tokenized-equity-evidence-v1",
        "--input",
        folder / "disclosure.json",
    )
    context = dict(
        pftl_genesis_hash=nav.GENESIS,
        nav_asset_id=coin.asset,
        proof_profile_id=nav.offline(registration=profile)["profile_id"],
        valuation_policy_hash=profile["valuation_policy_hash"],
        source_manifest_hash=profile["source_manifest_hash"],
        valuation_unit_id=nav.UNIT_ID,
        valuation_scale=1000000,
        observation_epoch=epoch,
        observation_not_before=height,
        observation_not_after=height,
    )
    nav.save(folder / "context.json", context)
    observations = folder / "observations"
    observations.mkdir()
    args = ["--manifest", TEMPLATE / "manifest.json", "--context", folder / "context.json"]
    for role, source, amount in zip(("valuation", "hedge"), ("bmnr-felix", "bmnr-hl"), values):
        key = nav.BASE / "bmnrc-attestors" / (role + ".ed25519.key.hex")
        nav.require(not key.stat().st_mode & 0o077, "unsafe attestor permissions")
        sk = Ed25519PrivateKey.from_private_bytes(bytes.fromhex(key.read_text().strip()))
        statement = dict(
            kind="attested_ed25519",
            evidence_commitment=evidence,
            verifier_public_key=public[role],
            signature="",
        )
        draft = dict(
            source_id=source,
            observed_at_block=height,
            gross_assets=amount,
            total_liabilities=0,
            quantity_evidence=statement.copy(),
            valuation_evidence=statement.copy(),
            disclosure_commitment=evidence,
        )
        nav.save(folder / "draft.json", draft)
        for dim in ("quantity", "valuation"):
            out = folder / (source + "-" + dim + ".statement")
            tool(
                "adapter",
                "ed25519-evidence-statement",
                *args,
                "--source-id",
                source,
                "--observation",
                folder / "draft.json",
                "--dimension",
                dim,
                "--output",
                out,
            )
            signature = sk.sign(out.read_bytes())
            sk.public_key().verify(signature, out.read_bytes())
            draft[dim + "_evidence"]["signature"] = signature.hex()
        nav.save(observations / (source + ".json"), draft)
    witness = folder / "witness.cbor"
    tool("observe", *args, "--input-dir", observations, "--output", folder / "witness.json")
    tool("witness", "build", "--input", folder / "witness.json", "--output", witness)
    tool("execute", "--witness", witness, "--elf", ELF, "--output", folder / "exec.bin")
    decoded = json.loads(tool("verify", "--public-values", folder / "exec.bin"))
    nav.require(
        decoded["attested_value"] == decoded["verified_net_assets"] == sum(values)
        and decoded["controlled_value"] == 0,
        "guest disagrees",
    )
    proof = folder / "proof"
    tool("prove", "--witness", witness, "--elf", ELF, "--output-dir", proof, prover="cpu")
    nav.require(
        json.loads(tool("verify", "--proof", proof / "proof.bin", "--elf", ELF, prover="cpu"))["valid"] is True
        and (proof / "public-values.bin").read_bytes() == (folder / "exec.bin").read_bytes(),
        "proof did not verify",
    )
    coin.publish(
        folder.parent,
        epoch,
        (proof / "proof-calldata.bin").read_bytes(),
        (proof / "public-values.bin").read_bytes(),
    )


def fresh_at_binding(bundle, policy):
    # The collector also checks these. Its last canonical-block lookup can take time.
    now = time.time_ns() // 1_000_000
    report = bundle["report"]
    age = now - report["ethereum"]["timestamp"] * 1000
    nav.require(0 <= age <= policy["max_block_age_seconds"] * 1000, "expired source block")
    for item in [report["hedge"], *bundle["evidence"]["prices"]]:
        age = now - item["timestamp_ms"]
        nav.require(0 <= age <= policy["max_price_age_seconds"] * 1000, "expired market data")


def check_committee(policy):
    for committee in nav.six(lambda i: nav.rpc.call("fastswap_capabilities", node=i)["committee"]):
        nav.require(
            bytes(committee["committee_root"]).hex() == policy["committee_root"]
            and committee["validator_count"] == 6
            and committee["quorum"] == 5,
            "committee mismatch",
        )


def preflight(coin, policy, profile):
    check_committee(policy)
    row = coin.check()
    nav.require(
        row
        and row["profile_id"] == nav.offline(registration=profile)["profile_id"]
        and nav.load(coin.path / "registration.json") == profile,
        "wrong active or local registration",
    )
    return row


def run(coin, policy, profile, public, scheduled, day):
    row = preflight(coin, policy, profile)
    epoch = row["finalized_epoch"] + 1
    print("BMNRC next epoch", epoch, flush=True)
    if epoch > 1:
        nav.require(scheduled, "manual read is for first observation only")
        previous = coin.path / f"epoch-{epoch - 1}"
        # Do not overtake a concurrent or incompletely verified finalization.
        last = nav.load(previous / "complete.json")
        nav.require(
            last["finalized_epoch"] == epoch - 1
            and last["finalized_reserve_packet_hash"] == row["finalized_reserve_packet_hash"],
            "previous finality differs",
        )
        last_day = nav.load(previous / "day.json")
        if last_day >= day:
            print("BMNRC already finalized for", last_day)
            return True

    journal = coin.path / f"epoch-{epoch}"
    submit = journal / "nav_reserve_submit.intent"
    nav.require(not (journal / "nav_epoch_finalize.intent").exists(), "inspect finalization")
    if submit.exists():
        nav.require((journal / "nav_reserve_submit.json").exists(), "reconcile submission")
        op = nav.load(submit)
        nav.require(
            op["operation"] == "nav_reserve_submit" and op["epoch"] == epoch,
            "wrong submission journal",
        )
        # send with an existing receipt only verifies the certified tx across all six.
        coin.send(op, journal)
        coin.finish(journal)
        return nav.load(journal / "day.json") == day

    nav.require(not any(journal.glob("nav_*.json")), "unexpected receipt")
    nav.require(all(p["epoch"] < epoch for p in coin.proof_status()["packets"]), "pending packet")
    if not price_check(policy, scheduled=scheduled):
        return False
    height = nav.identity(nav.query("status"))["block_height"]
    bundle = collect(policy)
    fresh_at_binding(bundle, policy)
    journal.mkdir(exist_ok=True)
    nav.save(journal / "day.json", day)
    # Pre-submit failures leave an audit trail. Always start a new observation.
    folder = Path(tempfile.mkdtemp(prefix="attempt-", dir=journal))
    print("BMNRC observation height", height, "epoch", epoch, flush=True)
    prove(coin, folder, profile, public, bundle, height, epoch)
    return True


def main():
    os.umask(0o077)
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=("check", "price", "register", "read", "scheduled"))
    parser.add_argument("--allow-public-balance-reads", action="store_true")
    args = parser.parse_args()
    coin = nav.Issuer("BMNRC")
    scheduled = args.mode == "scheduled"
    with (coin.path / "reading.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        day = datetime.now(timezone.utc).date().isoformat()
        done = coin.path / "last-success.json"
        if scheduled:
            nav.require((nav.WORK / "enabled").read_text().strip() == nav.CHAIN, "wrong network")
            if done.exists() and nav.load(done) == day:
                print("BMNRC already finalized for", day)
                return
        policy, profile, public = inputs(coin)
        print("BMNRC profile", nav.offline(registration=profile)["profile_id"], flush=True)
        if args.mode == "check":
            row = preflight(coin, policy, profile)
            print("BMNRC registration and release confirmed on six, epoch", row["finalized_epoch"])
            return
        if args.mode == "price":
            return price_check(policy)
        if args.mode == "register":
            check_committee(policy)
            coin.register(profile)
            return
        nav.require(args.allow_public_balance_reads, "public evidence reads not enabled")
        if run(coin, policy, profile, public, scheduled, day):
            nav.save(done, day)


if __name__ == "__main__":
    main()
