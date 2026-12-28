# Launch a NAV coin on Post Fiat

> **For agents.** Get a trusted chain ID and genesis hash, two local RPC ports, a fresh code, four test accounts, three appointed key **paths**, the signer path and an approved fee and refresh budget. Confirm authority to create, mint and redeem these exact amounts. Use disposable test inventory. Stop on any failed check, unknown submission, conflicting reading, halt or unexpected balance. Never request key contents, change governance or repeat a write to see if it worked.

## 1. What you launch

A NAV coin is a native asset that trades to net asset value (NAV).<br>
Its reserve evidence is proven on chain under a registered verification policy.<br>
A finalized reading sets a price per unit and a supply ceiling.<br>
The issuer can mint against that ceiling. A holder can redeem for a claim.<br>
A secondary trade can clear above or below NAV.

**Already registered?** Jump to [pricing](#6-price-the-coin) or [health checks](#8-keep-the-price-fresh).

This example uses a public PFT balance and one registered observer. It needs no capture service. Consensus checks the signed verdict and collateral arithmetic. The observer must check the balance. This example creates no market, automatic payout or lock on the reserve.

## 2. Check the network, keys and fees

Use Bash, Python 3.10+ and a matching `postfiat-root-account` binary. Start in an empty private directory with a human-supplied `inputs.json`. Keep the same directory throughout. Replace the labels below. Use integer port numbers and absolute local paths. Never put key material in this file.

```json
{
  "chain": "local-CHAIN",
  "genesis": "FULL_GENESIS_HASH",
  "ports": [23000, 23001],
  "accounts": ["ISSUER", "HOLDER", "ATTESTOR", "RESERVE"],
  "keys": ["/path/issuer", "/path/holder", "/path/attestor"],
  "cli": "/path/postfiat-root-account",
  "code": "RAIN",
  "gate_blocks": [],
  "refreshes": 2
}
```

Use three funded signers with ML-DSA-87 everyday keys appointed at epoch 1. The fourth account holds exactly 1,000 test PFT and never signs. Dedicate it to this coin. Exclude all other activity. Use a new issuer/code pair, an unused profile and a new attestor. The example keeps the keys on one test machine. For independent assurance, the observer must control its own key and data source.

The rehearsal used the [PR #835 revision](https://github.com/postfiatorg/postfiatl1v2/commit/afc935eb679ef2b487f3f828be218ab68b9c498b) on six local validators. The example ports above are placeholders for trusted, locally forwarded TCP RPC endpoints. Use the first for submission and the second for comparison. A public HTTP endpoint will not speak this protocol.

The helper requires 1 PFT per signer as a starting budget. One PFT is 1,000,000 atoms. It quotes each fee, checks the account reserve and caps each fee at 200,000 atoms. These are example budgets. It writes an exclusive intent before submission. It checks a certified receipt and reads the transaction back by ID. Verify commands exit nonzero on a failed check.

### Install the local RPC and signing helper

Run this block once. Its last line prints the pinned chain and genesis. A mismatch stops with `wrong network`.

<details markdown="1">
<summary>Copy the RPC helper and verify the network</summary>

```bash
set -eu
umask 077
test ! -e coin.py && test ! -e keep.py || exit 1
cat > coin.py <<'PY'
import hashlib, json, socket, subprocess, tempfile, time
from pathlib import Path

cfg = json.loads(Path("inputs.json").read_text())
chain, genesis = cfg["chain"], cfg["genesis"]
I, H, A, R = cfg["accounts"]
port, peer = cfg["ports"]
keys = dict(zip((I, H, A), cfg["keys"], strict=True))
code, unit, cap = cfg["code"], 10**6, 10**9

def check(ok, reason):
    if not ok:
        raise SystemExit(reason)

def rpc(method, at=port, **params):
    req = dict(version="postfiat-local-rpc-v1", id="nav", method=method, params=params)
    with socket.create_connection(("localhost", at), 180) as conn:
        conn.sendall((json.dumps(req) + "\n").encode())
        reply = json.loads(conn.makefile().readline())
    check(reply["ok"], reply.get("error"))
    return reply["result"]

def status(at=port):
    s = rpc("status", at)
    check((s["chain_id"], s["genesis_hash"]) == (chain, genesis), "wrong network")
    return s

def gates():
    tip = status()["block_height"]
    active = {}
    for h in cfg["gate_blocks"]:
        b, = rpc("blocks", from_height=h, limit=1)
        head = b["header"]
        check(head["height"] == h and head["certificate"] and
              head["batch_kind"] == "governance", "bad block")
        entry, = rpc("batch_archive", batch_id=head["batch_id"], limit=2)
        data = json.loads(entry["payload_json"])
        check(data["batch_id"] == head["batch_id"], "wrong archive")
        for a in data["amendments"]:
            t = a["amendment_id"]
            r, = rpc("receipts", tx_id=t)
            check(t in b["receipt_ids"] and r["tx_id"] == t and r["accepted"],
                  "gate refused")
            start = int(a["value"])
            check(tip >= start, "gate pending")
            active[a["kind"]] = min(start, active.get(a["kind"], start))
    print("gates", active or "no amendments requested")
    if chain == "postfiat-testnet-1":
        check({"asset_gate_v1_activation_height", "vault_bridge_route_authority_activation_height",
               "solana_bridge_activation_height", "navcoin_vault_safety_v1_activation_height"}
              <= active.keys(), "missing gate evidence")

def balance(address, at=port):
    return rpc("account", at, address=address)["balance"]

def preflight():
    check(chain.startswith("local-") or chain == "postfiat-testnet-1", "test only")
    gates()
    check(1 <= cfg["refreshes"] <= 100, "check refresh budget")
    check(port != peer and len({I,H,A,R}) == 4, "separate roles required")
    for addr, path in keys.items():
        a = rpc("account", address=addr)
        check(a.get("root_authority", {}).get("epoch") == 1 and Path(path).is_file(),
              "need epoch 1 everyday key")
        check(a["balance"] >= 10**6, "low fee budget")
    check(status()["node_id"] != status(peer)["node_id"], "need two nodes")
    for p in (port, peer):
        s = status(p)
        check(balance(R, p) == cap, "reserve changed")
        print(s["node_id"], s["block_height"], s["build_git_revision"], "reserve", cap)

def verify(label):
    op = json.loads(Path(label + ".intent").read_text())
    tx = Path(label + ".tx").read_text()
    f = rpc("tx", tx_id=tx)
    row, = f["transaction_rows"]
    b = f["block"]
    check(row["from"] == op["source"] and row["sequence"] == op["sequence"]
          and row["transaction_kind"] == op["operation"] and f["proof_id"]
          and f["confirmed"] and f["receipt"]["accepted"] and row["accepted"]
          and tx == f["receipt"]["tx_id"] == row["tx_id"] == b["receipt_ids"][f["receipt_index"]]
          and b["header"]["certificate"] and row["block_height"] == b["header"]["height"]
          and (f["chain_id"], f["genesis_hash"]) == (chain, genesis), "unconfirmed")
    print(row["transaction_kind"], row["block_height"], tx)
    return row["block_height"]

def send(label, who, operation, **fields):
    check(chain.startswith("local-") or chain == "postfiat-testnet-1", "test only")
    status()
    op = dict(operation=operation, **fields)
    deadline = time.monotonic() + 180
    while True:
        try:
            q = rpc("asset_fee_quote", source=who, operation_json=json.dumps(op))
            break
        except SystemExit as err:
            if "stale pending" not in str(err) or time.monotonic() >= deadline:
                raise
            time.sleep(2)
    check((q["chain_id"], q["genesis_hash"], q["source"]) == (chain, genesis, who),
          "wrong quote")
    fee = q["minimum_fee"]
    check(q["sender_meets_reserve_after_fee"] and fee <= 200000
          and not q["mempool_pending_for_sender"], "check fees or pending tx")
    body = dict(chain_id=chain, genesis_hash=genesis, protocol_version=q["protocol_version"],
                address_namespace="postfiat.address.v1", transaction_kind=q["transaction_kind"],
                signature_algorithm_id="ML-DSA-87", source=who, fee=fee, sequence=q["sequence"], **op)
    with tempfile.TemporaryDirectory() as d:
        u, s = Path(d)/"unsigned", Path(d)/"signed"
        u.write_text(json.dumps(body))
        subprocess.run([cfg["cli"], "sign", "asset", keys[who], "1", u, s], check=True,
                       capture_output=True)
        with open(label + ".intent", "x") as log:
            json.dump(body, log)
        f = rpc("mempool_submit_signed_asset_transaction_finality",
                signed_asset_transaction_json=s.read_text())["finality"]
    check(f["confirmed"] and f["receipt"]["accepted"], f["receipt"]["code"])
    Path(label + ".tx").write_text(f["receipt"]["tx_id"])
    print(label, "accepted, fee", fee)
    deadline = time.monotonic() + 180
    while status()["block_height"] < f["block"]["header"]["height"]:
        check(time.monotonic() < deadline, "node behind")
        time.sleep(1)
    return verify(label)

PY
python3 -c 'from coin import *; print(status()["chain_id"], status()["genesis_hash"])'
```

</details>

### Verify the gates and accounts

For a fresh local network with the testnet genesis rules, leave `gate_blocks` empty. This non-bridge example with an explicit trustline ran without any governance batches. On the 16 December restart of `postfiat-testnet-1`, use `[2478, 2484]` and the independently verified full genesis hash beginning `ded9fc11`. Those are filing heights. The helper checks the block certificate field, archived amendment, receipt and effective height. RPC access must include history. Use trusted nodes.

```bash
python3 -c 'from coin import *; preflight()'
```

Expect two different node IDs, heights, build revisions and `reserve 1000000000`. An unappointed signer gives `need epoch 1 everyday key`. Local output includes `no amendments requested`. For the restarted testnet require these results before continuing.

| Amendment | Active from | Purpose |
|---|---:|---|
| `asset_gate_v1_activation_height` | 2479 | Asset movement and recipient eligibility |
| `vault_bridge_route_authority_activation_height` | 2479 | Governed vault routes |
| `solana_bridge_activation_height` | 2479 | Solana bridge |
| `navcoin_vault_safety_v1_activation_height` | 2485 | Vault safety and SP1 pricing prerequisite |

The two bridge activations are deployment checks here. A direct PFT reading does not require a bridge or FastSwap. For SP1 also verify the matching genesis. `navcoin_overlay_guardrails_v1_activation_height`, `bridge_quorum_policy_v2_activation_height`, `bridge_cancel_v2_activation_height` and `navcoin_valuation_scale_v1_activation_height` are 1 on this release. RPC `status` identifies genesis but omits those settings. Check the [execution guard](https://github.com/postfiatorg/postfiatl1v2/blob/afc935eb679ef2b487f3f828be218ab68b9c498b/crates/execution/src/nft_escrow_asset_execution.rs#L2027-L2048). Stop if the network requires an authenticated genesis route that excludes this profile.

## 3. Create the native asset

Use six decimals. The maximum is 1,000 units. The issuer disables authorization, freezing and clawback. Save the ID returned by `issuer_assets`. The code alone cannot identify the asset.

```bash
cat >> coin.py <<'PY'
def create():
    send("create", I, "asset_create", issuer=I, code=code, version=1, precision=6,
         display_name=code, max_supply=cap, requires_authorization=False,
         freeze_enabled=False, clawback_enabled=False)

def asset():
    a, = [x for x in rpc("issuer_assets", issuer=I)["assets"] if x["code"] == code]
    info = rpc("asset_info", asset_id=a["asset_id"])["asset"]
    check(info["issuer"] == I and info["code"] == code and info["precision"] == 6
          and info["max_supply"] == cap, "wrong asset")
    return info

PY
python3 -c 'from coin import *; create()'
python3 -c 'from coin import *; verify("create"); check(asset()["outstanding_supply"] == 0, "issued"); print(asset()["asset_id"], 0)'
```

Expect `asset_create`, a height and transaction ID, then the asset ID and `0` outstanding. An existing definition gives `duplicate_asset`.

## 4. Register the proof profile

The profile ID commits to ordered fields. The registrant pays for registration. Its address is outside the [profile hash](https://github.com/postfiatorg/postfiatl1v2/blob/afc935eb679ef2b487f3f828be218ab68b9c498b/crates/types/src/market_nav_asset_types.rs#L853-L896). Keep the order and final newline.

```bash
cat >> coin.py <<'PY'
profile = dict(verifier_kind="multi-fetch-quorum", source_class="public-pft",
               max_snapshot_age_blocks=20, challenge_window_blocks=3,
               max_epoch_gap_blocks=100, settle_deadline_blocks=0,
               min_challenge_bond=0, min_attestations=1, tolerance_bp=0,
               valuation_policy_hash="", sp1_program_vkey="", sp1_proof_encoding="",
               max_proof_bytes=0, max_public_values_bytes=0)
fields = "".join(f"{k}={v}\n" for k,v in profile.items())
pid = hashlib.sha3_384(b"postfiat.nav_proof_profile_id.v1\0" + fields.encode()).hexdigest()

def register():
    send("profile", I, "nav_profile_register", registrant=I, **profile)

PY
python3 -c 'from coin import *; register()'
python3 -c 'from coin import *; verify("profile"); print(pid)'
```

Expect `nav_profile_register` and an ID starting `08c5058d`. On `duplicate_nav_profile`, stop and verify the existing registration against every field before reusing it.

| Field | Meaning in this example |
|---|---|
| `verifier_kind`, `source_class` | Multi-fetch requires signed observations. The source label describes the public PFT reader. |
| `max_snapshot_age_blocks` | Finalize within 20 blocks of submission. |
| `challenge_window_blocks` | Wait at least 3 blocks after submission. |
| `max_epoch_gap_blocks` | Allow price use through 100 blocks after finalization. |
| `settle_deadline_blocks` | Zero disables the overdue-claim mint stop. A positive deadline blocks mint once a pending claim is older. |
| `min_challenge_bond` | Minimum PFT atoms a challenger posts. Zero here. |
| `min_attestations` | One passing verdict required. Multi-fetch requires a positive count. The packet holds at most 64 verdicts. |
| `tolerance_bp` | Observer tolerance in basis points. This reader requires exact equality. Validators receive verdicts. |
| `valuation_policy_hash` | Optional commitment to valuation rules here. Empty in this test. |
| `sp1_program_vkey`, `sp1_proof_encoding`, `max_proof_bytes`, `max_public_values_bytes` | SP1 program, encoding and size ceilings. Unused here. |

Omitted fields default to empty, zero or false. Bridge profiles can set `bridge_observer_min_confirmations` and `vault_bridge_route_policy_hash`. SP1 reserve profiles bind `public_values_schema`, `source_manifest_hash`, `valuation_unit_id`, `max_observation_span_blocks` and `allow_controlled_sources`. These select the public data format, approved sources, unit, observation span and whether controlled sources count. SP1 reserve profiles use a different profile hash. See the [profile definition](https://github.com/postfiatorg/postfiatl1v2/blob/afc935eb679ef2b487f3f828be218ab68b9c498b/crates/types/src/market_nav_asset_types.rs#L526-L757).

## 5. Register the NAV asset

Bind the asset ID to the profile. Here the issuer also operates reserves and handles redemptions. `pft_1e6` is our label for millionths of PFT. The valuation unit belongs on the asset registration. It does not convert currencies.

```bash
cat >> coin.py <<'PY'
aid = asset()["asset_id"]

def bind():
    send("bind", I, "nav_asset_register", issuer=I, asset_id=aid, reserve_operator=I,
         proof_profile=pid, valuation_unit="pft_1e6", redemption_account=I)

def nav():
    s = status()
    n, = [x for x in s["active_nav_profiles"] if x["asset_id"] == aid]
    check(n["profile_id"] == pid and not n["halted"], "wrong profile or halted")
    return n

def proof():
    return rpc("nav_reserve_proof_status", asset_id=aid)

PY
python3 -c 'from coin import *; bind()'
python3 -c 'from coin import *; verify("bind"); check(nav()["finalized_epoch"] == 0 and proof()["active_profile"]["profile_id"] == pid, "bad binding"); print("bound", 0)'
```

Expect `nav_asset_register` and `bound 0`. Epoch zero has no price. Missing registrations give `missing_asset` or `unknown_nav_profile`. To audit the unit later, read the accepted transaction's batch with `batch_archive` and match the unsigned source and sequence. The active profile summary omits the asset unit.

## 6. Price the coin

**Finalize the next reading before the current one expires.** For the SP1 reserve verifier on this release, count 100 blocks from the **end of the observation**. The example below uses multi-fetch. Its 100 blocks come from the profile and start at **finalization**. Always budget for inclusion, the challenge delay and finalization.

### Calculate the price

Use integer atoms. With six decimals, divide net reserve atoms times 1,000,000 by the supply in coin atoms and round down. SP1 [requires that floor for positive supply](https://github.com/postfiatorg/postfiatl1v2/blob/afc935eb679ef2b487f3f828be218ab68b9c498b/crates/execution/src/nft_escrow_asset_execution.rs#L1989-L2009). Multi-fetch checks [collateral coverage](https://github.com/postfiatorg/postfiatl1v2/blob/afc935eb679ef2b487f3f828be218ab68b9c498b/crates/types/src/market_nav_asset_types.rs#L1017-L1042). Our reader also computes the floor.

At zero supply there is no quotient. A packet still needs a positive NAV. B24 reported 1,000,000 microdollars per unit by convention at zero supply. Its reserve was **423,583.91 USD**, not the price of one unit. A zero packet ceiling leaves no direct mint capacity. The [mint check](https://github.com/postfiatorg/postfiatl1v2/blob/afc935eb679ef2b487f3f828be218ab68b9c498b/crates/execution/src/nft_escrow_asset_execution.rs#L3934-L3955) compares outstanding supply after mint to the finalized ceiling.

Here the initial **issued** supply is zero. We declare an opening **packet ceiling** of 1,000,000,000 atoms against 1,000,000,000 PFT atoms. That permits 1,000 units at 1 PFT each. Later readings subtract the one pending redemption in step 7. This reader is specific to that inventory. For changing reserves, reconcile all liabilities and all issued supply before pricing.

### Read, submit, attest and finalize

The [issuer or registered reserve operator](https://github.com/postfiatorg/postfiatl1v2/blob/afc935eb679ef2b487f3f828be218ab68b9c498b/crates/execution/src/nft_escrow_asset_execution.rs#L2858-L2911) submits. The issuer finalizes. Both readers fetch the reserve via `account` and check inventory via `asset_info`. These hashes commit to the example's inputs. They are not an independent proof of ownership or exclusive backing.

For multi-fetch, an account signs `nav_attestor_register` once. Any registered attestor may vote once per submitted packet. Consensus does not restrict votes to the address hashed by this reader or require matching registration domains. It counts passing verdicts and rejects any failing verdict. An unregistered signer gets `unregistered_nav_attestor`. See [attestation checks](https://github.com/postfiatorg/postfiatl1v2/blob/afc935eb679ef2b487f3f828be218ab68b9c498b/crates/execution/src/nft_escrow_asset_execution.rs#L4303-L4376).

```bash
cat >> coin.py <<'PY'
def digest(*items):
    return hashlib.sha3_384(json.dumps(items, separators=(",", ":")).encode()).hexdigest()

def join():
    send("join", A, "nav_attestor_register", attestor=A, domain="public-pft", bond=0)

def reading(epoch, at):
    status(at)
    gross = balance(R, at)
    issued = rpc("asset_info", at, asset_id=aid)["asset"]["outstanding_supply"]
    check(gross == cap and issued == (0 if epoch == 1 else cap-unit),
          "reserve or inventory changed")
    due = 0 if epoch == 1 else unit
    net = gross - due
    supply = issued or cap
    price = net * unit // supply
    root = digest(genesis, aid, epoch, R, gross, due, supply, price)
    return dict(asset_id=aid, epoch=epoch, verified_net_assets=net,
                circulating_supply=supply, nav_per_unit=price, proof_profile=pid,
                reserve_accounts=[R], source_root=root, attestor_root=digest(A),
                reserve_packet_hash=digest(pid, root, A))

def pin(packet):
    return {k: packet[k] for k in ("asset_id", "epoch", "reserve_packet_hash")}

def refresh():
    e = nav()["finalized_epoch"] + 1
    packet = reading(e, port)
    print("epoch", e, "net", packet["verified_net_assets"], "NAV", packet["nav_per_unit"])
    check(reading(e, peer) == packet, "readers disagree")
    start = send(f"submit{e}", I, "nav_reserve_submit", issuer=I, submitter=I, **packet)
    check(reading(e, peer) == packet, "readers disagree")
    send(f"attest{e}", A, "nav_reserve_attest", attestor=A, **pin(packet),
         **{"pass": True}, observation_root=packet["source_root"])
    deadline = time.monotonic() + 600
    while status()["block_height"] < start + profile["challenge_window_blocks"]:
        check(time.monotonic() < deadline, "chain stalled")
        time.sleep(1)
    check(status()["block_height"] < start + profile["max_snapshot_age_blocks"], "too late")
    send(f"finish{e}", I, "nav_epoch_finalize", issuer=I, **pin(packet))

def health():
    n = nav()
    e = n["finalized_epoch"]
    check(e > 0, "unpriced")
    p, = [x for x in proof()["packets"] if x["epoch"] == e and x["state"] == "finalized"]
    label = f"finish{e}"
    saved = json.loads(Path(label + ".intent").read_text())
    check(pin(saved) == pin(dict(p, asset_id=aid)), "different finalization")
    end = verify(label) + n["max_epoch_gap_blocks"]
    tip = status()["block_height"]
    check(n["finalized_reserve_packet_hash"] == p["reserve_packet_hash"]
          and n["nav_per_unit"] == p["nav_per_unit"] == unit, "packet mismatch")
    print("epoch", e, "NAV", unit, "height", tip, "last usable", end)
    check(tip < end, "stale for next block")
    return end - tip

PY
python3 -c 'from coin import *; join()'
python3 -c 'from coin import *; verify("join"); check(reading(1, port) == reading(1, peer), "readers disagree"); print(reading(1, port)["nav_per_unit"])'
```

Expect `nav_attestor_register` and `1000000`. Now publish the first packet. The issuer waits for the challenge delay even if the quorum is already met.

```bash
python3 -c 'from coin import *; refresh()'
python3 -c 'from coin import *; verify("submit1"); verify("attest1"); health()'
```

Expect `nav_reserve_submit`, `nav_reserve_attest`, `nav_epoch_finalize` and `epoch 1 NAV 1000000`. In the rehearsal these landed at 39, 40 and 43. At 39 the earliest permitted finalization was 42. An early attempt gives `nav_challenge_window_open`. Missing votes give `nav_attestation_quorum_not_met`.

A challenge can still arrive while a multi-fetch packet is pending. An accepted challenge marks it challenged and halts the asset. Stop and investigate. With `ledger-transparent`, validators themselves sum native balances. With the active SP1 overlay they verify the proof. Neither path takes multi-fetch votes. Both reject the ordinary packet challenge. See [native checks](https://github.com/postfiatorg/postfiatl1v2/blob/afc935eb679ef2b487f3f828be218ab68b9c498b/crates/execution/src/nft_escrow_asset_execution.rs#L2925-L2968) and [challenge handling](https://github.com/postfiatorg/postfiatl1v2/blob/afc935eb679ef2b487f3f828be218ab68b9c498b/crates/execution/src/nft_escrow_asset_execution.rs#L3154-L3274).

### Which block closes the price?

Let **O** be `observation_not_after`, **S** the submission block, **F** the finalization block and **H** the execution block. Bounds include their endpoints. Use the earliest applicable limit.

| Check | Rule and source at PR #835 |
|---|---|
| SP1 observation | End cannot be in the future. End minus start must fit `max_observation_span_blocks`. A nonzero snapshot age also caps observation age. [nav_sp1_verifier.rs 284–306](https://github.com/postfiatorg/postfiatl1v2/blob/afc935eb679ef2b487f3f828be218ab68b9c498b/crates/execution/src/nav_sp1_verifier.rs#L284-L306) |
| SP1 successor | Use the next epoch. Advance the cutoff beyond the previous end and at least to the previous finalization. Do not regress the start. [nav_overlay.rs 779–829](https://github.com/postfiatorg/postfiatl1v2/blob/afc935eb679ef2b487f3f828be218ab68b9c498b/crates/execution/src/nav_overlay.rs#L779-L829) |
| SP1 submission | **O + 1 ≤ S ≤ O + 10**. Discard a late proof and recapture. [Constants 246–247](https://github.com/postfiatorg/postfiatl1v2/blob/afc935eb679ef2b487f3f828be218ab68b9c498b/crates/nav_reserve_protocol/src/lib.rs#L246-L247) and [nav_overlay.rs 858–866](https://github.com/postfiatorg/postfiatl1v2/blob/afc935eb679ef2b487f3f828be218ab68b9c498b/crates/execution/src/nav_overlay.rs#L858-L866) |
| Profile finalization | **S + challenge window ≤ F**. When snapshot age is positive, **F ≤ S + snapshot age**. Multi-fetch also needs the quorum. [nft_escrow_asset_execution.rs 3324–3400](https://github.com/postfiatorg/postfiatl1v2/blob/afc935eb679ef2b487f3f828be218ab68b9c498b/crates/execution/src/nft_escrow_asset_execution.rs#L3324-L3400) |
| SP1 finalization and use | **F and H ≤ O + 100**. A shorter nonzero snapshot age also applies from O. `MAX_PRICE_USE_WINDOW` is enforced at [nav_overlay.rs 1315–1325](https://github.com/postfiatorg/postfiatl1v2/blob/afc935eb679ef2b487f3f828be218ab68b9c498b/crates/execution/src/nav_overlay.rs#L1315-L1325), [1365–1375](https://github.com/postfiatorg/postfiatl1v2/blob/afc935eb679ef2b487f3f828be218ab68b9c498b/crates/execution/src/nav_overlay.rs#L1365-L1375) and [1445–1482](https://github.com/postfiatorg/postfiatl1v2/blob/afc935eb679ef2b487f3f828be218ab68b9c498b/crates/execution/src/nav_overlay.rs#L1445-L1482). |
| Profile epoch gap | For a positive gap, **H ≤ F + max_epoch_gap_blocks**. The example uses 100. [nav_vault_asset_execution.rs 9985–10027](https://github.com/postfiatorg/postfiatl1v2/blob/afc935eb679ef2b487f3f828be218ab68b9c498b/crates/execution/src/nav_vault_asset_execution.rs#L9985-L10027) |
| Settlement | A positive deadline blocks mint after claim creation height plus `settle_deadline_blocks` if still pending. [nft_escrow_asset_execution.rs 3900–3917](https://github.com/postfiatorg/postfiatl1v2/blob/afc935eb679ef2b487f3f828be218ab68b9c498b/crates/execution/src/nft_escrow_asset_execution.rs#L3900-L3917) |
| Primary route | Respect the route's own expiry and maximum NAV age too. [nav_overlay.rs 1546–1566](https://github.com/postfiatorg/postfiatl1v2/blob/afc935eb679ef2b487f3f828be218ab68b9c498b/crates/execution/src/nav_overlay.rs#L1546-L1566) |

The [NAVCoin specification §3](../navcoins/navcoin-create-and-swap-spec.md#3-route-states-and-freshness-contract) calls a route Open with a recent finalization, an open venue and no pause. It calls an epoch over 100 blocks old Stale. The SP1 observation check can close pricing **earlier**. Finalizing eight blocks after capture leaves 92 more blocks. The spec's four-hour watchdog is a separate operating rule.

While stale, you can inspect the last packet, submit fresh evidence and finalize a replacement. Ordinary transfers and secondary trading can continue subject to their own controls. They have no guaranteed NAV price. Stale SP1 pricing blocks mint, redeem, primary buys and sells and redemption funding. It does not erase existing claims. See the [priced operations and verifier selection](https://github.com/postfiatorg/postfiatl1v2/blob/afc935eb679ef2b487f3f828be218ab68b9c498b/crates/execution/src/nav_overlay.rs#L1606-L1651).

### Live examples and cost per reading

On 19 December 2026 the restarted testnet recorded B24 at **O 2498, S 2505, F 2506**. The last eligible price block was **2598**. From **2599** the reading was stale even though the profile allowed 4,320 blocks for snapshot and epoch gap. BMNRC was registered at 2508 but still had no packet at 2859. Its external quote was stale. Both used `usd_1e6`, SP1, zero challenge delay and zero on-chain votes. Proof-source signatures are separate from `nav_reserve_attest`. Observation spans were 1 and 50 blocks respectively. Their settlement deadlines were 256 and 0.

| Reading | Cost observed |
|---|---|
| Public PFT balance | No paid capture. Local submit 35,072 + attest 41 + finalize 40 = **35,153 atoms (0.035153 PFT)**. Add any RPC or hosting cost. |
| B24 | Submit and finalize paid **0.4 test PFT** combined. One capture reserved **USD 8.04** and proving incurred **USD 0.143**. USD 8.183 is a budgeting example. The capture bill was not audited. |

Count actual blocks. At one block per minute, 100 blocks last 100 minutes. A daily reading cannot maintain continuous SP1 pricing at that rate. An 80-block observation cadence means 18 captures per day. Finish each successor within the previous window and still submit within ten blocks of its own observation. At those sample costs, 18 cycles cost 0.632754 PFT for the public reader or about USD 147.29 plus 7.2 test PFT for B24. Requote fees and confirm the budget before automating.

## 7. Mint and redeem at the fresh NAV

The holder opens a trustline with a 10-atom reserve field and a 1,000-unit limit. Verify both the line and total outstanding supply.

```bash
cat >> coin.py <<'PY'
def trust():
    send("trust", H, "trust_set", account=H, issuer=I, asset_id=aid, limit=cap, reserve_paid=10)

def supply(want):
    line, = rpc("account_lines", account=H, asset_id=aid)["lines"]
    check(line["balance"] == asset()["outstanding_supply"] == want, "balance mismatch")
    print("holder and outstanding", want)

def trade(mint):
    check(health() > 2, "refresh first")
    n = nav()
    check(n["finalized_epoch"] == 1, "opening trades only")
    ref = dict(issuer=I, asset_id=aid, epoch=n["finalized_epoch"],
               reserve_packet_hash=n["finalized_reserve_packet_hash"])
    if mint:
        send("mint", I, "nav_mint_at_nav", to=H, amount=cap, **ref)
    else:
        send("redeem", H, "nav_redeem_at_nav", owner=H, amount=unit, **ref)

PY
python3 -c 'from coin import *; trust()'
python3 -c 'from coin import *; verify("trust"); supply(0)'
```

Expect `trust_set` and `holder and outstanding 0`. Now the issuer mints the opening amount. The epoch and packet hash must match the current finalization.

```bash
python3 -c 'from coin import *; trade(True)'
python3 -c 'from coin import *; verify("mint"); supply(cap)'
```

Expect `nav_mint_at_nav` and `holder and outstanding 1000000000`. Exceeding the packet ceiling gives `nav_supply_cap_exceeded`. The holder can now redeem one unit.

```bash
python3 -c 'from coin import *; trade(False)'
python3 -c 'from coin import *; verify("redeem"); supply(cap-unit)'
```

Expect `nav_redeem_at_nav` and `holder and outstanding 999000000`. That creates a [pending claim](https://github.com/postfiatorg/postfiatl1v2/blob/afc935eb679ef2b487f3f828be218ab68b9c498b/crates/execution/src/nft_escrow_asset_execution.rs#L4102-L4146) worth one PFT. It does not send PFT. Actual payment and `nav_redeem_settle` are separate. Leave the reserve untouched for this exercise. Never record settlement without evidence of delivery.

## 8. Keep the price fresh

Run one foreground timer. The first refresh immediately accounts for the pending claim. The next starts after 70 more blocks. Keep the process running until it exits. The example stops after two refreshes. Set the approved count once in the inputs (1 to 100). The timer waits up to three hours for each trigger and ten minutes for the challenge delay. These are local safety limits. Each additional cycle costs three signed transactions. A changed balance or inventory stops the reader. Check the reserve independently before restarting.

```bash
cat > keep.py <<'PY'
from coin import *

verify("redeem")
supply(cap-unit)
for cycle in range(cfg["refreshes"]):
    if cycle:
        deadline = time.monotonic() + 3*3600
        while status()["block_height"] < wake:
            check(time.monotonic() < deadline, "chain stalled")
            time.sleep(3)
    refresh()
    health()
    wake = status()["block_height"] + 70

PY
python3 -u keep.py
python3 -c 'from coin import *; check(nav()["finalized_epoch"] == 1 + cfg["refreshes"], "refresh incomplete"); health(); supply(cap-unit)'
```

With the supplied count expect epochs 2 and 3 with `net 999000000 NAV 1000000`. Check again from the same directory. The final line should be `OK`.

```bash
python3 -c 'from coin import *; health(); print("OK")'
```

Health matches the active profile in `status` to the finalized packet in `nav_reserve_proof_status` and reads F from `tx`. Use the header height. The packet list holds only the 16 latest entries. A missing match requires investigation. The helper stops at the last usable block because the next transaction would land too late. For SP1 monitoring also take the minimum with **O + 100** and any shorter observation limit.

## 9. Troubleshoot a stopped launch

A fee quote can succeed for a transaction that admission will reject. Read the inner code. After an ambiguous result, stop. Match the saved intent's source and sequence against `account_tx`, then check `tx` and the archived operation. Never delete the intent and send again blindly.

| Code or message | Cause and next action |
|---|---|
| `rpc_error` with `stale pending` or `bad_sequence` | The node may still list a finalized transaction. Wait for synchronization and requote. Reconcile a persistent sequence mismatch. |
| `rpc_mempool_submit_rate_limited` | Too many submissions. Let the limit reset and reconcile outstanding writes. |
| `rpc_finality_submit_failed` | Inspect the inner admission code below. Stop if the outcome is unclear. |
| `duplicate_asset`, `missing_asset` | Check the issuer, code and ID. Verify the existing asset or complete step 3. |
| `duplicate_nav_profile`, `unknown_nav_profile` | Match the ordered fields and registered ID. Register a missing profile before binding. |
| `duplicate_nav_attestor`, `unregistered_nav_attestor` | Check the signing address. Register it once before voting. |
| `stale_nav_epoch`, `nav_epoch_mismatch` | Use the next epoch for new evidence and the finalized epoch for a trade. |
| `missing_reserve_accounts`, `nav_reserve_undercollateralized` | Declare the reserve source. Reconcile net backing, ceiling and integer scale. |
| `missing_nav_reserve_packet` | Verify the accepted submission, epoch and packet hash. |
| `nav_challenge_window_open`, `nav_attestation_quorum_not_met` | Wait until the deadline and obtain the required passing votes. |
| `nav_failed_attestations_present`, `nav_asset_halted` | Investigate the failed reading or challenge. Stop trading and resolve the cause. |
| `stale_nav_reserve_packet` | The submission aged out before finalization. Collect a replacement. |
| `nav_cutoff_lag_invalid`, `nav_price_window_expired`, `nav_reserve_observation_stale` | SP1 evidence missed a bound. Recapture and prove a new eligible observation. |
| `nav_reserve_stale_deadman`, `stale for next block` | The epoch gap ran out. Finalize a fresh reading before trading. |
| `reserve_mismatch` | A trustline update must preserve its existing reserve. Read `account_lines`. |
| `nav_supply_cap_exceeded`, `insufficient_issued_balance` | Reduce the mint to available capacity or redeem only units held. |
| `nav_redemptions_overdue` | Resolve and document overdue payments before minting again. |
