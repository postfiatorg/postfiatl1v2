# FastPay For Agents

FastPay is the Post Fiat Ledger's consensusless payment lane for prefunded
single-owner `PFT` objects (`1 PFT = 1,000,000 atoms`). Instead of waiting for
block consensus, a client or x402 facilitator collects `>= 2f+1` distinct
validator ML-DSA-65 approval votes directly to assemble a finality certificate
in a single network round trip (`11.7 ms` co-located `owned_sign_v3`; `273 ms`
p50 / `307 ms` p95 direct 1-RTT certificate finality and `322 ms` p50 /
`350 ms` p95 x402 `402 -> 200` settlement across a 3-continent `5-of-5` active
WAN quorum in a 6-node fleet, with `9.33 calls/s` across `K = 8` concurrent
`OwnedObjectPool` calls).

## When to use FastPay vs. consensus `payment_v2`

| Workload | Lane | Reason |
| --- | --- | --- |
| Pay-per-call AI agent HTTP APIs & MCP tools (`x402`) | FastPay (`OwnedTransferOrderV3`) | Sub-second 1-RTT finality, immutable 48-byte `order_hash` deduplication, 51-byte inline `request_hash` memo |
| High-frequency `PFT` payouts and micropayments | FastPay (`OwnedTransferOrderV3`) | Parallel execution via `OwnedObjectPool`, indexed in `account_tx` and `tx` by `order_hash` |
| Sub-second anchored `pf.ptr` v5 messages | FastPay transfer or self-transfer | Up to 4 memos (`<= 256 B` each, lowercase hex) without consensus latency |
| Account-balance transfers without prefunded objects | Consensus (`payment_v2`) | No prior `OwnedDepositV1` wrap needed |
| Issued assets (`pfUSDC`, NAVCoins), escrows, NFTs, DEX offers | Consensus (`issued_payment_v2`, etc.) | FastPay v3 moves native `PFT` owned objects only |

## Root-profile recovery filings

The opt-in root profile accepts up to 7 active validators and 16 inputs per order,
with recovery filings as FastLane tags 6 and 7. A root-profile genesis may set
`fastpay_compact_recovery_activation_height`: from that height the caps are
25 validators and 64 inputs, and recovery filings must use the compact form
(tags 9 and 10); tags 6 and 7 are refused there. A 7-member committee requires
five signatures, a 25-member committee 17. To prepare a reveal or cancellation
from collected responses, export the `committee` object from `fastpay_recovery_committee`
and pass the candidate FastLane transaction to the offline SDK command.

```sh
postfiat-root-account fastpay-recovery-filing committee.json collected.json filing.json
postfiat-root-account fastpay-recovery-filing --text-form committee.json collected.json filing.json
```

The first form writes the compact filing; use `--text-form` (tags 6 and 7) on
a chain without the activation height or before it.

For a reveal, use the order's committee. For a cancellation, use the committee
that signed the cancel attestations, which can belong to a later epoch.
The builder verifies the witnesses, takes a quorum in validator-ID order and
checks the 131,072-byte canonical limit (of the compact bytes for a compact filing). Submit `filing.json` through
`mempool_submit_fastlane_primary`. Confirmation of a previously revealed
certificate uses the signed order alone.

The root-account CLI and web-wallet WASM both use the `new-devnet-accounts`
feature. Build the root-profile wallet bundle with
`scripts/build-wallet-wasm-release -- --features new-devnet-accounts`.

## End-to-end lifecycle

1. **Preflight (fail closed):**
   - Call `server_info` and require `rpc.owned_lane_enabled == true`.
   - Call `owned_recovery_capabilities` for the active recovery domain (`chain_id`, `genesis_hash`, `protocol_version`), `committee_epoch`, `current_height`, and the limits of an order's height window (`policy.max_validity_blocks`, `policy.max_recovery_blocks`).
   - Call `fastpay_recovery_committee` (no params = active epoch) and pin validator IDs, ML-DSA-65 public keys, `registry_root`, and quorum threshold (`2f+1`).
   - Set the order's `valid_from_height` to `current_height - 1`, but not before the committee's own `valid_from_height` or, on a root account, the `active_from_height` of the key epoch named in the order. Count `expires_at_height` and `recovery_closes_at_height` from that start. Validators commit a block at slightly different moments, and one that has not reached the start refuses the order as `NotYetValid`.
2. **Fund (wrap) `PFT` into an owned object:**
   - Submit a source-signed consensus `OwnedDepositV1` via `mempool_submit_fastlane_primary` (or `postfiat_rpc.wrap_fastpay`) and verify receipt code `owned_deposit_applied`.
   - Once the ledger holds the FastPay fence limit (65,536), the submit is refused with `owned_deposit_fastpay_fence_limit`, because funds could no longer leave the owned lane; an honest proposer also leaves a deposit admitted earlier out of its block. This is an admission rule, not a block rule.
   - A deposit still queued when the limit is reached is dropped from the mempool without a receipt; resubmit it once fences are pruned.
   - Legacy `wrap_owned` and `unwrap_owned` RPCs are disabled.
3. **Read owned objects completely:**
   - Call `owned_objects` with `owner_public_key_hex`, `limit: 2048`, `omit_owner_keys: true`.
   - Pages cap at `960 KiB`. When `truncated == true`, paginate with `next_cursor` until `next_cursor == null` before selecting inputs. Restart from page 1 on `owned_objects_view_changed`.
4. **Compute the minimum fee (`fastpay_fee_quote`):**

```text
min_fee_atoms = 25
              + ceil(tx_bytes / 512)
              + max(0, outputs - inputs) * 1,000
              + inputs
```

   - 1-in / 1-out sweep (`4,582 B` canonical unsigned order, `ceil / 512 = 9`): `35 atoms` (`0.000035 PFT`).
   - 1-in / 2-out transfer with change (`8,513 B`, `ceil / 512 = 17`, 1 net-new object): `1,043 atoms` (`0.001043 PFT`).
   - 10-in / 1-out merge (`5,590 B`, `ceil / 512 = 11`, up to `2,048` inputs via JSON-RPC v1): `46 atoms` (`0.000046 PFT`, zero new-object surcharge). Accounts have a `4,096` owned-object soft cap (`10,000,000` global ceiling).
5. **Settle over JSON-RPC v1 or Direct TLS 1.3 Protobuf RPC v2:**
   - Collect `>= 2f+1` distinct active-committee votes via `owned_sign_v3`. When a validator answers `NotYetValid`, wait a moment and send it the same signed order again. Never sign a second order for the same object.
   - **1-RTT (`certificate`) mode:** durably `fsync` the verified certificate to a `FileCertificateStore` WAL, synchronously apply to the co-located validator (`coLocatedValidatorSyncApply: true`), return HTTP `200`, and converge remaining validators asynchronously with exponential retry (`GET /x402/certificates/:orderHash`).
   - **2-RTT (`applied_quorum`) mode:** collect `>= 2f+1` signed `FastPayApplyAckV1` acknowledgments via `owned_apply_v3_fast` (with automatic `OrderNotCached` -> `owned_apply_v3_full` fallback) or `owned_apply_v3`.

## Zero-`redb` hot path & persistent TLS transport

**Source/deployment check, 2026-11-30:** this speed work is included in
`v0.5.0-devnet2` (`9f04bf2a2`, merged through #335), whose binary hash all
six validators report. The earlier benchmark below was not repeated by the
status/server_info-only weekly read; see [Current State](../status/chain-state-current.md).

The 28 November 2026 `train-a-r8` report (`postfiat-wan-devnet-2`) records `0`
hot-path `redb` opens and `0` cache misses across 19 live consensus blocks
(`1,370` server RPCs) via four invariants that future changes must preserve:

- **Persist-before-vote & speculative WAL:** `owned_sign_v3` persists input
  locks to `owned_locks.wal` (`fdatasync`) under `owned_locks.guard`;
  `owned_apply_v3` appends CRC32C-framed CBOR records to
  `fastpay_speculative_effects_v2.wal`.
- **Post-block ledger snapshot sidecar & synchronized pre-warmer:** Every
  finalized block commit atomically writes `chain_tip_generation.v1` and
  `fastpay_ledger_snapshot.v1.json` (keyed by inode + finalized tip commitment)
  so post-block FastPay reads never open `redb`. A background pre-warmer parses
  the snapshot off-lock once per finalized tip, then acquires
  `lock_ordered_commit()` before reading `v2.wal` and installing the cache
  (never read or truncate `v2.wal` off-lock, or an in-flight `owned_apply_v3`
  append can race it).
- **Commit-time WAL pruning:** `prune_fastpay_speculative_wal_after_block_commit`
  (`crates/node/src/storage_commit.rs`) compacts `fastpay_speculative_effects_v2.wal`
  during `apply_transactional_ordered_commit_delta()` so post-block
  `owned_apply_v3` never re-opens `redb` to check whether prior speculative
  records were anchored.
- **Persistent TLS 1.3 idle timeout (`300 s`):** `FASTPAY_V2_IDLE_READ_TIMEOUT_SECS = 300`
  (`crates/node/src/fastpay_rpc_v2.rs`) decouples the idle socket read timeout
  between framed requests from short per-request `--timeout-ms` values (e.g.
  `30 s`), preventing 3-RTT TLS reconnect spikes after consensus block pauses.
- **Devnet epoch-1 committee quirk:** On `postfiat-wan-devnet-2`, `validator-5`
  rotated its consensus key at height `917` while FastPay committee epoch 1
  remained pinned to its prior key. Active signing is therefore `5-of-5` across
  `validator-0..4`, and `validator-5` acts as a non-voting holder returning
  unsigned `postfiat-fastpay-held-effect-v1` receipts until an epoch-2 rotation
  is enacted.

## Concurrent agent calls (`OwnedObjectPool`)

An owned object `(id, version)` can only be spent once. Signing two conflicting orders for the same `(object_id, version)` triggers an equivocation lock until ordered recovery resolves it.

Agents issuing concurrent x402 HTTP/MCP calls should pre-split `K` owned objects and manage them with `OwnedObjectPool` (`tools/x402-facilitator/mcp-client.js`):

```js
const { X402HttpClient, X402McpClient, OwnedObjectPool } = require('./tools/x402-facilitator/mcp-client');

const pool = new OwnedObjectPool(initialObjects, { lowWaterRatio: 0.5 });

const httpClient = new X402HttpClient({
  chainId: 'postfiat-wan-devnet-2',
  payerAccount,
  payerPublicKey,
  payerSecretKey,
  maxBudgetAtoms: 500_000,
  allowedNetworks: ['postfiat:wan-devnet-2'],
  allowedAssets: ['PFT'],
  nativeFastPay: async ({ required }) => {
    const obj = pool.checkout(required.max_amount_atoms + 2_000, required.asset_id);
    if (!obj) throw new Error('OwnedObjectPool exhausted');
    return {
      domain: activeRecoveryDomain,
      recovery: activeRecoveryWindow,
      payeePubkeyHex,
      inputs: [{ id: obj.id, version: obj.version }],
      inputTotalAtoms: obj.value,
      nextNonce: () => nextNonce++,
    };
  },
});

const mcp = new X402McpClient({ endpointUrl: 'https://api.example.com/mcp', httpClient });
const { result, paymentReceipt } = await mcp.callTool(
  'market_quote',
  { ticker: 'PFT' },
  { expectedPayment: { amountAtoms: 1_000, assetId: 'PFT', payTo: payeeAccount } }
);
```

## Python agent flow (`postfiat_rpc`)

```python
from pathlib import Path
from postfiat_rpc import PostFiatRpcClient, create_wallet, wrap_fastpay, send_fastpay, unwrap_fastpay

client = PostFiatRpcClient("127.0.0.1:27650")
wallet = create_wallet(chain_id="postfiat-wan-devnet-2", wallet_dir="wallets/agent")

wrap_fastpay(client, wallet=wallet, amount=100_000)

# Always pass a durable work_dir so crash/timeout retries replay the exact
# journaled order_hash/certificate instead of signing a conflicting order.
send_fastpay(
    client,
    wallet=wallet,
    recipient_public_key_hex=recipient_pubkey_hex,
    amount=5_000,
    fee=1_043,
    work_dir=Path("state/fastpay-journal/payout-001"),
)

unwrap_fastpay(client, wallet=wallet, amount=50_000)
```

## Mandatory safety invariants

1. **Never sign two conflicting orders for the same `(object_id, version)`.** Persist `(object_id, version, order_hash, signed_order)` before broadcast and retry that exact `order_hash` on timeout or crash.
2. **Deduplicate strictly on immutable 48-byte `order_hash` (SHA3-384), never `certificate_digest`.**
3. **Never delete a lock locally on timeout.** Resolve stuck locks through ordered recovery (`owned_certificate`, `owned_recovery_status`, and quorum-verified `owned_fence_status`).
4. **Always set `maxBudgetAtoms` and `expectedPayment`** on x402 clients: a signed FastPay order has no protocol-level refund if a server withholds HTTP `200`.
5. **Pin `registry_root` and verify `>= 2f+1` distinct active-committee ML-DSA-65 signatures locally.** Ignore unsigned `postfiat-fastpay-held-effect-v1` receipts from non-voting holders when counting committee quorum acks.
6. **A vote locks the object version, not the committee.** A validator that voted for an order on `(object_id, version)` refuses any other order on that version, also one signed for a later `registry_root` (`equivocation refused`). So an order that has not reached `2f+1` when a validator registry update activates (a removal, admission, suspension, restore or key rotation) cannot be re-signed for the new committee by the validators that already voted. Before you sign an owned order, read the governance state: if a validator registry update is recorded and its activation height is at or above the current tip, wait until the chain is past it. If you get `equivocation refused` after a committee change, treat the input as locked: finish or cancel the original order through ordered recovery (invariant 3); do not sign a new order for the same version. This is each validator's local signing rule, not a consensus rule; it does not change any block or state root.

## Source anchors

- `crates/node/src/fastpay_rpc_v2.rs` — Direct TLS 1.3 + mTLS binary Protobuf FastPay RPC v2 listener, codec, and `FASTPAY_V2_IDLE_READ_TIMEOUT_SECS = 300`
- `crates/node/src/fastpay_recovery_node.rs` — Append-only CRC32C speculative WAL (`v2.wal`), lock-free `chain_tip_generation.v1` sidecar, `fastpay_ledger_snapshot.v1.json` sidecar, synchronized single-per-tip pre-warmer, and commit-time WAL pruning helper
- `crates/node/src/storage_commit.rs` — `apply_transactional_ordered_commit_delta()` atomic sidecar writes and commit-time FastPay WAL pruning
- `tools/x402-facilitator/chain-adapter.js` — Production FastPay/consensus settlement adapter, `FileCertificateStore`, 1-RTT/2-RTT racing, full multi-validator error reporting & background convergence
- `tools/x402-facilitator/fastpay-rpc-v2.js` — Persistent Node.js TLS 1.3 Protobuf v2 client
- `tools/x402-facilitator/mcp-client.js` — `X402HttpClient`, `X402McpClient`, and `OwnedObjectPool`
- [RPC Methods](../rpc/methods.md#fastpay-wallet-methods)
- [Python Wallet Functions](../python/wallet-functions.md#fastpay-helpers)
- [FastPay Inventory Ordering](../wallets/fastpay-inventory-ordering.md)

## FastPay on a root-account genesis

Sign a V3 transfer or unwrap with the current everyday key and put its epoch in
`recovery.owner_key_epoch` before computing the lock ID. The node applies the
same rules through the older transfer and unwrap RPC names on this profile.
The offline `postfiat-root-account sign` command accepts `fastpay-transfer`
and `fastpay-unwrap`. A guarded account needs its root only to wrap; wrapped
coins spend with the everyday key.

The committee checks the sender at its finalized tip. After a key replacement
or guard edit, an earlier certificate can still settle. Its signed start must
fall within the historical epoch. Direct apply runs through the expiry height,
and the last direct anchor is the following block. File a recovery reveal
strictly between expiry and close, then request confirmation at or after close.
For an uncertified cancellation, keep the original lock ID and use
`fastpay-cancel-transfer` or `fastpay-cancel-unwrap` with the current key and
epoch.

The governance recovery policy can schedule a permanent signature-scheme
retirement. At the cutoff, the node refuses new direct anchors and new reveals
under that scheme. A full certificate already recorded by a timely finalized
reveal can still be confirmed.
