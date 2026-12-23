"""Testnet-1 NAV registration and readings through existing local RPC tunnels."""

import hashlib
import json
import os
import re
import subprocess
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import release_pin
import rpc

BASE = Path.home() / "var/pq-testnet-1-navcoins"
WORK = BASE / "r14"
COORD = Path.home() / "repos/b23-coord"
SIGNER = Path.home() / "var/pq-testnet-1-r12/bin/postfiat-root-account"
SIGNER_HASH = "8a939757aaf852f61e0770d3f9a0700a7ff0ffac9915099ec31d12ca3d9bc278"
VERIFY = WORK / "bin/nav_empty_overlay"
CHAIN = "postfiat-testnet-1"
GENESIS = (
    "ded9fc1113e6ca7325091d51277fd6a9b79ceb92a20c6aef633f5b86cce45db5bae4079ca309df20efa3691f5e55d5f1"
)
UNIT = "usd_1e6"
UNIT_ID = hashlib.sha3_384(b"postfiat.nav_reserve_valuation_unit_id.v1\0" + UNIT.encode()).hexdigest()
PF_PROFILE = (
    "f288e649b0af8f19337b5b26191067835603d8b0f5afacee27bd49246351f90693392250bea0fee680949c21d1cd2af5"
)


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def load(path):
    return json.loads(path.read_bytes())


def save(path, data):
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False, mode="w") as out:
        json.dump(data, out, indent=2)
        out.flush()
        os.fsync(out.fileno())
    os.replace(out.name, path)


def identity(row):
    require(row["chain_id"] == CHAIN and row["genesis_hash"] == GENESIS, "wrong chain or genesis")
    return row


def six(read):
    with ThreadPoolExecutor(6) as pool:
        return list(pool.map(read, range(6)))


def query(method, params=None, node=0):
    """Bounded retries for transient read failures only."""
    require(method in {"status", "asset_info", "nav_reserve_proof_status", "tx"}, "not a read")
    for attempt in range(5):
        try:
            if method == "status":
                return rpc.read(method, node=node)
            return rpc.call(method, params, node)
        except RuntimeError as error:
            if attempt == 4 or not any(code in str(error) for code in rpc.RETRIED):
                raise
        except (ConnectionError, TimeoutError, json.JSONDecodeError):
            if attempt == 4:
                raise
        time.sleep(2)


def fleet_statuses():
    statuses = six(lambda i: identity(query("status", node=i)))
    for i, s in enumerate(statuses):
        require(
            s["validator_count"] == 6 and s["deployment_validator_id"] == f"validator-{i}",
            "unexpected validator identity",
        )
    heights = [s["block_height"] for s in statuses]
    require(max(heights) - min(heights) <= 1, "validators diverged")
    for h in set(heights):
        require(
            len({s["block_tip_hash"] for s in statuses if s["block_height"] == h}) == 1,
            "validators disagree at the same height",
        )
    require(
        all(0 <= time.time() - s["block_tip_time_ms"] / 1000 < 300 for s in statuses),
        "stale validator tip",
    )
    return statuses


def pinned_release(found):
    chosen = release_pin.release(found, COORD)
    # Only reviewed testnet releases with the current NAV overlay qualify.
    match = re.fullmatch(r"pq-testnet-1-r([1-9][0-9]*)", chosen["name"])
    require(match and int(match[1]) >= 14, "testnet-1 r14 or later required")
    return chosen


def fleet():
    statuses = fleet_statuses()
    pinned_release(release_pin.fleet(dict(zip(release_pin.VALIDATORS, statuses))))
    return statuses


def offline(**data):
    run = subprocess.run([VERIFY], input=json.dumps(data), text=True, capture_output=True, timeout=30)
    if run.returncode:
        raise ValueError("offline NAV verifier refused: " + run.stderr[:160])
    return json.loads(run.stdout)


def active(status, asset):
    rows = [x for x in status.get("active_nav_profiles", []) if x["asset_id"] == asset]
    require(len(rows) <= 1 and (not rows or rows[0]["halted"] is False), "halted or ambiguous NAV")
    return rows[0] if rows else None


def finalized(row, kind, source):
    identity(row)
    receipt = row["receipt"]
    tx = row["tx_id"]
    header = row["block"]["header"]
    ids = row["block"]["receipt_ids"]
    require(
        ids.count(tx) == 1
        and len(ids) == header["receipt_count"] == row["receipt_count"]
        and ids.index(tx) == row["receipt_index"],
        "receipt index mismatch",
    )
    (record,) = row["transaction_rows"]
    require(
        tx
        and row["confirmed"] is True
        and receipt["accepted"] is True
        and row["proof_id"]
        and header["certificate"]
        and receipt["tx_id"] == record["tx_id"] == tx
        and record["accepted"] is True
        and record["block_height"] == header["height"] > 0
        and record["batch_id"] == header["batch_id"]
        and record["from"] == source
        and record["transaction_kind"] == kind,
        "inconsistent transaction finality",
    )
    return {"kind": kind, "tx_id": tx, "height": header["height"]}


class Issuer:
    def __init__(self, code):
        require(code in ("BMNRC", "B24"), "unsupported coin")
        self.code = code
        role = code.lower() + "-issuer"
        self.ids = load(BASE / "asset_ids.json")
        self.asset = self.ids[code + "_ASSET_ID"]
        self.address = load(BASE / "accounts/addresses.json")["accounts"][role]
        self.key = BASE / "accounts" / role / "everyday-epoch1.private.json"
        self.path = WORK / code
        self.path.mkdir(mode=0o700, parents=True, exist_ok=True)

    def check(self):
        statuses = fleet()
        pf = self.ids["PFUSDC_ASSET_ID"]
        for s in statuses:
            require((active(s, pf) or {}).get("profile_id") == PF_PROFILE, "waiting for step D")
        require(self.key.is_file() and not self.key.stat().st_mode & 0o077, "issuer key unavailable")
        require(hashlib.sha256(SIGNER.read_bytes()).hexdigest() == SIGNER_HASH, "signer mismatch")

        def check_asset(i):
            info = identity(query("asset_info", {"asset_id": self.asset}, i))
            a = info["asset"]
            require(
                info["found"]
                and a["asset_id"] == self.asset
                and a["issuer"] == self.address
                and a["code"] == self.code
                and a["precision"] == 6,
                "wrong or missing asset",
            )
            require(a["outstanding_supply"] == 0, "requires an empty issued inventory")

        six(check_asset)
        rows = [active(s, self.asset) for s in statuses]
        require(all(r == rows[0] for r in rows), "NAV state not synchronized")
        return rows[0]

    def proof_status(self, node=0):
        return identity(query("nav_reserve_proof_status", {"asset_id": self.asset}, node))

    def send(self, op, directory):
        kind = op["operation"]
        require(
            kind
            in {
                "nav_profile_register",
                "nav_asset_register",
                "nav_reserve_submit",
                "nav_epoch_finalize",
            },
            "not a NAV operation",
        )
        require(
            op.get("issuer", op.get("registrant")) == self.address
            and op.get("asset_id", self.asset) == self.asset,
            "issuer mismatch",
        )
        result = directory / (kind + ".json")
        intent = directory / (kind + ".intent")
        if result.exists():
            require(load(intent) == op, "different operation already recorded")
            fin = load(result)
        else:
            require(not intent.exists(), "outstanding intent, reconcile before retry")
            deadline = time.monotonic() + 120
            while True:
                try:
                    q = rpc.call(
                        "asset_fee_quote",
                        {
                            "source": self.address,
                            "operation_json": json.dumps(op, separators=(",", ":")),
                        },
                    )
                    break
                except RuntimeError as err:
                    if "stale pending" not in str(err) or time.monotonic() > deadline:
                        raise
                    time.sleep(3)
            require(
                q["transaction_kind"] == kind and 0 < q["minimum_fee"] <= 200000,
                "unexpected kind or fee",
            )
            unsigned = dict(
                chain_id=CHAIN,
                genesis_hash=GENESIS,
                protocol_version=q["protocol_version"],
                address_namespace="postfiat.address.v1",
                transaction_kind=kind,
                signature_algorithm_id="ML-DSA-87",
                source=self.address,
                fee=200000,
                sequence=q["sequence"],
                **op,
            )
            with tempfile.TemporaryDirectory(dir=directory) as tmp:
                u, out = Path(tmp) / "unsigned", Path(tmp) / "signed"
                save(u, unsigned)
                subprocess.run(
                    [SIGNER, "sign", "asset", self.key, "1", u, out],
                    check=True,
                    capture_output=True,
                    timeout=40,
                )
                with intent.open("x") as f:
                    json.dump(op, f)
                    f.flush()
                    os.fsync(f.fileno())
                reply = rpc.envelope(
                    "mempool_submit_signed_asset_transaction_finality",
                    {"signed_asset_transaction_json": out.read_text()},
                    timeout=200,
                )
                if not reply["ok"]:
                    save(directory / (kind + ".error"), reply["error"])
                    raise RuntimeError("submission failed, inspect private journal")
                fin = reply["result"]["finality"]
                save(result, fin)
        summary = finalized(fin, kind, self.address)
        print(self.code, summary, flush=True)

        def confirm(i):
            deadline = time.monotonic() + 120
            while query("status", node=i)["block_height"] < summary["height"]:
                require(time.monotonic() < deadline, "validator behind")
                time.sleep(2)
            tx = query("tx", {"tx_id": summary["tx_id"]}, i)
            require(finalized(tx, kind, self.address) == summary, "receipt disagrees")

        six(confirm)
        return summary

    def register(self, registration):
        profile = offline(registration=registration)["profile_id"]
        current = self.check()
        if current is None:
            require(not self.proof_status()["found"], "unexpected existing registration")
            self.send(dict(operation="nav_profile_register", **registration), self.path)
            self.send(
                dict(
                    operation="nav_asset_register",
                    issuer=self.address,
                    asset_id=self.asset,
                    reserve_operator=self.address,
                    proof_profile=profile,
                    valuation_unit=UNIT,
                    redemption_account=self.address,
                ),
                self.path,
            )
            current = self.check()
        require(current["profile_id"] == profile, "registered profile differs")
        require(self.proof_status()["active_profile"]["profile_id"] == profile, "profile RPC mismatch")
        save(self.path / "registration.json", registration)
        return current

    def publish(self, directory, epoch, proof, public):
        row = self.check()
        require(row and row["finalized_epoch"] + 1 == epoch, "unexpected epoch")
        data = offline(
            registration=load(self.path / "registration.json"),
            proof=list(proof),
            public=list(public),
            genesis=GENESIS,
            asset=self.asset,
            epoch=epoch,
            height=identity(query("status"))["block_height"] + 1,
        )
        require(data["profile"] == row["profile_id"], "profile differs")
        require(all(p["epoch"] < epoch for p in self.proof_status()["packets"]), "pending packet")
        packet = hashlib.sha3_384(b"postfiat.nav.issuer.v1\0" + public + proof).hexdigest()
        common = dict(issuer=self.address, asset_id=self.asset, epoch=epoch, reserve_packet_hash=packet)
        self.send(
            dict(
                operation="nav_reserve_submit",
                submitter=self.address,
                **common,
                proof_profile=row["profile_id"],
                nav_per_unit=1000000,
                circulating_supply=0,
                verified_net_assets=data["verified_net_assets"],
                source_root=data["source_root"],
                attestor_root=data["attestor_root"],
                reserve_accounts=[],
                sp1_proof_bytes=list(proof),
                sp1_public_values=list(public),
            ),
            directory,
        )
        self.finish(directory)

    def finish(self, directory):
        submit = load(directory / "nav_reserve_submit.intent")
        confirmed = finalized(
            load(directory / "nav_reserve_submit.json"), "nav_reserve_submit", self.address
        )
        require(confirmed["tx_id"], "missing submit receipt")
        keys = ("issuer", "asset_id", "epoch", "reserve_packet_hash")
        common = {k: submit[k] for k in keys}

        def packet(i):
            (match,) = [p for p in self.proof_status(i)["packets"] if p["epoch"] == common["epoch"]]
            require(
                all(
                    match[k] == submit[k]
                    for k in (
                        "reserve_packet_hash",
                        "verified_net_assets",
                        "nav_per_unit",
                        "circulating_supply",
                    )
                ),
                "packet mismatch",
            )
            return match

        require(all(p["state"] == "submitted" for p in six(packet)), "not pending on all six")
        self.send(dict(operation="nav_epoch_finalize", **common), directory)
        row = self.check()
        require(
            row["finalized_epoch"] == common["epoch"]
            and row["nav_per_unit"] == submit["nav_per_unit"]
            and row["finalized_reserve_packet_hash"] == common["reserve_packet_hash"]
            and all(p["state"] == "finalized" for p in six(packet)),
            "final NAV mismatch",
        )
        save(directory / "complete.json", row)
        print(self.code, "finalized", row["finalized_epoch"], row["nav_per_unit"], flush=True)
