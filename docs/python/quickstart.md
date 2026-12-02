# Python Client Quickstart

The Python client is under `python/postfiat_rpc`.

## Discover read-only methods

From the repository root, list the canonical public reads and their CLI coverage:

```bash
PYTHONPATH=python python -m postfiat_rpc --list-read-only
```

The command reads the checked-in RPC inventory offline. Each tab-separated row
shows a method, its status, and either its CLI invocation flag or the reason for
a gap. Use `--help` to inspect the available parameters before running a query.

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
