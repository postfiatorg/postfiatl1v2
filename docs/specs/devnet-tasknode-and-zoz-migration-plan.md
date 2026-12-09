# Execution Spec: ZOZ NFT Migration to `postfiat-testnet-1` (Workstream #6) & Full Devnet Task Node / `postfiatd` Deprecation (Workstream #5)

- **Audit Date:** 2026-12-09 (UTC)
- **Workstream #6 Code Status:** **MERGED** (`postfiatorg/tasknode#513`, commit `c0c267d`, 64/64 tests, 4/4 CI green, 195-item dry run passed; live carry-over awaits the 4 owners' `pf.nft.owner_map.v1` signatures).
- **Target L1 Network:** `postfiat-testnet-1` (Option D Post-Quantum: `SLH-DSA-SHA2-256s` root `pf<64-hex>` + appointed `ML-DSA-87` everyday keys; genesis `80f4659518a4c8addc1e265a2c26bfab4cf055e75d5b66cf17342df897e5c614d8023a818c839002286ff7dd05171a98`; validator release `pq-testnet-1-r3`)
- **Primary Audited Worktrees & State:**
  - Task Node PQ worktree: `/home/postfiat/repos/_bm_worktrees/tasknode-pq-testnet-1` (branch `feat/pq-testnet-1-wallet-and-solbridge`, HEAD `55fb1e0e`)
  - L1 Option D / WASM worktrees: `/home/postfiat/repos/_bm_worktrees/wallet-wasm-option-d`, `/home/postfiat/repos/_bm_worktrees/pq-testnet-1-r1`
  - Pillar 2 Message Protocol spec: `/home/postfiat/repos/_bm_worktrees/l1-superstructure/big_milestone/pillars/02-message-protocol.md`
  - Live NFT migration host state: `/home/postfiat/var/nft-migration/` (`relay-ledger.json`, `old-chain-account-nfts.json`, `tasknode/server/l1/nft-migration-relay-server.js`)

---

## Part A — Workstream #6: ZOZ / Profile NFT Migration (`postfiatd` / `devnet-2` -> `postfiat-testnet-1`)

### A.1 Live `postfiatd` (`wss://ws.testnet.postfiat.org`) & `relay-ledger.json` Audit

#### 1. Is `postfiatd` still producing ledgers?
**Yes — actively producing ledgers**, but with **pruned ledger history**:
- Read-only `server_info` queried at `2026-12-08T22:46:46Z` and `2026-12-08T22:46:53Z`:
  - `build_version`: `"1.0.9"`
  - `server_state`: `"full"`
  - `network_id`: `2025`
  - `peers`: `21`
  - `complete_ledgers`: `"8650054-8738929"`
  - Validated ledger advanced `8738929` -> `8738931` in 5 seconds (~3.5 s/ledger).

> **CRITICAL OPERATIONAL FINDING (History Pruning):**
> All 194 historical burns in `/home/postfiat/var/nft-migration/relay-ledger.json` occurred at ledgers **`8479845..8508113`** (Nov 29 – Dec 1, 2026). Because `wss://ws.testnet.postfiat.org` only retains ledgers `>= 8650054`, querying both the earliest (`B8978A39582EED67DE42DA9D524A5F933EA1C0E29FE5F95D83975905321CEECD`, ledger `8479845`) and latest (`DBE0CB026577BB8773F62985F2B56768A408CB30BBEB073C17063827D33DF307`, ledger `8508113`) burn transactions returns `{"error":"Transaction not found."}`.
> **Implication:** Carrying the 194+1 already-burned NFTs onto `postfiat-testnet-1` **cannot** rely on live `verifyOldChainBurn`/`findOldChainBurn` RPC queries against `ws.testnet.postfiat.org`. It must run in a dedicated **carry-over mode** grounded in the existing `relay-ledger.json` provenance + pinned IPFS `pf.nft.claim.v1` / `pf.nft.metadata.v1` envelopes (and optional archive-node verification if a full-history `postfiatd` archive is still retained).

#### 2. ZOZ / Profile NFT Inventory: Live `postfiatd` vs `relay-ledger.json`
All 4 accounts referenced in `/home/postfiat/var/nft-migration/old-chain-account-nfts.json` and `/home/postfiat/var/nft-migration/relay-ledger.json` were queried live (`account_info` + paginated `account_nfts` at ledger `8738930`). Note `nfts_by_issuer` returns `Unknown method` on `postfiatd` `1.0.9`.

| Old-Chain Account (`oldOwner`, `r...`) | `devnet-2` Owner (`newOwnerAccount`, `pf<40-hex>`) | `postfiatd` Minted Total | `postfiatd` Burned Total | `postfiatd` Live Unburned | `relay-ledger.json` `minted` (`devnet-2`) | `relay-ledger.json` `claim_signed_and_pinned` | Notes |
|---|---|---:|---:|---:|---:|---:|---|
| `rsS2Y6CK9dz9dVFjJvRyD2gBdoLPqjaXRZ` | `pfa5014e09ae335cec122bcb6a93db9a59af600f70` | 114 | 112 | 2 | 111 | **1** | Pending token `000900001AC6A764943186E674E435913720328C4F621CF56731347600085FDB` is **no longer in `account_nfts`** (already burned on `postfiatd`, owed a mint!). |
| `rBTYXwQofjJraScghrzt9CUHCa1gzUxknC` | `pfe105719a510bd2c7963ad440717c3c202f4b228a` | 77 | 75 | 2 | 75 | 0 | Clean 1:1 match (`75` burned = `75` minted). |
| `rPo8GkCA9YMKzuJGTHbj11kdVfPqSJHxNx` | `pf4f5e4a6e2574af3e3f3b2269f1ed828d9b953a5c` | 26 | 12 | 14 | 7 | 0 | Account in `old-chain-account-nfts.json` (25 NFTs at ledger `8477538`: 13 still live + 1 newer = 14 live; 7 in `relay-ledger.json`; 5 burned outside `relay-ledger.json`). |
| `rKF7zToDECjwtYZAM3JLrdQDto9fvTbQSf` | `pfc30fd339ecf9c5ed4d87f12194cf417c01f5ee40` | 183 | 1 | 182 | 1 | 0 | 182 unburned NFTs remain live on `postfiatd`. |
| **Total (4 distinct owners)** | **4 distinct `pf<40-hex>` accounts** | **400** | **200** | **200** | **194** | **1** | **195 total owed carry-over NFTs** (`194` minted on `devnet-2` heights `2051..2252` + `1` already-burned pending item). |

Additional `relay-ledger.json` invariants verified:
- `schema`: `"postfiat-nft-migration-ledger-v1"`, `updatedAt`: `"2026-12-01T01:23:42.697Z"`
- `targetChainId`: `"postfiat-wan-devnet-2"` (all 195 items)
- `targetCollectionId`: `"TASKNODE-PROFILE-V1"` (all 195 items)
- `migrationIssuerAccount`: `"pfcb6a5522586563466c7cd23550c7c269b4314584"` (42-char `devnet-2` ML-DSA-65 address, all 195 items)
- `used_nft_serials`: 194 permanent tombstones (1:1 with the 194 minted items)
- Artifact completeness: `195/195` have `claimCid` + `claimHashHex`; `194/194` minted have `metadataCid`, `metadataUri`, `metadataHash`, `imageDigestHex`, `burnTxHash`, `burnLedgerIndex`, `burnValidated: true`.

---

### A.2 Exact Changes Required to Carry 194+1 ZOZ NFTs (and Remaining Live NFTs) onto `postfiat-testnet-1`

#### 1. Owner Address Mapping: `devnet-2` (`pf<40-hex>`) -> `postfiat-testnet-1` (`pf<64-hex>`)
**Why deterministic re-derivation from `relay-ledger.json` alone is impossible:**
- On `postfiat-wan-devnet-2`, `newOwnerAccount` (`pf<40-hex>`) was derived as `pf || SHA3-384("postfiat.address.v1\0" || ML-DSA-65_pk)[0..20]` from the 24-word mnemonic (`shared/l1-unified-kdf.js:39-48`).
- On `postfiat-testnet-1` (Option D), `RootAddress` (`pf<64-hex>`) is derived as `RootAddress::derive(chain_hash, SLH-DSA-SHA2-256s_root_pk)` from independent 32-byte `rootEntropy` (`crates/rpc_sdk/src/root_accounts.rs:95-105`, `src/features/wallet/l1/core.js:206-224`). There is no mathematical map from a `devnet-2` `pf<40-hex>` public address to a `postfiat-testnet-1` `pf<64-hex>` address.

**Clean, Cryptographically Verified Mapping Strategy (Only 4 Owners):**
1. Create a signed carry-over owner map file (`/home/postfiat/var/nft-migration/owner-mapping-testnet-1.json`, schema `pf.nft.owner_map.v1`) mapping each of the **4 distinct owners**:
   ```json
   {
     "schema": "pf.nft.owner_map.v1",
     "targetChainId": "postfiat-testnet-1",
     "mappings": [
       {
         "oldOwner": "rsS2Y6CK9dz9dVFjJvRyD2gBdoLPqjaXRZ",
         "devnet2Owner": "pfa5014e09ae335cec122bcb6a93db9a59af600f70",
         "testnet1Owner": "pf<64-hex>",
         "oldOwnerProof": { "algorithm": "secp256k1|ed25519", "publicKey": "...", "signature": "..." },
         "testnet1EverydayProof": { "algorithm": "ML-DSA-87", "keyEpoch": 1, "publicKeyHex": "...", "signatureHex": "..." }
       }
     ]
   }
   ```
2. **Verification rule:** For each of the 4 owners, verify:
   - `oldOwnerProof` verifies against `oldOwner` (or `devnet2Owner` ML-DSA-65 key), proving the original holder authorizes the destination; AND
   - `testnet1EverydayProof` verifies against `testnet1Owner`'s on-chain appointed `ML-DSA-87` everyday key (`account` RPC -> `root_authority.epoch >= 1`), proving the destination `pf<64-hex>` wallet is active and controlled by the owner.
3. **Deterministic IDs & Provenance Preservation on `postfiat-testnet-1`:**
   - Keep `migratedSerial = computeMigratedSerial("postfiat-legacy-xrpl", nftokenId)` (identical bit-63 serial — `nft-protocol.js:72-87`).
   - Recompute `targetNftId = computeL1NftId({ chainId: "postfiat-testnet-1", issuer: NEW_OPTION_D_ISSUER_PF64, collectionId: "TASKNODE-PROFILE-V1", serial: migratedSerial })`.
   - Preserve original `origin` fields (`nftokenId`, `originalOwner`, `burnTx`, `burnLedgerIndex`, `claimCid`, `claimHash`, `migratedSerial`) and image `sha3_384Digest` (`imageDigestHex`), plus add `extensions: { prior_chain_id: "postfiat-wan-devnet-2", prior_nft_id, prior_mint_tx_hash, prior_owner_devnet2 }` into the re-signed `pf.nft.metadata.v1` envelope.
   - For the **1** `claim_signed_and_pinned` item (`000900001AC6A764943186E674E435913720328C4F621CF56731347600085FDB`), hydrate its `title`, `description`, `imageCid`, `attributes` from Task Node Postgres `profile_nfts` (and verify its `claimCid` `bafkreigldonejmo47usc2uvmrm5gpsuk4yqepvh6mhpg4thyxrl6ivtkqm` on IPFS + confirm live `account_nfts` absence on `rsS2Y6`), then mint it alongside the 194 items so all **195** owed NFTs land cleanly on `postfiat-testnet-1`.
   - Enforce locked Pillar 4 official policy on every mint: `flags = 1` (`TRANSFERABLE = true`, `ISSUER_BURNABLE = false`), `collection_flags = 0`, `issuer_transfer_fee = 0`.
   - Persist results to a brand-new ledger file (`/home/postfiat/var/nft-migration/relay-ledger-testnet-1.json`) — never overwrite `relay-ledger.json`.

#### 2. Exact File-by-File Code Changes

##### A. `/home/postfiat/repos/_bm_worktrees/tasknode-pq-testnet-1/scripts/l1-nft-settle.py`
Every line requiring update to target `postfiat-testnet-1` (`pq-testnet-1-r3` + Option D `pf<64-hex>` + `ML-DSA-87`):

| Location | Current (`devnet-2` / `train-a-r9`) | Required Change (`postfiat-testnet-1` / `pq-testnet-1-r3`) |
|---|---|---|
| L2, L28 | `SDK = "/home/postfiat/var/train-a-r1/target/release/postfiat-rpc-sdk"` | Point to Option D `root_account` binary (from `crates/rpc_sdk/src/bin/root_account.rs`, built from `pq-testnet-1-r3` / `wallet-wasm-option-d`) or pass `--signer-bin` via env/CLI. |
| L31–38 | `rt()` returns `/opt/postfiat/releases/train-a-r9/postfiat-node`; `topology()` returns `/etc/postfiat/releases/train-a-r9/topology.json` | Read release paths from env/config defaulting to `/opt/postfiat/releases/pq-testnet-1-r3/postfiat-node` and `/etc/postfiat/releases/pq-testnet-1-r3/topology.json`. |
| L74 | `config.require("ce22.genesis_hash")` | Parameterize genesis hash & fleet config for `postfiat-testnet-1` (`80f4659518a4c8addc1e265a2c26bfab4cf055e75d5b66cf17342df897e5c614d8023a818c839002286ff7dd05171a98`). |
| L122–153 | Reads `transparent-0.key.json` + `transparent-0.backup.json` (ML-DSA-65) and invokes `SDK wallet-sign-nft-transaction` | **Option D issuer wallet & ML-DSA-87 signing:** Provision an Option D issuer account (`RootBackup` -> `pf<64-hex>` + appointed `EverydayBackup` `ML-DSA-87` at `epoch >= 1`). Query `account` RPC to confirm `root_authority.epoch >= 1`. Construct `UnsignedNftTransaction` from `nft_fee_quote` result (`chain_id`, `genesis_hash`, `protocol_version`, `source`, `fee`, `sequence`, `operation`, `everyday_intent`), and sign via `root_account sign nft <everyday-backup.json> <epoch> <unsigned.json> <signed.json>` (`crates/rpc_sdk/src/bin/root_account.rs:557` -> `root_accounts::sign_everyday_transaction(..., "nft", ...)`). |
| L163–182 | SSHes to proposer, calls `mempool-submit-signed-nft-transaction` and manually runs `transport-peer-certified-mempool-round --key-file {data_dir}/validator_keys.json` | **CRITICAL:** `pq-testnet-1-r3` validators run isolated `postfiat-validator-N-signer.service` sockets (`/run/postfiat-signer/validator-N/signer.sock`) and `postfiat-validator-N-rpc.service` (`rpc-serve --allow-mempool-submit-finality`, port `27650+N`). Replace direct `validator_keys.json` SSH rounds with HTTP/WS RPC calls to `rpc-serve` (or `wallet-proxy`): `nft_fee_quote`, `mempool_submit_signed_nft_transaction` (or add `mempool_submit_signed_nft_transaction_finality` matching `transfer`/`asset`/`offer`), `nft_info`, `account_nfts`, `issuer_nfts`, and `receipts`. This eliminates storage lock contention (`storage_writer_busy`) and accelerates 195-NFT carry-over from ~2+ hours to minutes. |
| L194–202 | Returns `tx_id`, `height`, `fee` | Also verify `receipt.accepted === true` via `receipts` RPC before returning `ok: true` (matching `src/features/wallet/l1/lib/tx-builder.js:45-55`). |

##### B. `/home/postfiat/var/nft-migration/tasknode/server/l1/nft-migration-relay-server.js` & `server/l1/nft-migration-*.js`
Note: The deployed directory `/home/postfiat/var/nft-migration/tasknode/` is a **Nov 29 snapshot** of Task Node that pre-dates commit `cfb75121`. It must be synced from `tasknode-pq-testnet-1` with the following changes:

1. **`server/l1/nft-migration-relay-server.js` (L15, L38–46):**
   - Keep loopback bearer auth (`L1_RELAY_TOKEN`), `GET /nft/health` (add `chainId` and `collectionId` alongside `issuer` so callers can fail closed on chain mismatch), `POST /nft/migrate`, and `POST /nft/status`.
   - Bump `readJson` maxBytes from `65536` to `131072` (Option D `ML-DSA-87` claim envelopes are ~7.5–9 KiB raw / ~12 KiB base64, plus attributes).
   - Optionally add `POST /nft/carryover` (operator-authenticated, gated by `NFT_MIGRATION_CARRYOVER_MAP_FILE`) or run the 195-item carry-over directly via a local batch script on the relay host invoking `createBurnFirstNftMigrator(..., { mode: "carryover_from_ledger" })`.
2. **`server/l1/nft-migration-relay.js` (L12, L42–43):**
   - Line 12 (deployed copy still checks `value.length === 42`!): enforce Option D `pf<64-hex>` (`/^pf[0-9a-f]{64}$/`) when `settings.chainId === "postfiat-testnet-1"` (note `tasknode-pq-testnet-1` patched L12 to `42 || 66`, which should tighten to 66 for `postfiat-testnet-1`).
   - Line 43: `if (claim.length < 3000 || claim.length > 16384)` -> accept `ML-DSA-87` envelopes (`claim.length < 3000 || claim.length > 24576`).
3. **`server/l1/nft-inventory.js` (L14):**
   - Change `DEFAULT_L1_CHAIN_ID` from `"postfiat-wan-devnet-2"` to `"postfiat-testnet-1"`.
4. **`server/l1/message-protocol.js` (L2, L113–116, L143–150, L681–769):**
   - Import `ml_dsa87` alongside `ml_dsa65` from `@noble/post-quantum/ml-dsa.js`.
   - Add `SIGNATURE_ALGORITHM.ML_DSA_87 = 2` (2592-byte pubkey, 4627-byte signature).
   - Add `signEnvelopeMlDsa87(...)` and update `verifyEnvelopeRaw(...)` so:
     - `ML_DSA_65 (1)` continues verifying legacy `devnet-2` `pf<40-hex>` envelopes (read-only backward compatibility).
     - `ML_DSA_87 (2)` verifies `ml_dsa87.verify(signature, preimage, senderPubkey)` and validates `header.senderAccount` (`pf<64-hex>`) against an injected `resolveEverydayKey(account)` callback (checking on-chain `account.root_authority` active everyday public key on `postfiat-testnet-1`) or explicit `expectedSenderPubkeyHex`! *(Because on Option D, the `pf<64-hex>` address is derived from the offline SLH-DSA root key, NOT the ML-DSA-87 everyday key!)*
5. **`server/l1/nft-protocol.js` (L328–371, L422–435):**
   - Update `buildSignedNftMetadataEnvelope` and `assembleSignedMigrationClaim` to accept `signatureAlgorithm = SIGNATURE_ALGORITHM.ML_DSA_87` (and explicit `issuerAccount: pf<64-hex>` without calling legacy 40-hex `addressFromPublicKey(issuerPublicKey)`!).
6. **`server/l1/nft-burn-migrator.js` (L262–269, L510–540, L606–661):**
   - Accept explicit Option D `migrationIssuerAccount` (`pf<64-hex>`) rather than deriving a 40-hex address from `migrationIssuerSigner.publicKey`.
   - Add a `mode: "carryover_from_ledger"` path that skips `findOldChainBurn` / `burnOldChainNft` ONLY when given a signed `pf.nft.owner_map.v1` entry + verified prior `relay-ledger.json` item (`status === "minted"` or verified burned in `account_nfts`), rebuilds & signs `pf.nft.metadata.v1` with the `postfiat-testnet-1` Option D issuer key, pins to Pinata/IPFS, mints on `postfiat-testnet-1`, confirms `nft_info` across validators, and records permanent tombstones in `relay-ledger-testnet-1.json`.
7. **`server/l1/nft-migration-transports.js` (L19–26, L132–158):**
   - Update `signerFromKeyFile` to load the Option D issuer's `EverydayBackup` (`ML-DSA-87` keypair + `rootAddress: pf<64-hex>` + `keyEpoch`).
   - Update `queryL1NftInfo` / `mintL1Nft` to talk to `l1-nft-settle.py` (or directly to `postfiat-testnet-1` `rpc-serve` via JSON-RPC).
8. **`server/profile-nft-migrate.js` (L216–220, L261–275) & `src/features/profile/nft-migration.js` (L51–71):**
   - For the **200 remaining unburned NFTs** on `postfiatd`: replace `publicKeyHex.length !== 3904` / `signatureHex.length > 8000` (ML-DSA-65) with Option D `pf<64-hex>` + `ML-DSA-87` (`5184`-hex pubkey, `9254`-hex signature), signing claims in the browser via `L1WalletCore`'s unlocked Option D everyday key instead of `shared/l1-unified-kdf.js` (`devnet-2` ML-DSA-65).

---

## Part B — Workstream #5: Full Devnet Task Node (`postfiat-testnet-1` FastPay-First Wallet/Rewards/Bridge + Blog `pf.msg.v1`/`pf.ptr` v5 + Quantum-Resistant Doc System) & Complete `postfiatd` Deprecation

### B.0 Three-Pillar Target Architecture (Confirmed with Alex, 2026-12-09)

1. **Pillar 1 — FastPay-First Wallet, Rewards & Bridge UX:**
   - **Default FastPay Wallet in the primary Wallet tab:** Promote `L1WalletView` (`src/features/wallet/l1/`) to the primary `wallet` view in `src/app/App.jsx` (retiring legacy XRPL `WalletView.jsx` to a read-only archive drawer). Display unified PFT (FastPay + consensus) + PFUSDC + NAVCoins, default Send to sub-second FastPay (`owned_sign_v3` -> `owned_apply_v3`) with 1-click Wrap (`OwnedDeposit`), Auto-Merge (`<= 16` inputs on Option D), and Unwrap (`owned_unwrap`), and allowlist all FastPay RPCs in `src/features/wallet/l1/lib/rpc-methods.js` & `server/l1/gateway.js`.
   - **Option D FastPay Task Rewards:** Upgrade `server/l1/fastpay-payout.js` from `ml_dsa65`/`postfiat-wan-devnet-2` to Option D `ML-DSA-87` + `key_epoch` + `pf<64-hex>` + `postfiat-testnet-1` (respecting `fast-lanes-v1.md` v1.2 bounds: `N <= 7`, `16` inputs, `131,072 B` frame cap), inject `fastpayDriver` (`PostgresFastPayPayoutStore`, migration `169_fastpay_payouts.sql`) into `server/task-review-worker.js:76`, and bypass XRPL `authoritySeed`/`rewardSeed`/`syncTaskWallets` in `server/task-review-reward.js:404-422` when `TASKNODE_L1_ONLY=true`. Fix the `tools/x402-facilitator/chain-adapter.js:739-773` partial-ack quorum bug.
   - **Seamless FastPay & Cross-Chain Bridge UX:** Reconcile Solana/Phantom vs Ethereum copy in `L1WalletView.jsx`, integrate clean L1 <-> FastPay wrap/unwrap with Solana `PFSOLRC2` / Ethereum PFUSDC deposit & withdraw flows, and extend `wallet-proxy/pfusdc-withdrawal-jobs.js` & `exit_payout.py` to accept `pf<64-hex>` Option D burn owners.

2. **Pillar 2 — Blog-Post Messaging Protocol (`postfiat.message.v1` / `pf.ptr` v5) with Option D Parity:**
   - Canonical sources: blog posts (`content/blog/post-quantum-messaging-fastpay-x402.md`, `sub-second-post-quantum-fastpay-x402.md`), frozen protobuf (`proto/postfiat/message/v1/message.proto`), and spec (`docs/specs/message-protocol-v1.md`, `pillars/02-message-protocol.md`).
   - **Exact Option D Delta vs Nov 28 Blog Post:** The blog post and `message.proto:87-91` still specify `ML-DSA-65` (`1,952 B` pk / `3,309 B` sig) with address derived from the signing key. On `postfiat-testnet-1`, everyday signing uses **`ML-DSA-87` (`2,592 B` pk / `4,627 B` sig)** appointed under an offline SLH-DSA root `pf<64-hex>`. Add `SIGNATURE_ALGORITHM_ML_DSA_87 = 2` (matching merged PR #513 `server/l1/message-protocol.js`) + additive `uint64 sender_key_epoch` to `message.proto` and `MessageKeyBinding`, verifying `sender_pubkey` against on-chain `account.root_authority` `(account, key_epoch)`.
   - Unify `wallet-proxy/message-protocol.js` (`cek_commitment`, blinded `SEALED` tags, `MessageKeyBinding`, 16 MiB `Manifest`) with Task Node's Option D `server/l1/message-protocol.js` into a shared browser+Node ESM module (`shared/l1-message-protocol.js`).

3. **Pillar 3 — Quantum-Resistant Doc, Context & Prompt Storage System:**
   - **Codebase Audit Finding:** No separate standalone `pf.doc` ML-KEM-1024 crate exists (`ML-KEM-1024` is used in validator P2P sessions and `PFSH03` shielded notes). Task Node's current Docs Library (`src/features/docs-library/docs-crypto.js`) and Prompts (`packages/tasknode-cli/lib/prompt-crypto.mjs`) already use Grover-resistant **AES-256-GCM** for local symmetric payloads, **but** their key-wrapping (`docsRootKey`, share capability grants, agent device grants) and auth challenges (`src/features/collaboration/collaboration-client.js`) still use classical **X25519 + XRPL secp256k1**, and Context publishing (`server/context-publish.js`) still uses classical `ENC_X25519_XCHACHA20P1305` + CIDv0 JSON + XRPL `pf.ptr` v4.
   - **Unified PQ Doc Engine:** Port Context Doc (`CONTENT_KIND_CONTEXT = 5`), Docs Library/Prompt key-wrapping & share grants (`CONTENT_KIND_DOCUMENT = 10`), and evidence/message docs onto **`postfiat.message.v1`** (X-Wing `ML-KEM-768 + X25519` + XChaCha20-Poly1305 + `cek_commitment` + raw-byte `ML-DSA-87` + deterministic CIDv1 `raw` blocks + `Manifest` multi-chunk storage up to `16 MiB` + `pf.ptr` v5 anchoring). Add `pinRawCidv1Block` (`cid-version=1&raw-leaves=true`) + durable Postgres pin outbox to `server/context-ipfs.js`, upgrade `server/collaboration-routes.js` & `server/prompt-routes.js` to Option D `ML-DSA-87` challenges, and follow up in `/home/postfiat/repos/pftdocs` (`src/common/postfiat-wallet-auth.js`). *(If NIST Level-5 ML-KEM-1024 is desired for archival docs, add `CIPHER_SUITE_XWING_1024_XCHACHA20_POLY1305 = 4` additively to `message.proto`.)*

### B.1 Pillar 2 (`pf.msg.v1` / `pf.ptr` v5) Alignment & Current State in `tasknode-pq-testnet-1`

Per `/home/postfiat/repos/_bm_worktrees/l1-superstructure/big_milestone/pillars/02-message-protocol.md`:
- **Wire Format:** Protobuf `pf.msg.v1` envelopes stored as single IPFS CIDv1 `raw` blocks (`<= 1 MiB`, or signed `Manifest` up to `16 MiB`), anchored by `pf.ptr` v5 transaction memos (`memo_type = "pf.ptr"`, `memo_format = "v5"`, lowercase hex `<= 256` bytes, 36-byte `cid_bin`, exactly one visibility bit: `public`, `private`, or `sealed`).
- **Zero Re-Serialization Rule:** Verifiers check CID and signature over exact raw transmitted `header`, `encryption_header`, and `body` bytes before decoding.
- **Post-Quantum Encryption:** **X-Wing (`X25519 + ML-KEM-768`) + XChaCha20-Poly1305**, no plaintext hash published, deterministic message KEM key derived via HKDF (`postfiat-l1-v2/message-key/v1`), zero-balance onboarding key registration signed by the account key (`postfiat-l1-v2/message-key-bind/v1`).
- **FastPay Payouts:** Task Node rewards move to FastPay (`OwnedTransferOrderV3`) with `PRIVATE` `pf.reward.v1` memos (`"Task reward"` explorer badge when `sender_pubkey` matches the pinned official Task Node payout key), crash-safe multi-object DB-locked payout pool (`PostgresFastPayPayoutStore`), and Sui-inspired non-zero FastPay fee (`25 + ceil(bytes/512) + max(0, outputs - inputs)*1000 + inputs`).
- **What is ALREADY built vs missing in `tasknode-pq-testnet-1`:**
  - **Built (commit `cfb75121`):** Browser Option D `pf<64-hex>` wallet (`src/features/wallet/l1/core.js`, `tx-builder.js`, `utils.js`, `postfiat_wallet_wasm` with `root_wallet_keygen`, `root_wallet_appoint_everyday`, `root_wallet_sign_transfer_fields`, `root_wallet_sign_payment_v2`, `root_wallet_sign_asset_fields`, `root_wallet_sign_offer_fields`, `root_wallet_sign_everyday_tx`), L1 RPC gateway/relay (`server/l1/gateway.js`, `relay.js`), Solana bridge, and off-chain Postgres task lifecycle (`server/offchain-task-lifecycle.js`, `TASKNODE_OFFCHAIN_TASK_LIFECYCLE`).
  - **Partially built (needs Option D upgrade & wiring):**
    - `server/l1/message-protocol.js` + `wire-codec.js`: implements `pf.ptr` v5 + X-Wing + `pf.reward.v1`, **but** still hardcodes `ML_DSA_65` + 40-hex `pf` address derivation.
    - `server/l1/fastpay-payout.js` + `fastpay-payout-postgres.js` + hook in `server/task-review-reward.js:711–751`: implements crash-safe FastPay payouts, **but** (a) hardcodes `ml_dsa65` + `chainId = "postfiat-wan-devnet-2"`, (b) `server/task-review-worker.js:76` calls `processVerificationResponse(row, { logger })` **without injecting `fastpayDriver`**, and (c) `task-review-reward.js:406–407` still unconditionally requires XRPL `authoritySeed()` / `rewardSeed()`.
    - `server/l1-validator-identity.js` & `server/l1-validator-rewards.js`: already verify L1 ML-DSA validators, while legacy XRPL validator binding remains in `server/validator-identity.js`.

---

### B.2 Exhaustive Inventory of Remaining `postfiatd` / XRPL Dependencies (`server/`, `src/`, `shared/`)

| Subsystem | Files (`tasknode-pq-testnet-1`) | Specific `postfiatd` / XRPL Dependency | Disposition |
|---|---|---|---|
| **1. Core XRPL Transport, Balance, Faucet & Submit** | `server/pftl-balance.js`, `server/pftl-submit.js`, `server/pftl-transactions.js`, `server/pftl-nfts.js`, `server/pftl-faucet.js`, `server/pftl-wss-tls.js`, `server/pftl-pointer.js` | `xrpl` (`Client`, `Wallet`, `decode`, `isValidClassicAddress`, `xrpToDrops`, `dropsToXrp`), `wss://ws.testnet.postfiat.org`, `PFTL_*` env vars, `pf.ptr` v4 uppercase hex memo builder. | **Replace** with L1 `postfiat-testnet-1` RPC (`account`, `account_tx`, `account_nfts`, `mempool_submit_signed_payment_v2_finality`, `/api/l1/bridge/faucet`) + `server/l1/message-protocol.js` (`pf.ptr` v5); **delete** in Phase 4. |
| **2. On-Chain Indexer, Watcher & Reducer Workers** | `server/pftl-cache-watcher.js`, `server/pftl-cache-sync.js`, `server/pftl-cache-reducer.js`, `server/pftl-cache-route.js`, `server/pftl-cache-maintenance.js`, `server/repositories/pftl-cache.js`, `server/system-status-pftl.js`, `server/background-workers.js` | Subscribes to `wss://ws.testnet.postfiat.org` for `r...` accounts, stores XRPL txs in `pftl_*` tables, extracts `pf.ptr` v4 memos, runs 5 background workers (`startPftlCacheWatcher`, `startPftlCacheWorker`, `startPftlArchiveWorker`, `startPftlCacheReducerWorker`, `startPftlCacheRetentionWorker`). | **Replace** with L1 `postfiat-testnet-1` `account_tx` + `wallet_subscribe` indexer parsing `pf.ptr` v5 (dual-read v4 for archived rows); **stop & delete** workers in Phase 4. |
| **3. Task Payload Encryption** | `server/task-payloads.js`, `server/task-payload-recipients.js` | `ENC_X25519_XCHACHA20P1305` (non-PQ), `xrpl.Wallet.fromSeed` (`TASKNODE_SERVICE_SEED`), publishes plaintext `content_hash` (SHA-256), includes Task Node on all payloads. | **Replace** with `pf.msg.v1` X-Wing (`X25519 + ML-KEM-768`) + XChaCha20-Poly1305 + ML-DSA-87 signature in `server/l1/message-protocol.js`; retain read-only legacy decryptor for historical rows. |
| **4. Task Request, Actions, Submission & Generation** | `server/task-request.js`, `server/task-actions.js`, `server/task-submission.js`, `server/task-generation-worker.js`, `server/task-generation-contract.js`, `server/network-task-generation-worker.js` | Prepares/submits XRPL `Payment` with `pf.ptr` v4 memos (`pftl-submit.js`), signs offers with XRPL `taskAuthorityWallet`, validates `r...` `subject_wallet`, triggers `syncPftlWalletTransactions` & `runPftlCacheReducerOnce`. | **Cut over** to Option D `pf<64-hex>` + `pf.ptr` v5 on `postfiat-testnet-1` (`payment_v2` / FastPay) paired with `offchain-task-lifecycle.js` fast path + async anchor outbox. |
| **5. Task Review, Verification, Reward Payout & Reconciliation** | `server/task-review-core.js`, `server/task-review-publication.js`, `server/task-review-reward.js`, `server/task-review-submission.js`, `server/task-review-worker.js`, `server/task-reward-reconciliation.js`, `server/task-legacy-review-recovery.js` | `publishAuthorityPointer` writes XRPL `Payment` (`REWARD_CARRIER_DROPS`); `task-review-reward.js:406-407` requires XRPL `authoritySeed`/`rewardSeed`; `task-review-worker.js:76` does not pass `fastpayDriver`; reconciliation reads XRPL txs via `readPftlTransaction`. | **Wire** Option D `fastpayDriver` (`PostgresFastPayPayoutStore` + `pf.reward.v1` PRIVATE envelope) in `task-review-worker.js`; migrate review/verification pointers to `pf.ptr` v5; reconcile via L1 `tx` / `receipts` / `order_hash`. |
| **6. Task Transition Signatures** | `server/task-transition-signatures.js`, `src/features/tasks/task-transition-signature.js` | Signs/verifies task transitions with `ripple-keypairs` (`secp256k1`, `r...` `signer_wallet`). | **Upgrade** to `pf.task.transition_signature.v2` signed by Option D `ML-DSA-87` everyday key (verify against `pf<64-hex>` account's active `root_authority` everyday pubkey). |
| **7. Context Document Publishing & History** | `server/context-publish.js`, `server/context-history-rpc.js`, `server/product-context-contracts.js` | `xrpl.Client`/`Wallet`, `ENC_X25519_XCHACHA20P1305`, `ED<hex>` X25519 `MessageKey`, `pf.ptr` v4 anchoring & XRPL history scan. | **Cut over** to `pf.msg.v1` (X-Wing + ML-DSA-87) + `pf.ptr` v5 (`CONTENT_KIND.CONTEXT`) on `postfiat-testnet-1` `payment_v2` self-payment; dual-read archived v4 context history. |
| **8. Wallet Auth, Linking, Cloud & Account State** | `server/auth-wallet-login.js`, `server/wallet-proof.js`, `server/product-wallet-contracts.js`, `server/account-auth-routes.js`, `server/account-switching.js`, `server/app-state.js`, `server/runtime-store.js`, `server/runtime-store-auth-challenges.js`, `server/repositories/account-wallets.js`, `server/repositories/auth-sessions.js`, `server/repositories/device-account-sets.js` | Enforces `isValidClassicAddress` (`r...`), verifies challenge proofs with `ripple-keypairs`, stores single `wallet_address` (`r...`) + `encryption_public_key` (X25519) in `account_linked_wallets`. | **Extend** `account_linked_wallets` (add `l1_address` `pf<64-hex>`, `everyday_pubkey_hex`, `key_epoch`, `xwing_pubkey_hex`, `xwing_key_id`, `xwing_bind_sig_hex`, keeping legacy `wallet_address` read-only); add Option D ML-DSA-87 wallet challenge verification in `wallet-proof.js` & `auth-wallet-login.js`. |
| **9. Direct Send, Airdrops, Profile NFTs & Terminal** | `server/wallet-send.js`, `server/profile-daily-airdrop-issuance.js`, `server/profile-nft-mint.js`, `server/profile-nft-migrate.js`, `server/tasknode-terminal-routes.js`, `server/server-http-boundary.js` | XRPL `Payment` send, XRPL daily airdrop, XRPL `NFTokenMint`/`NFTokenBurn`, terminal `/balance` calling `fetchPftBalance` (`postfiatd`). | **Cut over** to L1 `payment_v2`/FastPay, native Option D `nft_mint`, and L1 `account` RPC balance; sunset `profile-nft-migrate.js` after Phase 3 migration cutoff. |
| **10. Hive Governance & Validator Identity** | `server/hive-governance-runtime.js`, `shared/hive-governance.js`, `server/validator-identity.js`, `server/validator-work-evidence.js`, `server/repositories/validator-bindings.js`, `src/features/research/validator-signing.js` | `hive-governance.js` default chainId (`postfiat-wan-devnet-2`) & `pf<40-hex>` checks; `validator-identity.js` uses `ripple-address-codec`/`ripple-keypairs`/`ripple-binary-codec` + `vhs.testnet.postfiat.org`. | **Update** Hive governance default chainId to `postfiat-testnet-1` + `pf<64-hex>`; **bind** `account_nostr_identities` to `pf<64-hex>` + Pillar 6 `identity_set`; **retire** XRPL VHS validator proof in favor of `server/l1-validator-identity.js` & `server/l1-validator-rewards.js`. |
| **11. Frontend Wallet, Explorer & NPM Deps** | `src/wallet-core.js`, `src/pftl-explorer.js`, `src/features/profile/dual-chain-nfts.js`, `src/features/profile/NftMigrationDialog.jsx`, `src/features/hive/HiveProjectPanels.jsx`, `src/features/hive/HiveTaskPopout.jsx`, `src/features/tasks/TaskDetailPrimitives.jsx`, `src/features/tasks/TaskForensicsPanel.jsx`, `package.json` | `src/wallet-core.js` derives XRPL `m/44'/144'/0'/0/0` + X25519; explorer links point to old `explorer.testnet.postfiat.org`; `package.json` depends on `xrpl`, `ripple-keypairs`, `ripple-binary-codec`, `ripple-address-codec`. | **Promote** `src/features/wallet/l1/` Option D wallet to primary Task Node wallet; route explorer links to `postfiat-testnet-1` explorer (supporting `order_hash` + `tx_id`); **remove** `xrpl` & `ripple-*` npm packages in Phase 4. |

---

### B.3 Phased Migration Plan (Phases 1..4)

```mermaid
flowchart LR
    P1["Phase 1: Option D Identity,<br/>X-Wing Key Bootstrap &<br/>Hive/Nostr Binding"] --> P2["Phase 2: pf.msg.v1 / pf.ptr v5<br/>Task Lifecycle & Context<br/>Cutover + L1 Indexer"]
    P2 --> P3["Phase 3: FastPay pf.reward.v1<br/>Payouts, Native NFT Minting<br/>& ZOZ Carry-Over Complete"]
    P3 --> P4["Phase 4: Archive v4 History,<br/>Remove xrpl/pftl-* Stack &<br/>Decommission postfiatd"]
```

#### Phase 1 — Option D Identity, Wallet Linking, Auth & Hive/Nostr Binding
**Goal:** Make `postfiat-testnet-1` Option D (`pf<64-hex>` + `ML-DSA-87` everyday key + `X-Wing` KEM key) a first-class Task Node identity alongside legacy `r...` read-only bindings.

1. **Upgrade `pf.msg.v1` Crypto & Address Layer (`server/l1/message-protocol.js`, `wallet_wasm`):**
   - Add `SIGNATURE_ALGORITHM.ML_DSA_87 = 2` (`@noble/post-quantum/ml-dsa.js` `ml_dsa87`).
   - Support Option D `pf<64-hex>` `senderAccount` verification by resolving `account.root_authority` active everyday pubkey from `postfiat-testnet-1` RPC (or pinned service pubkey for Task Node).
   - Expose deterministic X-Wing (`X25519 + ML-KEM-768`) keypair derivation (`HKDF(rootEntropy, chainId="postfiat-testnet-1", "postfiat-l1-v2/message-key/v1")`) + signed key-binding proof (`"postfiat-l1-v2/message-key-bind/v1"`) in `wallet_wasm` and `src/features/wallet/l1/core.js`.
2. **Database & Wallet Linking Cutover:**
   - Add Postgres migration extending `account_linked_wallets` (or adding `account_l1_wallets`): `l1_address` (`pf<64-hex>`, UNIQUE), `chain_id` (`postfiat-testnet-1`), `root_pubkey_hex`, `everyday_pubkey_hex`, `key_epoch`, `xwing_pubkey_hex`, `xwing_key_id`, `xwing_bind_sig_hex`, `linked_at`.
   - Update `server/wallet-proof.js`, `server/auth-wallet-login.js`, and `server/product-wallet-contracts.js` to accept `pf<64-hex>` addresses and verify ML-DSA-87 challenge signatures (checking `account.root_authority` on-chain for appointed wallets, or root-signed pre-appointment binding for 0-PFT brand-new users per Pillar 2 Section 2).
   - Switch onboarding initiation grant (`server/pftl-faucet.js` -> `/api/l1/bridge/faucet` on `postfiat-testnet-1`) so every new Option D wallet receives starter PFT to auto-submit `AppointEverydayKey` (`1,000` atoms) on first unlock (`src/features/wallet/l1/core.js:112-171`).
3. **Hive / Nostr & Governance Identity Binding:**
   - Bind `account_nostr_identities` (`nostr_pubkey_hex` / `npub`) to `l1_address` (`pf<64-hex>`) and wire Pillar 6 `identity_set` (`wallet_sign_identity_set_mint_v2`, upgraded for Option D everyday signing) so on-chain `message_key` becomes authoritative once minted.
   - Update `shared/hive-governance.js` & `server/hive-governance-runtime.js` default `chainId` to `"postfiat-testnet-1"` and `pf<64-hex>` founder/member address checks.
   - **Exit Gate P1:** New devnet user creates Option D wallet -> receives starter PFT -> appoints ML-DSA-87 everyday key -> registers signed X-Wing key -> authenticates via `/api/auth/wallet/verify` -> binds Hive Nostr identity without ever touching `postfiatd`.

#### Phase 2 — `pf.msg.v1` / `pf.ptr` v5 Messaging, Task Generation & Lifecycle Cutover
**Goal:** Move task request, task generation, accept/refuse/cancel, evidence submission, verification request, and context document publishing onto `postfiat-testnet-1` `pf.ptr` v5 + X-Wing `pf.msg.v1`.

1. **Browser & Server `payment_v2` Memo Signing:**
   - Wire `wasm.root_wallet_sign_payment_v2` in `src/features/wallet/l1/lib/tx-builder.js` (`intent.kind === 'payment_v2'`, attaching up to 4 lowercase-hex memos `<= 256` bytes each) and add `mempool_submit_signed_payment_v2_finality` (already in `L1_SUBMIT_METHODS` at `rpc-methods.js:12`!) to the browser flow.
   - Provision Task Node's Option D **Authority Account** (`pf<64-hex>` + appointed ML-DSA-87 everyday key + X-Wing service KEM key) replacing `TASKNODE_SERVICE_SEED` / `authoritySeed()`.
2. **Task & Context Envelope Cutover (`pf.msg.v1` + `pf.ptr` v5):**
   - Replace `server/task-payloads.js` (`ENC_X25519_XCHACHA20P1305`) and `server/pftl-pointer.js` (`pf.ptr` v4) in:
     - `server/task-request.js` (`CONTENT_KIND.TASK`, `pf.task.request.v1`)
     - `server/task-generation-worker.js` & `server/network-task-generation-worker.js` (`CONTENT_KIND.TASK`, `pf.task.offer.v1`)
     - `server/task-actions.js` (`CONTENT_KIND.TASK_UPDATE`, `pf.task.update.v1` for `accept`/`refuse`/`cancel`)
     - `server/task-submission.js` (`CONTENT_KIND.TASK_SUBMISSION`, `pf.task.submission.v1` & `pf.task.verification_response.v1`)
     - `server/task-review-publication.js` & `server/task-review-submission.js` (`pf.task.verification_request.v1`)
     - `server/context-publish.js` (`CONTENT_KIND.CONTEXT`, `pf.context.v1`)
   - Enforce Pillar 2 reader policy: include Task Node's X-Wing key **only** on Task Node lifecycle/reward/context schemas; **never** on user-to-user messages.
   - Keep `TASKNODE_OFFCHAIN_TASK_LIFECYCLE=true` (`server/offchain-task-lifecycle.js`) for instant UI transitions, backed by a durable Postgres IPFS + L1 `pf.ptr` v5 anchoring outbox so browser close or transient L1 latency never loses a CID or strands a transition.
   - Upgrade `server/task-transition-signatures.js` and `src/features/tasks/task-transition-signature.js` from `ripple-keypairs.secp256k1` to `ML-DSA-87` (`pf.task.transition_signature.v2`).
3. **L1 `postfiat-testnet-1` Indexer (Replacing `pftl-cache-*`):**
   - Build `server/l1/tx-indexer.js` consuming `postfiat-testnet-1` `account_tx` + `wallet_subscribe` via `server/l1/read-rpc.js` / `relayRead`.
   - Decode `pf.ptr` v5 memos via `decodeAnyPointerMemo` (`server/l1/message-protocol.js:332`), populate unified `l1_account_transactions` & task/context history projections, and serve dual-read history (new `pf.ptr` v5 + archived `pf.ptr` v4).
   - **Exit Gate P2:** Full `request -> generate -> accept -> submit evidence -> verification request -> submit verification response` loop + context publish runs end-to-end on `postfiat-testnet-1` with X-Wing encrypted `pf.msg.v1` envelopes and `pf.ptr` v5 memos, verified via `account_tx` and decoded locally in the browser wallet.

#### Phase 3 — FastPay Reward Payouts (`pf.reward.v1`), Native NFTs & ZOZ Carry-Over
**Goal:** Move all value-bearing Task Node flows (task rewards, daily airdrops, profile NFTs, wallet sends, terminal balance) onto `postfiat-testnet-1` and finish Workstream #6.

1. **L1 FastPay Readiness (`postfiatl1v2` M2 Gate):**
   - Confirm `postfiat-testnet-1` validators (`pq-testnet-1-r3+`) enforce the Sui-inspired FastPay fee formula (`25 + ceil(bytes/512) + max(0, outputs-inputs)*1000 + inputs`), index applied FastPay transfers/unwraps into `account_tx`/`tx` keyed by canonical `order_hash`, and raise the owned-object cap above 100k.
2. **Option D FastPay Payout Driver Wiring:**
   - Upgrade `server/l1/fastpay-payout.js` from `ml_dsa65` / `postfiat-wan-devnet-2` to Option D (`ML-DSA-87` + `key_epoch` + `postfiat-testnet-1`, using `OwnedTransferOrderV3` signing via `postfiat_rpc_sdk::root_accounts::sign_everyday_transaction` / object-key signer).
   - Provision Task Node's Option D **Reward Payout Pool** (~20 owned PFT objects seeded into `PostgresFastPayPayoutStore` tables).
   - Wire `fastpayDriver` directly into `server/task-review-worker.js:76` (`processVerificationResponse(row, { logger, fastpayDriver })`) and remove the mandatory `xrpl.Wallet.fromSeed` check in `server/task-review-reward.js:406–407` when `TASKNODE_L1_ONLY=true`.
   - Pin the official Task Node Option D payout `sender_pubkey` in the block explorer so `PRIVATE` `pf.reward.v1` FastPay payouts render the spoof-proof `"Task reward"` badge (`02-message-protocol.md` Section 4).
   - Update `server/task-reward-reconciliation.js` to reconcile stuck payouts via persisted `order_hash` / L1 `tx` & `receipts` RPCs (zero equivocation, zero double-pay).
3. **Remaining Value Flows & ZOZ NFT Completion:**
   - Migrate `server/profile-daily-airdrop-issuance.js` to FastPay / `payment_v2` on `postfiat-testnet-1`.
   - Migrate `server/profile-nft-mint.js` to mint new profile NFTs directly on `postfiat-testnet-1` via Option D `nft_mint` + `pf.nft.metadata.v1` (official policy: `TRANSFERABLE=1, ISSUER_BURNABLE=0`).
   - Update `server/wallet-send.js` and `server/tasknode-terminal-routes.js` (`fetchPftBalance` -> L1 `account` + FastPay owned balance) and `src/pftl-explorer.js` -> `postfiat-testnet-1` explorer URLs.
   - Execute Workstream #6: carry over the **194+1** burned ZOZ NFTs using the 4-owner signed mapping table, open a bounded final burn-first migration window (`NFT_MIGRATION_OPEN=true`) for the **200** remaining live `postfiatd` NFTs across the 4 accounts, then close migration permanently.
   - **Exit Gate P3:** Live FastPay task reward settles in `< 500ms` p50 (`< 1%` consensus fallback), renders `"Task reward"` badge on explorer, decrypts locally in user wallet; all 195 owed ZOZ NFTs + user-migrated live NFTs confirmed on `postfiat-testnet-1` across all 6 validators.

#### Phase 4 — Complete `postfiatd` Deprecation & Decommission
**Goal:** Zero runtime, code, or infrastructure dependency on `postfiatd` or XRPL.

1. **Freeze & Archive Legacy Chain State:**
   - Set `TASKNODE_LEGACY_PFTL_WRITES_DISABLED=true`: all legacy `r...` prepare/submit/mint/burn/faucet routes return `410 Gone` with migration guidance.
   - Snapshot final `postfiatd` `account_nfts` & `pftl_transactions` Postgres tables + verify all referenced legacy `pf.ptr` v4 IPFS CIDs are pinned on first-party IPFS.
   - Retain a lightweight, zero-`xrpl` read-only archive viewer (and client-side old-seed X25519 decryption helper per Pillar 2 Section 2) so users can still inspect historical v4 records locally.
2. **Stop Legacy Workers & Delete `postfiatd` Code:**
   - Remove the 5 `pftl-cache-*` worker launches from `server/background-workers.js` and legacy probes from `server/system-status-pftl.js`.
   - Delete `server/pftl-{balance,submit,transactions,nfts,faucet,wss-tls,pointer,cache-watcher,cache-sync,cache-reducer,cache-route,cache-maintenance}.js`, `server/repositories/pftl-cache.js`, `server/context-history-rpc.js`, `server/task-legacy-review-recovery.js`, `server/validator-identity.js` (old VHS/XRPL), `server/validator-work-evidence.js` (migrated to `l1-validator-identity.js`/`l1-validator-rewards.js`), and `server/profile-nft-migrate.js` (post-cutoff).
   - Remove XRPL derivation/signing from `src/wallet-core.js` and `server/wallet-proof.js`.
3. **Purge Dependencies, Env Vars & Infrastructure:**
   - Remove `xrpl`, `ripple-keypairs`, `ripple-binary-codec`, and `ripple-address-codec` from `package.json` and `package-lock.json`; add a CI guard failing if any `import` references `xrpl`, `ripple-*`, or `ws.testnet.postfiat.org`.
   - Remove `PFTL_*`, `TASKNODE_SERVICE_SEED`, `TASKNODE_PFT_FAUCET_SEED`, and `NFT_MIGRATION_OLD_CHAIN_WSS` from Fly/prod secrets & configs.
   - Drain and shut down `postfiatd` validator fleet, `ws.testnet.postfiat.org`, `rpc.testnet.postfiat.org`, and legacy VHS services after a 7-day zero-traffic observation window.
   - **Exit Gate P4:** `rg -l "xrpl|ripple-keypairs|ws\.testnet\.postfiat\.org|postfiatd" server/ src/` returns zero matches (excluding explicit read-only archive docs/tests); Task Node full test suite + live end-to-end task lifecycle + FastPay payout + Hive governance + NFT minting pass with `postfiatd` powered off.

---

### B.4 Clean PR-Sized Execution Roadmap (PR 1..PR 6)

| PR | Repo | Scope & Key Files | Exit Gate |
|---|---|---|---|
| **PR 1** | `postfiatl1v2` | Add `SIGNATURE_ALGORITHM_ML_DSA_87 = 2` + `sender_key_epoch` to `proto/postfiat/message/v1/message.proto`, `docs/specs/message-protocol-v1.md`, `scripts/test-message-protocol-vectors.py`; export typed FastPay (`owned_deposit`, `fastpay_transfer`, `fastpay_unwrap`) & X-Wing (`derive_xwing_keypair`, `sign_message_key_binding`, `sign_envelope_mldsa87`) helpers in `crates/wallet_wasm/`; fix `tools/x402-facilitator/chain-adapter.js:739-773` quorum bug; accept `pf<64-hex>` in `wallet-proxy/pfusdc-withdrawal-jobs.js`. | Vector parity script + `cargo test -p postfiat-wallet-wasm` + `wallet-proxy/run_tests.js` green. |
| **PR 2** | `tasknode` | Unify `wallet-proxy/message-protocol.js` (`cek_commitment`, blinded `SEALED`, `MessageKeyBinding`, 16 MiB `Manifest`) + Option D `ML-DSA-87` into `shared/l1-message-protocol.js` & `server/l1/message-protocol.js`; add `pinRawCidv1Block` + Postgres pin outbox to `server/context-ipfs.js`; extend `account_linked_wallets` + `wallet-proof.js` + `auth-wallet-login.js` for Option D `pf<64-hex>` + X-Wing key bootstrap. | Cross-language vector tests + zero-balance Option D signup & X-Wing registration green. |
| **PR 3** | `tasknode` | Allowlist FastPay RPCs in `rpc-methods.js` & `server/l1/gateway.js`; wire FastPay balance, 1-click Wrap (`OwnedDeposit`), FastPay Send (`owned_sign_v3`/`owned_apply_v3`), Auto-Merge (`<= 16` inputs), and Unwrap in `src/features/wallet/l1/`; promote `L1WalletView` to the primary **Wallet** tab in `src/app/App.jsx` (legacy XRPL to read-only drawer); polish Solana/Ethereum Bridge UX & Gate copy. | Live browser wrap -> sub-second FastPay send with `pf.ptr` v5 -> unwrap on `postfiat-testnet-1`. |
| **PR 4** | `tasknode` | Upgrade `server/l1/fastpay-payout.js` to Option D `ML-DSA-87` + `key_epoch` + `postfiat-testnet-1`; inject `fastpayDriver` (`PostgresFastPayPayoutStore`) in `server/task-review-worker.js:76`; bypass XRPL seeds in `server/task-review-reward.js:404-422`; update `task-reward-reconciliation.js` & `profile-daily-airdrop-issuance.js`. | `fastpay-payout*.test.mjs` + live `< 500 ms` p50 FastPay reward payout with `"Task reward"` badge. |
| **PR 5** | `tasknode` (+ `pftdocs`) | Port Context Doc (`context-publish.js`), Docs Library/Prompts key-wrapping & collaboration challenges (`collaboration-client.js`, `DocsLibraryView.jsx`, `PromptDevices.jsx`, `collaboration-routes.js`, `prompt-routes.js`), and Task lifecycle (`task-{request,actions,submission,generation-worker,review-publication,transition-signatures}.js`) to `pf.msg.v1` + `pf.ptr` v5; deploy `server/l1/tx-indexer.js`. | End-to-end task loop, Context publish/restore, and PQ Docs/Prompts work with zero `postfiatd` traffic. |
| **PR 6** | `tasknode` + Ops | Execute ZOZ carry-over (`195` owed + optional `200` live window), freeze legacy `r...` writes (`410 Gone`), archive `pftl_transactions`, delete `server/pftl-*.js` & `xrpl`/`ripple-*` deps + add CI import guard, decommission `postfiatd`. | `rg -l "xrpl|ripple-keypairs|postfiatd" server/ src/` empty; full suite green with `postfiatd` off. |

---

## Verification & Open Decisions Checklist

1. **ZOZ 4-Owner Mapping Collection (Workstream #6 Blocker):** Collect signed `pf.nft.owner_map.v1` attestations for the 4 distinct owners (`rsS2Y6...`, `rBTYXw...`, `rPo8Gk...`, `rKF7zT...`) mapping each to their active `postfiat-testnet-1` `pf<64-hex>` account before running the 195-item carry-over script.
2. **Remaining 200 Live `postfiatd` NFTs Decision:** Confirm with the holder of `rKF7zToDECjwtYZAM3JLrdQDto9fvTbQSf` (182 live NFTs) and `rPo8GkCA9YMKzuJGTHbj11kdVfPqSJHxNx` (14 live NFTs) whether those 200 NFTs should be burn-migrated during Phase 3 or retired via `pin_only` provenance before Phase 4 `postfiatd` shutdown.
3. **L1 `mempool_submit_signed_nft_transaction_finality` RPC:** Confirm whether `pq-testnet-1-r3` `rpc-serve` adds `mempool_submit_signed_nft_transaction_finality` (matching `transfer`/`asset`/`offer`), or whether `l1-nft-settle.py` submits via `mempool_submit_signed_nft_transaction` and polls `receipts` + `nft_info` across validators.
4. **L1 FastPay M2 Readiness:** Verify `account_tx` / `tx` `order_hash` indexing and non-zero Sui-inspired FastPay fees are active on `postfiat-testnet-1` prior to Phase 3 Task Node reward cutover.
