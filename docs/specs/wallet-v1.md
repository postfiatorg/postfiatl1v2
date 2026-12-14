# Wallet Specification v1 (web, extension, WASM)

**Source revision** `4c467cf3f`. This specification covers the browser clients,
Rust SDK and committed WASM binaries. Historical line numbers refer to
`db159c4e1ab2c84f4ade3bad07a0671ba6effac1`. Use the named functions for
the current recovery, vault and signing paths. Deployment, certification
and live network settings require separate evidence.

## 1. Scope and guarantees

**The account screens use ML-DSA-65. The packaged module also exposes Option D.** The distinction matters for recovery. A v1 seed restores a chain-specific account. An Option D everyday backup cannot reconstruct the offline root. The two formats and address widths differ (`crates/rpc_sdk/src/wallet_sdk.rs:169-211`, `crates/rpc_sdk/src/root_accounts.rs:39-49,188-226`, `crates/types/src/root_accounts/address.rs:46-64`).

| Surface | Responsibility and boundary | Source |
| --- | --- | --- |
| Web | Create/import, unlock, review, sign and submit. The loader hands screens a restricted API. The serving origin controls the JS and WASM and can read unlocked material. | `wallet-web/src/App.jsx:325-405`, `wallet-web/src/lib/wasm-loader.js:10-36`, `wallet-web/src/components/Send.jsx:346-443` |
| Chrome MV3 | Popup custody and transfer review. The worker tracks an address and lock state. | `wallet-extension/manifest.json:2-22`, `wallet-extension/popup/popup.js:15-43,276-305,390-478`, `wallet-extension/background.js:5-77` |
| Shared JS | Snapshots quotes, checks network and intent, selects signers and compares locally computed transaction IDs. The screen API omits root key management and mnemonic derivation. | `wallet-extension/lib/reviewed-signing.js:55-206`, `wallet-web/src/lib/utils.js:148-156` |
| Rust and WASM | SDK key derivation and typed signing, browser exports and recovery encoding. The release build enables `new-devnet-accounts`. Both committed binaries are 6,529,763 bytes with SHA-256 `0ce47642504af9075984a3871888645649873bbd36006e3b34a36b4c0906950a`. | `scripts/build-wallet-wasm-release:18`, `crates/wallet_wasm/Cargo.toml:13-22`, `crates/wallet_wasm/src/lib.rs:13-14,272-305,784-845`, `scripts/test-public-artifact-policy:85-86`, §11 |

### Which backup restores which account?

Version numbers belong to different formats. A **v2 vault** can hold the
same master seed used for a **v1 address**. Unlocking it can produce a
**v2 signing backup** without changing the address. The **v2 mnemonic
derivation** changes the input to key generation and can change the address.

| What you have | What it recovers | What else you need |
| --- | --- | --- |
| `pfseed1` code or legacy seed hex | The 32-byte master seed | Original chain ID and account index. Compare the address before use (§3.2). |
| Encrypted web or extension export | The master seed after successful decryption | Vault password, matching metadata and the correct client wrapper (§4). |
| SDK `postfiat-wallet-backup-v2` JSON | One ML-DSA-65 signing child | Treat it as plaintext. Feeding the child into master-seed import derives another key (§3.1). |
| English mnemonic | Keys for the selected derivation and roles | Original passphrase, derivation version, chain and indices. Use the exported bindings (§3.4). |
| Option D everyday backup | One operational signer | Current appointment and epoch. Recovery of signing authority requires the current root (§3.5). |

### 1.1 What a successful signature establishes

- **Intent depends on the caller.** An application review covers the fields checked in R11–R16. Direct use of the generated bindings can skip the JS review. An SDK fee limit bounds a fee independently of consent to that fee (§5).
- **An accepted receipt is still an RPC statement.** Matching the locally derived ID and a success code prevents substitution of an unrelated receipt. The account path does not verify a block certificate or state proof. FastPay v3 separately verifies apply signatures against a supplied roster (§5.2).
- **Unlock exposes recoverable material.** The encrypted vault holds a master seed. New signing backups contain a child seed. Both require confidential handling. JavaScript copies can survive Rust zeroization.
- **Scope ends at the client boundary.** Sections 5–6 cover adjacent proxy, FastPay and Orchard checks where they change what the wallet signs or accepts. Consensus safety, circuits, external contracts and market economics are outside this specification. Section 9 separates model results from executable behavior.

## 2. Rules

An atom is the integer unit. One PFT is 1,000,000 atoms. `MAX_SAFE = 2^53 − 1` and `MAX_U64 = 2^64 − 1`. `H(d,m) = SHA3-384(UTF8(d) ‖ 00 ‖ m)` where `00` is one byte (`wallet-web/src/lib/utils.js:18-34`, `wallet-extension/lib/units.js:144-158,179-191`, `crates/crypto_provider/src/lib.rs:250-256`). Each rule is paired with implementation and test locations in §2.1.

| ID | Rule | Enforced by |
| --- | --- | --- |
| R1 | Generate 32 random bytes and export the checksummed `pfseed1` code in §3.1. | WASM |
| R2 | Derive the v1 ML-DSA-65 key from the master seed, chain ID and unsigned 32-bit account index using §3.1. Creation and hex restore use index zero. File restore can supply another index. | SDK, both UIs |
| R3 | A v1 address is `pf` followed by the first 20 bytes of `H("postfiat.address.v1", pk)` in lowercase hex. Option D uses a distinct 32-byte address (§3.5). | Provider |
| R4 | Write checksummed v2 signing backups and verify their metadata. Keep v1 as a read-only recovery format. The SDK can still derive a signing key from a validated legacy backup. | SDK |
| R5 | Write only v2 vaults. Derive a 32-byte key with Argon2id v19, 65,536 KiB, three passes and four lanes. Use a fresh 16-byte salt and 12-byte IV. Authenticate the header in both Argon2id and AES-256-GCM (§4). | Both UIs |
| R6 | Creation, seed restore and web password change require at least ten JS string units. This minimum is a UI/write policy. | Both UIs |
| R7 | Validate the exact v2 profile before derivation. Never retry v2 as PBKDF2. Read v1 only with the historical counts in §4 and upgrade after authenticated unlock and address verification (§13). | Both UIs |
| R8 | Stage a file import until decryption and derived-address equality succeed. Validate the index and preserve the matching derivation domain. The two search orders differ (§4). | Both UIs |
| R9 | Keep unlocked secrets in the web module or popup. Clear references on lock. Web idle leases defer auto-lock. The extension worker receives the address only. | Both UIs |
| R10 | Inspect web RPC parameters and selected HTTP bodies for forbidden custody fields and registered secrets, recursively including JSON strings. Refuse over-depth inspection and oversized JSON-like strings. | Web |
| R11 | Require a frozen review snapshot and the configured network. Bind sender, recipient, exact atoms and affirmative sender reserve. Plain transfer repeats the intent comparison in WASM. Memo payment uses reviewed fields plus locally encoded memos. | Shared JS, WASM |
| R12 | Apply the default 100,000-atom ceiling per signing account unless explicitly overridden where supported. The six SDK account signers reject zero fee or sequence. Transfer and payment also reject zero amount. Legacy keys bind chain ID. Appointed SDK accounts additionally compare supplied genesis, version and nonzero epoch. | SDK, WASM (§5) |
| R13 | Require canonical designated destinations for the selected account profile, 40 lowercase hex digits after `pf` for v1 or 64 for appointed accounts. | SDK |
| R14 | `WalletAccount::sign` verifies its own signature before returning. This covers the six SDK account families. Other exports have path-specific coverage (§3.3). | SDK |
| R15 | Web asset and escrow signing compares source and reviewed operation before calling fields signers. Direct WASM quote signing requires the originating request, checks typed preservation and rejects duplicate keys (§5.1). | Shared JS, WASM |
| R16 | Compute the transaction ID locally, require equality with submission and receipt IDs and require strict acceptance plus the expected code. Web account Send uses finality submission. Extension uses plain submit and polls. | Both UIs |
| R17 | Check nonempty RPC URL prefixes for `ws://` or `wss://`. Web RPC retries can repeat a submit. Changing endpoint does not redefine a review's signing network. | Both UIs |
| R18 | MV3 requests `storage` only, declares no host permissions, content scripts or external connection entry and exposes WASM resources to `chrome-extension://*/*`. | Manifest |
| R19 | Reject an unexpected sender ID. Accept `unlock` with nonempty address, `lock`, `getState` and `poke` only. | Worker |
| R20 | Web account Send requires canonical v1 addresses. The popup also accepts exact checksums. FastPay verifies a remote published key against the entered address. Direct key entry is separate (§5.2). | Both UIs |
| R21 | Preserve typed text. Refuse invalid, inexact, nonpositive or overflowing native amounts. Issued payments use declared precision 0–18 and a tagged operation (§7). | Both UIs |
| R22 | Preserve unsafe integer literals in RPC JSON as decimal strings. Fractional and exponent tokens remain floating point. | Both UIs |
| R23 | Serialize `BigInt` as unquoted integer tokens. Normalize the 15 named quote fields, including sequence for memo payments, and selected nested operation fields before WASM. | Shared JS |
| R24 | Accept a `u64` only as an in-range bigint, a nonnegative safe integer or an in-range canonical unsigned decimal string. Invalid exact parses return `null`. | Both UIs |
| R25 | Convert signed and unsigned 64-bit JSON integers outside the JS safe range to `BigInt`. Define own object properties including `__proto__`. Wider numbers have no such guarantee. | WASM |
| R26 | Offer quote signing requires the caller's request and checks response ID, source, optional sequence and operation preservation. The old request-free SDK entry refuses. | SDK, CLI, WASM |
| R27 | Bind Asset-Orchard delivery at the applicable cutover. Independently check opening disclosure, recipient reuse in available history, prover generation and circuit IDs under the supplied context (§5.3). | Web helpers, proxy, SDK |

### 2.1 Rule-to-evidence matrix

Locations identify the implementation and the assertions to inspect. A source inspection, host test, packaged-WASM test and Chromium scenario exercise different boundaries. Section 11 gives reproducible checks.

| Rule | Implementation | Evidence and limits |
| --- | --- | --- |
| R1 | `crates/wallet_wasm/src/lib.rs:1133-1138`, `crates/wallet_wasm/Cargo.toml:28` | `wallet-proxy/test_full_pipeline.js:22-24` checks format. `wallet-web/src/lib/public-route-smoke.e2e.js:273-282` checks displayed seed. |
| R2 | `crates/rpc_sdk/src/wallet_sdk.rs` · `derive_child`, `derive_wallet_seed`, `crates/crypto_provider/src/signature.rs:727-754` | `crates/rpc_sdk/src/response_validation_tests.rs:5601-5716` checks backup, scheme and signing. `wallet-proxy/test_full_pipeline.js:49-57` checks repeatability. Fixed outputs in §3.2. |
| R3 | `crates/crypto_provider/src/lib.rs:241-256`, `crates/crypto_provider/src/address.rs:27-36,232,242,271,303,386,437-491` | `crates/rpc_sdk/src/response_validation_tests.rs:1392-1418` checks identity. `crates/rpc_sdk/src/root_accounts.rs:973-1004` pins both root address hashes. |
| R4 | `crates/rpc_sdk/src/protocol_requests.rs` · `WalletBackupFile` and `wallet_sdk.rs` · `validate_wallet_backup_file`, `backup_checksum` | `crates/rpc_sdk/src/response_validation_tests.rs:1392-1418,5665-5730` covers normalization, scheme rejection and redaction. `checksummed_recovery_and_isolated_children` checks siblings and corruption. W13 tracks remaining negatives. |
| R5 | `wallet-extension/lib/keystore.js` · `encryptSeed`, `vaultKey` and `wallet-web/src/lib/vault.js` · `encryptVault` | Both Node suites run `wallet-extension/lib/vault-test-cases.mjs`, including RFC 9106 §5.3 and a full-cost fixture. |
| R6 | `wallet-web/src/components/Onboard.jsx:97-108`, `wallet-web/src/App.jsx:418-429`, `wallet-extension/lib/keystore.js:9-26` | `wallet-extension/lib/security-regression.test.mjs:38` checks write policy. Web minimum remains a source check here. |
| R7 | `wallet-extension/lib/keystore.js` · `validateVault`, `decryptSeed`, `upgradeVault` | `wallet-extension/lib/popup-wallet.test.mjs` and `wallet-web/src/lib/public-route-smoke.e2e.js` exercise migration through the UIs. |
| R8 | `wallet-web/src/App.jsx:377-405,476-486`, `wallet-extension/popup/popup.js:252-310,617-672` | `wallet-web/src/lib/public-route-smoke.e2e.js:490-525` and `wallet-extension/lib/popup-wallet.test.mjs:75-93,166-194,210-224,265-276` cover mismatch, original domain and staged replacement. |
| R9 | `wallet-web/src/lib/vault.js:137-204,400`, `wallet-extension/popup/popup.js:15-43`, `wallet-extension/background.js:25-77` | `wallet-web/src/lib/vault.test.js:133,151` checks lease and restart. `wallet-proxy/test_security.js:516-562` inspects worker source. |
| R10 | `wallet-web/src/lib/custody-boundary.js:6-7,125`, `wallet-web/src/lib/rpc-client.js:496` and §6 | `wallet-web/src/lib/custody-boundary.test.js:13-65`, `wallet-web/src/lib/rpc-client.test.js:175` cover nested fields, active seed, lock and pre-socket refusal. |
| R11 | `wallet-extension/lib/tx-builder.js:3-16`, `wallet-extension/lib/reviewed-signing.js:55-109`, `crates/wallet_wasm/src/lib.rs:59-73,365-417` | `wallet-web/src/lib/tx-builder.test.js:123,273,439`, `wallet-proxy/test_full_pipeline.js:107-122`, `wallet-extension/lib/popup-wallet.test.mjs:120-165` cover intent, reuse and network. |
| R12 | `crates/rpc_sdk/src/wallet_sdk.rs:6-28,79-117,335-360,404-431,528-554,658-684,788-814,1363-1389` | `crates/rpc_sdk/src/response_validation_tests.rs:5590-5600`, `wallet-web/src/lib/wasm-lossless.test.js:190-233,244-298` and `wallet-proxy/test_gate5.js:102-122` check fee limits and zero values. See W5. |
| R13 | `crates/rpc_sdk/src/wallet_sdk.rs:152-166,216-225,360` | `crates/rpc_sdk/src/response_validation_tests.rs:1471-1499` checks invalid and noncanonical recipients. |
| R14 | `crates/rpc_sdk/src/wallet_sdk.rs:127-150,381,448,575,705,835,1410` | `crates/rpc_sdk/src/response_validation_tests.rs:5643-5716` verifies signatures and rejects a foreign context. This does not force the internal signer to fail. |
| R15 | `wallet-extension/lib/reviewed-signing.js:38-53,110-124`, `crates/wallet_wasm/src/b23_signing.rs:369-563` | `crates/wallet_wasm/src/b23_signing_tests.rs:570,740,842,930` and `wallet-web/src/lib/wasm-asset-escrow-quote.test.js:99,115,159` cover declarations, substitution, duplicates and field preservation. |
| R16 | `crates/wallet_wasm/src/lib.rs:675-701`, `wallet-extension/lib/reviewed-signing.js:177-192`, `wallet-web/src/lib/tx-builder.js:88-102,179-199,1567-1582` | `wallet-web/src/lib/tx-builder.test.js:237,2944,2956`, `wallet-web/src/lib/wasm-lossless.test.js:332` and `wallet-extension/lib/popup-wallet.test.mjs:225-255` exercise mismatched IDs and success codes. |
| R17 | `wallet-web/src/lib/rpc-client.js:328-340,421-431,495-559`, `wallet-extension/lib/rpc-client.js:6-16`, `wallet-extension/popup/popup.js:562-586` | `wallet-proxy/test_security.js:485` is source inspection. `wallet-web/src/lib/vault.test.js:45` tests endpoint choice. |
| R18 | `wallet-extension/manifest.json:2-22` | `wallet-proxy/test_full_pipeline.js:198-207` parses the manifest. |
| R19 | `wallet-extension/background.js:35-77` | `wallet-proxy/test_security.js:516-562` inspects the listener. `wallet-extension/lib/popup-wallet.test.mjs:18-31` mocks Chrome. |
| R20 | `wallet-web/src/lib/utils.js:9-15`, `wallet-extension/lib/address.js:157-178`, `wallet-extension/popup/popup.js:364`, `wallet-web/src/lib/fastpay.js:5-64` | `wallet-extension/lib/address.test.mjs:31,45,57,72` and `wallet-web/src/lib/fastpay.test.js:24,35,46,72,93` cover checksum, self, unpublished and mismatched keys. |
| R21 | `wallet-extension/lib/units.js:144-159`, `wallet-web/src/lib/utils.js:52-87`, `wallet-web/src/components/Send.jsx:346-368,584` | `wallet-extension/lib/units.test.mjs:24,54,60`, `wallet-web/src/lib/amount-input.test.js:69-113` cover excess digits, malformed input, precision and overflow. |
| R22 | `wallet-web/src/lib/rpc-client.js:103-124,466`, `wallet-extension/lib/units.js:21-106` | `wallet-web/src/lib/rpc-client.test.js:468`, `wallet-extension/lib/units.test.mjs:33` check unsafe integers. |
| R23 | `wallet-extension/lib/units.js:107-128,161-201`, `wallet-extension/lib/reviewed-signing.js:4-36,102-123`, `wallet-web/src/lib/rpc-client.js:150-171` | `wallet-web/src/lib/wasm-lossless.test.js:152,299` and `wallet-web/src/lib/tx-builder.test.js:2692,2871` cover real signing, memo sequence and large amounts. |
| R24 | `wallet-web/src/lib/tx-builder.js:9-24`, `wallet-extension/lib/units.js:179-191` | `wallet-extension/lib/units.test.mjs:33,54`, `wallet-web/src/lib/amount-input.test.js:82` exercise range and exact matching. |
| R25 | `crates/wallet_wasm/src/lib.rs:162-234,1099-1127` | `wallet-web/src/lib/wasm-lossless.test.js:16,54,71,152` covers integer boundaries, errors, own `__proto__` and signing in the committed binary. |
| R26 | `crates/rpc_sdk/src/wallet_sdk.rs:1094-1124,1157-1219,1239-1349`, `crates/wallet_wasm/src/b23_signing.rs:12-95` | `crates/rpc_sdk/src/response_validation_tests.rs:2062-2127,2137,2207,2268,2314,2465-2483,2539`, `crates/wallet_wasm/src/b23_signing_tests.rs:251,285,439,487` and `wallet-web/src/lib/wasm-offer-quote.test.js:103-257` cover missing request, expiry, cancellation, pins, unknown fields and admission. |
| R27 | `wallet-web/src/lib/shielded-navswap.js:469,734,835,963,1063,1367,1512,1924,2022` and §5.3 | `wallet-web/src/lib/shielded-navswap.test.js:397-467,656,1014,1268` checks readiness, seed reuse, cutover and real-WASM burn binding. `crates/rpc_sdk/src/main.rs:4589` covers CLI height selection. |

## 3. Keys and signing bytes

### 3.1 V1 recovery contract

`WalletBackupFile` contains plaintext signing material. For `postfiat-wallet-backup-v2`, serialize schema, algorithm ID `ML-DSA-65`, KDF `sha3-384-domain-truncate32`, derivation domain `postfiat.wallet.seed.v1`, chain ID, account index, role `transparent-spend` and lowercase `child_seed` as a compact JSON tuple for the checksum. The checksum is the first 16 bytes of `H("postfiat.wallet.backup.v2", tuple)` in lowercase hex. Validate before use. The parent `master_seed_hex` belongs only to v1 import. Exporting a child does not grant access to sibling accounts.

For human recovery use `pfseed1-<64 lowercase seed digits>-<16 checksum digits>`. Take the first eight bytes of `H("postfiat.recovery.v1", seed_bytes)` for the suffix. Verify the complete string before extracting vault plaintext. Legacy raw seed input retains the original address mapping below. A checksum detects corruption and supplies no authentication or encryption. See `crates/rpc_sdk/src/wallet_sdk.rs` · `recovery_code`, `backup_checksum`, `derive_child` and `validate_wallet_backup_file`.

Chain IDs must be nonempty, trimmed, free of control characters and at most 256 UTF-8 bytes (`crates/types/src/transactions_validation_helpers.rs:8-30`, `crates/types/src/core_chain.rs:287,826`). The SDK decodes exactly 32 seed bytes and re-encodes lowercase. For the derivation payload, reproduce `serde_json::to_vec` on this ordered tuple as a compact UTF-8 JSON array. Use JSON string escaping, an unquoted decimal `u32` index and no formatting whitespace or trailing newline (`crates/rpc_sdk/src/wallet_sdk.rs:1943-1985`).

```text
payload  = JSON([derivation_domain,algorithm_id,chain_id,account_index,key_role,master_seed_hex])
key_seed = H(derivation_domain, payload)[0..32]
(pk, sk) = ML-DSA-65.KeyGen_internal(key_seed)
address  = "pf" ‖ lowerhex(H("postfiat.address.v1", pk)[0..20])
```

`wallet_keygen` returns `address`, `public_key_hex` and serialized `backup_json`. The SDK reconstructs the key for signing. Anyone holding that v2 JSON has the account's child seed even though the expanded secret key is absent (`crates/wallet_wasm/src/lib.rs:272-305`, `crates/rpc_sdk/src/wallet_sdk.rs:79-95,1916-1924`).

### 3.2 Fixed v1 examples

The first row illustrates the difference between recovery and signing.
The recovery input is 32 bytes of `11` in hex. Its signing backup contains
the `7131…9a51` child below. In `derive_wallet_seed`, a validated v2 file
supplies that child directly. A legacy v1 file supplies the parent and
runs `derive_child` once. V2 rejects a nonempty parent field. V1 rejects
nonempty child or checksum fields. Neither checksum prevents deliberate
replacement of the entire file. Compare the resulting address against a
record obtained independently of the import.

These are public test inputs computed with R2–R3 and checked against both committed modules using §11. The first two isolate the chain ID. The last covers a leading-zero input and nonzero index. The public key digest is SHA-256 over the decoded public key bytes.

| Seed byte repeated 32 times | Chain ID / index | `key_seed` | SHA-256(pk) | Address |
| --- | --- | --- | --- | --- |
| `11` | `postfiat-wan-devnet-2` / 0 | `7131ffcbad80ed0393a73ad2711144a824f5254688a731a4231bfbf6f33d9a51` | `65f4ba2872b26342d9d7708f93879f3998c87d124cc8db4c5150a556a23f8506` | `pfaf69d1d173233432bf410b391b09043d9fc5936e` |
| `11` | `postfiat-wan-devnet` / 0 | `fefddba2f7051188cc884f2884cfb374c6d08b0b2b4f5d32ab9c3add1474ec84` | `baf7769fb4775c1839146767b8c3d47241299a10c2ab22991d74d639902613e8` | `pf596ac926b2accc6984056df70595e15a43c46571` |
| `00` | `postfiat-wan-devnet-2` / 1 | `f8de941115f52554be59edd3f66d6d8d9ae021f8dce15edea3ccb44d1731afff` | `d5f4fef1a820f950864c395b76feadbdeaa2d897f42dcfb43d82d09d1b7b8777` | `pf9a7ac2297c1cce68ef3bd9639ab3432f0fe62baa` |

The first address displays as `pfaf69D1D173233432Bf410b391B09043d9Fc5936E` in the popup (`wallet-extension/lib/address.js:178`, `wallet-extension/popup/popup.js:128-130`).

### 3.3 Signature profile and verification

The reference is [NIST FIPS 204 Final, 13 August 2024](https://csrc.nist.gov/pubs/fips/204/final), Algorithms 2 and 3 in the [published standard](https://nvlpubs.nist.gov/nistpubs/FIPS/NIST.FIPS.204.pdf). The August 2023 draft is excluded. NIST lists potential updates dated 31 July 2026. This pin does not assert that every proposed correction is incorporated or that a module is FIPS validated.

| Algorithm | Public / secret / signature bytes | Implementation |
| --- | --- | --- |
| ML-DSA-65 | 1,952 / 4,032 / 3,309 | `third_party/fips204/src/lib.rs:688-692` |
| ML-DSA-87 | 2,592 / 4,896 / 4,627 | `third_party/fips204/src/lib.rs:729-733` |
| SLH-DSA-SHA2-256s | 64 / 128 / 29,792 | [FIPS 205 Final](https://csrc.nist.gov/pubs/fips/205/final), `third_party/fips205/src/lib.rs:962-983` |

The provider uses the workspace **`fips204` 0.4.6** fork. A second registry 0.4.6 entry supplies the provider's test reference. The root profile enables the patched **`fips205` 0.5.0**. These are the algorithm implementations behind the provider names (`Cargo.toml:74,92`, `Cargo.lock:1551-1581`, `crates/crypto_provider/Cargo.toml:14-17,25-32`, `crates/crypto_provider/src/signature.rs:20-35`).

The lockfile also lists `fips203` 0.4.3 (`Cargo.lock:1539-1540`). A package-name search of the same lockfile finds no `ml-dsa`, `slh-dsa`, `argon2` or `pbkdf2` package. The mnemonic loop is local Rust (§3.4). The vault uses bundled JavaScript Argon2id and Web Crypto AES-GCM (§4).

**Pure, hedged ML-DSA.** Normal signing selects `try_sign(message, context)`. `OsRng` fills a fresh 32-byte `rnd` and propagates failure. Seed-based key generation is reproducible. The separate seeded signature interface supports deterministic fixtures. The wallet does not select HashML-DSA by hashing a transaction ID first (`crates/crypto_provider/src/signature.rs:587-675`, `crates/crypto_provider/src/lib.rs:91-116`, `third_party/fips204/src/traits.rs:150-151`, `third_party/fips204/src/lib.rs:268-292`, `wallet-web/src/wasm/postfiat_wallet_wasm.js:2151`).

The pure interface frames `M′ = 0x00 ‖ u8(len(ctx)) ‖ ctx ‖ M`. Context length is in bytes, maximum 255. The library absorbs `tr` followed by this frame. Supply the application context once through the API. SLH root signing also selects pure, hedged mode with `try_sign(message, context, true)` (`third_party/fips204/src/ml_dsa.rs:189-197,394-402`, `crates/crypto_provider/src/signature.rs:449-456`, `crates/crypto_provider/src/signature/slh.rs:46-74`, `third_party/fips205/src/lib.rs:280-286`).

Let `T` be ASCII `postfiat-l1-v2/tx/v1` and `E(e)` be ASCII `postfiat.account.everyday.v1/` followed immediately by the eight-byte unsigned big-endian epoch. `L` denotes the lane's existing context bytes (`crates/crypto_provider/src/lib.rs:28`, `crates/types/src/root_accounts.rs:22-34,59`).

| Signing path | Native `ctx` and message | Check before returning |
| --- | --- | --- |
| SDK transfer, payment v2, asset, escrow, NFT, offer | Legacy `T` or appointed `E(e)` over typed signing bytes. Appointed transactions carry intent including epoch and chain hash. | Sign then verify with the same key, context and message. `crates/rpc_sdk/src/wallet_sdk.rs:54-76,127-150,364-394` and R14. |
| Root control / everyday consent | Root uses `T` over unsigned asset signing bytes. Consent uses `postfiat.account.appointment.consent.v1`. | Control construction verifies consent. Root signing returns the resulting witness without a second root verification. `crates/rpc_sdk/src/root_accounts.rs:240-272,286-319,433-462` |
| Dedicated Option D account wrappers | `E(e)` over typed signing bytes via `sign_account_input`. | Checks scheme, source, epoch and destinations. This branch calls `signature::sign` directly. `crates/rpc_sdk/src/root_accounts.rs:510-580,650-698` |
| Owned deposit / v3 transfer / v3 unwrap | `L` is `postfiat-l1-v2/owned-deposit/v1`, `postfiat-l1-v2/owned-transfer/v3` or `postfiat-l1-v2/owned-unwrap/v3`. Appointed context is `E(e) ‖ L`. | SDK account signing verifies. Root deposit cosign verifies the everyday signature before root approval. Dedicated Option D orders sign directly. `crates/types/src/fastswap_types.rs:14`, `crates/execution/src/owned_transfer_recovery.rs:1-2`, `crates/rpc_sdk/src/fastswap_signing.rs:79-111`, `crates/rpc_sdk/src/wallet_sdk.rs:1592-1603,1654-1665`, `crates/rpc_sdk/src/root_accounts.rs:582-635,733-774` |
| Legacy WASM owned v2 / swap intent | `postfiat-l1-v2/owned-transfer/v2`, `postfiat-l1-v2/owned-unwrap/v2` or `postfiat.pftl_swap.intent.v1` | Direct signing without self-verification. The native SDK v2 order functions do verify. `crates/wallet_wasm/src/lib.rs:40-41,326-360,583-672`, `crates/rpc_sdk/src/wallet_sdk.rs:1462-1476,1523-1537` |
| Message and NFT envelopes | Option D message binding and envelope use empty `ctx` with domain-prefixed messages (§3.6). V1 NFT envelopes additionally use the envelope domain as `ctx`. | Both verify before return. `crates/wallet_wasm/src/root_account_signing.rs:938-951,1057-1067`, `crates/wallet_wasm/src/nft_signing.rs:28,229-253,726-732,796-802` |
| Identity and credential proofs | Identity dual binding uses `postfiat-l1-v2/identity-set-binding/v1` in the preimage and context. Rotation, controller link, self-unlink and delegated acceptance use their respective domain constants as contexts. | Dual binding self-verifies. The four individual proof constructors sign directly. `crates/wallet_wasm/src/identity_signing.rs:41-46,667-689,890-896,923-929,949-955`, `crates/wallet_wasm/src/pillar78_builders.rs:59,655-667` |

**Known answers and negative tests.** Provider ACVP key generation checks 25 cases per ML-DSA parameter set. External pure verification checks 15 per set, including invalid signatures. The deterministic external generation subset checks five ML-DSA-87 cases. Zero signing randomness in that fixture is a test choice (`crates/crypto_provider/src/signature/tests.rs:536-662`, `third_party/fips204/tests/nist_vectors/mod.rs:1-4`). Wrong lengths, contexts, cross-scheme confusion, registry-reference comparisons and mutated signatures are covered separately (`crates/crypto_provider/src/signature/tests.rs:219,321,420,665`, `crates/crypto_provider/src/lib.rs:335,392,431,538`). SLH tests check 14 external verification and ten key-generation cases per tested 256s variant plus hedged message/context/scheme binding (`crates/crypto_provider/src/signature/tests.rs:790-984`). These host tests do not establish packaged-browser ACVP parity.

Wallet tests pin private intent field order and owned-order length encoding, exercise NFT tampering and lock checks, and cover identity rotation, fee builders and credential acceptance (`crates/wallet_wasm/src/lib.rs:927,1025`, `crates/wallet_wasm/src/w3_signing_tests.rs:353,489,686,899,961`). SDK tests cover owned transfer and unwrap, foreign chains, live recovery capabilities and tampered acknowledgments (`crates/rpc_sdk/src/response_validation_tests.rs:1026,1074,1109,1155,1263`). The Rust CI workspace step has explicit exclusions (`.github/workflows/rust-ci.yml:315-321`).

### 3.4 English BIP-39 derivation

**Mnemonic validation.** The unified and Option D paths share `bip39_seed64_from_nfkd`. `bip39` 2.2.2 uses the English parser with zeroization enabled and `unicode-normalization` 0.1.26 supplies NFKD (`crates/wallet_wasm/Cargo.toml:17-18`, `Cargo.lock:663-670,5743-5744`, `crates/wallet_wasm/src/lib.rs:1239-1288`).

1. NFKD-normalize both inputs in Rust. Split the phrase on whitespace, require exactly 24 English words with 256 entropy bits and eight checksum bits and cap the normalized passphrase at 4,096 UTF-8 bytes. Join words with one space and lowercase the phrase. `Mnemonic::parse_in_normalized(English, …)` rejects unknown words and a bad SHA-256 checksum before stretching (`crates/wallet_wasm/src/unified_kdf.rs:189-204`, `wallet-web/src/lib/wasm-lossless.test.js:205-212,234-242`).
2. Run the local PBKDF2-HMAC-SHA-512 implementation for 2,048 rounds with the canonical phrase as password and UTF-8 `"mnemonic" ‖ normalized_passphrase` as salt. XOR the chain for block index `00000001` to obtain 64 bytes. Empty passphrase is valid. A different passphrase changes the derived identity (`crates/wallet_wasm/src/unified_kdf.rs:44,156-218`).
3. For `postfiat-unified-bip39-kdf-v2`, validate the network frame. Derive 32 bytes with HKDF-SHA-384, the existing unified salt and the framed role `postfiat/ML-DSA-65/hardened/v2`, chain binding, account and address indices. Reject indices ≥ 2³¹ and set bit 31 in both big-endian indices. Apply §3.1 to that account input. See `crates/wallet_wasm/src/unified_kdf.rs` · `hardened_signing_child`.
4. For Option D use `root_wallet_keygen_from_mnemonic` and the same entropy check. Use separate `postfiat/SLH-DSA-root/hardened/v2` and `postfiat/ML-DSA-87/hardened/v2` roles at hardened key index zero. The raw Option D interface takes two distinct 32-byte inputs. Length alone cannot establish randomness.

Appendix [3], [Generating the mnemonic and From mnemonic to seed](https://bips.dev/39/#generating-the-mnemonic), defines the 256/8/264/24 row and PBKDF2. The minimum is local policy. Appendix [2], [CKDpriv, hardened indices](https://bips.dev/32/#private-parent-key--private-child-key), motivates secret-only derivation. This HKDF scheme has no BIP-32 public child operation. Appendix [4], FIPS 204 Algorithms 1 and 6, covers ML-DSA key generation from 32 bytes.

**Exact signing inputs.** In `derive_role_key_bytes`, let `F(x)` be the
four-byte big-endian byte length followed by x. For chain-bound signing
roles the HKDF salt is the literal `postfiat/unified-bip39-kdf/v1/hkdf-salt`.
The v1 label in the salt is intentional. For account i and key index j,
use the following expansion input.

```text
F(role) ‖ F("chain-bound") ‖ F(chain_id) ‖ F(BE32(i + 2^31)) ‖ F(BE32(j + 2^31))
```

For the transparent path, the 32-byte output becomes the master input to
§3.1 with **the original i** as its account index. The unified preview
validates the genesis frame, but the transparent HKDF input contains the
chain ID alone as its network identifier. A matching address cannot
authenticate a genesis hash. Option D sets j to zero before hardening for
both roles. A single phrase and passphrase can reproduce both roles, so
storing the resulting files separately leaves that common recovery secret.

**Recovery compatibility.** A v2 mnemonic derives a different signing address from the historical v1 mnemonic path. Preserve the original version and verify the address before migration. Short phrases are rejected. Existing raw seed and v1 signing backup imports use the original account mapping. See `unified_bip39_kdf_enforces_strength_and_matches_strong_golden_vector` and `option_d_enforces_mnemonic_entropy_and_separates_roles`.

Rust uses `Zeroizing` for normalized phrases, passphrases, HMAC pads, KDF outputs, serialized seed material and owned Option D inputs. `RootBackup`, `EverydayBackup` and `WalletBackupFile` erase their secrets on drop. User-held copies and JavaScript strings remain sensitive.

### 3.5 Option D authority and recovery

**#616 added bindings. #691 packaged them.** The Rust module is feature-gated. The release script enables the feature for both browser targets (`crates/wallet_wasm/src/lib.rs:13-14`, `scripts/build-wallet-wasm-release:18`, `wallet-web/src/wasm/postfiat_wallet_wasm.d.ts:51-138`, `wallet-extension/wasm/postfiat_wallet_wasm.d.ts:51-138`).

1. `root_wallet_keygen` accepts separate 32-byte root entropy and everyday seed inputs. The wrapper selects SHA3-384, parses a 48-byte genesis and validates a nonempty chain ID of at most 64 bytes without ASCII controls and a nonzero protocol version. It returns both public keys, address forms and both secret backup JSON strings (`crates/wallet_wasm/src/root_account_signing.rs:47-87,147-187`, `crates/rpc_sdk/src/root_accounts.rs:21-31`).
2. Root profile 1 uses HKDF-SHA-384 with salt `postfiat.root-backup.v1` and info `SLH-DSA-SHA2-256s`. Split 96 output bytes into `SK.seed`, `SK.prf` and `PK.seed`. Hash `"postfiat.address.v2" ‖ 00 ‖ ROOT.algorithm_id ‖ 00 ‖ pk` with the selected chain hash. Encode the first 32 bytes as `pf` plus 64 lowercase hex digits. Root restore checks profile, hash, chain, genesis, version and rederived address (`crates/rpc_sdk/src/root_accounts.rs:76-114,165-186`, `crates/crypto_provider/src/signature.rs:768-783`, `crates/types/src/root_accounts/address.rs:46-104`).
3. The default everyday backup records profile, scheme, seed and public hex. It derives ML-DSA-87 independently. The SDK also recognizes a built SLH-DSA-SHAKE-256s successor. ML-DSA-87 is eligible before retirement. Once it retires, a first appointment or replacement requires an effective SHAKE successor schedule and build support. If the schedule starts later than retirement, neither scheme can be appointed in the gap (`LedgerState::allows_appointment`, `crates/execution/src/root_accounts.rs` · `apply_control`).
4. `root_wallet_appoint_everyday` signs initial consent at epoch 0 and a root control with sequence 1. The SDK maps initial and replacement controls to `AppointEverydayKey` and `ReplaceEverydayKey`. Execution checks the prior epoch, eligible scheme, key ownership and consent, then advances the epoch. Replacement supersedes the old key for new authorization. Existing certified effects can retain historical bindings (`crates/wallet_wasm/src/root_account_signing.rs:189-215`, `crates/rpc_sdk/src/root_accounts.rs:286-319`, `crates/execution/src/root_accounts.rs:43-183`, `crates/execution/src/entrypoints.rs:206-224`, `crates/types/src/root_accounts.rs:47-52`).
5. The transfer quote wrapper matches `from/to/amount` and checks the fee. Fields wrappers cover transfer, payment v2, asset and offer. The generic everyday dispatcher also handles escrow, NFT, swap legs and FastPay families. It rejects root controls in the asset branch. An everyday backup alone supplies no trusted live appointment or network pin (`crates/wallet_wasm/src/root_account_signing.rs:217-464`, `crates/rpc_sdk/src/root_accounts.rs:510-730`).

**After root rotation.** The original public key still forms the address.
The SDK's `RootBackup::accept_rotation` creates a profile-2 backup with
the original key and a new signing secret. Check `RootAuthority::active_root`
and the finalized epoch before choosing a backup. Restoring an old root
can reproduce the right address while failing to authorize a new control.
The [signature specification](signatures-multischeme-v1.md) gives the
countersignature and retirement rules. The screen API exposes neither
root rotation nor a control for a lost signing root.

The SDK tests hash/epoch mismatch and fixes root entropy `00 01 … 1f` to a public key and two addresses, one per hash. For SHA3-384 the address is `pfa16c83e4e57c2ea39e67992eff78323c42635f687eaf2746cd260970baa5415e` (`crates/rpc_sdk/src/root_accounts.rs:924-1004`).

### 3.6 Message keys and shielded addresses

**#622** exposes a C1 X-Wing message-key **seed**. HKDF-SHA-256 uses 32 bytes of master entropy, chain ID bytes as salt, `postfiat-l1-v2/message-key/v1` as info and 32 output bytes. The root-backup route checks profile, chain and derived address. The direct entropy route has no backup to check (`crates/wallet_wasm/src/unified_kdf.rs:78-94`, `crates/wallet_wasm/src/lib.rs:1325-1341`, `crates/rpc_sdk/src/root_accounts.rs:121-149`). For `10` repeated 32 times and `postfiat-devnet-2` the C1 test expects `430e4662271619e3e43878bddafd267013540a0e72aec34a4eeb1225af12199a` and rejects a mismatched chain (`crates/wallet_wasm/src/root_account_signing.rs:1403-1422`).

For the next two messages, `F(x) = u32be(byte_length(x)) ‖ x`. Both use ML-DSA-87 with empty FIPS context and self-verification.

- **Binding.** Sign `"postfiat-l1-v2/message-key-bind/v1" ‖ 00 ‖ F(chain_id) ‖ F(account) ‖ xwing_pk ‖ SHA256(xwing_pk) ‖ u64be(created_at_unix_ms) ‖ u32be(key_epoch) ‖ u64be(sender_key_epoch)`. Require a canonical root address, positive epochs and 1,216 public-key bytes. This length check does not perform X-Wing encapsulation (`crates/wallet_wasm/src/root_account_signing.rs:33-34,807-845,900-986`).
- **Envelope.** Sign `"postfiat-l1-v2/message-envelope/v1" ‖ 00 ‖ u32be(1) ‖ F(header) ‖ F(encryption_header) ‖ F(body)`. Inspect the original protobuf header bytes. Require a canonical sender and positive signing epoch. A nonzero header epoch must agree. Zero or absence does not trigger that comparison (`crates/wallet_wasm/src/nft_signing.rs:28,229-253`, `crates/wallet_wasm/src/root_account_signing.rs:847-897,1004-1109`).

The protocol assigns algorithm 2 and sender epoch fields 10 (binding) and 17 (header). JS and Python append a positive binding epoch, preserving the zero-epoch legacy encoding. Tests cover round trips, zero epoch, wrong key width, legacy address and header epoch mismatch (`proto/postfiat/message/v1/message.proto:92,233,334`, `wallet-proxy/message-protocol.js:575-593,876,1108`, `python/postfiat_rpc/message_protocol.py:517-533,989,1424`, `crates/wallet_wasm/src/root_account_signing.rs:1425-1554`).

**#666 / #670** enforce the [FIPS 203](https://csrc.nist.gov/pubs/fips/203/final) §7.2 modulus check on shielded address encode and decode. The 1,568-byte ML-KEM-1024 encapsulation key contains 1,024 packed 12-bit coefficients in the first 1,536 bytes. Each must be below 3,329. The trailing 32-byte `rho` is unrestricted. This is separate from X-Wing binding. Rust covers both coefficient slots at multiple offsets. Packaged WASM accepts 3,328, rejects 3,329 even with a recomputed address checksum and allows changed `rho` (`Cargo.lock:1539-1540`, `crates/types/src/pq_address.rs:5-23,37-65,94-160`, `crates/wallet_wasm/src/lib.rs:1147-1192,1868`, `wallet-web/src/lib/wasm-pq-address-fips203.test.js:27-60`).

## 4. Storage, import and unlock

**Three different objects carry recovery material.** A recovery code holds a master seed. The SDK signing backup contains one account seed and metadata. The encrypted vault stores the master seed with authenticated metadata.

| Property | Web | Extension |
| --- | --- | --- |
| Storage | IndexedDB `postfiat-wallet`, stores `vaults` and `settings`, default account `default` | `chrome.storage.local` keys `wallet_encrypted` and `wallet_metadata` |
| Export | `{vault, metadata, exported_at}` | `{blob, metadata}` |
| New blob | v2 header and Base64 `ciphertext` | Same v2 blob |
| New metadata | `address`, `public_key_hex`, `chain_id`, `created_at` | `address`, `accountIndex`, `chainId` |
| V1 unlock candidates in order | Configured chain, legacy chain, recorded `chain_id` | Recorded `chainId`, legacy chain, current chain |
| Evidence | `wallet-web/src/lib/vault.js` and `wallet-web/src/App.jsx` · `handleUnlock` | `wallet-extension/lib/keystore.js` and `wallet-extension/popup/popup.js` · `unlockBtn` |

**Create or restore from a recovery code or legacy hex.** Web lowercases trimmed input and asks the user to check the derived address. The popup trims and requires lowercase. Both create flows require a seed preview and saved-seed acknowledgement. A prechecked popup box without a pending seed is reset. The original chain and index are required to reproduce an address (`wallet-web/src/components/Onboard.jsx:18-28,48-60,97-108,168-180,209-221`, `wallet-extension/popup/popup.js:163-211,215-247`).

**Import a file.** Both clients limit files to 16 KiB before reading JSON. They check the KDF fields and require canonical Base64 for the 16-byte salt, 12-byte IV and 80-byte ciphertext with tag. Web stages `pendingRestore` and saves the verified domain and derived public key on success. The popup validates the optional chain ID, keeps only known fields and requires confirmation to replace a wallet. Both validate the address and account index before reopening. An omitted metadata index defaults to zero. V1 can recover the domain by matching the derived address. V2 requires a match on the authenticated domain alone. Neither client saves a staged replacement until unlock and address verification succeed (`wallet-extension/lib/vault-format.js`, `wallet-extension/lib/keystore.js` · `KeyStore.reopen`, `wallet-web/src/lib/vault.js` · `readVaultBackup` and `reopenVault`).

**Network selection.** Web defaults to `postfiat-wan-devnet-2` and genesis `ce22ca8c932da0998b484483a09647138a30e0bf44408dd49a8d6d452787ad25521aff3ed334da07e150a7233a3e90a9`, overridable by environment. Protocol is 1. Unlock preserves a legacy address but the web review API still pins the configured network. Signing on the old domain requires a matching configuration. The popup uses the same current defaults independently of RPC status. Other domains require a separately pinned 96-lowercase-hex genesis. Local unlock reuses a pin only for the matching recorded domain. File import omits `genesisHash` from clean metadata, so an imported legacy wallet needs a fresh pin (`wallet-web/src/lib/utils.js:137-156`, `wallet-web/src/App.jsx:384-404`, `wallet-extension/popup/popup.js:17-26,84-96,115-145,305,581-584,659-663`).

### 4.1 Vault v2

Serialize the following header as UTF-8 using compact `JSON.stringify` in the displayed property order, regardless of file key order. Replace placeholders with actual values. The blob adds a single `ciphertext` field to this object.

```json
{"version":2,"kdf":"argon2id","v":19,"m":65536,"t":3,"p":4,"dkLen":32,"chain_id":"<domain>","account_index":0,"address":"<address>","salt":"<base64>","iv":"<base64>"}
```

- `version` identifies the envelope. `v` identifies Argon2 version 0x13. Memory `m` is in KiB, `t` counts passes, `p` counts lanes and `dkLen` is in bytes. Floors and ceilings coincide with the values above. Reject missing, extra, mistyped or unsupported fields before allocating the memory matrix.
- Both UIs bind the signing domain, unsigned 32-bit account index and address. The popup maps `chainId` and `accountIndex` to the common header. The low-level seed-only API uses three nulls when no account was supplied. UI unlock requires the stored identity to agree with the header. Timestamps, optional genesis pins and other outer metadata are outside the header.
- Encode the password with `TextEncoder` (UTF-8, no normalization). Use the decoded salt and the header as Argon2id associated data X. The optional secret K is empty. Import the result as a non-extractable AES-256-GCM key. Encrypt the 64 UTF-8 seed hex digits with the decoded IV and the same header as GCM additional data. Append the 16-byte tag to the ciphertext. Encode salt, IV and the resulting 80 bytes with standard padded Base64.
- Web passphrase changes require an unlocked seed and generate fresh v2 encryption. Existing exported files keep their original password and KDF. Export a new backup after migration.

### 4.2 Legacy reads and lifetime

V1 uses Web Crypto PBKDF2-HMAC-SHA-256 and AES-256-GCM without additional data. The original fields are `salt`, `iv`, `ciphertext` and an optional numeric `iterations`. Readers also accept explicit `version: 1` and `kdf: "pbkdf2"`. Web uses 310,000. Extension accepts 100,000 or 310,000. Only when the count is absent does the extension try 100,000 and then 310,000 on an authentication error to recover older stripped imports. Explicit null or unsupported counts fail. V2 authentication failure ends the attempt.

Web defaults to 15 minutes idle. A lease suppresses idle locking until the last release starts a fresh interval. The worker's timer only clears its own state. Reopening a popup requires unlocking again. Failed popup account reads show `Unavailable` or `?` and failed history reads differ from an empty history (`wallet-web/src/lib/vault.js:133-204,400`, `wallet-extension/background.js:25-32,48-72`, `wallet-extension/popup/popup.js:55-63,98-104,148-159,504-519`).

## 5. From review to submission

For a native transfer, follow one ID through three checks in
`wallet-extension/lib/reviewed-signing.js`.

1. **Before signing**, bind the review to the request and configured network.
   For example, `1.000001` PFT means 1,000,001 atoms. A quote for 1,000,000
   fails the amount comparison even if the address and fee are correct.
2. **After signing**, compute `wallet_transaction_id` locally over the signed
   transaction. `submittedId` throws if the submission returns another ID.
3. **On confirmation**, `hasAcceptedReceipt` requires that same ID,
   `accepted === true` and the transfer code `accepted`. A timeout or
   mismatched reply leaves the outcome unresolved. Reconcile the original
   ID and account sequence before constructing another payment.

These checks catch specific substitutions. They still rely on the serving
origin for the review code and the RPC source for chain state.

### 5.1 Fees, intent and receipts

**#542 made review a shared signing boundary.** `snapshotQuote` clones the result, recursively freezes it and registers the clone in a `WeakSet`. The synchronous signer requires membership, exact chain ID, the configured lowercase 96-hex genesis and protocol 1. This protects against mutation and accidental re-quoting. Membership alone cannot establish that a human saw the quote. The general confirmation helper shows exact operation or amount, fee and network. The terminal helper requires an interactive affirmative answer (`wallet-extension/lib/reviewed-signing.js:55-109`, `wallet-web/src/lib/quote-review.js:8-19`, `scripts/wallet-terminal-quote-review.mjs:7-19`, `wallet-web/src/lib/signing-boundary.test.js:23-47`).

**Fee policy.** `WalletFeeLimit::default()` rejects values above 100,000 native atoms (0.1 PFT), including 100,001 and `u64::MAX`. Equality passes the cap. Nonzero checks are separate. SDK `*_with_fee_limit` callers can supply a different `u64` limit. The RPC SDK CLI defaults to the same ceiling and accepts one explicit `--max-signed-fee-atoms`, rejecting duplicate or malformed values (`crates/rpc_sdk/src/wallet_sdk.rs:6-28,297-340`, `crates/rpc_sdk/src/main.rs:1482-1496,1518-1542,1567-1648,1690,1715,1735,1751,1806,1821,1848,1879,4915`, `wallet-web/src/lib/wasm-lossless.test.js:190-204`).

| Fee-bearing path | Coverage |
| --- | --- |
| V1 account and swap | WASM checks quote minimum or explicit fee and private-primary maximum fee. The SDK also caps both atomic-swap legs and each FastSwap party's burn. `crates/wallet_wasm/src/lib.rs:43-56,129-146,396,428,446`, `crates/wallet_wasm/src/b23_signing.rs:55,90,380,513,559`, `crates/wallet_wasm/src/nft_signing.rs:1020-1047`, `crates/rpc_sdk/src/atomic_swap_wallet.rs:19-27`, `crates/rpc_sdk/src/fastswap_signing.rs:164-171` |
| Deposits and owned orders | SDK FastLane and owned deposits, v2/v3 orders and direct WASM v2 transfer/unwrap apply limits. Web deposit sets one atom locally. `crates/rpc_sdk/src/fastswap_signing.rs:30-42,72-84`, `crates/rpc_sdk/src/wallet_sdk.rs:1438,1495,1562,1624`, `crates/wallet_wasm/src/lib.rs:456-473,590,640,706-736`, `wallet-web/src/lib/tx-builder.js:758-782` |
| Option D | Dedicated appointment, transfer, payment, asset, offer, deposit/cosign and FastPay wrappers call the cap. The generic `root_wallet_sign_everyday_tx` passes unsigned JSON to family dispatch. The direct account and order branches have no equivalent blanket cap. Deposit delegates to the capped SDK. `crates/wallet_wasm/src/root_account_signing.rs:200,237,280,323,366,408,441-459,488,535,577,632`, `crates/rpc_sdk/src/root_accounts.rs:510-635` |

**Quote binding by entry point**

1. **Transfer and payment.** Web checks intent before review, discards stale responses by review version and reuses the snapshot. Send confirmation has a three-second spacing check. Popup confirmation rechecks destination and amount against the retained review. Both require `sender_meets_reserve_after_transfer === true`. The transfer WASM intent rejects unknown fields and binds `from` to the derived address. Explicit fields do not require a quote. The SDK request path also checks requested sequence and refuses memo fields. CLI checks the response ID (`wallet-web/src/components/Send.jsx:359-387,426-443`, `wallet-extension/popup/popup.js:391-442`, `wallet-extension/lib/reviewed-signing.js:98-109`, `crates/wallet_wasm/src/lib.rs:59-73,365-453`, `crates/rpc_sdk/src/wallet_sdk.rs:227-282`, `crates/rpc_sdk/src/main.rs:1500-1523`).
2. **Publication and memos.** Public-key publication reviews a one-atom self-transfer and requires an accepted receipt. Memo payments encode type, format and data as UTF-8 hex, with byte limits of 64, 64 and 256. The combined 512-byte check cannot fire after these limits. Payment fields use the normalized quote sequence (`wallet-web/src/components/WalletHome.jsx:241-242`, `wallet-web/src/lib/tx-builder.js:30-35,104-134,701-709,815-825`, `wallet-extension/lib/reviewed-signing.js:102-108`).
3. **Asset, escrow and offer screens.** Compare exact source and present operation. Sort object keys and compare selected unsigned integer fields in canonical decimal form. Serialize reviewed fields and use the fields exports. Escrow checks an explicit template sequence when supplied. These builders refuse explicit false reserve flags. Issued Send uses the original reviewed quote (`wallet-extension/lib/reviewed-signing.js:4-53,110-124`, `wallet-web/src/components/Send.jsx:346-358,415-425`, `wallet-web/src/lib/tx-builder.js:827-843,857-885`).
4. **#665 asset and escrow exports.** `wallet_sign_asset_transaction` and `wallet_sign_escrow_transaction` require `(backup_json, quote_json, request_json)`. Validate response kind, request method and ID, caller and wallet source, backup chain, optional sequence and typed equality of requested and quoted operations. Recursive duplicate-key refusal covers request, nested `operation_json`, quote and explicit fields. Round-trip checks reject lost fields while allowing recognized omitted defaults. The fields path restricts top-level keys. These checks do not retrofit independent requests into native SDK/CLI quote-only calls (`crates/wallet_wasm/src/lib.rs:476-544`, `crates/wallet_wasm/src/b23_signing.rs:97-200,262-367,369-563`, `crates/rpc_sdk/src/wallet_sdk.rs:464-516,594-646`, `crates/rpc_sdk/src/main.rs:1558-1593`).
5. **Offer quote API.** The third argument is required. Compare JSON values and types, allowing omitted `offer_create.expiration_height` to mean integer zero. Reject fields lost by typed encoding. The browser fields path checks the serialized signed operation before returning the envelope. Submit uses `signed_offer_transaction_json` (`crates/rpc_sdk/src/wallet_sdk.rs:869-887,1094-1124,1166-1219,1272-1349`, `crates/wallet_wasm/src/lib.rs:549-580`, `crates/wallet_wasm/src/b23_signing.rs:23-95`, `wallet-web/src/lib/rpc-client.js:754-757`).
6. **Adjacent money flows.** Private-primary review compares route, direction, quote, output mode, policy, expiry, NAV epoch, input, fee ceiling and output minimum. Withdrawal burn and NAV actions require acceptance. Ethereum receipt checking binds hash, block presence and status `0x1`. Bridge completion requires `accepted` and `ACCEPTED` (`wallet-extension/lib/reviewed-signing.js:125-133,183-191`, `wallet-web/src/lib/pftl-private-primary.js:158-169`, `wallet-web/src/components/BridgeWithdraw.jsx:198-211`, `wallet-web/src/components/NavcoinPrimaryMarket.jsx:281-283`, `wallet-web/src/lib/navswap-actions.js:669,724`, `wallet-web/src/lib/evm.js:459-475`, `wallet-web/src/lib/bridge-relay.js:7-9,119-125`).

**Submission.** Web transfer and payment v2 require finality RPCs. Asset and escrow prefer finality with plain method fallback when unavailable. Offer uses plain submit. Web accepts only an ID-matching inline or hot receipt, otherwise polling at two-second intervals against a 30-second deadline checked before each iteration. An in-flight call can outlast it. Timeout returns `accepted: null`. A certificate, round flag or confirmation field alone cannot produce success. Popup plain transfer polls up to 15 times at two-second intervals. Both require `accepted === true`, matching local ID and code `accepted` for an account success (`wallet-web/src/lib/tx-builder.js:88-102,179-199,662-677,815-836,857-885,1567-1582`, `wallet-extension/popup/popup.js:447-475`, `wallet-extension/lib/reviewed-signing.js:177-192`).

### 5.2 FastPay committee and recovery

- **Recipient and order review (#542).** Self-send uses the local key. A different account requires a published 3,904-hex key whose R3 address matches. Direct even-length hex of at least 128 digits bypasses account lookup. Deposit review binds network, source, both owner keys, amount and fee. Order review checks domain, recovery capability identity, fee, destination and amount. Transfer also restricts output count, asset and change owner (`wallet-web/src/lib/fastpay.js:5-64`, `wallet-extension/lib/reviewed-signing.js:134-173`, `wallet-web/src/components/Send.jsx:208-215,255-264,292-317,393-411`).
- **Committee (#649).** `fastPayValidatorContext` requires 4–128 distinct validators, exact advertised count and quorum `floor(2n/3)+1`. Six need five. Reject empty or untrimmed IDs, malformed hex and duplicate IDs or case-normalized keys. When a domain is present, require a 96-lowercase-hex registry ID. Apply verification rechecks map size and quorum, counts distinct valid signatures and compares domain, epoch, lock and certificate digest plus agreement on order and terminal-state digests. The registry format check does not bind the RPC roster to a trusted registry (`wallet-web/src/lib/tx-builder.js:37-51,249-306,347-389`, `wallet-web/src/lib/tx-builder.test.js:2132-2344`, `crates/rpc_sdk/src/response_validation_tests.rs:1263`).
- **Option D orders (#622).** Deposit signing and root cosigning are separate. For ordinary v3 transfer and unwrap a missing owner epoch is populated. Cancellation can use a later signer epoch than the original lock. The dispatcher calculates an empty lock ID and checks the resulting lock and epoch. Host tests cover deposit, transfer, unwrap and cancellation (`crates/wallet_wasm/src/root_account_signing.rs:479-673,1185,1270,1339`, `crates/rpc_sdk/src/root_accounts.rs:582-649,733-774`).
- **Recovery (#604, `1699e9b97`, #691).** Web checks committee and status heights before choosing legacy reveal/decision tags 6/7 or compact 9/10 at the next-height activation. Conflicting sides of the activation boundary leave recovery pending. Root-profile caps change from 7 validators/16 inputs to 25/64 at compact activation, separately from the JS roster bounds. Cancellation can seek a later attesting committee. Already confirmed/cancelled status returns without a new filing (`crates/types/src/core_chain.rs:421-428`, `wallet-web/src/lib/tx-builder.js:419-499,579-615`).
- **Filing versus confirmation.** The SDK validates committee and domain, lowercases collected signature text, sorts responses and selects a distinct verifying quorum for a reveal or cancellation. Confirmation of an already revealed order accepts a root-profile decision without cancel attestations. Both WASM encoders default to legacy when the compact argument is omitted. Web checks the operation form, local filing ID and specific receipt code (`crates/rpc_sdk/src/fastpay_filing.rs:12-106,123-215,225-245`, `crates/wallet_wasm/src/lib.rs:784-845`, `wallet-web/src/lib/tx-builder.js:502-555,603-653`, `wallet-extension/lib/reviewed-signing.js:183-191`).
- **Evidence.** Host tests exercise both encoders. JS tests cover rotation, rejection, boundary disagreement and missing wrappers. The packaged test checks export presence and legacy/compact confirmation serialization with synthetic data. It supplies no ledger proof (`crates/wallet_wasm/src/lib.rs:1904-2033`, `wallet-web/src/lib/tx-builder.test.js:1396-1628`, `wallet-web/src/lib/wasm-fastpay-recovery.test.js:6-41`).

### 5.3 Orchard client checks

**Delivery (#660 / #682).** The native transfer's optional `orchard_deposit_binding` and an Asset-Orchard burn's `orchard_delivery` are different fields. Ordinary SDK transfers leave the former absent. Status reports the root delivery hash, effective deposit-binding activation and current activation state. The SDK validates the status fields (`crates/types/src/transactions_mempool_receipts.rs:17-44`, `crates/rpc_sdk/src/wallet_sdk.rs:377`, `crates/types/src/core_chain.rs:535-546,1164-1182`, `crates/node/src/lifecycle_queries.rs:1882-1888`, `crates/rpc_sdk/src/response_validation.rs:32-50`).

1. Resolve the **next** height from supplied status, readiness, preflight and explicit inputs. Reject inconsistent activation heights, flags or block context. A root delivery hash requires binding independently of height. Browser computation supports SHA3-384 and refuses SHA-384. With no specified deposit-binding state the merge returns inactive for next height (`wallet-web/src/lib/shielded-navswap.js:1105-1264,1266-1356`).
2. Before activation omit delivery and reject a supplied digest. When active, compute `H("postfiat.account.orchard.delivery.v1", JSON([pool_id,asset_id,amount,output_commitment,encrypted_output,opening]))` locally before signing. Require pool `asset-orchard-v1`, normalized 96-hex asset, positive safe-integer atoms, lowercase 64-hex commitment and lowercase even hex ciphertext beginning with `PFAOENC1` bytes. Opening is null or the ordered five-field object in step 3. Reject disagreement with preflight or signed burn on payload construction (`wallet-web/src/lib/shielded-navswap.js:5-7,1006-1103,1367-1505,1601-1638`).
3. The separate **ingress** activation setting governs disclosure. When configured, require `g_d`, `pk_d`, `rho`, `psi` and `rcm` as 64 lowercase hex digits each. Reject reused seed or recipient pair against available history. The local prover also remembers pairs per instance. The shielded-material guard permits matching ingress containers and top-level preflight openings on their respective routes. The custody guard remains active (`wallet-web/src/lib/shielded-navswap.js:171-198,240-273,921-957,1512-1607`, `wallet-web/src/lib/swap-server.js:26-34`).
4. With no root hash, the proxy distinguishes an explicitly null activation height from an omitted field. It refuses the latter to avoid building an unbound burn against mixed-version status. Tests compare the activation boundary with a Rust digest (`wallet-proxy/navswap-shielded.js:1335-1398`, `wallet-proxy/test_navswap_adapter.js:4790-4802,4993-5028`). The proxy checks preflight shape and digest and compares the submitted burn with delivery data. The browser helper test exercises preflight through real WASM and rejects tampering. This evidence covers helper integration, without establishing a live screen-to-ledger transfer (`wallet-proxy/navswap-config-bridge.js:1140-1156,1194-1202`, `wallet-proxy/navswap-shielded.js:1424,1613-1620,1666-1684,1783`, `wallet-proxy/private-actions.js:79-80,258-296`, `wallet-web/src/lib/shielded-navswap.test.js:1268`).

**Circuit selection (#482, #497, #519).** Swap/private egress switch from v4/v2 to v5/v3 when `block_height + 1` reaches sound-circuit activation. Readiness needs chain context and consistent prover generation and IDs. Capabilities supply missing chain status when neither caller nor prover provides it. Standalone verifiers prefer explicit IDs, derive from cutover context when available and skip ID comparison without either. CLI `shield_batch_swap --swap-file` validates bounded local input with a batch file and requires block height for Asset-Orchard format (`wallet-web/src/lib/shielded-navswap.js:9-12,469-507,715-770,835-916,1924-1945,2022-2058`, `crates/rpc_sdk/src/protocol_requests.rs:1336`, `crates/rpc_sdk/src/main.rs:689-706,1431-1455,4589`).

## 6. Browser and service boundaries

**Web.** The production build injects a CSP meta element. Preview sends the policy as a header. The Vite development server omits it. The policy permits same-origin scripts with WASM evaluation and restricts connections to self, WSS and named loopback endpoints. These controls leave the serving origin trusted (`wallet-web/vite.config.js:9-23,69-81`). RPC calls can make up to three attempts, so timeout alone cannot establish whether a submission was processed (`wallet-web/src/lib/rpc-client.js:495-559`).

The custody guard checks names and registered seed/backup content, including nested JSON. Its limits are depth 64 and 1,048,576 string units for JSON inspection. Registration follows unlock and is cleared on lock (`wallet-web/src/lib/custody-boundary.js:6-7,125`, `wallet-web/src/lib/vault.js:137-156`). In addition to RPC, the guarded HTTP paths include `wallet-web/src/lib/swap-server.js:33`, `wallet-web/src/lib/bridge-relay.js:183`, `wallet-web/src/lib/pnok-fix.js:38`, `wallet-web/src/lib/navcoin-export-relay.js:120` and `wallet-web/src/lib/navcoin-return-relay.js:100`. This is a check at specific call sites.

**Extension.** The popup initializes the bundled module with `initSync`. Its CSP allows self and WASM evaluation and disables objects. The worker rejects foreign sender IDs and unknown messages. The popup ignores the returned lock state for access and clears its own secret references independently. Settings default to an unencrypted loopback WebSocket endpoint. Endpoint changes refresh height (`wallet-extension/popup/popup.js:33-104,562-586`, `wallet-extension/lib/keystore.js:108-111`, R18–R19).

**Adjacent changes affecting wallet clients**

| Change | Observable boundary |
| --- | --- |
| #622 | The pfUSDC withdrawal address pattern accepts 40 or 64 lowercase hex digits after `pf`. The x402 adapter stops when apply quorum becomes unreachable and rejects insufficient distinct authenticated acknowledgements. `wallet-proxy/pfusdc-withdrawal-jobs.js:9`, `tools/x402-facilitator/chain-adapter.js:731-765` |
| #665 | The production Caddy configuration denies framing, disables camera/microphone/geolocation and returns 403 for the local-session path. Local session checks reject proxy headers and require a permitted authority. Forwarded host and client IP handling depend on trusted proxy peers. `wallet-caddy/Caddyfile.production:18-20,35`, `wallet-proxy/server.js:117-145,281-306,1630-1648`, `wallet-proxy/navswap-persistence-http.js:1421-1425` |
| #665 | Native session admission and fence-status budgets use resolved sources. Mutation counters prune expired entries and refuse capacity pressure without evicting live windows. WebSocket heartbeat sweeps and bounded shutdown handle stale clients. `wallet-proxy/native-session.js:384-416`, `wallet-proxy/server.js:792-866,1728-1785,1854-1868,2418`, `wallet-proxy/test_wave2_security_hardening.js:97,183,250,319,383,435,499` |

## 7. Exact amounts and transport

The largest native `u64` amount is 18,446,744,073,709.551615 PFT. The 100-billion-PFT target is 100,000,000,000,000,000 atoms. Plain JS numbers cease to represent every atom after 9,007,199,254.740991 PFT (`crates/types/src/core_chain.rs:11-12`, `wallet-web/src/lib/tx-builder.test.js:2692`).

**Text → atoms.** Native entry trims surrounding whitespace and accepts unsigned decimal digits, optionally with a nonempty fraction, or a leading point followed by digits. Right-pad the fraction to six places, combine as an integer and enforce `u64`. The Send helpers return `0n` on failure and Send requires a positive amount. Issued Send constructs `{operation:"issued_payment", from, to, issuer, asset_id, amount}` and reviews the operation's recipient and precision-scaled amount. Missing precision blocks signing and leaves balances labeled in atoms (`wallet-extension/lib/units.js:144-159`, `wallet-web/src/lib/utils.js:52-87`, `wallet-web/src/components/Send.jsx:346-368,573-584,745-758`).

| Input | Outcome |
| --- | --- |
| `01.000001` PFT | 1,000,001 atoms |
| `.5` PFT | 500,000 atoms |
| `1.2345675`, `0.0000005`, `1.0000000` | Refused, including excess trailing zero |
| `1.`, `-1`, `1e3`, `1,000` | Refused without silently rewriting input |
| `9007199254.740993` PFT | 9,007,199,254,740,993 atoms, exact |
| `18446744073709.551616` PFT | Refused, one atom beyond `MAX_U64` |
| `1.23` at precision 2 | 123 atoms. The browser scenario checks the reviewed and signed values and quote count (`wallet-web/src/lib/public-route-smoke.e2e.js:455-488`). |

**Display and history.** Activity formats issued amounts with the applicable precision. A positive safe block height yields “Indexed” for a nonfailed history row because there is no local signed envelope to compare. Home skips invalid precision in valuations. NAV list and detail use asset precision for balances (`wallet-web/src/components/Activity.jsx:57-62,126-127`, `wallet-web/src/components/WalletHome.jsx:482-491,547-563`, `wallet-web/src/components/NavList.jsx:98-122,164,174`, `wallet-web/src/components/NavDetail.jsx:135,145,153`).

**Bridge and NAV.** The USDC parser uses six decimals and a uint256 bound. NAV primary entry refuses a leading point or redundant leading zero. Private NAV defaults to a maximum of 1,000,000 atoms and checks both quote ID and idempotency key on signing, submission and polling (`wallet-web/src/lib/evm.js:541-548`, `wallet-web/src/components/Bridge.jsx:154,395`, `wallet-web/src/components/BridgeWithdraw.jsx:52,197-211,229`, `wallet-web/src/lib/navcoin-primary-route.js:10-16`, `wallet-web/src/lib/pftl-private-primary.js:157-191,234,258-269`, `wallet-web/src/lib/pftl-private-primary.test.js:175,188,198,219`, `wallet-web/src/lib/amount-input.test.js:90-122`).

**Transport.** For `9007199254740993`, plain `JSON.parse` returns `9007199254740992`. R22 returns the string `"9007199254740993"`, R23 writes the exact numeric token and R25 returns `9007199254740993n`. A JS number already rounded before entry cannot recover lost digits. The converter defines writable, enumerable and configurable own properties (`crates/wallet_wasm/src/lib.rs:162-227`, `wallet-web/src/lib/wasm-lossless.test.js:16-95,152-189`).

**Narrower limits.** Holder `trust_set` uses a positive safe-integer limit, `authorized: false`, `frozen: false` and `reserve_paid: 10`. Orchard ingress also requires positive safe integers and rejects integer prefixes followed by junk. FastPay recovery bounds its heights. Deposit checks the next sequence but computes `Number(capabilities.block_height) + 100` without the same local check. Order nonces use `Date.now() * 1000` plus the attempt index on legacy retries (`wallet-web/src/lib/tx-builder.js:137-162,225-245,758-782,971,1154,1325,1503`, `wallet-web/src/lib/shielded-navswap.js:1006-1031`).

## 8. Academic Conformance & Intentional Design Divergences

The standards address different layers. Their conformance questions are distinct from application authorization and backup portability. The trade-offs below explain what the current design buys and what remains exposed.

### 8.1 FIPS 204 — primitive versus authorization

The Final profile, context frame, randomized signing and known answers are specified in §3.3. The wallet can authenticate the bytes it signed even when a caller supplied the wrong economic terms. Fee policy, request matching, network selection and receipt identity therefore need separate evidence (R11–R16, R26). Neither NIST's signature algorithm nor a successful self-check establishes informed review. W5, W8 and W24 identify entry points with weaker caller guarantees. W29 tracks verification and artifact integrity.

**Secret lifetime.** The SDK wipes the parsed backup seed on drop and redacts debugging output. The decoded seed, canonical hex, JSON payload, hash and derived 32-byte signing seed use `Zeroizing`. Provider private vectors and signing key arrays also use wiping wrappers (`crates/rpc_sdk/src/protocol_requests.rs:2682-2698`, `crates/rpc_sdk/src/wallet_sdk.rs:1943-1975`, `crates/crypto_provider/src/signature.rs:298-310,616-654,727-746`). #665 moved v1 WASM seed and backup inputs to owned strings wrapped directly or by `parse_browser_backup`. Random bytes and their hex encoding are wrapped. Root and everyday backup structures wipe their secret fields, but several Option D exports still take borrowed strings. Neither JS strings, every temporary copy nor the browser's native KDF working memory has a demonstrated wipe guarantee (`crates/wallet_wasm/src/lib.rs:272-285,307-315,365-373,481,516,554,1133-1138,1229-1235`, `crates/rpc_sdk/src/root_accounts.rs:72-82,197-200`, `crates/wallet_wasm/src/root_account_signing.rs:150-186,192-205,441-449,554,702`).

### 8.2 RFC 9106 — password stretching

Both clients use the [RFC 9106 §4 second recommended profile](https://www.rfc-editor.org/rfc/rfc9106.html#section-4) for memory-constrained environments. A dedicated module worker schedules four lanes serially without shared memory. Node runs the same bundled `@noble/hashes` 2.4.0 implementation directly. Rebuild the MIT-licensed subset with `node wallet-web/scripts/bundle-vault-argon2.mjs` after `npm ci` in both `wallet-proxy` and `wallet-web`. The extension needs no install or remote scripts.

Both suites verify the [§5.3 known-answer test](https://www.rfc-editor.org/rfc/rfc9106.html#section-5.3) with 32 KiB, three passes, four lanes, password `01` × 32, salt `02` × 16, secret `03` × 8 and associated data `04` × 12. The expected 32-byte tag is `0d640df58d78766c08c037a34a8b53c9d01ef0452d75b65eb52520e96b01e659`. The small memory setting is confined to the primitive test. A separate independent libargon2 and AES-GCM fixture exercises the full 64 MiB profile and exact header.

The library clears its working matrix on normal completion. The worker and caller clear mutable password, key and plaintext buffers they own. JavaScript strings, engine copies and native buffers have no guaranteed erasure. Peak process memory and latency on low-end devices remain uncalibrated. Offline guessing remains possible, particularly for weak passwords and old exports.

### 8.3 BIP-32 — delegation without curve arithmetic

[Bitcoin BIP-32](https://bips.dev/32/) derives a non-hardened child public point by adding a tweak point to a parent point. The relation `(k + t)G = kG + tG` is essential. ML-DSA-65/87 and SLH-DSA expose no such elliptic-curve public-key operation. **BIP-32 CKDpub cannot be applied to these keys.** This does not rule out other post-quantum delegation schemes or a read-only list of public accounts. R2 is flat and has no chain code, extended keys, hardened child export or public derivation path.

For a post-quantum chain starting with independent root authority, §3.5 offers a different isolation property. Keep the slower hash-based root offline and provision a separate operational key. A desk holding only that everyday backup cannot derive the root from it. Root-authorized replacement changes the epoch for future use while retaining the address. This is stronger containment than sharing the same v1 master seed across desks. It depends on genuinely independent inputs, separate custody and on-chain state. The combined WASM keygen returns both secrets, and replacement cannot undo past signatures. The v1 screens still expose a master seed capable of deriving every index under it. They lack per-desk delegation and a watch-only account manifest (W30).

### 8.4 BIP-39 — what a recovery string describes

[BIP-39](https://bips.dev/39/) appends the first `ENT/32` SHA-256 checksum bits to 128–256 bits of entropy and maps 11-bit groups to words. The English parser in §3.4 enforces this check. The Rust path also normalizes both inputs. A checksum cannot identify the intended passphrase. The optional BIP-39 passphrase changes the seed. The local vault passphrase re-encrypts the same seed (§4).

The [BIP-39 shortcomings](https://bips.dev/39/#shortcomings) matter for algorithm upgrades. A bare phrase encodes neither chain nor derivation version. `WalletBackupFile` records the chain, transparent derivation domain, role and account index. It cannot reconstruct the preceding mnemonic derivation, passphrase or address index. That advantage applies to the SDK record only. A hex seed has neither checksum nor descriptor, and the encrypted exports retain different subsets of metadata. Encoding an existing v1 seed as new mnemonic entropy and feeding it through §3.4 would derive another key. There is no inverse recovery operation here. Preserve the original derivation information when restoring.

The fixed devnet strings keep existing vectors reproducible. Changing them silently would change recovered keys. They do not define a portable mainnet hierarchy. The English-only exports add an integration surface without account-screen generation, restore or complete multilingual interoperability coverage (W31).

## 9. Formal model and executable boundary

The Lean model distinguishes appointment and standalone revocation. It proves root authorization and consent for appointment, rejects everyday self-appointment, requires root authority for revocation and excludes revoked epochs from transaction authorization (`formal/lean/account-gov-v1/AccountGovV1/Types.lean:221-222`, `formal/lean/account-gov-v1/AccountGovV1/StateMachine.lean:108-145,180-205`, `formal/lean/account-gov-v1/AccountGovV1/Safety.lean:1126,1216,1231,1270`).

The corresponding Rust control enum exposes `Appoint` and `Replace`. The wire names are `appoint_everyday_key` and `replace_everyday_key`. The root CLI supports replacement. The browser appointment wrapper constructs the initial control only (`crates/rpc_sdk/src/root_accounts.rs:34-37,286-319`, `crates/types/src/transactions_mempool_receipts.rs:4194-4198,4353-4360`, `crates/rpc_sdk/src/bin/root_account.rs:1096-1102`, `crates/wallet_wasm/src/root_account_signing.rs:192-214`). The Lean revoke transition supplies no evidence of a standalone Rust `RevokeKey` transaction. These theorems do not prove browser custody, parsing, WASM correctness or refinement of Rust to the model.

## 10. Open items and findings

**CLOSED** means the original behavior is corrected on the named path. **PARTIAL** identifies the remaining boundary. Severity reflects the original finding for closed rows and the residual risk otherwise. High covers plausible direct loss or lockout, medium covers missing safeguards or evidence, and low covers narrower limits or documentation.

| ID | Severity | Status and change | Finding at this pin | Evidence |
| --- | --- | --- | --- | --- |
| W1 | High | CLOSED #542 `60a06cec3` | RPC height updates no longer choose the popup derivation domain. Legacy signing needs its own pin. | `wallet-extension/popup/popup.js:17-26,84-88,115-145,265-273` |
| W2 | High | CLOSED #542 `60a06cec3` | Extension import preserves supported counts and recovers files stripped of the count. | `wallet-extension/lib/keystore.js:15-20,77-84`, `wallet-extension/popup/popup.js:637-658` |
| W3 | High | CLOSED #542 `60a06cec3` | Popup verifies the derived address before replacing storage or displaying the unlocked identity. | `wallet-extension/popup/popup.js:55-63,265-305` |
| W4 | High | CLOSED #542 `60a06cec3` | Send uses exact asset precision and a tagged issued payment. | `wallet-web/src/components/Send.jsx:346-358,415-418`, `wallet-web/src/lib/public-route-smoke.e2e.js:455-469` |
| W5 | High | PARTIAL #542 `60a06cec3` | Original unbounded v1 account quote finding **CLOSED** for browser, SDK and CLI defaults. Explicit overrides exist. Generic Option D account/order dispatch lacks a uniform ceiling. The export inventory only selects `wallet_sign_` names. | `crates/rpc_sdk/src/wallet_sdk.rs:6-28`, `crates/rpc_sdk/src/main.rs:1482-1496`, `crates/wallet_wasm/src/root_account_signing.rs:441-459`, `crates/rpc_sdk/src/root_accounts.rs:554-610`, `wallet-web/src/lib/wasm-lossless.test.js:272-287` |
| W6 | Medium | CLOSED #466 `5b7640b34` | RPC conversion preserves 64-bit integers. | `crates/wallet_wasm/src/lib.rs:162-183,1099-1127` |
| W7 | Medium | CLOSED #542 `60a06cec3` | English word list, checksum and both NFKD inputs enforced in Rust. | `crates/wallet_wasm/src/unified_kdf.rs:189-218`, `wallet-web/src/lib/wasm-lossless.test.js:205-212,234-242` |
| W8 | Medium | PARTIAL #542 `60a06cec3` | Reviewed browser paths **CLOSED**. Direct legacy transfer signing compares chain ID but only validates genesis syntax and nonzero version. Raw Option D transfer takes its network from the quote. | `wallet-extension/lib/reviewed-signing.js:73-84,95-104`, `crates/rpc_sdk/src/wallet_sdk.rs:79-116,379`, `crates/types/src/transactions_mempool_receipts.rs:41-45`, `crates/wallet_wasm/src/root_account_signing.rs:219-262` |
| W9 | Medium | PARTIAL | Both clients authenticate a common v2 header. Outer file wrappers remain distinct and extension imports omit the optional genesis pin. | §4 |
| W10 | Medium | PARTIAL #515 `45d575c75` / #665 `cacc851c4` | V1 input-buffer finding **CLOSED**. JS strings, native KDF memory and borrowed Option D inputs remain outside the wipe guarantee. | `crates/wallet_wasm/src/lib.rs:370,1133-1138,1229-1235`, `crates/wallet_wasm/src/root_account_signing.rs:150-176,192-205`, §8.1 |
| W11 | Low | OPEN | Add Asset rejects trust limits above `MAX_SAFE`. | `wallet-web/src/lib/tx-builder.js:137-162`, `wallet-web/src/lib/tx-builder.test.js:2589` |
| W12 | Low | CLOSED #466 `5b7640b34` | Own data properties preserve `__proto__`. | `crates/wallet_wasm/src/lib.rs:193-226`, `wallet-web/src/lib/wasm-lossless.test.js:71` |
| W13 | Medium | PARTIAL #542 `60a06cec3` | Extension CI and web legacy/mismatch scenarios added. Root restoration has fixed addresses. §11 supplies manual v1 checks. No equivalent CI assertion located for the §3.2 values, full malformed-backup matrix, forced self-check failure, real Chrome worker, web minimum-length and mixed-case refusals or endpoint scheme refusal. | `.github/workflows/product-security-ci.yml:139-155`, `wallet-web/src/lib/public-route-smoke.e2e.js:490-525`, `crates/rpc_sdk/src/root_accounts.rs:973-1004`, §2.1 |
| W14 | Low | OPEN | Worker timeout clears its flag and address without locking a still-open popup. | `wallet-extension/background.js:25-32,67-72`, `wallet-extension/popup/popup.js:98-104,430-442` |
| W15 | Low | OPEN | No proof supplied here for exact decimal parsing, overflow refusal or formatting round-trip. | `wallet-extension/lib/units.js:144-159`, `wallet-web/src/lib/utils.js:41-87`, §9 |
| W16 | Medium | PARTIAL #542 `60a06cec3` / #682 `797bd1040` | Bridge and NAV parsing tests and strict ingress parsing narrow the audit gap. No general end-to-end integer guarantee across ancillary flows. Deposit expiry still uses unchecked Number addition. | `wallet-web/src/lib/amount-input.test.js:90-122`, `wallet-web/src/lib/shielded-navswap.js:1006-1031`, `wallet-web/src/lib/tx-builder.js:782` |
| W17 | Low | OPEN | Older designs still describe absent mnemonic code, old genesis/storage defaults or extension permissions and iteration counts. | `docs/specs/wallet-mnemonic-design.md:6-7`, `docs/specs/web-wallet.md:37,69,552`, `docs/specs/chrome-wallet.md:396,487`, R5–R8, R18 |
| W18 | Low | CLOSED #542 `60a06cec3` | Excess native digits are refused without rounding. | `wallet-extension/lib/units.js:144-159`, `wallet-web/src/lib/utils.js:74-87` |
| W19 | Low | CLOSED #542 `60a06cec3` | Plain extension submit remains. Confirmation requires strict success, code and local ID. | `wallet-extension/popup/popup.js:447-475`, `wallet-extension/lib/reviewed-signing.js:177-192` |
| W20 | Medium | CLOSED #542 `60a06cec3` | Web no longer synthesizes acceptance from finality flags. | `wallet-web/src/lib/tx-builder.js:88-102,179-199`, `wallet-web/src/lib/tx-builder.test.js:2944,2956` |
| W21 | High | CLOSED #542 `60a06cec3` | Popup and issued Send reuse the snapshot. Popup checks affirmative reserve. | `wallet-extension/popup/popup.js:396-408,437-442`, `wallet-web/src/components/Send.jsx:358,416`, `wallet-web/src/lib/tx-builder.test.js:2932` |
| W22 | High | CLOSED #542 `60a06cec3` | A prechecked box cannot skip popup preview. | `wallet-extension/popup/popup.js:176-196`, `wallet-extension/lib/popup-wallet.test.mjs:201` |
| W23 | High | CLOSED #542 `60a06cec3` | Remote FastPay key must reproduce the entered address. | `wallet-web/src/lib/fastpay.js:40-64`, `wallet-web/src/lib/fastpay.test.js:93` |
| W24 | Medium | PARTIAL #665 `cacc851c4` | WASM asset/escrow request binding **CLOSED**. Native SDK and CLI quote-only asset/escrow paths lack an independent request. NFT quote signing also lacks R26-style binding. | `crates/wallet_wasm/src/b23_signing.rs:369-563`, `crates/rpc_sdk/src/wallet_sdk.rs:475-516,605-646,735-776`, `crates/rpc_sdk/src/main.rs:1558-1610`, `crates/wallet_wasm/src/nft_signing.rs:1020-1039` |
| W25 | Low | CLOSED #542 `60a06cec3` | Web keeps literal input through validation. | `wallet-web/src/components/Send.jsx:584`, `wallet-web/src/lib/public-route-smoke.e2e.js:471-478` |
| W26 | Low | PARTIAL #542 `60a06cec3` | Popup balance/history errors **CLOSED**. Web asset fetch still clears on exception and can leave stale data for an unsuccessful response. | `wallet-extension/popup/popup.js:148-159,505-513`, `wallet-web/src/components/Send.jsx:158-170` |
| W27 | Low | PARTIAL #542 `60a06cec3` | Memo sequence normalization **CLOSED**. Combined 512-byte error remains unreachable under individual caps totaling 384. | `wallet-extension/lib/reviewed-signing.js:102-108`, `wallet-web/src/lib/wasm-lossless.test.js:299`, `wallet-web/src/lib/tx-builder.js:30-35,118-132` |
| W28 | High | PARTIAL | Both wallets use Argon2id, verified migration and an RFC 9106 §5.3 vector gate. Low-end device calibration and guaranteed memory erasure remain open. | `wallet-extension/lib/keystore.js`, §8.2, §13 |
| W29 | Medium | OPEN | Self-verification varies across exports. The packaged checks do not provide a runtime trust anchor for the web origin or full external KAT coverage. | `wallet-web/src/lib/wasm-loader.js:10-31`, `scripts/test-public-artifact-policy:85-86`, §3.3 |
| W30 | Medium | OPEN | Single-account screens, no delegated v1 sub-seed or watch-only manifest. Option D keygen returns both secrets. No standalone revoke operation identified in the Rust control path. | `wallet-web/src/lib/utils.js:152-156`, `wallet-extension/lib/reviewed-signing.js:196-206`, `crates/wallet_wasm/src/root_account_signing.rs:178-186`, §9 |
| W31 | Medium | PARTIAL | Checksummed recovery and hardened derivation are implemented. The account screens still lack mnemonic discovery and multilingual support. | §3.1, §3.4 |

## 11. Reproduction

From the pinned repository root, with dependencies available, these checks separate package behavior from host implementations. The workflow runs extension tests, web tests, a build and Chromium checks (`.github/workflows/product-security-ci.yml:144-155`). Running a host test does not rebuild the committed WASM.

```bash
git rev-parse HEAD
sha256sum wallet-web/src/wasm/postfiat_wallet_wasm_bg.wasm wallet-extension/wasm/postfiat_wallet_wasm_bg.wasm
scripts/test-public-artifact-policy
npm --prefix wallet-extension test
npm --prefix wallet-web test
npm --prefix wallet-web run test:public-browser
cargo test --locked -p postfiat-crypto-provider --features new-devnet-accounts --lib -- acvp_ slh_ cross_scheme wrong_length
cargo test --locked -p postfiat-wallet-wasm --lib
cargo test --locked -p postfiat-wallet-wasm --features new-devnet-accounts --lib -- option_d_ wasm_fastpay_recovery
cargo test --locked -p postfiat-rpc-sdk --features new-devnet-accounts --lib -- restore_profile_one_spec_vector everyday_wallet_binds
cargo test --locked -p postfiat-rpc-sdk --lib -- wallet_ offer_ v1_backup
cargo test --locked -p postfiat-rpc-sdk --bin postfiat-rpc-sdk -- cli_fee_override cli_shield_batch_swap_json_requires
```

The following Node 20 check reads the public examples in §3.2, reconstructs the derivation input independently and checks both binaries. It uses synthetic seeds and writes no backup files.

```bash
node --input-type=module <<'JS'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { createHash } from 'node:crypto'
const digest = (alg, data) => createHash(alg).update(data).digest('hex')
const spec = readFileSync('docs/specs/wallet-v1.md', 'utf8')
const rows = spec.split('\n').filter(line => /^\| `(?:11|00)` \| `postfiat-/.test(line))
assert.equal(rows.length, 3)
for (const dir of ['wallet-web/src/wasm', 'wallet-extension/wasm']) {
  const w = await import('./' + dir + '/postfiat_wallet_wasm.js')
  const bytes = readFileSync(dir + '/postfiat_wallet_wasm_bg.wasm')
  assert.equal(bytes.length, 6529763)
  assert.equal(digest('sha256', bytes), '0ce47642504af9075984a3871888645649873bbd36006e3b34a36b4c0906950a')
  w.initSync({ module: bytes })
  for (const row of rows) {
    const [, byte, network, expectedSeed, expectedHash, address] =
      row.replaceAll('`', '').split('|').map(s => s.trim())
    const [chain, i] = network.split(' / ')
    const seed = byte.repeat(32)
    const d = 'postfiat.wallet.seed.v1'
    const payload = JSON.stringify([d, 'ML-DSA-65', chain, Number(i), 'transparent-spend', seed])
    assert.equal(digest('sha3-384', d + '\0' + payload).slice(0, 64), expectedSeed)
    const v = w.wallet_keygen(chain, seed, Number(i))
    assert.equal(digest('sha256', Buffer.from(v.public_key_hex, 'hex')), expectedHash)
    assert.equal(v.address, address)
  }
  const v = w.wallet_keygen('fixture', '11'.repeat(32), 0)
  const fields = { chain_id: 'fixture', genesis_hash: '01'.repeat(48), protocol_version: 1,
    to: v.address, amount: 1, fee: 1, sequence: 1 }
  const sign = (backup, f = fields) => w.wallet_sign_transfer_fields(backup, JSON.stringify(f))
  assert.equal(sign(v.backup_json).unsigned.fee, 1)
  for (const [key, bad] of Object.entries({ schema: '', algorithm_id: 'ML-DSA-87', kdf: '',
    derivation_domain: '', chain_id: '', account_index: -1, key_role: '', master_seed_hex: 'FF'.repeat(32) })) {
    assert.throws(() => sign(JSON.stringify({ ...JSON.parse(v.backup_json), [key]: bad })))
  }
  assert.throws(() => sign('{'))
  assert.throws(() => sign(v.backup_json, { ...fields, sequence: 0 }))
  const domain = ['restore-vector', '01'.repeat(48), 1]
  const entropy = Buffer.from(Array.from({ length: 32 }, (_, i) => i)).toString('hex')
  const root = w.root_wallet_keygen(...domain, entropy, '22'.repeat(32))
  assert.equal(root.address, 'pfa16c83e4e57c2ea39e67992eff78323c42635f687eaf2746cd260970baa5415e')
  const tx = w.root_wallet_appoint_everyday(...domain, root.root_backup_json, root.everyday_backup_json, 128n)
  assert.equal(tx.algorithm_id, 'SLH-DSA-SHA2-256s')
  assert.equal(tx.signature_hex.length, 2 * 29792)
  console.log(dir, 'passed')
}
JS
```

## 12. Change index

| Revision | Where to inspect the shipped change |
| --- | --- |
| #542 `60a06cec3` | `wallet-extension/lib/reviewed-signing.js:55-206`, `crates/rpc_sdk/src/wallet_sdk.rs:6-28`, `crates/wallet_wasm/src/unified_kdf.rs:189-218`. See sections 3.4, 4, 5.1, 7 and W1–W27. |
| #616 `769ccea41` | Root and everyday keys, appointment and account signing, `crates/wallet_wasm/src/root_account_signing.rs:147-465`. |
| #622 `bc441e38a` | Option D deposit, FastPay, C1 and message signing, `crates/wallet_wasm/src/root_account_signing.rs:479-1109`. See §6 for adjacent client changes. |
| #649 `157d7d4a8` | Canonical BFT threshold and apply guard, `wallet-web/src/lib/tx-builder.js:37-51,249-306,347-389`. |
| #665 `cacc851c4` | Quote binding, duplicate refusal and owned input buffers, `crates/wallet_wasm/src/b23_signing.rs:171-200,369-563`, `crates/wallet_wasm/src/lib.rs:1229-1235`. See §6 for proxy and Caddy changes. |
| #666 `ca25d7d93` / #670 `779afd93f` | ML-KEM modulus check and packaged regression, `crates/types/src/pq_address.rs:14-23`, `wallet-web/src/lib/wasm-pq-address-fips203.test.js:27-60`. Separate fixture classification in `scripts/test-public-artifact-policy:122-124`. |
| #682 `797bd1040` | Delivery status and preflight through submission, `crates/node/src/lifecycle_queries.rs:1882-1888`, `wallet-web/src/lib/shielded-navswap.js:1367-1505,1601-1638`. |
| #691 `c845b0632` | Feature-enabled release, byte comparison, recovery test and extension ZIP size check, `scripts/build-wallet-wasm-release:18-36`, `wallet-proxy/test_gate8.js:76-82`. |

## 13. Recovery and vault migration

Restoring an address, unlocking local storage and authorizing a transaction
are separate operations. A correct password proves only that a ciphertext
can be opened with that input.

| Input | Result to check before use | Implementation |
| --- | --- | --- |
| Existing web vault | Check the address and signing chain against an independent record. | `wallet-web/src/App.jsx` · `handleUnlock` and `wallet-web/src/lib/vault.js` · `saveVault` |
| Existing extension vault | Recover the matching domain before persisting the verified replacement. | `wallet-extension/lib/keystore.js` · `KeyStore.reopen` and `upgradeVault` |
| English mnemonic and passphrase | Confirm the intended derivation version and index. A different passphrase can yield a valid but unintended account. | `crates/wallet_wasm/src/unified_kdf.rs` · `bip39_seed64_from_nfkd`, `hardened_signing_child` and `derive_unified_public_preview`. |
| Appointed everyday key | Check its current appointment, epoch and limits against authenticated chain state before review. | `crates/wallet_wasm/src/root_account_signing.rs` · `root_wallet_appoint_everyday` and `root_wallet_sign_everyday_tx`. An everyday key cannot recover its root. |

The historical v1 mnemonic labels remain in compatibility vectors. Record the KDF version with the recovery information. Expansion of a short input cannot provide additional independent entropy.

### Automatic upgrade on unlock

1. Authenticate the stored record or staged backup. Derive the address at its account index and find the matching domain. Stop on mismatch.
2. For v1, re-encrypt the recovered seed with the same password, including older short passwords. Reopen the in-memory v2 candidate and require exact seed equality before writing. A v2 unlock skips re-encryption.
3. Commit the replacement only after verification. Local web migration checks the prior ciphertext in the IndexedDB write transaction. The popup rechecks local storage before saving the blob and metadata together. Chrome storage has no atomic compare-and-swap. A failed authentication or candidate check leaves the previous record untouched. Keep an independent recovery copy.

For signing, compare the reviewed recipient, asset, amount, fee ceiling,
domain and sequence against the signing input. Test the packaged module
against independent signature vectors and verify the returned signature
over those bytes before broadcast. A self-check cannot detect user-interface
substitution before signing. `wallet-web/src/lib/vault.test.js` exercises
missing Web Crypto and auto-lock leases. Neither that coverage nor dropping
a JavaScript reference guarantees memory erasure.

## Appendix: Academic Literature & Standards

1. [RFC 9106: Argon2 Memory-Hard Function for Password Hashing and Key Derivation](https://datatracker.ietf.org/doc/html/rfc9106) — Alex Biryukov, Daniel Dinu, Dmitry Khovratovich, Simon Josefsson (2021).
2. [BIP-32: Hierarchical Deterministic Wallets](https://github.com/bitcoin/bips/blob/master/bip-0032.mediawiki) — Pieter Wuille (2012), [CKDpriv, hardened child](https://bips.dev/32/#private-parent-key--private-child-key).
3. [BIP-39: Mnemonic Code for Generating Deterministic Keys](https://github.com/bitcoin/bips/blob/master/bip-0039.mediawiki) — Marek Palatinus, Pavol Rusnak, Aaron Voisine, Sean Bowe (2013), [Generating the mnemonic, 256-bit row and seed derivation](https://bips.dev/39/#generating-the-mnemonic).
4. [FIPS 204: Module-Lattice-Based Digital Signature Standard (ML-DSA)](https://nvlpubs.nist.gov/nistpubs/FIPS/NIST.FIPS.204.pdf) — National Institute of Standards and Technology (NIST) (2024), Algorithms 1 and 6.

| Paper invariant | Post Fiat design | Code location | Honest gap |
| --- | --- | --- | --- |
| [1] Argon2id prices password guesses in memory and time | V2 uses the RFC 9106 second recommended profile and authenticates the header | `wallet-extension/lib/keystore.js`, `wallet-web/src/lib/vault.js`, §8.2 | Old exported files retain PBKDF2. Device calibration and guaranteed erasure remain open. |
| [2] Hardened secret children | Role-separated HKDF and child-only signing backup | `crates/wallet_wasm/src/unified_kdf.rs` · `hardened_signing_child` | No watch-only extended keys |
| [3] Entropy and checksum | Enforce 24 English words before PBKDF2 and checksum new exports | `bip39_seed64_from_nfkd`, `recovery_code`, `backup_checksum` | Historical raw imports have no checksum |
| [4] Key generation and seed custody | ML-DSA-65 and ML-DSA-87 use distinct secret domains and zeroizing inputs | `crates/wallet_wasm/src/root_account_signing.rs` · `option_d_inputs`, `crates/rpc_sdk/src/root_accounts.rs` | Input randomness and JavaScript erasure cannot be proven |
