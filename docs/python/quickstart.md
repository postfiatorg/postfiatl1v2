# Python Client Quickstart

The Python client is under `python/postfiat_rpc`.

## Use From The Repo

```bash
PYTHONPATH=python python -m postfiat_rpc --endpoint 127.0.0.1:27650 --method status
PYTHONPATH=python python -m postfiat_rpc --endpoint 127.0.0.1:27650 --method ledger
PYTHONPATH=python python -m postfiat_rpc --endpoint 127.0.0.1:27650 --method fee
```

## Account History

```bash
PYTHONPATH=python python -m postfiat_rpc \
  --endpoint 127.0.0.1:27650 \
  --method account_tx_history \
  --address <address> \
  --to-height 100 \
  --window-size 100
```

## Wallet Functions

The canonical Python wallet helpers are exported from `postfiat_rpc`.
For TrustSet, issued-token, escrow, NFT, offer, and atomic-swap examples, see
[XRP-Style Python Transactions](xrp-style-transactions.md). For smaller
snippets, see [Python Examples](examples.md).

```python
from postfiat_rpc import (
    PostFiatRpcClient,
    create_wallet,
    request_faucet_pft,
    send_pft,
)

client = PostFiatRpcClient("127.0.0.1:27650")
wallet = create_wallet(chain_id="postfiat-local", wallet_dir="wallets")  # the chain id of scripts/devnet-up

request_faucet_pft(
    data_dir="devnet/local/node0",
    faucet_key_file="devnet/local/faucet_key.json",
    to_address=wallet.address,
    amount=1_000,
)

result = send_pft(
    client,
    wallet=wallet,
    to_address="pfrecipient...",
    amount=100,
)
print(result.tx_id)
```

Pass `faucet_key_file` to the faucet key written outside the validator data
directory (for `scripts/devnet-up`, `devnet/local/faucet_key.json`). See the
[faucet runbook](../runbooks/faucet-testnet-transactions.md) for the CLI flow.

## Smoke Evidence

The smoke reports (`testnet-live-python-rpc-client-smoke`,
`testnet-python-rpc-client-smoke`, `testnet-six-wallet-account-tx-smoke`,
`testnet-python-wallet-functions-smoke`) were archived outside the repository
with the other generated reports (`reports/README.md`). The client's tests are
in `python/tests/`.

## Resume a ledger-history sync

Use `postfiat-node rpc-catch-up --checkpoint-history` with the usual local
data directory and source flags. This opt-in full-audit mode uses the existing
certified apply path. It writes `ledger-history-checkpoint.json` in the node
data directory after each applied block passes the height, hash and state-root
checks. The file is atomically replaced and synced. An empty chain has no
completed block and needs no file.

The JSON contract is `schema: postfiat-ledger-history-checkpoint-v1`,
`chain_id`, `genesis_hash`, `protocol_version`, `height` (last completed block,
starting at 1), `block_hash` and `state_root`. Resume starts from the durable
node tip. If a crash advanced the ledger before the cursor was saved, restart
checks the old cursor against retained local history and catches it up. A
cursor ahead of the ledger, from another domain, or with a different hash or
root is rejected. Keep separate directories for independent node writers.
The cursor records progress; the existing final audit still runs.

A Python reader can start from its own saved cursor or one exported by the
node. Pass a trusted RPC endpoint. The SDK checks history continuity and the
advertised tip; consensus certificate verification remains in the node.

```python
from postfiat_rpc.history_sync import LedgerCheckpoint, iter_ledger_history

cursor = LedgerCheckpoint.load("reader-progress.json")  # None on first use
for block, cursor in iter_ledger_history(client, cursor):
    index_block_idempotently(block)
    cursor.save("reader-progress.json")
```

Use a separate cursor per reader. Save after committing application work;
a crash between those operations can redeliver the last block. A reader that
requires atomic application effects can store the cursor and its updates in
the same transaction.

To stream newline-delimited JSON from the repository checkout, run
`PYTHONPATH=python python -m postfiat_rpc.history_sync --endpoint 127.0.0.1:27650 --checkpoint reader-progress.json`.
The CLI advances its cursor after flushing each block to stdout. When downstream
processing needs its own acknowledgement, use the iterator instead.
