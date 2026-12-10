# Faucet Testnet Transactions

Status: controlled-testnet operator checklist
Date: 2026-06-27

This runbook explains how to send PFT from the local operator faucet to a
target address on the controlled testnet or local devnet. The faucet is the
operator-funded account created during `postfiat-node init`.

Since #390, chain creation (`init`, `init --genesis-file` and
`init-consensus-v2`) never writes the faucet's private key into a validator
data directory. Every `init` command requires one of two explicit targets so
the genesis supply is never locked to an unrecoverable key:

- `--faucet-key-output PATH` writes the key file, mode `0600`, to `PATH`,
  which must be outside the data directory and must not exist yet;
- `--faucet-account-file PATH` gives the genesis balance to an existing
  public-only account file and writes no key.

`scripts/devnet-up` writes the key to `devnet/local/faucet_key.json`
(override with `FAUCET_KEY_FILE`); `scripts/node-init` writes it to
`<data-dir>.faucet_key.json`, for example `.postfiat/node0.faucet_key.json`.
A data directory created before #390 can still hold a `faucet_key.json`;
`scripts/testnet-validator-doctor` reports it as the critical
`spendable_faucet_key_present_in_validator_dir`.

## Do Not Publish

Never paste or upload:

- `faucet_key.json`
- `faucet_account.json`
- raw validator key material

## Prerequisites

- A built `postfiat-node` binary (`target/debug/postfiat-node` or
  `target/release/postfiat-node`).
- An initialized data directory containing `faucet_account.json` (created by
  `postfiat-node init` or `scripts/devnet-up`).
- The faucet key file written by `init --faucet-key-output`, outside the
  data directory (`devnet/local/faucet_key.json` for `scripts/devnet-up`).
- The recipient's PostFiat address (a `pf`-prefixed hex string).

## Scope Warning: Local Harness Only

The `batch-transfer` + `apply-batch` flow described below is a **local
harness / operator tool**. It requires local filesystem access to
validator data directories and faucet key material.

**Do not use `apply-batch` for WAN/testnet wallet sends.** WAN/testnet
wallets must use the RPC submit path:
`mempool_submit_signed_transfer` via a write-enabled RPC edge, followed
by polling `tx` / `receipts` for finality. The Python helpers
`send_pft()` (submit-only mode) and `send_pft_and_poll_finality()`
implement this path and never call `apply-batch`.

`apply-batch` is quarantined to local harness flows where the operator
has direct filesystem access to all validator data directories. See
`docs/specs/wallet-wan-devnet-finality-fix.md` for the full policy.

## CLI Flow: batch-transfer + apply-batch

The canonical **local harness** faucet flow is a two-step process:
create a signed transfer batch from the faucet account, then apply that
batch to each validator's data directory. This requires local filesystem
access to all validator data dirs.

### Step 1 — Create The Batch

```bash
postfiat-node batch-transfer \
  --data-dir devnet/local/node0 \
  --key-file devnet/local/faucet_key.json \
  --to pfde0ba09f38b1748f8d77709715e1095a0ff74d0f \
  --amount 20000000 \
  --batch-file /tmp/faucet-send/faucet-20pft.batch.json
```

This produces a JSON batch file containing the signed transparent transfer
from the faucet account. The batch is signed with the faucet key at the
current faucet sequence number.

| Flag | Description |
| --- | --- |
| `--data-dir` | Validator data directory; its genesis and ledger give the chain and the faucet's current sequence. |
| `--key-file` | Faucet key file that signs the transfer. Release builds require `--key-file` outside `--data-dir` and never fall back to `<data-dir>/faucet_key.json`. |
| `--to` | Recipient PostFiat address (`pf`-prefixed hex). |
| `--amount` | Raw PFT atoms as an integer. `1 PFT = 1,000,000` atoms. |
| `--batch-file` | Output path for the signed batch JSON. |

### Step 2 — Apply The Batch To Validators

```bash
postfiat-node apply-batch \
  --data-dir devnet/local/node0 \
  --batch-file /tmp/faucet-send/faucet-20pft.batch.json
```

For a multi-validator devnet, apply to each validator:

```bash
for i in 0 1 2 3; do
  postfiat-node apply-batch \
    --data-dir devnet/local/node$i \
    --batch-file /tmp/faucet-send/faucet-20pft.batch.json
done
```

Each `apply-batch` returns a receipt JSON array. A successful application
returns `"accepted": true` with `"code": "accepted"`.

### Sequence Note

The batch is signed at the faucet account's current sequence number on the
node that created it. All validators must be at the same chain height and
faucet sequence for the batch to be accepted by every node. If nodes have
diverged (e.g. from a prior single-node apply), re-initialize the devnet
with `scripts/devnet-up` before sending a new faucet batch. In a live
network using certified batch roundtrips, sequence propagation is handled
automatically.

### Step 3 — Verify The Recipient Balance

```bash
postfiat-node account \
  --data-dir devnet/local/node0 \
  --address pfde0ba09f38b1748f8d77709715e1095a0ff74d0f
```

Example output:

```json
{"address":"pfde0ba09f38b1748f8d77709715e1095a0ff74d0f","balance":20000000,"sequence":0,"public_key_hex":null}
```

## Wrapper Script

The repo includes `scripts/node-faucet`, which runs
`postfiat-node faucet --key-file <data-dir>.faucet_key.json` through
`cargo run` (a debug build):

```bash
scripts/node-faucet
```

It prints the whole faucet key record, private key included, so run it only
in a private shell. It does not send a transaction.

Since #390 the `faucet` command and the `faucet` RPC method exist only in
debug builds; a release build has neither. In a debug build the command reads
`--key-file PATH`, or `<data-dir>/faucet_key.json` with `--data-dir`.

## Python Helper

The Python helper for integration code is `request_faucet_pft()`.
It requires `faucet_key_file`, which points to the faucet key stored outside
every validator data directory, and passes `--key-file` to `batch-transfer`.

```python
from postfiat_rpc import request_faucet_pft

funding = request_faucet_pft(
    data_dir="devnet/local/node0",
    faucet_key_file="devnet/local/faucet_key.json",
    to_address="pfde0ba09f38b1748f8d77709715e1095a0ff74d0f",
    amount=20_000_000,
)

print(funding.tx_id)
```

For multi-validator local finality:

```python
from postfiat_rpc import request_faucet_pft

validators = [
    "devnet/local/node0",
    "devnet/local/node1",
    "devnet/local/node2",
    "devnet/local/node3",
]

funding = request_faucet_pft(
    data_dir=validators[0],
    faucet_key_file="devnet/local/faucet_key.json",
    to_address="pfde0ba09f38b1748f8d77709715e1095a0ff74d0f",
    amount=20_000_000,
    validator_data_dirs=validators,
)

print(funding.tx_id)
```

For a one-line human amount wrapper, use:

```bash
scripts/pftl-transfer.py faucet \
  --faucet-key-file devnet/local/faucet_key.json \
  --to pfde0ba09f38b1748f8d77709715e1095a0ff74d0f \
  --amount 20 \
  --allow-faucet-apply
```

`--allow-faucet-apply` is required: the faucet changes validator state, and the
wrapper refuses to run without it. `--faucet-key-file` (or
`PFTL_FAUCET_KEY_FILE`) selects the faucet key; when `--data-dir` is
`devnet/local/node0`, it defaults to `devnet/local/faucet_key.json` if present
and never reads `<data-dir>/faucet_key.json`.

### WAN/Testnet Wallet Send (No apply-batch)

For wallet sends on the WAN devnet or any live testnet, use the RPC
submit path instead of `apply-batch`:

```python
from postfiat_rpc import PostFiatRpcClient
from postfiat_rpc.wallet import send_pft, send_pft_and_poll_finality, load_wallet

client = PostFiatRpcClient("192.0.2.10:27650")
wallet = load_wallet(wallet_dir="/path/to/wallet", chain_id="postfiat-wan-devnet")

# Submit only — returns tx_id, does not wait for finality
result = send_pft(client, wallet=wallet, to_address="pf...", amount=1_000_000)
print(result.tx_id, result.submit_mode)  # submit_mode = "submit_only"

# Submit and poll — waits for finality receipt
result = send_pft_and_poll_finality(
    client, wallet=wallet, to_address="pf...", amount=1_000_000,
    poll_timeout_seconds=120.0,
)
print(result.tx_id, result.submit_mode, result.finalized)  # submit_and_poll, True
```

From the command line, `scripts/pftl-transfer.py send --poll-finality` reports
a poll that times out as a result, not an error: it exits `0` with `"ok": true` and
`result.finality_timeout: true`, and prints one warning line on stderr. The
transfer may still finalize: poll `result.tx_id`, and do not resubmit.

Neither of these functions calls `apply-batch`. The
`--finalize-data-dir` flag on `pftl-transfer.py` is labeled "(local
harness only)" and is the only path that invokes `apply-batch`.

See [Python RPC Client](python-rpc-client.md) and
[Python Wallet Functions](../python/wallet-functions.md) for the full
helper surface.

## Historical internal dashboard adapter

The former StakeHub dashboard server wrapped the same `batch-transfer` plus
`apply-batch` flow behind the `pftl_faucet_fund` action. That adapter is an
internal historical convenience, not part of the public faucet, wallet, or
protocol boundary. New tooling should invoke the documented PostFiat CLI/RPC
surface directly.

## Fee

The faucet transfer includes a minimum fee (32 base units at the current
protocol version) which is burned on acceptance. The fee is automatically
calculated and included in the signed batch.

## Related

- [Operator Day Two](operator-day-two.md)
- [Python RPC Client](python-rpc-client.md)
- [Python Wallet Functions](../python/wallet-functions.md)
- [Python Examples](../python/examples.md)
- [RPC Method Inventory](rpc-method-inventory.md)
