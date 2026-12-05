# Wallet Specification v1 (web, extension, WASM)

**Status:** Describes the code as it is on `public/main`. No rule here is gated or planned. Where the code does not enforce something, the text says so.
**Version scope:** `postfiatl1v2` `public/main` commit `cd480946c`. That commit includes PR #391 (`6b45fa224`, exact integers), PR #441 (`371d45949`, CLI FastPay committee quorum), PR #466 (`5b7640b34`, lossless `parse_rpc_response` and `__proto__` safety), PR #482 (`3ce49ad0a`, Orchard ingress binding client gating), PR #497 (`e1bdf889e`, height-aware Orchard sound circuits), PR #515 (`45d575c75`, legacy ML-DSA-65 allowlist and `ZeroizeOnDrop` on `WalletBackupFile` and `MlDsa65KeyPair`), PR #519 (`d5aaa8317`, Orchard prover readiness and CLI `--swap-file` hardening), PR #523 (`cd8a47633`, request-bound offer quote signing and `signed_offer_transaction_json`), and PR #530 (`6f5704560`, loopback NAVCoin market view, outside this spec). The last commit changing wallet signing, RPC, or WASM behaviour is `cd8a47633` (PR #523, merged 2026-12-04). This document and `superstructure/wallet/component.toml` live on `superstructure/manifests`; every file, line, hash, and test below was checked against `public/main` at `cd480946c`.
**Component:** `wallet` (`superstructure/wallet/component.toml`)
**Code:** `wallet-web` (React web app, version 0.1.2), `wallet-extension` (Chrome MV3 extension, version 0.1.0), `crates/wallet_wasm` (Rust compiled to WebAssembly), `crates/rpc_sdk` (Rust library the WASM module wraps; `wallet_sdk.rs`, plus the backup type in `protocol_requests.rs` and Orchard client helpers in `protocol_requests.rs`, `response_validation.rs`, and `main.rs` where cited).
**Lean model:** none. The component declares `proof_not_applicable`. Section 9 says why and names one rule that could carry a proof.
**Live status:** not read. This spec was written from the source tree at `cd480946c`. No deployed wallet page, extension build, or server was inspected.
**Tests at `cd480946c`:** `cargo test -p postfiat-wallet-wasm` 16 passed. Focused `cargo test -p postfiat-rpc-sdk --lib` wallet/offer/backup suite 27 passed, plus `cli_shield_batch_swap_json_requires_and_enforces_sound_circuits_height` (`--bin postfiat-rpc-sdk`) 1 passed. `wallet-extension` `npm test` 11 passed. `wallet-web` `npm test` 310 of 311 passed in a checkout without `node_modules` (including 4 real-WASM tests in `wasm-lossless.test.js` and 7 real-WASM tests in `wasm-offer-quote.test.js`); the one failure is `vite-security.test.js`, which cannot import `vite` until `npm ci` has run.

## 1. What this component does

The wallet lets one person hold one PFTL account key in a browser and sign transactions with it. It has four parts:

1. **The WASM module** derives the key pair from a seed, builds the bytes that are signed, and signs them with ML-DSA-65. The web app and the extension ship the same binary (3,936,376 bytes; SHA-256 `a0de2240…26296a28`, pinned in `scripts/test-public-artifact-policy:85` and `:86`).
2. **The web app** is the full wallet: create, restore, lock, send PFT, send issued assets, and a set of market, shielded-swap, and bridge screens.
3. **The extension** is a smaller wallet in a browser popup: create, restore, lock, send PFT, history.
4. **The JavaScript around the module** stores the encrypted seed, talks to the server over a WebSocket, converts amounts, and decides what to ask the module to sign.

### 1.1 Limits of the guarantees, stated first

1. **The web app trusts the server that serves it.** The page, the JavaScript, and the WASM binary come from the wallet's own origin. Whoever controls that origin can serve code that reads the seed after the user unlocks. Nothing in the browser checks the served code against the pinned hash. The hash pin is a repository check only.
2. **The backup is a 64-character hex seed, not a word list.** Neither user interface creates or accepts a mnemonic. The WASM module exports a BIP-39 derivation that no screen calls (Section 3.4).
3. **The fee is whatever the server quotes.** The wallet signs `minimum_fee` from the quote with no upper bound (finding W5).
4. **Balances, history, and receipts are unverified server statements.** The wallet checks no block certificate, no state proof, and no receipt signature. A server can show a false balance or a false "accepted".
5. **At rest, the seed is only as strong as the passphrase.** The only rule on a new passphrase is a length of at least 10 characters. Unlock attempts are not limited.
6. **"Cleared from memory" has limits in both JavaScript and WASM.** JavaScript strings cannot be overwritten. Since PR #515 (`45d575c75`), Rust wipes `WalletBackupFile` and `MlDsa65KeyPair` on drop (`crates/rpc_sdk/src/protocol_requests.rs:2475`, `crates/crypto_provider/src/lib.rs:47`), but most WASM signing exports (`crates/wallet_wasm/src/lib.rs:342` to `:694`) still take `backup_json` as a borrowed `&str` and do not zeroize the UTF-8 copy allocated by `wasm-bindgen` in WASM linear memory (finding W10).
7. **The extension cannot sign for the current network.** Its chain id is hard-coded to `postfiat-wan-devnet`; the web app uses `postfiat-wan-devnet-2` (finding W1).
8. **The review screen shows what the user typed, not the atoms that are signed.** R11 and R15 bind the signature to the atom amount the wallet computed from the typed text. For PFT the two differ by at most half an atom (R21). For an issued asset whose precision is not 6 they differ by a power of ten, because the web app scales every asset by `10^6` (finding W4).
9. **No rule in this spec has a machine-checked proof.** Evidence is tests, and Section 2.1 lists the rules that have none.

### 1.2 Out of scope

- The WebSocket proxy and its allow-list (`wallet-proxy` component).
- FastPay orders, certificates, recovery, and the CLI committee quorum loader (`fastpay` component; PR #441 in `crates/rpc_sdk/src/main.rs`). Section 5.2 states only what the wallet checks of a FastPay apply acknowledgement.
- Asset-Orchard circuits, note cryptography, and validator-side pool rules (`orchard` component, `docs/specs/orchard-private-payments-v1.md`). Section 5.3 and R27 state only the wallet-side Orchard client hardening landed in PRs #482, #497, and #519.
- NAVCoin markets (including PR #530's loopback `?navcoin-market` view and `NavcoinForkChecks.jsx`), the Uniswap route, the vault bridge, MetaMask and Ethereum code, post-quantum private payments, FIX, NFT, identity, and credential builders. They live in `wallet-web` and `crates/wallet_wasm`, but this spec does not state their rules. Their number handling was not audited (open item W16).
- The other modules of `crates/rpc_sdk` (FastSwap, atomic swap, generic response validation).
- Validator-side checks of a signed transaction.

## 2. Rules

Symbols: an **atom** is the smallest unit of an amount, an unsigned 64-bit integer. `1 PFT = 10^6 atoms`. `MAX_SAFE = 2^53 − 1 = 9,007,199,254,740,991`. `MAX_U64 = 2^64 − 1 = 18,446,744,073,709,551,615`. `H(d, m)` is SHA3-384 of the bytes of `d`, one zero byte, then `m`. "Web" is `wallet-web`; "extension" is `wallet-extension`. Error text is quoted exactly as the code produces it.

| # | Rule | Where |
| --- | --- | --- |
| R1 | **A new seed is 32 random bytes.** `random_master_seed` fills 32 bytes from `getrandom` and returns 64 lowercase hex characters. | WASM |
| R2 | **The key pair is a function of seed, chain id, and account index.** `payload` is the JSON array `["postfiat.wallet.seed.v1", "ML-DSA-65", chain_id, account_index, "transparent-spend", seed_hex]`. The key seed is the first 32 bytes of `H("postfiat.wallet.seed.v1", payload)`. `derive_account_signing_key` pins backup v1 to `AllowedSchemes::ml_dsa_65_only()` and derives the ML-DSA-65 key pair from that seed. Both user interfaces pass account index 0. | WASM / SDK |
| R3 | **The address is a hash of the public key.** `"pf"` followed by the first 20 bytes of `H("postfiat.address.v1", public_key)` in lowercase hex: 42 characters. | WASM / SDK |
| R4 | **A backup object is refused unless every field is the expected one.** Schema `postfiat-wallet-backup-v1`, algorithm `ML-DSA-65` (checked against `AllowedSchemes::ml_dsa_65_only()`), KDF `sha3-384-domain-truncate32`, domain `postfiat.wallet.seed.v1`, key role `transparent-spend`, a valid chain id, and a seed of exactly 32 bytes in lowercase hex. Errors: `wallet backup uses unsupported schema …` and one message of the same form per field; `wallet master seed hex must decode to 32 bytes, got N`; `wallet backup master seed must be lowercase canonical hex`. | WASM / SDK |
| R5 | **The stored seed is encrypted with a key derived from the passphrase.** PBKDF2-HMAC-SHA-256, 310,000 iterations, 16 random salt bytes, giving an AES-256-GCM key; 12 random IV bytes. Salt and IV are fresh on every encryption. The plaintext is the 64-character hex seed. | JS, both |
| R6 | **A new passphrase has at least 10 characters.** Web: `Passphrase must be at least 10 characters` on create and restore, `New passphrase must be at least 10 characters` on change. Extension: `KeyStore.encrypt` throws `Passphrase must be at least 10 characters`. | JS, both |
| R7 | **The extension reads two iteration counts and no other.** A stored vault with no `iterations` field is decrypted with 100,000. A field of 100,000 or 310,000 is used as given. Any other value is refused with `Unsupported encrypted vault KDF parameters`. The web vault has no such field and always uses 310,000. | JS, extension |
| R8 | **Web unlock checks the derived address.** After decryption the web app derives the address for the current chain id. If it differs from the stored address, it tries each chain id in `LEGACY_CHAIN_IDS` (`postfiat-wan-devnet`). A legacy match rewrites the stored address to the current one and shows a notice. No match: `Address mismatch — corrupt vault`. A wrong passphrase gives `Incorrect passphrase`. The extension makes no such check (finding W3). | JS, web |
| R9 | **Secrets live in module variables and are dropped on lock.** Web: the seed and the backup JSON are module-scope variables in `vault.js`, set to `null` on lock, on the idle timer (default 15 minutes; 5, 15, 30 or 60 selectable) and on `beforeunload`. A running money operation holds a lease that suspends the idle timer; releasing the last lease starts a full new window. Extension: the backup JSON is a module-scope variable of the popup and is lost when the popup closes. The background service worker holds a lock flag and the address, never the seed or the backup. | JS, both |
| R10 | **The web app refuses to send its own secrets.** Before every RPC call, and before the request body of five companion-service clients (`swap-server.js`, `bridge-relay.js`, `pnok-fix.js`, `navcoin-export-relay.js`, `navcoin-return-relay.js`), `assertNoCustodyMaterial` walks the payload to depth 64, including JSON found inside strings. It throws `… contains forbidden custody material at <path> (<reason>)` if a key name matches a secret pattern (for example `master_seed_hex`, `backup_json`, `private_key`, `passphrase`, `mnemonic`) or if any string contains the unlocked seed or backup JSON. The extension has no such guard. | JS, web |
| R11 | **A transfer is signed only if the quote repeats the sender, recipient, and atom amount the wallet asked for.** The atom amount is the output of R21, not the typed text (limit 8). Checked twice. JavaScript (`assertTransferQuoteMatchesIntent`): the quote's `from`, `to`, and `amount` must equal the wallet's own values, with amounts compared as exact integers: `Transfer fee quote does not match the reviewed sender, recipient, and amount`. WASM (`wallet_sign_transfer`): the intent's `from` must be the wallet's own address and the quote's `from`, `to`, and `amount` must equal the intent's: `transfer quote does not match the reviewed sender, recipient, and amount`. The intent object accepts no other field (`#[serde(deny_unknown_fields)]`). | JS and WASM |
| R12 | **Every signature is bound to the wallet's chain id and to nonzero values.** The transaction's `chain_id` must equal the backup's: `transfer chain_id … does not match wallet backup chain_id …` (and the same form for payment, asset, escrow, NFT, and offer transactions). Amount (on transfer and payment), fee, and sequence must be nonzero: `wallet transfer amount must be nonzero`, `wallet transfer fee must be nonzero`, `wallet transfer sequence must be nonzero`. The sender or source is always the address derived from the key, never an unchecked supplied value. | WASM / SDK |
| R13 | **The wallet signs only a canonical lowercase destination.** A destination that is not `pf` plus 40 lowercase hex characters is refused with `wallet refuses to sign: <code>: <message>`. | WASM / SDK |
| R14 | **A signature is verified before it is returned.** After signing with `TX_SIGNATURE_CONTEXT` (`postfiat-l1-v2/tx/v1`), `sign_account_bytes` verifies the signature with the public key and refuses on failure: `wallet transfer signature verification failed` (and the matching form for payment v2, asset, escrow, NFT, and offer). | WASM / SDK |
| R15 | **An asset or escrow transaction is signed only if the quote repeats the wallet's address and the operation the wallet built.** The operation holds atoms scaled as in finding W4. JavaScript: `Asset fee quote source does not match the wallet address.` and `Asset fee quote operation does not match the reviewed action.` (escrow: `Escrow fee quote source does not match the wallet address.`, `Escrow fee quote sequence does not match the reviewed template.`, `Escrow fee quote operation does not match the reviewed template.`). The comparison sorts keys and writes the integer fields as decimal strings. WASM / SDK: `asset transaction source … does not match wallet address …` (escrow: `escrow transaction source …`). | JS and WASM |
| R16 | **The web app reports success only on an explicit accepted receipt.** A PFT transfer is submitted with `mempool_submit_signed_transfer_finality` (with a memo: `mempool_submit_signed_payment_v2_finality`). There is no fallback to the plain submit method. If the answer carries no receipt, the app polls `receipts` every 2 seconds for 30 seconds. Only `accepted === true` is shown as accepted. A timeout returns `{accepted: null, message: "timeout"}` and the screen says `Do not treat it as final.` | JS, web |
| R17 | **The RPC endpoint must be a WebSocket URL.** A URL that does not start with `ws://` or `wss://` is refused: `RPC endpoint must use ws:// or wss:// scheme` in `RpcClient` (both; plus `setUrl` in web), and `Endpoint must start with ws:// or wss://` in the extension's Settings save handler. | JS, both |
| R18 | **The extension asks for one permission and exposes nothing to web pages.** `permissions` is `["storage"]`. The manifest has no `host_permissions`, no `content_scripts`, and no `externally_connectable`. Extension pages run under `script-src 'self' 'wasm-unsafe-eval'; object-src 'none'`. The two WASM files are web-accessible to `chrome-extension://*/*` only. | manifest |
| R19 | **The extension's background worker answers only its own extension.** A message whose `sender.id` is not the extension's own id gets `{ok: false, error: "unauthorized sender"}`. The accepted types are `unlock` (needs a string `address`, else `missing address`), `lock`, `getState`, and `poke`. Any other type gets `unknown message type`. | JS, extension |
| R20 | **Recipient input.** Web: only `pf` plus 40 lowercase hex characters is accepted. Extension: the lowercase form or the exact checksummed form is accepted and the lowercase form is what is quoted and signed; a mixed-case address with a wrong checksum is refused with `address checksum does not match; use the all-lowercase form or the exact checksummed form`. | JS |
| R21 | **A typed PFT amount becomes atoms by decimal string arithmetic.** No floating point is used. Digits past the sixth decimal are rounded half up. Grouping separators are not accepted. Web `pftToAtoms` returns `0n` for input that is invalid, negative, or rounds to zero. Extension `parsePftToAtoms` does the same and also returns `0n` above `MAX_U64`. | JS, both |
| R22 | **An integer from the server keeps every digit.** `parseRpcJson` returns a JSON integer outside `±MAX_SAFE` as its exact decimal string. Integers within the range stay JavaScript numbers. Numbers with a fraction or exponent are left as floating point. | JS, both |
| R23 | **An integer to the server or to the module keeps every digit.** `stringifyRpcJson` writes a `BigInt` as an unquoted JSON integer. `normalizeQuoteForWasm` turns the 15 named integer fields of a quote from decimal strings into `BigInt` before the quote is passed to the module. | JS, both |
| R24 | **An amount must fit in 64 bits.** `parseExactUint64` accepts a `BigInt` in `[0, MAX_U64]`, a non-negative safe-integer number, or a decimal string with no sign and no leading zero that is at most `MAX_U64`. Everything else is `null`, and the callers refuse. | JS, both |
| R25 | **Every integer from the module keeps every digit, and keys are defined without mutating prototypes.** Every export that returns an object through `serde_value_to_js_lossless` — including `parse_rpc_response` since PR #466 — returns integers outside `±MAX_SAFE` as JavaScript `BigInt`, integers within `±MAX_SAFE` as numbers, and installs object properties with `Reflect::define_property` so a key named `__proto__` becomes an own data property instead of changing the prototype. | WASM |
| R26 | **An offer quote is signed only for the exact request the caller sent.** Since PR #523, `wallet_sign_offer_transaction_from_quote` signs nothing and returns `OFFER_QUOTE_REQUEST_REQUIRED` (`offer quote signing needs the request that produced it: …`). `wallet_sign_offer_transaction_for_request` and WASM `wallet_sign_offer_transaction(backup_json, quote_json, request_json)` (required third string argument; omitting it or passing `null`/`undefined` throws a JS `TypeError`) require the `offer_fee_quote` request and verify response `id`, `source`, optional `sequence`, and every field of `operation` in value and JSON type (`offer_operation_difference`). Only `offer_create.expiration_height` treats absence as integer `0`. Before signing, `offer_operation_not_preserved` re-serializes the typed operation and refuses any unknown field the signature would drop (`offer quote <path> is not the requested one: …`). Proxy parent pins on the request are validated and ignored in the operation comparison. The web app's `TxBuilder.sendOfferTransaction` signs its own `fields.operation` through `wallet_sign_offer_transaction_fields` (which refuses dropped fields with `offer signing cannot preserve the reviewed operation`) and submits under `signed_offer_transaction_json`. | WASM / SDK / JS |
| R27 | **Wallet Orchard client paths fail closed on activation height, circuit generation, prover readiness, and ingress seed reuse.** Since PRs #482, #497, and #519: `buildAssetOrchardIngressPayload` requires an explicit status source, refuses `{ok: false}` status envelopes and conflicting activation heights, refuses reusing a note seed or `(g_d, pk_d)` pair (`asset_orchard_ingress_reused_note_seed`), and requires a 5-field lowercase 64-hex `commitment_opening` once `orchard_ingress_binding_v1_activation_height` is set (which `SwapServer._request` exempts from `assertNoShieldedPrivateMaterial` on `/api/shielded-nav-swap/ingress` only, while keeping `assertNoCustodyMaterial`). `resolveAssetOrchardSoundCircuitsState` selects `v4`/`v2` before `asset_orchard_sound_circuits_v1_activation_height` (or when unset) and `v5`/`v3` once `block_height + 1 >= activation_height`. `normalizeLocalProverReadiness` marks the prover unready when chain status is absent (`status: "chain_status_unavailable"`), when `sound_circuits` is omitted under a governed activation height (`local prover omitted sound_circuits for a governed activation height`), or when prover generation or circuit IDs disagree with chain status (`Local prover generation disagrees with chain status`). `LocalAssetOrchardProverClient.readiness` fetches `/api/navswap/capabilities` when `chainStatus` is omitted, and `verifyAssetOrchardSwapActionJson` / `verifyAssetOrchardPrivateEgressJson` enforce the height-resolved `circuit_id`. In `crates/rpc_sdk`, `postfiat-rpc-sdk request --method shield_batch_swap --swap-file` reads the file locally via `read_shielded_swap_json_file` and validates its height-bound circuit generation before writing the request. | JS, web / SDK |

### 2.1 Rule-to-evidence table

Tests are named exactly. "None" means no test at `cd480946c` asserts the rule.

| Rule | Function | Named test |
| --- | --- | --- |
| R1 | `random_master_seed` (`crates/wallet_wasm/src/lib.rs:1031`) | none |
| R2 | `derive_wallet_seed`, `derive_account_signing_key`, `derive_wallet_key_pair` (`crates/rpc_sdk/src/wallet_sdk.rs:1544,1573,1589`) | `wallet_sdk_creates_identity_and_signs_quoted_transfer_without_key_file`, `r2_r5_r22_wallet_restores_v1_backup_and_round_trips_both_transfer_scheme_fields`, `v1_backup_pins_identity_and_signing_to_ml_dsa_65`. No test pins a known seed to a known address |
| R3 | `address_from_public_key` (`crates/crypto_provider/src/lib.rs:241`) | `wallet_sdk_creates_identity_and_signs_quoted_transfer_without_key_file` (asserts the `pf` prefix and that the checksummed form lowercases to the address) |
| R4 | `validate_wallet_backup_file` (`crates/rpc_sdk/src/wallet_sdk.rs:1493`) | `v1_backup_pins_identity_and_signing_to_ml_dsa_65` and `r2_r5_r22_wallet_restores_v1_backup_and_round_trips_both_transfer_scheme_fields` (test unsupported `algorithm_id` refusal). None found for schema, KDF, derivation domain, chain id, key role, or seed format refusals |
| R5 | web `encryptVault`, `decryptVault` (`wallet-web/src/lib/vault.js:243,273`); extension `KeyStore.encrypt`, `KeyStore.decrypt` (`wallet-extension/lib/keystore.js:24,55`) | extension: `extension creates only strengthened vaults and retains legacy read compatibility`. Web: `encryptVault rejects clearly when crypto.subtle is unavailable (insecure origin)`; no web test encrypts and decrypts |
| R6 | web `Onboard.handleSave` (`Onboard.jsx:97`), `App.handleChangePassphrase` (`App.jsx:429`); extension `validateNewPassphrase` (`keystore.js:9`) | extension: the test above. Web: `unlocked wallet can rotate its browser passphrase without changing custody identity` reads source text; it does not run it |
| R7 | `vaultIterations` (`wallet-extension/lib/keystore.js:15`) | `extension creates only strengthened vaults and retains legacy read compatibility` (accepts no field, refuses `iterations: 1`) |
| R8 | `App.handleUnlock` (`wallet-web/src/App.jsx:376`) | none that runs it |
| R9 | `clearSensitiveMemory`, `acquireAutoLockLease` (`wallet-web/src/lib/vault.js:137,184`); `wallet-extension/background.js` | web: `active money operation prevents idle auto-lock until its lease is released`, `money operation cancels an already scheduled idle timer and restarts a full window`. Extension: none |
| R10 | `assertNoCustodyMaterial` (`wallet-web/src/lib/custody-boundary.js:125`), called from `RpcClient.call` (`rpc-client.js:496`) and the five companion clients | `custody boundary rejects secret fields recursively and inside JSON strings`, `custody boundary rejects an active seed hidden under an innocuous key`, `RpcClient rejects registered custody material before opening a socket`, `SwapServer rejects active wallet seed material on every HTTP route` |
| R11 | `assertTransferQuoteMatchesIntent` (web `tx-builder.js:71`, extension `tx-builder.js:5`); `wallet_sign_transfer`, `BrowserTransferIntent::matches_quote` (`crates/wallet_wasm/src/lib.rs:53,342`) | web: `sendTransfer rejects an RPC quote that substitutes the reviewed intent`; `real WASM signing preserves exact 100B+ PFT BigInt amounts through quote parse and sign` exercises the real WASM happy path. Extension: `extension transfer signing rejects an RPC-selected recipient or amount`. The WASM refusal branch: none |
| R12 | `wallet_sign_transfer_from_fields`, `wallet_sign_payment_v2_from_fields` (`crates/rpc_sdk/src/wallet_sdk.rs:148,207`) | FastPay only: `wallet_refuses_to_sign_fastpay_order_for_foreign_chain`. Transfer chain id and the three nonzero refusals: none found |
| R13 | `wallet_require_canonical_destinations` (`crates/rpc_sdk/src/wallet_sdk.rs:53`) | `wallet_sdk_creates_identity_and_signs_quoted_transfer_without_key_file` (`response_validation_tests.rs:1456` to `:1479`: asserts `invalid_recipient_address` and `noncanonical_recipient_address` refusals) |
| R14 | `sign_account_bytes` (`crates/rpc_sdk/src/wallet_sdk.rs:1555`), called by `wallet_sign_transfer_from_fields` and the five sibling signers | `r2_r5_r22_wallet_restores_v1_backup_and_round_trips_both_transfer_scheme_fields`, `v1_backup_pins_identity_and_signing_to_ml_dsa_65` verify produced signatures under `TX_SIGNATURE_CONTEXT` and reject foreign context. The failing self-verification branch inside `sign_account_bytes` cannot be reached with a correct signer |
| R15 | `TxBuilder.signAssetTransaction`, `TxBuilder.sendEscrowTransaction`, `stableOperationJson` (`tx-builder.js:147,755,806`); `wallet_sign_asset_transaction_from_fields`, `wallet_sign_escrow_transaction_from_fields` (`wallet_sdk.rs:305,408`) | `sendAssetTransfer rejects source substitution before signing`, `sendAssetTransfer rejects operation substitution before signing`, `sendEscrowTransaction rejects operation substitution before signing`, `sendEscrowTransaction rejects sequence substitution before signing`, `browser_b23_asset_fields_and_payments_preserve_review_and_verify` |
| R16 | `TxBuilder.sendTransfer`, `TxBuilder.sendPaymentV2`, `TxBuilder.pollReceipt` (`tx-builder.js:518,696,1579`) | `sendTransfer without memos uses the existing v1 transfer path`, `sendTransfer returns inline finality receipt without polling`, `sendTransfer with any memo uses payment v2 signing and finality submit`, `publishPublicKey fails closed unless the final receipt has the explicit accepted code` |
| R17 | web `RpcClient` constructor and `setUrl` (`rpc-client.js:328,421`); extension `RpcClient` constructor (`wallet-extension/lib/rpc-client.js:6`) and Settings save handler (`popup.js:491`) | none that asserts the refusal |
| R18 | `wallet-extension/manifest.json` | none |
| R19 | `chrome.runtime.onMessage` listener (`wallet-extension/background.js:35`) | none |
| R20 | web `isValidAddress` (`wallet-web/src/lib/utils.js:5`); extension `parseAddress` (`wallet-extension/lib/address.js`) | extension: `published vectors: valid lowercase and checksummed addresses`, `published vectors: wrong checksums are a distinct error`, `popup validates recipients through the checksum parser and signs the canonical form`. Web: none (one test regex-matches source text only) |
| R21 | web `parsePftToAtomsBigInt`, `pftToAtoms` (`utils.js:56,116`); extension `parsePftToAtoms` (`units.js`) | `100B PFT supply formatting and conversions are exact above Number.MAX_SAFE_INTEGER`, `extension parses decimal PFT inputs into exact BigInt atoms` |
| R22 | `parseRpcJson` (web `rpc-client.js:103`, extension `units.js:89`) | `parseRpcJson preserves > MAX_SAFE_INTEGER 100B PFT integers without rounding`, `extension JSON and quote matching stay exact above Number.MAX_SAFE_INTEGER` |
| R23 | `stringifyRpcJson`, `normalizeQuoteForWasm` (web `rpc-client.js`, `tx-builder.js:45`; extension `units.js:217`) | the two tests of R22; `100B PFT account and FastPay operations stay exact above Number.MAX_SAFE_INTEGER`; `sendAssetTransfer handles BigInt amounts (small and 100B-scale) without JSON.stringify error` |
| R24 | `parseExactUint64` (web `tx-builder.js:27`, extension `units.js:203`) | `extension JSON and quote matching stay exact above Number.MAX_SAFE_INTEGER`; web: through the R23 tests |
| R25 | `serde_value_to_js_lossless`, `to_json_js_value`, `parse_rpc_response` (`crates/wallet_wasm/src/lib.rs:146,217,1017`) | `real WASM parse_rpc_response preserves >2^53 integers as exact BigInt without rounding`, `real WASM parse_rpc_response preserves error responses`, `real WASM parse_rpc_response defines __proto__ as an own data property without mutating prototype`, `real WASM signing preserves exact 100B+ PFT BigInt amounts through quote parse and sign` (`wallet-web/src/lib/wasm-lossless.test.js`, loading the shipped WASM binary) |
| R26 | `wallet_sign_offer_transaction_for_request`, `wallet_sign_offer_transaction_from_quote`, `validate_offer_quote_for_request`, `offer_operation_difference`, `offer_operation_not_preserved` (`crates/rpc_sdk/src/wallet_sdk.rs:814,877,959,978,995`); `wallet_sign_offer_transaction` (`crates/wallet_wasm/src/lib.rs:539`), `sign_offer_quote_for_browser`, `offer_envelope_for_browser` (`crates/wallet_wasm/src/b23_signing.rs:12,56`); `RpcClient.submitSignedOfferTransaction` (`wallet-web/src/lib/rpc-client.js:745`) | SDK (`response_validation_tests.rs`): `wallet_signs_no_offer_quote_without_a_request`, `wallet_refuses_to_sign_a_quote_that_dropped_the_requested_expiry`, `wallet_refuses_to_sign_a_quote_whose_operation_or_envelope_is_not_the_request`, `wallet_signs_no_offer_create_with_a_field_the_signed_operation_would_drop`, `wallet_signs_no_cancellation_with_a_field_the_signed_operation_would_drop`, `wallet_signs_a_requested_no_expiry_offer_from_a_node_quote`, `wallet_signs_a_cancellation_only_for_the_requested_offer`, `wallet_signs_an_offer_quote_for_a_request_with_proxy_parent_pins`, `offer_operation_difference_is_what_the_python_wallet_reports` (60 shared vectors in `docs/fixtures/wallets/offer-operation-difference-vectors-v1.json`). WASM host (`b23_signing_tests.rs`): `browser_offer_quote_signs_nothing_for_text_that_is_not_the_request`, `browser_offer_quote_signs_only_the_requested_operation`, `browser_offer_quote_signs_no_operation_with_a_field_the_wallet_would_drop`, `browser_offer_quote_envelope_passes_node_admission_and_execution`. Real WASM (`wasm-offer-quote.test.js`): `the TypeScript declaration requires the request argument`, `real WASM wallet_sign_offer_transaction signs nothing without the request`, `real WASM wallet_sign_offer_transaction signs no operation with a field the wallet would drop`, `real WASM wallet_sign_offer_transaction signs only the operation the request asked for`, `real WASM wallet_sign_offer_transaction signs a no-expiry offer only for a request that asks for it`, `real WASM wallet_sign_offer_transaction signs a cancellation only for the offer the request named`, `real WASM wallet_sign_offer_transaction takes a request with proxy parent pins`. Web RPC (`rpc-client.test.js`): `submitSignedOfferTransaction uses the RPC parameter name the node reads` |
| R27 | `buildAssetOrchardIngressPayload`, `orchardIngressBindingActivationHeightFromStatus`, `resolveAssetOrchardSoundCircuitsState`, `normalizeLocalProverReadiness`, `LocalAssetOrchardProverClient.readiness`, `verifyAssetOrchardSwapActionJson`, `verifyAssetOrchardPrivateEgressJson` (`wallet-web/src/lib/shielded-navswap.js:450,715,816,944,985,1359,1457`); `SwapServer._request` (`swap-server.js:26`); `read_shielded_swap_json_file` (`crates/rpc_sdk/src/protocol_requests.rs:1168`, `main.rs:645`) | `wallet-web/src/lib/shielded-navswap.test.js`: `Asset-Orchard ingress helpers gate commitment_opening on chain status and enforce seed freshness`, `sound-circuits height cutover selects pre-cutover circuits before H and sound v1 from H on`, `upgraded local prover readiness checks the configured authenticated gateway`, `missing or failed chain status leaves an upgraded prover unverified`, `upgraded local prover must report all circuit IDs without an error`, `prover mirror and RPC may differ by a block within the same generation`, `legacy local prover readiness obtains missing chain context from wallet capabilities`. `swap-server.test.js`: `SwapServer rejects shielded private material before endpoint submission`. `crates/rpc_sdk/src/main.rs`: `cli_shield_batch_swap_json_requires_and_enforces_sound_circuits_height` |

Where the tests are: web tests are in `wallet-web/src/lib/*.test.js` (`tx-builder`, `rpc-client`, `utils`, `vault`, `custody-boundary`, `wallet-current-process`, `wasm-lossless`, `wasm-offer-quote`, `shielded-navswap`, `swap-server`, and others). Extension tests are in `wallet-extension/lib/*.test.mjs`. Rust SDK wallet, backup, and offer tests are in `crates/rpc_sdk/src/response_validation_tests.rs`, with the CLI swap-file test in `crates/rpc_sdk/src/main.rs`. WASM host tests are in `crates/wallet_wasm/src/b23_signing_tests.rs` and `crates/wallet_wasm/src/w3_signing_tests.rs`.

Most `wallet-web` unit tests replace the WASM module with a stub; two test files (`wasm-lossless.test.js` and `wasm-offer-quote.test.js`, 11 tests in all) load and execute the real shipped WASM binary. The extension tests are still not run by any workflow in `.github/workflows` (open item W13).

## 3. Keys

### 3.1 From seed to address

```text
seed_hex   = 64 lowercase hex characters (32 bytes)                        R1
payload    = JSON ["postfiat.wallet.seed.v1","ML-DSA-65",chain_id,
                   account_index,"transparent-spend",seed_hex]
key_seed   = first 32 bytes of SHA3-384("postfiat.wallet.seed.v1" ‖ 0x00 ‖ payload)   R2
(pk, sk)   = ML-DSA-65 key generation from key_seed
address    = "pf" ‖ hex(first 20 bytes of SHA3-384("postfiat.address.v1" ‖ 0x00 ‖ pk))  R3
```

The public key is 1,952 bytes (3,904 hex characters). The private key never leaves the module: `wallet_keygen` returns the address, the public key, and the backup object as a JSON string. The backup object holds the seed and the six fields of R4, not the derived private key. The key pair is derived again on every signing call. Since PR #515 (`45d575c75`), `WalletBackupFile` and `MlDsa65KeyPair` both implement `ZeroizeOnDrop` and redact their secret fields in `Debug` output (tested by `v1_backup_debug_redacts_secret_fields`).

Because `chain_id` is inside the payload, one seed gives a different address on every chain id.

### 3.2 Worked example: one seed, two chain ids

Test seed `11` repeated 32 times, account index 0, derived with the `postfiat-rpc-sdk` binary at `cd480946c` (commands in Section 11):

| `chain_id` | Address |
| --- | --- |
| `postfiat-wan-devnet-2` | `pfaf69d1d173233432bf410b391b09043d9fc5936e` |
| `postfiat-wan-devnet` | `pf596ac926b2accc6984056df70595e15a43c46571` |

The checksummed display form of the first is `pfaf69D1D173233432Bf410b391B09043d9Fc5936E`. The web app derives the first address from this seed and the extension derives the second. That is the reason for R8's legacy path and for finding W1.

### 3.3 Create, restore, unlock

- **Create.** The user interface calls `random_master_seed`, then `wallet_keygen(chain_id, seed, 0)`, shows the 64-character seed, and requires a ticked "saved" box and a passphrase (R6) before it stores anything.
- **Restore from seed.** Input is trimmed. The web app lowercases it (`Onboard.jsx:18`); the extension does not (`popup.js:194`). It must match `^[0-9a-f]{64}$`.
- **Restore from an encrypted backup file.** The file is stored without being decrypted. The address in the file is shown on the lock screen and is checked for format only. In the web app a wrong address is caught at the first unlock by R8. In the extension it is not caught (finding W3).
- **Unlock.** Decrypt, derive, then R8 in the web app.

### 3.4 The mnemonic

**No screen in the web app or the extension creates, shows, or accepts a mnemonic.** The user's backup is the hex seed or the encrypted backup file.

The WASM module exports a BIP-39 path that the two user interfaces do not call: `wallet_bip39_derive_public_preview` and `wallet_bip39_derive_wallet_init`. What that code does:

1. `bip39_seed64_from_nfkd` (`crates/wallet_wasm/src/unified_kdf.rs:140`) accepts 12, 15, 18, 21, or 24 whitespace-separated words (`:145`), joins them with single spaces, lowercases them, and runs PBKDF2-HMAC-SHA-512 with 2,048 rounds and salt `"mnemonic"` plus the passphrase. The caller must NFKD-normalise both strings first. **It checks the word count only. It does not check the words against a word list and does not check the BIP-39 checksum** (finding W7).
2. `derive_ml_dsa_master_seed_from_bip39` (`unified_kdf.rs:201`) takes the first 32 bytes of `H("postfiat.wallet.bip39.master_seed.v1", JSON [seed64_hex, "postfiat-wan-devnet-2", "postfiat-controlled-testnet-v1", "m/44'/1'/0'/0/0", 0, 0])`. The chain id, profile, and path in this payload are constants. The `chain_id` argument of the export does not change the master seed.
3. The result is a 32-byte master seed that enters R2 like any other.

Evidence: `unified_bip39_kdf_matches_all_five_golden_vectors` and `unified_kdf_preview_init_npub_and_redaction_behave_safely` in `crates/wallet_wasm/src/w3_signing_tests.rs`. No function generates a mnemonic.

## 4. Storage at rest

| | Web | Extension |
| --- | --- | --- |
| Store | IndexedDB database `postfiat-wallet`, object store `vaults`, key `default` | `chrome.storage.local`, keys `wallet_encrypted` and `wallet_metadata` |
| Encrypted blob | `{salt, iv, ciphertext}`, base64 | `{salt, iv, ciphertext, iterations}`, base64 and a number |
| Stored in clear | address, public key, chain id, creation time | address, account index, chain id |
| Settings | object store `settings`: RPC endpoint, idle minutes, companion service URL | key `settings`: RPC endpoint, idle minutes |
| Backup file | `{vault, metadata, exported_at}` | `{blob, metadata}` |
| Remove wallet | deletes the vault record and the settings record | removes `wallet_encrypted`, `wallet_metadata`, `tx_history`, `settings` |

There is no fallback store: if IndexedDB fails, the web app has no vault. The two backup file formats are different and neither wallet reads the other's file (open item W9).

AES-GCM authenticates the ciphertext, so a wrong passphrase or a changed blob fails to decrypt. The address stored in clear is not authenticated by anything except R8.

The web app needs `crypto.subtle`, which browsers provide only on HTTPS, `localhost`, or `127.0.0.1`. On plain HTTP `encryptVault` throws `Encrypted vault requires a secure context. …` (`wallet-web/src/lib/vault.js:236`).

The production build injects a Content-Security-Policy meta tag (`wallet-web/vite.config.js:9`): `default-src 'self'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'; script-src 'self' 'wasm-unsafe-eval'; object-src 'none'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self' wss: ws://127.0.0.1:8080 ws://localhost:8080 http://127.0.0.1:8789 http://localhost:8789;`. The preview server sends the same value as a header. The development server sends none.

## 5. What the module does and what the JavaScript does

| Step | Done by | Notes |
| --- | --- | --- |
| Random seed | WASM | R1 |
| Key derivation, address | WASM | R2, R3 |
| Encrypting and storing the seed | JavaScript (Web Crypto) | R5. The module never sees the passphrase |
| Holding the unlocked seed and backup | JavaScript | R9. The backup JSON is passed into the module on every signing call |
| Recipient and amount parsing | JavaScript | R20, R21 |
| Fee quote | server, asked by JavaScript | `transfer_fee_quote`, `asset_fee_quote`, `escrow_fee_quote`, `offer_fee_quote` |
| Binding the quote to what was reviewed | JavaScript, then WASM / SDK | R11, R15, R26 |
| Building the unsigned transaction and its signing bytes | WASM | the same Rust types the validators use |
| Signing and self-verification | WASM | ML-DSA-65 with context `postfiat-l1-v2/tx/v1`; R12 to R14 |
| Submitting and reading the receipt | JavaScript | R16 (`signed_offer_transaction_json` for offers since PR #523) |

### 5.1 A PFT transfer, step by step (web)

1. The user types a recipient and a decimal amount. R20 and R21 turn them into an address and atoms.
2. JavaScript calls `transfer_fee_quote` with `from`, `to`, `amount`.
3. The screen shows the amount, the quoted fee, the balance after, the sequence, and whether the recipient account exists. The user confirms. Confirmations on the Send screen must be 3 seconds apart (`Send.jsx:367`): `Please wait 3 seconds between sign attempts`. No other screen has this limit.
4. JavaScript applies R11 to the reviewed quote. If the quote says `sender_meets_reserve_after_transfer` is false it stops with `Insufficient balance after transfer. …`.
5. JavaScript calls `wallet_sign_transfer(backup_json, quote_json, intent_json)`. The module applies R4, R11, R12, R13, signs, applies R14, and returns the signed transfer.
6. The signed transaction carries, from the quote and unchanged: `chain_id` (checked by R12), `genesis_hash` (not checked, finding W8), `protocol_version`, `to` and `amount` (checked by R11), `fee = minimum_fee` (not bounded, finding W5), `sequence`.
7. JavaScript submits and reads the receipt (R16).

With any non-empty memo field the path is `wallet_sign_payment_v2` instead. Each memo field is UTF-8 encoded to hex. The limits are 64 bytes for the type, 64 for the format, 256 for the data, and 512 in total (`tx-builder.js:57` to `:62`), checked before the quote is requested: `Memo Data must be 256 bytes or less` (and `Memo fields must be 512 bytes or less in total`).

The extension follows steps 1 to 5 with two differences: it submits with `mempool_submit_signed_transfer`, the plain method (`popup.js:368`), and it shows `Confirmed!` for any receipt whose `accepted` is truthy (`popup.js:389`).

### 5.2 Trusted from the server, and checked by the wallet

| Item | Trusted or checked |
| --- | --- |
| The page, JavaScript, and WASM binary (web) | **Trusted.** Limit 1 |
| Balance, sequence, asset list, history | **Trusted.** Displayed as received. A failed read is shown as an error, never as zero (`parseAccountResult`) |
| Recipient and amount in a transfer quote | **Checked** twice (R11) |
| Source address and operation in an asset or escrow quote | **Checked** (R15) |
| Operation in an offer quote | **Checked** on every quote-signing path since PR #523 (R26): WASM `wallet_sign_offer_transaction(backup_json, quote_json, request_json)`, Rust `wallet_sign_offer_transaction_for_request`, and CLI `--quote-request` all compare the quote against the caller's request and refuse any unknown field the typed operation would drop; `wallet_sign_offer_transaction_from_quote` signs nothing. On the web app's `TxBuilder.sendOfferTransaction` fields path (`tx-builder.js:856`), JavaScript passes the caller's own `fields.operation` (not `quote.operation`) to `wallet_sign_offer_transaction_fields`, and the module checks `source` and preserves all reviewed fields (`offer_envelope_for_browser`) |
| `chain_id` in a quote | **Checked** against the backup (R12) |
| `genesis_hash`, `protocol_version` in a quote | **Trusted** on the send paths. The web app holds a `GENESIS_HASH` constant (`utils.js:180`), but the transfer path does not compare against it (W8) |
| Fee in a quote | **Trusted**, shown on the Send review screen, no bound (W5) |
| Sequence in a quote | **Trusted** unless requested explicitly. The escrow path checks it against a reviewed template when given (R15); offer quote signing checks it against the request when given (R26) |
| The `sender_meets_reserve…` flags | **Trusted.** They only stop a send early |
| Receipt | **Trusted** (limit 4) |
| A FastPay v3 apply acknowledgement | Each acknowledgement's ML-DSA signature is **checked** in the module (`wallet_verify_fastpay_apply_ack`) and a quorum is required. The validator public keys and the quorum size come from the same server, so this check holds only against a fault that does not also control those answers |
| Local Orchard prover readiness and action circuit IDs | **Checked** against chain status from RPC or `/api/navswap/capabilities` (R27, Section 5.3). Chain status itself is trusted from the server |

### 5.3 Orchard client hardening (#482, #497, #519)

Consensus rules for Asset-Orchard live in `docs/specs/orchard-private-payments-v1.md`. On the wallet side (`wallet-web/src/lib/shielded-navswap.js`, `swap-server.js`, `rpc-client.js`, and `crates/rpc_sdk`), three pull requests landed since `ad33891d7`:

- **Ingress binding and seed freshness (#482).** `RpcClient.privateReadiness` (`rpc-client.js:575`) reads `private_readiness`. `buildAssetOrchardIngressPayload` (`shielded-navswap.js:985`) requires an explicit status source (`chainStatus`, `privateReadiness`, or `orchardIngressBindingActivationHeight`, rejecting `{ok: false}` envelopes and conflicting heights), refuses reusing a note seed or `(g_d, pk_d)` recipient pair across deposits (`asset_orchard_ingress_reused_note_seed`), and attaches a validated 5-field lowercase 64-hex `commitment_opening` (`g_d`, `pk_d`, `rho`, `psi`, `rcm`) once `orchard_ingress_binding_v1_activation_height` is set. `SwapServer._request` (`swap-server.js:26`) permits that 5-field opening past `assertNoShieldedPrivateMaterial` only on `/api/shielded-nav-swap/ingress` and still runs `assertNoCustodyMaterial`.
- **Height-bound circuit cutover (#497).** `resolveAssetOrchardSoundCircuitsState` (`shielded-navswap.js:450`) selects `asset_orchard.swap.pricing_bound.v4` and `asset_orchard.private_egress.v2` before `asset_orchard_sound_circuits_v1_activation_height` (or when unset) and `v5` / `v3` once `block_height + 1 >= activation_height`. `verifyAssetOrchardSwapActionJson` (`:1359`) and `verifyAssetOrchardPrivateEgressJson` (`:1457`) refuse actions whose `circuit_id` disagrees with that height-resolved generation.
- **Prover readiness and CLI `--swap-file` validation (#519).** `normalizeLocalProverReadiness` (`shielded-navswap.js:715`) requires chain status (`status: "chain_status_unavailable"` when absent), checks the prover's `sound_circuits` report against chain status (`resolveProverGeneration`, `:696`), and refuses an omitted `sound_circuits` report whenever an activation height is governed. `LocalAssetOrchardProverClient.readiness` (`:816`) fetches `/api/navswap/capabilities` (with the bearer token if configured) when `chainStatus` is omitted; `buildSwapAction` (`:835`) and `buildPrivateEgressAction` (`:872`) pass the cutover context into both action verification and embedded readiness normalization. In `crates/rpc_sdk`, `postfiat-rpc-sdk request --method shield_batch_swap --swap-file` (`main.rs:645`) reads the file locally via `read_shielded_swap_json_file` (`protocol_requests.rs:1168`) and validates its height-bound circuit generation before writing the path-based request.

## 6. The extension

**State on `public/main`, in one place.** The extension can create a wallet, show an address, and read a balance. It cannot send on `postfiat-wan-devnet-2` (W1). A backup it exports cannot be unlocked after it is imported again (W2). It shows an imported address without checking it against the key (W3). Its 11 tests pass and no workflow runs them (W13). Its lock flag gates nothing (W14). It should be treated as a prototype, not as a second supported wallet.

- **Permissions and origins.** R18. The popup's WebSocket to the RPC endpoint needs no host permission. No web page can message the extension, and the extension injects nothing into any page. There is no dApp connection or site approval flow, so there are no per-origin rules to state.
- **Background worker.** R19. It keeps `unlocked`, the address, and an idle timer. The timer clears only the flag and the address. The popup, on opening, always shows the locked view, so the flag gates nothing (open item W14).
- **Popup.** It holds the backup JSON only while it is open. Text from the server is written with `textContent`, except the history list (`popup.js:440`), which is built as HTML with every server value passed through `escapeHtml`.
- **Endpoint.** Default `ws://127.0.0.1:8080`; R17 on any change.

## 7. Number handling

### 7.1 Amounts are integer atoms

Every amount in a transaction is a `u64` count of atoms. `1 PFT = 1,000,000 atoms`. The largest amount a transaction can carry is `MAX_U64` atoms, which is 18,446,744,073,709.551615 PFT.

### 7.2 Why JavaScript numbers are not enough

A JavaScript number is a 64-bit float. It holds every integer up to `MAX_SAFE = 2^53 − 1 = 9,007,199,254,740,991` and skips integers above it. At six decimals that is **9,007,199,254.740991 PFT, about 9.007 billion PFT**. Genesis supply can be configured up to 100 billion PFT, which is `100,000,000,000,000,000` atoms, about 11 times `MAX_SAFE`.

What plain `JSON.parse` does above the limit, computed with Node 20 at `cd480946c`:

| Text from the server | `JSON.parse` | `parseRpcJson` (R22) |
| --- | --- | --- |
| `9007199254740991` | `9007199254740991` | number `9007199254740991` |
| `9007199254740993` | `9007199254740992` (1 atom lost) | string `"9007199254740993"` |
| `100000000000000001` | `100000000000000000` (1 atom lost) | string `"100000000000000001"` |

### 7.3 The path of an amount on `public/main`

PR #391 (`6b45fa224`, 2026-12-01) and PR #466 (`5b7640b34`, 2026-12-02) moved both the JavaScript layer and the WASM boundary to exact integers. The path is:

1. **Typed input to atoms** (R21): string arithmetic to a `BigInt`.
2. **Server to wallet** (R22): unsafe integers arrive as decimal strings.
3. **Wallet arithmetic**: `BigInt`. A balance is displayed by `formatBalance`, which divides by `1,000,000n` and groups the whole part with en-US separators.
4. **Wallet to server and wallet to module** (R23): `BigInt` is written as an unquoted JSON integer. The Rust side parses it into `u64` exactly.
5. **Module to wallet** (R25): integers outside `±MAX_SAFE` come back as `BigInt` on every object-returning export, including `parse_rpc_response`.

### 7.4 Worked examples

Each line was computed by running the code at `cd480946c`.

| Input | Function | Result |
| --- | --- | --- |
| `"1.5"` PFT | web `pftToAtoms` | `1500000n` |
| `"1.2345674"` | web `pftToAtoms` | `1234567n` (seventh decimal rounds down) |
| `"1.2345675"` | web `pftToAtoms` | `1234568n` (rounds half up) |
| `"0.0000005"` | web `pftToAtoms` | `1n` |
| `"0.0000004"` | web `pftToAtoms` | `0n`, refused by the Send screen: `Amount must be a positive number` |
| `"1e3"` | web `pftToAtoms` | `1000000000n` (exponent form is accepted) |
| `"1,000"` | web `pftToAtoms` | `0n` (grouping is not accepted) |
| `"9007199254.740993"` | web `pftToAtoms` | `9007199254740993n`, exact, 2 atoms above `MAX_SAFE` |
| `"99999999999.999999"` | web `pftToAtoms` | `99999999999999999n` |
| `"18446744073709.551615"` | extension `parsePftToAtoms` | `18446744073709551615n` = `MAX_U64` |
| `"18446744073710"` | extension `parsePftToAtoms` | `0n` (above `MAX_U64`) |
| `"18446744073710"` | web `pftToAtoms` | `18446744073710000000n`; then R24 returns `null` and R11 refuses |
| atoms `"9007199254740993"` | web `formatBalance` | `"9,007,199,254.740993"` |
| `{amount: 100000000000000001n, fee: 1}` | `stringifyRpcJson` | `{"amount":100000000000000001,"fee":1}` |

Rounding a typed amount half up means the wallet can send up to half an atom more than was typed. The review screen shows the text the user typed, not the rounded atoms.

### 7.5 Lossless `parse_rpc_response` and `__proto__` handling (#466)

`parse_rpc_response` (`crates/wallet_wasm/src/lib.rs:997` to `:1025`) parses a raw RPC response and returns `{ok, result, error}`.

Before PR #466, it serialized `result` back to text and called `js_sys::JSON::parse`, silently rounding integers above `MAX_SAFE` (for example turning `100000000000000001` into `100000000000000000`), and `serde_value_to_js_lossless` assigned object keys with `Reflect::set`, allowing a `__proto__` key to mutate the returned object's prototype.

Since PR #466 (`5b7640b34`), `parse_rpc_response` converts `result` through `serde_value_to_js_lossless` (`lib.rs:1017`), returning `100000000000000001n` as a `BigInt`, and `serde_value_to_js_lossless` installs keys with `Reflect::define_property` and a data descriptor (`lib.rs:181` to `:210`). Both user interfaces still parse RPC responses in JavaScript with `parseRpcJson`, and `wallet-web/src/lib/wasm-lossless.test.js` exercises the shipped WASM binary directly (rebuilt again in PR #523 to SHA-256 `a0de2240…26296a28`), closing findings W6 and W12.

### 7.6 Places that still use JavaScript numbers

- **Sequence numbers and block heights.** `Number(account.sequence) + 1` (`tx-builder.js:648`) and the FastPay recovery heights (`tx-builder.js:280` to `:290`) are checked with `Number.isSafeInteger` and the operation is refused if the check fails. The FastPay deposit's `valid_through_height` (`Number(capabilities.block_height) + 100`, `tx-builder.js:672`) is not checked.
- **FastPay order nonce.** `Date.now() * 1000` (`tx-builder.js:972,1155,1333,1511`), about `1.8 × 10^15`, below `MAX_SAFE`.
- **Trust line limit.** `buildTrustSetOperation` (`tx-builder.js:232`) requires `limit` to be a positive safe integer: `trust_set limit must be a positive safe integer`. A holder cannot set a limit above `MAX_SAFE` atoms from the web app (open item W11).
- **Orchard ingress amount.** `buildAssetOrchardIngressPayload` (`shielded-navswap.js:1015`) parses `amountAtoms` with `Number.parseInt` and refuses values above `MAX_SAFE` (open item W16).
- **Issued-asset decimals.** Finding W4.

## 8. Differences between the old spec and the code

The old spec is `docs/specs/web-wallet.md`. It is an August build plan written before the current chain and code. Every gate in it is still an unticked box. These are the places where it and the code at `cd480946c` disagree.

| # | Old spec says | Code on `public/main` (`cd480946c`) |
| --- | --- | --- |
| D1 | Chain id `postfiat-wan-devnet`, genesis hash `231b1cfb…` | Web: `postfiat-wan-devnet-2`, genesis hash `ce22ca8c…` (`wallet-web/src/lib/utils.js:179` to `:180`). Extension: still `postfiat-wan-devnet` (W1) |
| D2 | Vault in IndexedDB "with localStorage fallback" | IndexedDB only. No fallback |
| D3 | IndexedDB holds `wallet_metadata`, `tx_history_cache`, `settings`; the send flow ends by updating a local history cache | Two object stores, `vaults` and `settings`. No history cache |
| D4 | Components `WalletView`, `SendTransfer`, `SendAsset`, `OfferBook`, `TransactionHistory`, `Settings`, `SwapView`, `BridgeView`, `NavSnapshot` | None of these files exists. The components are `WalletHome`, `Send`, `Activity`, `More`, `Swap`, `Bridge`, `BridgeWithdraw`, `NavList`, `NavDetail`, and others |
| D5 | Amount input is a positive integer | A decimal PFT amount, converted by R21 |
| D6 | A transfer falls back to `mempool_submit_signed_transfer` if the finality method is unavailable | No fallback (R16). The extension uses the plain method only |
| D7 | A memo payment is submitted with `mempool_submit_signed_payment_v2` | `mempool_submit_signed_payment_v2_finality` |
| D8 | `account_assets` takes `address` (on `superstructure/manifests` it also still lists `signed_asset_json` and `signed_offer_json`) | `account_assets` takes `account` (`rpc-client.js:665`). PR #523 already corrected `signed_asset_transaction_json`, `signed_offer_transaction_json`, and the 3-argument `wallet_sign_offer_transaction` in `docs/specs/web-wallet.md` on `public/main` |
| D9 | CSP is `script-src 'self' 'wasm-unsafe-eval'; object-src 'none'` | A longer policy, in production builds and the preview server only (Section 4) |
| D10 | "Rate limiting. Min 3s between sign attempts" as a general requirement | The Send screen only (`Send.jsx:367`) |
| D11 | The extension supports cross-app signing through `externally_connectable` | The manifest has no `externally_connectable` (R18) |
| D12 | Mnemonic support, NFT transactions, and escrow transactions are out of scope | The module exports BIP-39 derivation (unused by the screens), NFT signing, and escrow signing; the web app has an escrow send path |
| D13 | Numbers: nothing stated | Section 7 |
| D14 | "The server never sees seeds" stated as satisfied by design | True of the code as written (R10 adds a runtime guard), subject to limit 1 |

Two supporting documents also disagree with the code. `docs/specs/wallet-mnemonic-design.md` says no BIP-39 code exists in `crates/`; `crates/wallet_wasm/src/unified_kdf.rs` has it, and that code does not do the word-list and checksum validation the design asks for. `docs/specs/chrome-wallet.md` says PBKDF2 uses 100,000 iterations, that the background worker holds the decrypted seed, that the manifest has `host_permissions`, and that there is a `content_scripts` directory; the code uses 310,000, the worker holds no seed, and the manifest and the tree have neither.

## 9. Formal model

There is none, and the component keeps `proof_not_applicable`. Most of this component is user interface, storage, and transport, where the rules are about which browser API is called.

One rule is decidable and small enough to model: **R21 with R24**, the function from a decimal string to atoms. A model would state that the result is the exact value rounded half up at the sixth decimal, that it is never above `MAX_U64` when accepted, and that `formatAmountInput` followed by `pftToAtoms` returns the same atoms. This is recorded as open item W15 and nothing has been written.

## 10. Open items and findings

Every item was checked against `public/main` at `cd480946c`. Severity is the author's reading, on this scale. **High:** funds can be sent in the wrong amount or to an address the key cannot spend from, or the user is locked out of a stored vault. **Medium:** a check or a test is missing; nothing is lost unless a second fault occurs. **Low:** hygiene, or a limit with no loss. Each finding has its own status cell so future code fixes can flip it to `fixed in #N`.

| # | Item | Where (`public/main` `cd480946c`) | Severity | Status on `main` |
| --- | --- | --- | --- | --- |
| W1 | The extension's chain id is the constant `postfiat-wan-devnet`. The same seed gives a different address than in the web app (Section 3.2), and a quote from a `postfiat-wan-devnet-2` server is refused by R12. The extension cannot send on the current network. | `wallet-extension/popup/popup.js:17` | high | open on main |
| W2 | Extension backup import keeps only `salt`, `iv`, and `ciphertext` and drops `iterations`. By R7 the vault is then decrypted with 100,000 iterations. A backup exported from a vault made by the current extension (310,000) cannot be unlocked after import; the popup reports `Wrong passphrase`. Reproduced with `KeyStore` in Node at `cd480946c`: decryption of the stripped blob fails with `OperationError`. The seed is not lost if the user still has the hex seed. | `wallet-extension/popup/popup.js:559` | high | open on main |
| W3 | Extension unlock uses the stored address without comparing it to the derived one. An imported backup file with a changed address makes the popup display, as the receive address, an address the key does not control. Signing is still refused by R11. | `wallet-extension/popup/popup.js:237` | high | open on main |
| W4 | The web app treats every issued asset as having six decimals. `formatAssetBalance` ignores its asset argument and the Send screen converts the typed amount with `pftToAtoms`. Assets carry their own `precision` (`crates/types/src/account_owned_asset_types.rs:468`). For an asset with precision 2, typing `1` signs 1,000,000 atoms, which is 10,000 units. The review screen shows the typed text. | `wallet-web/src/lib/utils.js:48`, `wallet-web/src/components/Send.jsx:316` and `:338` | high | open on main |
| W5 | The signed fee is the server's `minimum_fee` with no upper bound in JavaScript, the WASM module, or the Rust SDK. The Send screen shows it before the user confirms. Flows that send without a review screen, such as the 1-atom self-transfer of `publishPublicKey`, sign it unseen. | `crates/wallet_wasm/src/lib.rs:380`, `crates/rpc_sdk/src/wallet_sdk.rs:1047`, `wallet-web/src/lib/tx-builder.js:712` and `:781` | medium | open on main |
| W6 | `parse_rpc_response` rounded integers above `MAX_SAFE` via `JSON.parse` (Section 7.5). Replaced with `serde_value_to_js_lossless` and tested against the shipped WASM binary. | `crates/wallet_wasm/src/lib.rs:1017` | medium | fixed in #466 |
| W7 | The BIP-39 path accepts any 12, 15, 18, 21, or 24 words: no word-list check and no checksum check. A mistyped phrase derives a different wallet without an error. The path is not reachable from either user interface. | `crates/wallet_wasm/src/unified_kdf.rs:140` (word-count check at `:145`) | medium | open on main |
| W8 | `genesis_hash` and `protocol_version` in a transfer quote are signed as received. A wrong value produces a transaction for another network domain; this spec does not state what validators do with it. | `crates/wallet_wasm/src/lib.rs:376`, `wallet-web/src/lib/tx-builder.js:708` | low | open on main |
| W9 | The web and extension backup files have different shapes and the web vault has no `iterations` field. Neither wallet can read the other's backup. | `wallet-web/src/App.jsx:728`, `wallet-extension/popup/popup.js:520` | low | open on main |
| W10 | `WalletBackupFile` and `MlDsa65KeyPair` now implement `ZeroizeOnDrop` (`crates/rpc_sdk/src/protocol_requests.rs:2475`, `crates/crypto_provider/src/lib.rs:47`), so the parsed seed and derived key are wiped on drop. However, `wallet_sign_transfer`, `wallet_sign_transfer_fields`, `wallet_sign_payment_v2`, `wallet_sign_owned_deposit`, and the asset, escrow, offer, and FastPay exports still take `backup_json: &str`, leaving the UTF-8 copy allocated by `wasm-bindgen` in WASM linear memory unzeroized (unlike the swap-intent, NFT, identity, and credential exports that take `String` and wrap it in `Zeroizing::new` inside `parse_browser_backup` at `:1113`). | `crates/wallet_wasm/src/lib.rs:342` to `:694` | low | partially fixed in #515 |
| W11 | A trust line limit above `MAX_SAFE` atoms cannot be set from the web app. | `wallet-web/src/lib/tx-builder.js:232` | low | open on main |
| W12 | `serde_value_to_js_lossless` assigned object keys with `Reflect::set`, so a `__proto__` key mutated the returned object's prototype. Changed to `Reflect::define_property` with a data descriptor and tested against the shipped WASM binary. | `crates/wallet_wasm/src/lib.rs:201` | low | fixed in #466 |
| W13 | Evidence gaps, complete against Section 2.1. No test at all: R1, R8, R14 (unreachable failure branch with a correct signer), R17, R18, R19. Partial: R4 (algorithm refusal tested; schema, KDF, domain, chain id, key role, and seed format refusals untested), R5 (no web encrypt-then-decrypt test), R6 (web test reads source text), R9 (extension untested), R11 (WASM refusal branch untested), R12 (transfer chain id and nonzero refusals untested), R20 (web `isValidAddress` has no behavioural test). No test pins a seed to an address (R2, R3). Extension tests still run in no CI workflow. | Section 2.1 | medium | open on main |
| W14 | The extension's background lock flag and idle timer protect nothing: the popup never reads the flag to grant access and never sends `poke`. | `wallet-extension/background.js`, `wallet-extension/popup/popup.js:90` | low | open on main |
| W15 | No formal model of amount parsing (Section 9). | — | low | open on main |
| W16 | Number handling in the market, bridge, private-payment, and Ethereum code of `wallet-web` was not audited for this spec (for example `buildAssetOrchardIngressPayload` at `shielded-navswap.js:1015` uses `Number.parseInt` and requires a safe integer). | Section 1.2 | medium | open on main |
| W17 | The old spec and two supporting documents are out of date (Section 8). | `docs/specs/` | low | open on main |
| W18 | A typed PFT amount with more than six decimals is rounded half up, not refused, and the review screen shows the typed text. The signed amount can exceed the typed amount by up to half an atom. | `wallet-web/src/lib/utils.js:103` | low | open on main |
| W19 | The extension submits with the plain mempool method and shows `Confirmed!` for any receipt whose `accepted` is truthy. The web app requires the finality method and `accepted === true` (R16). | `wallet-extension/popup/popup.js:368` and `:389` | low | open on main |

## 11. How to check this spec

Verification spans two branches while `superstructure/manifests` and `main` remain separate: manifest checks run on `superstructure/manifests` (or this spec branch); code, WASM bundle, and test checks run on a `public/main` checkout at `cd480946c`.

```bash
# On superstructure/manifests (or this spec branch): manifest and spec schema checks
scripts/check-superstructure
python3 scripts/test-check-superstructure.py

# On public/main (cd480946c): Rust tests for WASM (16), SDK wallet/offer/backup (27), and CLI swap-file (1)
cargo test -p postfiat-wallet-wasm
cargo test -p postfiat-rpc-sdk --lib -- \
  wallet_sdk_creates_identity offer_ v1_backup r2_r5_r22 wallet_signs_ wallet_refuses_ wallet_verifies_fastpay
cargo test -p postfiat-rpc-sdk --bin postfiat-rpc-sdk -- \
  cli_shield_batch_swap_json_requires_and_enforces_sound_circuits_height

# Web wallet (npm ci first, or vite-security.test.js cannot load; 311 tests total, 310 without node_modules)
cd wallet-web && npm ci && npm test

# Extension (no dependencies; 11 tests)
cd wallet-extension && npm test

# The two shipped binaries are identical and match the pinned hash (a0de2240...26296a28)
sha256sum wallet-web/src/wasm/postfiat_wallet_wasm_bg.wasm wallet-extension/wasm/postfiat_wallet_wasm_bg.wasm
scripts/test-public-artifact-policy

# Section 3.2: one test seed, two chain ids
SEED=$(printf '11%.0s' $(seq 32))
for c in postfiat-wan-devnet-2 postfiat-wan-devnet; do
  cargo run -q -p postfiat-rpc-sdk --bin postfiat-rpc-sdk -- wallet-backup --chain-id $c --master-seed-hex $SEED --output /tmp/b-$c.json
  cargo run -q -p postfiat-rpc-sdk --bin postfiat-rpc-sdk -- wallet-identity --backup-file /tmp/b-$c.json --output /tmp/i-$c.json
  grep '"address"' /tmp/i-$c.json
done

# Section 7.2: what JSON.parse loses
node -e 'console.log(JSON.parse("9007199254740993"), JSON.parse("100000000000000001"))'

# The extension manifest (R18)
cat wallet-extension/manifest.json
```

## 12. History

| Date | Change | Reference |
| --- | --- | --- |
| 2026-05-21 | Mnemonic design written. It is a design only. | `docs/specs/wallet-mnemonic-design.md` |
| 2026-08-01 | The old web wallet spec is amended to say the implementation has moved past it. | `docs/specs/web-wallet.md` |
| 2026-12-01 | Genesis supply becomes configurable up to 100 billion PFT. The web app, the extension, and the module's return path move to exact integers. | PR #391, `6b45fa224` |
| 2026-12-02 | `parse_rpc_response` is made exact and object keys are defined, not assigned; real-WASM lossless tests added (closes W6, W12). | PR #466, `5b7640b34` |
| 2026-12-02 | First version of this spec written at `ad33891d7`. | PR #475, `c8f3ac4b4` |
| 2026-12-03 | Orchard client ingress binding, seed-reuse refusal, and height-bound sound-circuits cutover (`v4`/`v2` to `v5`/`v3`) added in `wallet-web` and `crates/rpc_sdk`. | PR #482 (`3ce49ad0a`), PR #497 (`e1bdf889e`) |
| 2026-12-04 | Backup v1 signing pinned to `AllowedSchemes::ml_dsa_65_only()`; `WalletBackupFile` and `MlDsa65KeyPair` gain `ZeroizeOnDrop` and redacting `Debug` (partially closes W10). | PR #515, `45d575c75` |
| 2026-12-04 | Orchard prover readiness bound to chain status / `/api/navswap/capabilities`, and CLI `--swap-file` validated locally before request output. | PR #519, `d5aaa8317` |
| 2026-12-04 | Offer quote signing bound to the caller's `offer_fee_quote` request across CLI, SDK, and WASM (required third argument, unknown-field refusal, rebuilt WASM `a0de2240…26296a28`), and `submitSignedOfferTransaction` fixed to send `signed_offer_transaction_json`. | PR #523, `cd8a47633` |
| 2026-12-05 | Spec brought up to date with `public/main` at `cd480946c` (R25 updated, R26 and R27 added, Section 5.3 added, R13/R17/W10/W13 corrected, per-finding `Status on main` column added) and moved cleanly onto `superstructure/manifests`, replacing PR #475. | this document, v1.1 |
