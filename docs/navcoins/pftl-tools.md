# NAVCoin PFTL Tools

> **Tooling lineage notice (2026-07-30):** Most commands below are generic or
> historical a651/devnet tools. The current A666 resident service, production
> deployment, and evidence entry points are documented in
> [A666 Current State](../status/A666-PFUSDC-PRIVATE-SWAP-CURRENT-STATE-20260730.md).
> Do not infer current production routing from an older script name.
> Added 2026-11-25: the B24 daily reading job and launch scripts are in
> `ops/b24-live/` and `ops/b24-replacement/`, and the read-only NAV proof
> watchdog is `tools/nav-proof-watch/`.

This page maps the main NAVCoin tools to the evidence they produce. It is a
starting point for operators and reviewers who need to find the actual scripts,
commands, Python builders, and contracts behind the docs.

## Smoke and evidence scripts

| Tool | Purpose | Availability |
|---|---|---|
| `scripts/navcoin-current-infra-smoke` | Runs the native NAV lifecycle: issued asset, NAV registration, reserve packet, epoch finalization, mint, offer-book swap, redeem, and validator convergence. | Archived outside this repository; see `scripts/README.md`. |
| `scripts/navcoin-multifetch-smoke` | Exercises `multi-fetch-quorum` against live Hyperliquid data with registered attestors, observation roots, tolerance policy, and quorum finalization. | Archived outside this repository; see `scripts/README.md`. |
| `scripts/hyperliquid-drift-study` | Measures snapshot drift so tolerance bands are based on observed external-source behavior instead of exact-match assumptions. | Archived outside this repository; see `scripts/README.md`. |
| `scripts/navcoin-a651-wan-devnet-phase1` | Registers and finalizes interim a651 NAV state on the WAN devnet. | Archived outside this repository; see `scripts/README.md`. |
| `scripts/navcoin-sp1-test-wan-devnet.sh` | Tests the SP1-backed a651 proof path against WAN devnet state. | Archived outside this repository; see `scripts/README.md`. |
| `scripts/navcoin-sp1-test-wan-devnet-remote.sh` | Remote-run variant of the SP1 WAN devnet proof path. | Archived outside this repository; see `scripts/README.md`. |
| `scripts/navcoin-a651-sp1-wan-devnet-remote.sh` | Remote a651/SP1 WAN devnet execution helper. | Archived outside this repository; see `scripts/README.md`. |
| `scripts/navcoin-market-ops-cold-start-check` | Checks market-operation cold-start assumptions and parameter readiness. | Archived outside this repository; see `scripts/README.md`. |
| `scripts/private-a651-pfusdc-optimized-swap-live` | Runs the legacy optimized private a651/pfUSDC shielded swap path for regression/reproduction. | Current in-repository command. |

Common local runs:

```bash
# HISTORICAL: the first two commands were archived outside the repository
# during the open-source cleanup; see scripts/README.md.
scripts/navcoin-current-infra-smoke
scripts/navcoin-multifetch-smoke
PYTHONPATH=python python3 docs/examples/navcoin_mint_and_nav.py --chain-id postfiat-navcoin-devnet
```

## Vault-bridge and pfUSDC commands

The vault-bridge path is the PFTL primitive behind source-labeled pfUSDC:

| Command | Purpose |
|---|---|
| `postfiat-node vault-bridge-asset-id` | Derives the PFTL issued-asset identity for a configured source asset and issuer. |
| `postfiat-node vault-bridge-bootstrap-bundle` | Writes PFTL setup operations for proof profile, asset creation, NAV registration, and initial trustlines. |
| `postfiat-node vault-bridge-deposit-intent` | Commits the intended PFTL recipient and source deposit identity before a bridge deposit is counted. |
| `postfiat-node vault-bridge-deposit-plan` | Converts a source-chain event or receipt into PFTL deposit operations. |
| `postfiat-node vault-bridge-deposit-relay-bundle` | Builds the PFTL relay bundle from a source receipt file. |
| `postfiat-node vault-bridge-deposit-relay-rpc-bundle` | Fetches the source-chain receipt and produces the PFTL relay bundle. |
| `postfiat-node vault-bridge-status` | Displays bridge asset status, counted capacity, buckets, and queue state. |
| `postfiat-node vault-bridge-receipts` | Lists source receipts and their PFTL accounting state. |
| `postfiat-node vault-bridge-export-reserve-packet` | Exports a reserve packet for replay or audit. |
| `postfiat-node vault-bridge-replay-reserve-packet` | Replays an exported reserve packet bundle. |
| `postfiat-node vault-bridge-burn-to-redeem-bundle` | Builds the PFTL burn path for source-chain withdrawal. |
| `postfiat-node vault-bridge-withdrawal-plan` | Derives the exact source-chain withdrawal packet from PFTL state. |
| `postfiat-node vault-bridge-withdrawal-signature-bundle` | Builds the controlled-launch verifier submission bundle for a finalized PFTL withdrawal. |
| `postfiat-node vault-bridge-withdrawal-relay-bundle` | Relays the accepted withdrawal packet to the source-chain vault. |

The detailed bridge profile is tracked in the source tree at
`docs/specs/vault-bridge-navcoin-profile.md`.

## Ethereum relays on the validator hosts

Each validator host runs three loopback Ethereum JSON-RPC relays:

| Port | Upstream | How it runs |
|---|---|---|
| `127.0.0.1:28701` | `https://ethereum-rpc.publicnode.com` | The enabled unit `navcoin-ethereum-rpc-28701.service`, on all six hosts |
| `127.0.0.1:28702` | `https://eth.drpc.org` | The enabled unit `navcoin-ethereum-rpc-28702.service`, on all six hosts |
| `127.0.0.1:28703` | `https://eth.drpc.org` | The enabled unit `navcoin-ethereum-rpc-28703.service`, on all six hosts |

All three run `/opt/postfiat/route-tools/navcoin-20260907/https-jsonrpc-loopback-proxy.py
--attempts 3` from enabled units in `/etc/systemd/system` that restart on boot.

Since 2026-10-01, 28701 refuses archive reads: `eth_getCode` at a historical block
returns HTTP 403, "Archive requests require a personal token". Plain block reads
still succeed. `ethereum-checkpoint-vote-sign` makes such archive reads, so
`scripts/a666-mainnet-return-import.sh` and
`scripts/a666-mainnet-record-destination-consume.sh` default to 28703. Set
`A666_VALIDATOR_ETHEREUM_RPC` to override the default. The observed relay state is
recorded in
[Current State](../status/chain-state-current.md#2026-10-16-archive-relay-runs-as-a-systemd-unit).

## FastSwap control certificates

`ActivateCommittee` (admit the next FastSwap and Ethereum bridge committee
epoch) and `StopPrepare` (fence one FastSwap policy epoch) need a control
certificate from the active FastSwap committee: a quorum of ML-DSA-65 votes
under `FASTLANE_CONTROL_CONTEXT_V1` over the committee domain (chain ID,
genesis hash, protocol version, epoch, root) and the action digest. The
`ActivateCommittee` digest binds the new committee's domain and root and the
final checkpoint ID; the `StopPrepare` digest binds the committee epoch,
policy epoch and finalized height. Each validator signs from its own key
file, as with `ethereum-checkpoint-vote-sign`:

```bash
# One node: build the unsigned message (refuses unless the epoch is active + 1,
# the root matches the active registry keys, and a drained final checkpoint is anchored).
postfiat-node fastswap-control-prepare --data-dir DIR --kind activate-committee \
  --epoch 2 --committee-root HEX --control-file activate-2.json
postfiat-node fastswap-control-prepare --data-dir DIR --kind stop-prepare \
  --policy-epoch N --control-file stop-prepare-N.json
# Each signer, on its own host: one vote.
postfiat-node fastswap-control-vote-sign --data-dir DIR --control-file activate-2.json \
  --validator validator-N --validator-key-file DIR/validator_keys.json --vote-file vote-N.json
# Anyone: check quorum and signatures, write the certificate.
postfiat-node fastswap-control-assemble --data-dir DIR --control-file activate-2.json \
  --vote-files vote-0.json,...,vote-4.json --certificate-file activate-2.certificate.json
```

`vote-sign` refuses a key that does not match the active committee and a
message the ledger would not admit. It keeps one record per (committee epoch,
kind, target epoch) under `fastswap-control-signing/`, next to
`ethereum-checkpoint-signing/`, and refuses a second different message;
re-signing the same message returns the recorded vote. `assemble` runs the
certificate through `execute_fastlane_control` on a copy of the ledger before
writing it. The certificate is the `Control` operation of
`mempool_submit_fastlane_primary_finality`. The final drained checkpoint is not
signed with `ethereum-checkpoint-vote-sign`, which signs Ethereum checkpoints;
its votes come from the FastSwap service request `fastswap_checkpoint_status`.

### Sign the FastLane submission fee

After fee schedule v1 activates, a separate ML-DSA-65 account pays for
`Redeem`, `AnchorCheckpoint`, `Control` and `IssuerControl`. Use a node
wallet key file and a current local ledger. On root-profile chains, fund the
[32-byte fee address](../specs/fee-schedule-v1.md) derived from that key.
The signer reports the address if the account is missing. The 20-byte
address in the key file is for legacy chains.

Start with a complete primary transaction. For the control certificate above,
wrap it once before signing.

```bash
jq '{operation: {kind: "control", certificate: .}}' activate-2.certificate.json > primary.json
postfiat-node fastlane-submission-fee-sign --data-dir DIR \
  --fastlane-primary-file primary.json --sponsor-key-file sponsor.json --output-file signed.json
postfiat-node rpc --data-dir DIR --method mempool_submit_fastlane_primary --fastlane-primary-file signed.json
```

The signer uses the minimum fee and the next sequence from the ledger.
Wait for one filing to commit before signing another with the same account.
Use a new output path. Before activation, skip signing and submit the
original filing.

For issuer control, install both binaries built with `new-devnet-accounts`
in the same directory. To assemble and sign in one step, run

```bash
postfiat-root-account attach-issuer-control certificate.json approval.json signed.json \
  --data-dir DIR --sponsor-key-file sponsor.json
```

Omit both flags to assemble without a fee. The issuer approval can still be
prepared offline.

## Python modules

Python source under `python/postfiat_rpc/` mirrors the NAV operation builders and
source adapters:

| Module | Role |
|---|---|
| `navcoin.py` | Builds NAV operation JSON, reserve packets, profile ids, attestor ops, reserve attestations, and redeem-settle operations. |
| `hyperliquid.py` | Fetches and normalizes public Hyperliquid account state for observation roots. |
| `solana.py` | Fetches and normalizes public Solana balances and stake-account state. |
| `basis_policy.py` | Applies the nSOL/nETH valuation policy, hedge-gap checks, margin checks, and policy hashing. |

The hosted example is [NAVCOIN Python Example](../business/navcoin-python-example.md).

## Solidity contracts

| File | Tooling role |
|---|---|
| `crates/ethereum-contracts/src/ERC20BridgeVault.sol` | Source-chain deposit custody and withdrawal payment. |
| `crates/ethereum-contracts/src/PFTLWithdrawalVerifier.sol` | Accepted PFTL withdrawal proof/challenge/finality record. |
| `crates/ethereum-contracts/src/PFTLBridgeAdapter.sol` | PFTL market-operation envelope admission. |
| `crates/ethereum-contracts/src/MarketOpsEnvelope.sol` | EVM representation of the PFTL envelope. |
| `crates/ethereum-contracts/src/MarketOpsVault.sol` | Alignment reserve execution. |
| `crates/ethereum-contracts/src/MintController.sol` | Escrowed above-NAV mint release. |
| `crates/ethereum-contracts/src/NAVGuardHook.sol` | Venue evidence adapter for Uniswap-shaped flows; controlled-launch only. |
| `crates/ethereum-contracts/src/PolicyRegistry.sol` | Accepted market-policy registry. |

## Evidence locations

Reports generated by smoke scripts normally land under `reports/`. The public
evidence index is [Evidence](../evidence/index.md). NAVCoin-specific detailed
pages are:

- [Detailed Proof Of Reserves](../business/navcoin-proof-of-reserves.md)
- [Current Infrastructure](../business/navcoin-current-infra.md)
- [Archive Summary](../evidence/navcoin-archive-summary.md)

Excluded internal handoffs and runbooks remain useful for operators, but they
are not part of the hosted MkDocs nav. Search them by path, for example
`docs/status/otc-swaps-mvp-proven-2026-06-19.md` and
`docs/runbooks/wan-devnet-full-live-end-to-end-run.md`.

## Local Ethereum export checks

From the repository root, run the following on Linux with Docker, Rust, Foundry and Python 3. Allow space for a release build of the SP1 host. The first run builds the pinned guest and host. Anvil reads Ethereum at a finalized block. The CLI runs Foundry against its disposable loopback fork.

```sh
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target/navcoin-export}"
export CARGO_BUILD_JOBS=4 RAYON_NUM_THREADS=4
python3 scripts/navcoin-verify-export.py --output /tmp/navcoin-export.json
```

To reproduce the program identity independently, build the ELF in an empty target directory with the same pinned image. The following commands print its SHA-256 and derive the SP1 verification key for comparison with `programs/pftl-uniswap-receipt-v2/program-info.json`.

```sh
programs/pftl-uniswap-receipt-v2/build.sh
SP1_PROVER=cpu cargo run --release --locked --manifest-path tools/pftl-uniswap-prover/Cargo.toml -- \
  program-info --elf "$CARGO_TARGET_DIR/export-elf/pftl-uniswap-receipt-v2-program"
```

Use a fresh report filename for each run. To repeat a specific observation, add `--block BLOCK_NUMBER` and choose an upstream that serves state at that block. To use an existing untouched Anvil mainnet fork on chain 31337, pass `--fork http://127.0.0.1:8545`.

The signed synthetic fixture issues at 10020 and redeems at 9980 basis points. The native route carries a SHA3-384 digest of the ASCII domain `postfiat.pftl_uniswap.export_route.v2`, one zero byte, the 48-byte base configuration digest, and both multipliers as four-byte big-endian integers in issue, redeem order. Register that digest as the route configuration and supply its base digest to the guest. The Ethereum verifier pins Keccak-256 of the base digest. For each route registration and each epoch advance, recompute the digest from the intended multipliers, then compare it with the finalized L1 route state before using the route.

To check the digest before preparing a route operation, substitute the 48-byte base and the intended issue and redeem multipliers. This example reproduces the signed export fixture's route digest.

```sh
python3 - <<'HASH'
from hashlib import sha3_384
from struct import pack
base = bytes.fromhex("10" * 48)
issue_bps, redeem_bps = 10020, 9980
print(sha3_384(b"postfiat.pftl_uniswap.export_route.v2\0" + base + pack(">II", issue_bps, redeem_bps)).hexdigest())
HASH
```

The CLI derives the verification key from the ELF and runs a synthetic export, a six-validator rotation and its child on the SP1 CPU backend. It compares the public bytes with the Foundry fixtures. The EVM tests exercise mint and expired-packet cancellation through a proof double, including cancellation after the controller stays paused past the deadline. The report records both wrapped-token pause reads at the fork block. Final-key Groth16 verification remains open.

The rotation fixtures are recordings of a local chain run, not hand-built structures. This command runs six validators on the real transport, rotates keys through the node's own governance commands, exports checkpoints with the node's exporter, and checks that the guest accepts what the chain signed. It takes a few minutes and binds loopback ports.

```sh
cargo test --locked -p postfiat-node --bin postfiat-node -- --ignored --exact --nocapture --test-threads=1 \
  pftl_uniswap_export_rotation_tests::chain_signed_rotations_verify_in_the_export_guest
```

To record new fixtures, set `PFTL_EXPORT_V2_FIXTURE_DIR` to a scratch directory when running it. Copy the four JSON files into `programs/pftl-uniswap-receipt-v2/fixtures`. For `rotation.json` and `rotation-child.json`, run the host tool's `export-v2` with `--elf`, `--witness` and `--output-dir`, and copy each `public-values.bin` over the matching `navcoin-rotation-values.bin` or `navcoin-rotation-child-values.bin` in `crates/ethereum-contracts/test/fixtures`. A new recording has new keys and a new genesis, so those two outputs change with it. The synthetic export fixture and its output do not.

### Pack an export for its proof

The node builds the V2 guest's input from its own data directory and checks it with the guest's statement before printing it. `BASE` is the route's base configuration digest from above, which the chain does not store.

```sh
postfiat-node pftl-uniswap-export-proof-input --data-dir DATA_DIR \
  --prior-checkpoint PRIOR_BLOCK --packet-hash PACKET_HASH --base-route-config BASE > export.json
# A checkpoint with no export:
postfiat-node pftl-uniswap-export-proof-input --data-dir DATA_DIR \
  --prior-checkpoint PRIOR_BLOCK --target-block TARGET_BLOCK > checkpoint.json
```

A receipt commits to the route as its export left it. When the route has changed since (another order, export or redemption, a new price epoch, a pause), the node replays its batch archive up to the export, which can take as long as `verify-blocks` up to that height. `pftl-uniswap-receipt-witness`, the V1 command, does the same. The replay needs an archive that starts at genesis, or at a history checkpoint below the export. Both commands refuse an export that the node's ledger already marks as consumed or refunded. They read only that ledger: a mint on Ethereum can still be waiting for its acknowledgement, and then the export looks pending here.

Two routes can hold an export with the same packet hash. Both commands then stop and list the routes; pass `--route-id` to name one.

Both export guests accept only committees that sign with ML-DSA-65 and have no validator profile. On a chain with a profile, such as the public testnet, both commands refuse.

This command runs two exports on six local validators, moves the route on, and checks both guests against the result. It prices the coin without a reserve proof, so it says nothing about a coin's backing.

```sh
cargo test --locked -p postfiat-node --bin postfiat-node -- --ignored --exact --nocapture --test-threads=1 \
  pftl_uniswap_export_receipt_tests::queued_exports_verify_in_the_export_guests_after_the_route_moves_on
```

With `PFTL_EXPORT_V2_FIXTURE_DIR` set, it also leaves the chain (`chain`), the exports' names (`exports.json`) and the first export's input (`receipt.json`) there, to run the commands above by hand.

To view the report in NAV Markets, start the existing local interface and open **Local export checks** under Trade. The loopback market link also works without opening a wallet.

```sh
cd wallet-web
npm ci
npm run dev -- --host 127.0.0.1
# Open http://127.0.0.1:5173/?navcoin-market and select the CLI's JSON file.
```

Open the [recorded CLI result](../assets/navcoin-export-fork.json) in that view or see the [qualification screenshot](../assets/navcoin-export-fork.png) and [active milestone](../plans/active/MILESTONE-navcoin-metamask-roundtrip.md).
