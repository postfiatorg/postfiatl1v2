# Solana deposits on postfiat-testnet-1

Run these tools from an operator checkout with Python 3 and solders. Keep the signer and the
wallet API token on the operator host. The remote observer needs only public vault and binding
values and its own non-voting identity.

## Export an anchor

Build Agave 4.4.1 with the observer patch in `ops/sol-public-node`. Start `run-node.sh` with
a fresh mainnet snapshot pair and the custody PDA in `public-capture/watch-account`. Use
`observer-anchor.py` on the caught-up observer with the epoch's first slot, the finalized
slot, and the base58 vault and binding. Bring back the numbered bank directory containing
`certificate`, `finalized-id`, `shreds`, `state` and `validators`.

```sh
python3 ops/sol-live/certified_anchor.py "$BANK" "$NEW_EXPORT" \
  --capture "$SOL_CAPTURE" --vault "$VAULT_BASE58" --binding "$BINDING_BASE58"
```

The command rebuilds the witness with the local capture binary and checks the bank and parent
against finalized mainnet RPC. The export keeps the actual bank slot separately from the epoch
start. Give the manager `anchor-meta.json` and `validators` from the same export for route
activation. Never substitute an older epoch's validator table.

## Run the relay

Set the following values in a private operator environment.

| Variables | Meaning |
| --- | --- |
| SOL_L1_GENESIS, SOL_ASSET, SOL_VAULT_HEX, SOL_ROUTE_BINDING | Hex pins for this chain, PFUSDC family, vault program and Solana route |
| SOL_ACTIVATION_BLOCK, SOL_PROFILE_HASH, SOL_PROFILE_FILE | Finalized activation block hash, approved profile hash and exact approved profile JSON |
| SOL_VALIDATOR_PORTS | Space-separated local validator RPC tunnel ports in proposer order |
| SOL_SUBMITTER, SOL_SIGNER_FILE, SOL_ROOT_CLI | Fee payer, everyday signing file and account CLI |
| SOL_OBSERVER_CONFIG | Dedicated SSH configuration with a pinned host key and alias `obs` |
| SOL_CAPTURE, SOL_VERIFY_HOST | Local capture and ingress host executables |
| SOL_PROVER_SOCKET | Forwarded warm prover Unix socket |
| SOL_RELAY_HOME | Private state directory containing an existing `wallet-api-token` |
| SOL_TEST_OPERATOR, SOL_TEST_RECIPIENT | During qualification, require a single deposit by this Solana signer to this lowercase holder address, capped at one USDC |

```sh
python3 ops/sol-live/sol_testnet_relay.py --check
python3 ops/sol-live/sol_testnet_relay.py
```

The generic family route lookup skips Solana ingress on this release. The relay reads the
committed governance batch and the accepted amendment receipt, matches the configured
profile and follows block hashes from activation through the current tip. A later activation
for the same route requires operator review. Use a recent activation with the complete block
archive available on the selected validator.

The first command checks the governed route, observer and prover independently. The second
runs the custody watcher and the local wallet API. Operator mode keeps public readiness at
HTTP 503 and exposes a separate `operator_ready` flag. A missing route or stale anchor
blocks signing. The watcher polls the most recent 25 custody signatures. After an extended
outage, reconcile earlier slots separately.

Compare the finalized Solana receipt with the certified journal, the accepted L1 transaction
and the holder's account assets. A job interrupted during submission stays fenced against
resubmission. Reconcile it by transaction ID or signer sequence before manual recovery.
This relay handles deposits only.
