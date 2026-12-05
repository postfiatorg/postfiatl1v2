# Wallet Specification v1 (web, extension, WASM)

**Status:** Describes the code as it is. No rule here is gated or planned. Where the code does not enforce something, the text says so.
**Version scope:** `postfiatl1v2` commit `ad33891d7`. The last commit that changed any of the four code paths below is `d9027a8cf`. The last change to wallet behaviour is `6b45fa224` (PR #391, merged 2026-12-01). PR #466 was merged to `main` on 2026-12-02 as `5b7640b34`. **That commit is not an ancestor of `ad33891d7`, so this spec describes the behaviour before PR #466.** Section 7.5 states the difference. Between `ad33891d7` and `main` at `5b7640b34`, two commits touch the four code paths: PR #466 (two functions in `crates/wallet_wasm/src/lib.rs`, both WASM bundles, one new test file) and PR #441 (`crates/rpc_sdk/src/main.rs`, a command-line tool outside this spec). On `main` three statements of this spec change: the binary hash, the exception in R25, and findings W6 and W12. Nothing else in the JavaScript or the module differs.
**Component:** `wallet` (`superstructure/wallet/component.toml`)
**Code:** `wallet-web` (React web app, version 0.1.2), `wallet-extension` (Chrome MV3 extension, version 0.1.0), `crates/wallet_wasm` (Rust compiled to WebAssembly), `crates/rpc_sdk` (Rust library the WASM module wraps; only `wallet_sdk.rs` is in scope).
**Lean model:** none. The component declares `proof_not_applicable`. Section 9 says why and names one rule that could carry a proof.
**Live status:** not read. This spec was written from the source tree. No deployed wallet page, extension build or server was inspected.
**Tests at this commit:** `cargo test -p postfiat-wallet-wasm` 12 passed. `wallet-extension` `npm test` 11 passed. `wallet-web` `npm test` 292 of 293 passed in a checkout without `node_modules`; the one failure is `vite-security.test.js`, which cannot import `vite` until `npm ci` has run.

## 1. What this component does

The wallet lets one person hold one PFTL account key in a browser and sign transactions with it. It has four parts:

1. **The WASM module** derives the key pair from a seed, builds the bytes that are signed, and signs them with ML-DSA-65. The web app and the extension ship the same binary (SHA-256 `844ebfb1…99aa3cc`, pinned in `scripts/test-public-artifact-policy`).
2. **The web app** is the full wallet: create, restore, lock, send PFT, send issued assets, and a set of market and bridge screens.
3. **The extension** is a smaller wallet in a browser popup: create, restore, lock, send PFT, history.
4. **The JavaScript around the module** stores the encrypted seed, talks to the server over a WebSocket, converts amounts, and decides what to ask the module to sign.

### 1.1 Limits of the guarantees, stated first

1. **The web app trusts the server that serves it.** The page, the JavaScript and the WASM binary come from the wallet's own origin. Whoever controls that origin can serve code that reads the seed after the user unlocks. Nothing in the browser checks the served code against the pinned hash. The hash pin is a repository check only.
2. **The backup is a 64-character hex seed, not a word list.** Neither user interface creates or accepts a mnemonic. The WASM module exports a BIP-39 derivation that no screen calls (Section 3.4).
3. **The fee is whatever the server quotes.** The wallet signs `minimum_fee` from the quote with no upper bound (finding W5).
4. **Balances, history and receipts are unverified server statements.** The wallet checks no block certificate, no state proof and no receipt signature. A server can show a false balance or a false "accepted".
5. **At rest, the seed is only as strong as the passphrase.** The only rule on a new passphrase is a length of at least 10 characters. Unlock attempts are not limited.
6. **"Cleared from memory" means the reference is dropped.** JavaScript strings cannot be overwritten. Most WASM exports take the backup as a borrowed string and do not zeroize it (finding W10).
7. **The extension cannot sign for the current network.** Its chain id is hard-coded to `postfiat-wan-devnet`; the web app uses `postfiat-wan-devnet-2` (finding W1).
8. **The review screen shows what the user typed, not the atoms that are signed.** R11 and R15 bind the signature to the atom amount the wallet computed from the typed text. For PFT the two differ by at most half an atom (R21). For an issued asset whose precision is not 6 they differ by a power of ten, because the web app scales every asset by `10^6` (finding W4).
9. **No rule in this spec has a machine-checked proof.** Evidence is tests, and Section 2.1 lists the rules that have none.

### 1.2 Out of scope

- The WebSocket proxy and its allow-list (`wallet-proxy` component).
- FastPay orders, certificates and recovery (`fastpay` component). Section 5 states only what the wallet checks of a FastPay answer.
- NAVCoin markets, the Uniswap route, the vault bridge, MetaMask and Ethereum code, private payments, FIX, NFT, identity and credential builders. They are in `wallet-web` and `crates/wallet_wasm` but this spec does not state their rules. Their number handling was not audited (open item W16).
- The other modules of `crates/rpc_sdk` (FastSwap, atomic swap, response validation).
- Validator-side checks of a signed transaction.

## 2. Rules

Symbols: an **atom** is the smallest unit of an amount, an unsigned 64-bit integer. `1 PFT = 10^6 atoms`. `MAX_SAFE = 2^53 − 1 = 9,007,199,254,740,991`. `MAX_U64 = 2^64 − 1 = 18,446,744,073,709,551,615`. `H(d, m)` is SHA3-384 of the bytes of `d`, one zero byte, then `m`. "Web" is `wallet-web`; "extension" is `wallet-extension`. Error text is quoted exactly as the code produces it.

| # | Rule | Where |
| --- | --- | --- |
| R1 | **A new seed is 32 random bytes.** `random_master_seed` fills 32 bytes from `getrandom` and returns 64 lowercase hex characters. | WASM |
| R2 | **The key pair is a function of seed, chain id and account index.** `payload` is the JSON array `["postfiat.wallet.seed.v1", "ML-DSA-65", chain_id, account_index, "transparent-spend", seed_hex]`. The key seed is the first 32 bytes of `H("postfiat.wallet.seed.v1", payload)`. The key pair is ML-DSA-65 key generation from that seed. Both user interfaces pass account index 0. | WASM |
| R3 | **The address is a hash of the public key.** `"pf"` followed by the first 20 bytes of `H("postfiat.address.v1", public_key)` in lowercase hex: 42 characters. | WASM |
| R4 | **A backup object is refused unless every field is the expected one.** Schema `postfiat-wallet-backup-v1`, algorithm `ML-DSA-65`, KDF `sha3-384-domain-truncate32`, domain `postfiat.wallet.seed.v1`, key role `transparent-spend`, a valid chain id, and a seed of exactly 32 bytes in lowercase hex. Errors: `wallet backup uses unsupported schema …` and one message of the same form per field; `wallet master seed hex must decode to 32 bytes, got N`; `wallet backup master seed must be lowercase canonical hex`. | WASM |
| R5 | **The stored seed is encrypted with a key derived from the passphrase.** PBKDF2-HMAC-SHA-256, 310,000 iterations, 16 random salt bytes, giving an AES-256-GCM key; 12 random IV bytes. Salt and IV are fresh on every encryption. The plaintext is the 64-character hex seed. | JS, both |
| R6 | **A new passphrase has at least 10 characters.** Web: `Passphrase must be at least 10 characters` on create and restore, `New passphrase must be at least 10 characters` on change. Extension: `KeyStore.encrypt` throws `Passphrase must be at least 10 characters`. | JS, both |
| R7 | **The extension reads two iteration counts and no other.** A stored vault with no `iterations` field is decrypted with 100,000. A field of 100,000 or 310,000 is used as given. Any other value is refused with `Unsupported encrypted vault KDF parameters`. The web vault has no such field and always uses 310,000. | JS, extension |
| R8 | **Web unlock checks the derived address.** After decryption the web app derives the address for the current chain id. If it differs from the stored address, it tries each chain id in `LEGACY_CHAIN_IDS` (`postfiat-wan-devnet`). A legacy match rewrites the stored address to the current one and shows a notice. No match: `Address mismatch — corrupt vault`. A wrong passphrase gives `Incorrect passphrase`. The extension makes no such check (finding W3). | JS, web |
| R9 | **Secrets live in module variables and are dropped on lock.** Web: the seed and the backup JSON are module-scope variables in `vault.js`, set to `null` on lock, on the idle timer (default 15 minutes; 5, 15, 30 or 60 selectable) and on `beforeunload`. A running money operation holds a lease that suspends the idle timer; releasing the last lease starts a full new window. Extension: the backup JSON is a module-scope variable of the popup and is lost when the popup closes. The background service worker holds a lock flag and the address, never the seed or the backup. | JS, both |
| R10 | **The web app refuses to send its own secrets.** Before every RPC call, and before the request body of five companion-service clients (`swap-server.js`, `bridge-relay.js`, `pnok-fix.js`, `navcoin-export-relay.js`, `navcoin-return-relay.js`), `assertNoCustodyMaterial` walks the payload to depth 64, including JSON found inside strings. It throws `… contains forbidden custody material at <path> (<reason>)` if a key name matches a secret pattern (for example `master_seed_hex`, `backup_json`, `private_key`, `passphrase`, `mnemonic`) or if any string contains the unlocked seed or backup JSON. The extension has no such guard. | JS, web |
| R11 | **A transfer is signed only if the quote repeats the sender, recipient and atom amount the wallet asked for.** The atom amount is the output of R21, not the typed text (limit 8). Checked twice. JavaScript (`assertTransferQuoteMatchesIntent`): the quote's `from`, `to` and `amount` must equal the wallet's own values, with amounts compared as exact integers: `Transfer fee quote does not match the reviewed sender, recipient, and amount`. WASM (`wallet_sign_transfer`): the intent's `from` must be the wallet's own address and the quote's `from`, `to` and `amount` must equal the intent's: `transfer quote does not match the reviewed sender, recipient, and amount`. The intent object accepts no other field. | JS and WASM |
| R12 | **Every signature is bound to the wallet's chain id and to nonzero values.** The transaction's `chain_id` must equal the backup's: `transfer chain_id … does not match wallet backup chain_id …`. Amount, fee and sequence must be nonzero: `wallet transfer amount must be nonzero`, `wallet transfer fee must be nonzero`, `wallet transfer sequence must be nonzero`. The sender is always the address derived from the key, never a supplied value. | WASM |
| R13 | **The wallet signs only a canonical lowercase destination.** A destination that is not `pf` plus 40 lowercase hex characters is refused with `wallet refuses to sign: <code>: <message>`. | WASM |
| R14 | **A signature is verified before it is returned.** After signing, the module verifies the signature with the public key and refuses on failure: `wallet transfer signature verification failed`. | WASM |
| R15 | **An asset or escrow transaction is signed only if the quote repeats the wallet's address and the operation the wallet built.** The operation holds atoms scaled as in finding W4. JavaScript: `Asset fee quote source does not match the wallet address.` and `Asset fee quote operation does not match the reviewed action.` (escrow: `… reviewed template.`). The comparison sorts keys and writes the integer fields as decimal strings. WASM: `asset transaction source … does not match wallet address …`. | JS and WASM |
| R16 | **The web app reports success only on an explicit accepted receipt.** A PFT transfer is submitted with `mempool_submit_signed_transfer_finality` (with a memo: `mempool_submit_signed_payment_v2_finality`). There is no fallback to the plain submit method. If the answer carries no receipt, the app polls `receipts` every 2 seconds for 30 seconds. Only `accepted === true` is shown as accepted. A timeout returns `{accepted: null, message: "timeout"}` and the screen says `Do not treat it as final.` | JS, web |
| R17 | **The RPC endpoint must be a WebSocket URL.** A URL that does not start with `ws://` or `wss://` is refused: `RPC endpoint must use ws:// or wss:// scheme`. | JS, both |
| R18 | **The extension asks for one permission and exposes nothing to web pages.** `permissions` is `["storage"]`. The manifest has no `host_permissions`, no `content_scripts` and no `externally_connectable`. Extension pages run under `script-src 'self' 'wasm-unsafe-eval'; object-src 'none'`. The two WASM files are web-accessible to `chrome-extension://*/*` only. | manifest |
| R19 | **The extension's background worker answers only its own extension.** A message whose `sender.id` is not the extension's own id gets `{ok: false, error: "unauthorized sender"}`. The accepted types are `unlock` (needs a string `address`, else `missing address`), `lock`, `getState` and `poke`. Any other type gets `unknown message type`. | JS, extension |
| R20 | **Recipient input.** Web: only `pf` plus 40 lowercase hex characters is accepted. Extension: the lowercase form or the exact checksummed form is accepted and the lowercase form is what is quoted and signed; a mixed-case address with a wrong checksum is refused with `address checksum does not match; use the all-lowercase form or the exact checksummed form`. | JS |
| R21 | **A typed PFT amount becomes atoms by decimal string arithmetic.** No floating point is used. Digits past the sixth decimal are rounded half up. Grouping separators are not accepted. Web `pftToAtoms` returns `0n` for input that is invalid, negative, or rounds to zero. Extension `parsePftToAtoms` does the same and also returns `0n` above `MAX_U64`. | JS, both |
| R22 | **An integer from the server keeps every digit.** `parseRpcJson` returns a JSON integer outside `±MAX_SAFE` as its exact decimal string. Integers within the range stay JavaScript numbers. Numbers with a fraction or exponent are left as floating point. | JS, both |
| R23 | **An integer to the server or to the module keeps every digit.** `stringifyRpcJson` writes a `BigInt` as an unquoted JSON integer. `normalizeQuoteForWasm` turns the 15 named integer fields of a quote from decimal strings into `BigInt` before the quote is passed to the module. | JS, both |
| R24 | **An amount must fit in 64 bits.** `parseExactUint64` accepts a `BigInt` in `[0, MAX_U64]`, a non-negative safe-integer number, or a decimal string with no sign and no leading zero that is at most `MAX_U64`. Everything else is `null`, and the callers refuse. | JS, both |
| R25 | **An integer from the module keeps every digit, with one exception.** Every export that returns an object through `to_json_js_value` returns an integer above `MAX_SAFE` as a JavaScript `BigInt` and one at or below it as a number. The exception at this commit is `parse_rpc_response` (Section 7.5). | WASM |

### 2.1 Rule-to-evidence table

Tests are named exactly. "None" means no test at this commit asserts the rule.

| Rule | Function | Named test |
| --- | --- | --- |
| R1 | `random_master_seed` (`crates/wallet_wasm/src/lib.rs`) | none |
| R2 | `derive_wallet_seed`, `derive_wallet_key_pair` (`crates/rpc_sdk/src/wallet_sdk.rs`) | `wallet_sdk_creates_identity_and_signs_quoted_transfer_without_key_file` checks that a backup restores the same identity. No test pins a known seed to a known address |
| R3 | `address_from_public_key` (`crates/crypto_provider/src/lib.rs`) | same test: asserts the `pf` prefix and that the checksummed form lowercases to the address |
| R4 | `validate_wallet_backup_file` | none found for the individual refusals |
| R5 | web `encryptVault`, `decryptVault` (`wallet-web/src/lib/vault.js`); extension `KeyStore.encrypt`, `KeyStore.decrypt` | extension: `extension creates only strengthened vaults and retains legacy read compatibility`. Web: `encryptVault rejects clearly when crypto.subtle is unavailable (insecure origin)`; no web test encrypts and decrypts |
| R6 | web `Onboard.handleSave`, `App.handleChangePassphrase`; extension `validateNewPassphrase` | extension: the test above. Web: `unlocked wallet can rotate its browser passphrase without changing custody identity` reads the source text; it does not run it |
| R7 | `vaultIterations` (`wallet-extension/lib/keystore.js`) | the extension test above (accepts no field, refuses `iterations: 1`) |
| R8 | `App.handleUnlock` (`wallet-web/src/App.jsx`) | none that runs it |
| R9 | `clearSensitiveMemory`, `acquireAutoLockLease` (`vault.js`); `wallet-extension/background.js` | `active money operation prevents idle auto-lock until its lease is released`, `money operation cancels an already scheduled idle timer and restarts a full window`. Extension: none |
| R10 | `assertNoCustodyMaterial` (`wallet-web/src/lib/custody-boundary.js`), called from `RpcClient.call` | `custody boundary rejects secret fields recursively and inside JSON strings`, `custody boundary rejects an active seed hidden under an innocuous key`, `RpcClient rejects registered custody material before opening a socket` |
| R11 | `assertTransferQuoteMatchesIntent` (web and extension `tx-builder.js`); `wallet_sign_transfer`, `BrowserTransferIntent::matches_quote` | web: `sendTransfer rejects an RPC quote that substitutes the reviewed intent`. Extension: `extension transfer signing rejects an RPC-selected recipient or amount`. The WASM check: none |
| R12 | `wallet_sign_transfer_from_fields`, `wallet_sign_payment_v2_from_fields` | FastPay only: `wallet_refuses_to_sign_fastpay_order_for_foreign_chain`. Transfer chain id and the three nonzero checks: none found |
| R13 | `wallet_require_canonical_destinations` | none found in `crates/rpc_sdk` or `crates/wallet_wasm` |
| R14 | `wallet_sign_transfer_from_fields` | none (the failing branch cannot be reached with a correct signer) |
| R15 | `TxBuilder.signAssetTransaction`, `TxBuilder.sendEscrowTransaction`, `stableOperationJson`; `wallet_sign_asset_transaction_from_fields` | `sendAssetTransfer rejects source substitution before signing`, `sendAssetTransfer rejects operation substitution before signing`, `sendEscrowTransaction rejects operation substitution before signing`, `browser_b23_asset_fields_and_payments_preserve_review_and_verify` |
| R16 | `TxBuilder.sendTransfer`, `TxBuilder.sendPaymentV2`, `TxBuilder.pollReceipt` | `sendTransfer without memos uses the existing v1 transfer path`, `sendTransfer returns inline finality receipt without polling`, `sendTransfer with any memo uses payment v2 signing and finality submit`, `publishPublicKey fails closed unless the final receipt has the explicit accepted code` |
| R17 | `RpcClient` constructor and `setUrl` (both) | none that asserts the refusal |
| R18 | `wallet-extension/manifest.json` | none |
| R19 | `chrome.runtime.onMessage` listener (`background.js`) | none |
| R20 | web `isValidAddress` (`utils.js`); extension `parseAddress` (`lib/address.js`) | extension: `published vectors: valid lowercase and checksummed addresses`, `published vectors: wrong checksums are a distinct error`, `popup validates recipients through the checksum parser and signs the canonical form`. Web: none |
| R21 | web `parsePftToAtomsBigInt`, `pftToAtoms`; extension `parsePftToAtoms` | `100B PFT supply formatting and conversions are exact above Number.MAX_SAFE_INTEGER`, `extension parses decimal PFT inputs into exact BigInt atoms` |
| R22 | `parseRpcJson` (web `rpc-client.js`, extension `lib/units.js`) | `parseRpcJson preserves > MAX_SAFE_INTEGER 100B PFT integers without rounding`, `extension JSON and quote matching stay exact above Number.MAX_SAFE_INTEGER` |
| R23 | `stringifyRpcJson`, `normalizeQuoteForWasm` | the two tests of R22; `100B PFT account and FastPay operations stay exact above Number.MAX_SAFE_INTEGER`; `sendAssetTransfer handles BigInt amounts (small and 100B-scale) without JSON.stringify error` |
| R24 | `parseExactUint64` | `extension JSON and quote matching stay exact above Number.MAX_SAFE_INTEGER`; web: through the R23 tests |
| R25 | `serde_value_to_js_lossless`, `to_json_js_value` | **none at this commit.** The function runs only on the `wasm32` target and no test here loads the shipped binary. PR #466 adds `wallet-web/src/lib/wasm-lossless.test.js`, which does |

Where the tests are: web tests are in `wallet-web/src/lib/*.test.js` (`tx-builder`, `rpc-client`, `utils`, `vault`, `custody-boundary`, `wallet-current-process`). Extension tests are in `wallet-extension/lib/*.test.mjs`. `wallet_sdk_creates_identity_and_signs_quoted_transfer_without_key_file` and the FastPay test are in `crates/rpc_sdk/src/response_validation_tests.rs`. `browser_b23_asset_fields_and_payments_preserve_review_and_verify` is in `crates/wallet_wasm/src/b23_signing_tests.rs`.

The web tests replace the WASM module with a stub. They show what the JavaScript passes to the module, not what the module does with it. The extension tests are not run by any workflow in `.github/workflows` (open item W13).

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

The public key is 1,952 bytes (3,904 hex characters). The private key never leaves the module: `wallet_keygen` returns the address, the public key and the backup object as a JSON string. The backup object holds the seed and the six fields of R4, not the derived private key. The key pair is derived again on every signing call.

Because `chain_id` is inside the payload, one seed gives a different address on every chain id.

### 3.2 Worked example: one seed, two chain ids

Test seed `11` repeated 32 times, account index 0, derived with the `postfiat-rpc-sdk` binary (commands in Section 11):

| `chain_id` | Address |
| --- | --- |
| `postfiat-wan-devnet-2` | `pfaf69d1d173233432bf410b391b09043d9fc5936e` |
| `postfiat-wan-devnet` | `pf596ac926b2accc6984056df70595e15a43c46571` |

The checksummed display form of the first is `pfaf69D1D173233432Bf410b391B09043d9Fc5936E`. The web app derives the first address from this seed and the extension derives the second. That is the reason for R8's legacy path and for finding W1.

### 3.3 Create, restore, unlock

- **Create.** The user interface calls `random_master_seed`, then `wallet_keygen(chain_id, seed, 0)`, shows the 64-character seed, and requires a ticked "saved" box and a passphrase (R6) before it stores anything.
- **Restore from seed.** Input is trimmed. The web app lowercases it; the extension does not. It must match `^[0-9a-f]{64}$`.
- **Restore from an encrypted backup file.** The file is stored without being decrypted. The address in the file is shown on the lock screen and is checked for format only. In the web app a wrong address is caught at the first unlock by R8. In the extension it is not caught (finding W3).
- **Unlock.** Decrypt, derive, then R8 in the web app.

### 3.4 The mnemonic

**No screen in the web app or the extension creates, shows or accepts a mnemonic.** The user's backup is the hex seed or the encrypted backup file.

The WASM module exports a BIP-39 path that the two user interfaces do not call: `wallet_bip39_derive_public_preview` and `wallet_bip39_derive_wallet_init`. What that code does:

1. `bip39_seed64_from_nfkd` accepts 12, 15, 18, 21 or 24 whitespace-separated words, joins them with single spaces, lowercases them, and runs PBKDF2-HMAC-SHA-512 with 2,048 rounds and salt `"mnemonic"` plus the passphrase. The caller must NFKD-normalise both strings first. **It checks the word count only. It does not check the words against a word list and does not check the BIP-39 checksum** (finding W7).
2. `derive_ml_dsa_master_seed_from_bip39` takes the first 32 bytes of `H("postfiat.wallet.bip39.master_seed.v1", JSON [seed64_hex, "postfiat-wan-devnet-2", "postfiat-controlled-testnet-v1", "m/44'/1'/0'/0/0", 0, 0])`. The chain id, profile and path in this payload are constants. The `chain_id` argument of the export does not change the master seed.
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

The web app needs `crypto.subtle`, which browsers provide only on HTTPS, `localhost` or `127.0.0.1`. On plain HTTP `encryptVault` throws `Encrypted vault requires a secure context. …`.

The production build injects a Content-Security-Policy meta tag: `default-src 'self'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'; script-src 'self' 'wasm-unsafe-eval'; object-src 'none'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self' wss: ws://127.0.0.1:8080 ws://localhost:8080 http://127.0.0.1:8789 http://localhost:8789;`. The preview server sends the same value as a header. The development server sends none.

## 5. What the module does and what the JavaScript does

| Step | Done by | Notes |
| --- | --- | --- |
| Random seed | WASM | R1 |
| Key derivation, address | WASM | R2, R3 |
| Encrypting and storing the seed | JavaScript (Web Crypto) | R5. The module never sees the passphrase |
| Holding the unlocked seed and backup | JavaScript | R9. The backup JSON is passed into the module on every signing call |
| Recipient and amount parsing | JavaScript | R20, R21 |
| Fee quote | server, asked by JavaScript | `transfer_fee_quote`, `asset_fee_quote`, `escrow_fee_quote`, `offer_fee_quote` |
| Binding the quote to what was reviewed | JavaScript, then WASM | R11, R15 |
| Building the unsigned transaction and its signing bytes | WASM | the same Rust types the validators use |
| Signing and self-verification | WASM | ML-DSA-65 with context `postfiat-l1-v2/tx/v1`; R12 to R14 |
| Submitting and reading the receipt | JavaScript | R16 |

### 5.1 A PFT transfer, step by step (web)

1. The user types a recipient and a decimal amount. R20 and R21 turn them into an address and atoms.
2. JavaScript calls `transfer_fee_quote` with `from`, `to`, `amount`.
3. The screen shows the amount, the quoted fee, the balance after, the sequence, and whether the recipient account exists. The user confirms. Confirmations on the Send screen must be 3 seconds apart: `Please wait 3 seconds between sign attempts`. No other screen has this limit.
4. JavaScript applies R11 to the reviewed quote. If the quote says `sender_meets_reserve_after_transfer` is false it stops with `Insufficient balance after transfer. …`.
5. JavaScript calls `wallet_sign_transfer(backup_json, quote_json, intent_json)`. The module applies R4, R11, R12, R13, signs, applies R14, and returns the signed transfer.
6. The signed transaction carries, from the quote and unchanged: `chain_id` (checked by R12), `genesis_hash` (not checked, finding W8), `protocol_version`, `to` and `amount` (checked by R11), `fee = minimum_fee` (not bounded, finding W5), `sequence`.
7. JavaScript submits and reads the receipt (R16).

With any non-empty memo field the path is `wallet_sign_payment_v2` instead. Each memo field is UTF-8 encoded to hex. The limits are 64 bytes for the type, 64 for the format, 256 for the data and 512 in total, checked before the quote is requested: `Memo Data must be 256 bytes or less`.

The extension follows steps 1 to 5 with two differences: it submits with `mempool_submit_signed_transfer`, the plain method, and it shows `Confirmed!` for any receipt whose `accepted` is truthy.

### 5.2 Trusted from the server, and checked by the wallet

| Item | Trusted or checked |
| --- | --- |
| The page, JavaScript and WASM binary (web) | **Trusted.** Limit 1 |
| Balance, sequence, asset list, history | **Trusted.** Displayed as received. A failed read is shown as an error, never as zero (`parseAccountResult`) |
| Recipient and amount in a quote | **Checked** twice (R11) |
| Source address and operation in an asset or escrow quote | **Checked** (R15) |
| Operation in an offer quote | The module signs the operation the user built, not the one in the quote. The source is checked in the module |
| `chain_id` in a quote | **Checked** against the backup (R12) |
| `genesis_hash`, `protocol_version` in a quote | **Trusted** on the send paths. The web app holds a `GENESIS_HASH` constant but the transfer path does not compare against it (W8) |
| Fee in a quote | **Trusted**, shown on the Send review screen, no bound (W5) |
| Sequence in a quote | **Trusted.** The escrow path checks it against a reviewed template when one is given |
| The `sender_meets_reserve…` flags | **Trusted.** They only stop a send early |
| Receipt | **Trusted** (limit 4) |
| A FastPay v3 apply acknowledgement | Each acknowledgement's ML-DSA signature is **checked** in the module (`wallet_verify_fastpay_apply_ack`) and a quorum is required. The validator public keys and the quorum size come from the same server, so this check holds only against a fault that does not also control those answers |

## 6. The extension

**State at this commit, in one place.** The extension can create a wallet, show an address and read a balance. It cannot send on `postfiat-wan-devnet-2` (W1). A backup it exports cannot be unlocked after it is imported again (W2). It shows an imported address without checking it against the key (W3). Its 11 tests pass and no workflow runs them (W13). Its lock flag gates nothing (W14). It should be treated as a prototype, not as a second supported wallet.

- **Permissions and origins.** R18. The popup's WebSocket to the RPC endpoint needs no host permission. No web page can message the extension, and the extension injects nothing into any page. There is no dApp connection or site approval flow, so there are no per-origin rules to state.
- **Background worker.** R19. It keeps `unlocked`, the address and an idle timer. The timer clears only the flag and the address. The popup, on opening, always shows the locked view, so the flag gates nothing (open item W14).
- **Popup.** It holds the backup JSON only while it is open. Text from the server is written with `textContent`, except the history list, which is built as HTML with every server value passed through `escapeHtml`.
- **Endpoint.** Default `ws://127.0.0.1:8080`; R17 on any change.

## 7. Number handling

### 7.1 Amounts are integer atoms

Every amount in a transaction is a `u64` count of atoms. `1 PFT = 1,000,000 atoms`. The largest amount a transaction can carry is `MAX_U64` atoms, which is 18,446,744,073,709.551615 PFT.

### 7.2 Why JavaScript numbers are not enough

A JavaScript number is a 64-bit float. It holds every integer up to `MAX_SAFE = 2^53 − 1 = 9,007,199,254,740,991` and skips integers above it. At six decimals that is **9,007,199,254.740991 PFT, about 9.007 billion PFT**. Genesis supply can be configured up to 100 billion PFT, which is `100,000,000,000,000,000` atoms, about 11 times `MAX_SAFE`.

What plain `JSON.parse` does above the limit, computed with Node 20:

| Text from the server | `JSON.parse` | `parseRpcJson` (R22) |
| --- | --- | --- |
| `9007199254740991` | `9007199254740991` | number `9007199254740991` |
| `9007199254740993` | `9007199254740992` (1 atom lost) | string `"9007199254740993"` |
| `100000000000000001` | `100000000000000000` (1 atom lost) | string `"100000000000000001"` |

### 7.3 The path of an amount at this commit

PR #391 (merged 2026-12-01, commit `6b45fa224`, an ancestor of this commit) moved the wallet to exact integers. The path is:

1. **Typed input to atoms** (R21): string arithmetic to a `BigInt`.
2. **Server to wallet** (R22): unsafe integers arrive as decimal strings.
3. **Wallet arithmetic**: `BigInt`. A balance is displayed by `formatBalance`, which divides by `1,000,000n` and groups the whole part with en-US separators.
4. **Wallet to server and wallet to module** (R23): `BigInt` is written as an unquoted JSON integer. The Rust side parses it into `u64` exactly.
5. **Module to wallet** (R25): integers above `MAX_SAFE` come back as `BigInt`.

### 7.4 Worked examples

Each line was computed by running the code at this commit.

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

### 7.5 What PR #466 changes, and what this commit does

`parse_rpc_response` is an export of the module that parses a raw RPC response and returns `{ok, result, error}`.

- **At this commit** (`crates/wallet_wasm/src/lib.rs`, lines 1010 to 1016) it serialises `result` back to text and calls the browser's `JSON.parse`. An integer above `MAX_SAFE` in the result is rounded as in Section 7.2: `100000000000000001` becomes `100000000000000000`. No error is raised.
- **After PR #466** (merged to `main` 2026-12-02 as `5b7640b34`, not in this commit) it converts `result` with `serde_value_to_js_lossless`, so the same integer is returned as the `BigInt` `100000000000000001n`. The same pull request changes `serde_value_to_js_lossless` to define object properties instead of assigning them, so a key named `__proto__` in server data cannot change an object's prototype, and it rebuilds both WASM bundles (new SHA-256 `e66bb1cc…bd75fe63`).

Neither user interface calls `parse_rpc_response` at this commit; both parse responses in JavaScript with `parseRpcJson`. The defect is reachable only by other callers of the module (open item W6).

### 7.6 Places that still use JavaScript numbers

- **Sequence numbers and block heights.** `Number(account.sequence) + 1` and the FastPay recovery heights are checked with `Number.isSafeInteger` and the operation is refused if the check fails. The FastPay deposit's `valid_through_height` (`block_height + 100`) is not checked.
- **FastPay order nonce.** `Date.now() * 1000`, about `1.8 × 10^15`, below `MAX_SAFE`.
- **Trust line limit.** `buildTrustSetOperation` requires `limit` to be a positive safe integer: `trust_set limit must be a positive safe integer`. A holder cannot set a limit above `MAX_SAFE` atoms from the web app (open item W11).
- **Issued-asset decimals.** Finding W4.

## 8. Differences between the old spec and the code

The old spec is `docs/specs/web-wallet.md`. It is a build plan written before the code. Every gate in it is still an unticked box. These are the places where it and the code disagree.

| # | Old spec says | Code at this commit |
| --- | --- | --- |
| D1 | Chain id `postfiat-wan-devnet`, genesis hash `231b1cfb…` | Web: `postfiat-wan-devnet-2`, genesis hash `ce22ca8c…` (`wallet-web/src/lib/utils.js:179`). Extension: still `postfiat-wan-devnet` (W1) |
| D2 | Vault in IndexedDB "with localStorage fallback" | IndexedDB only. No fallback |
| D3 | IndexedDB holds `wallet_metadata`, `tx_history_cache`, `settings`; the send flow ends by updating a local history cache | Two object stores, `vaults` and `settings`. No history cache |
| D4 | Components `WalletView`, `SendTransfer`, `SendAsset`, `OfferBook`, `TransactionHistory`, `Settings`, `SwapView`, `BridgeView`, `NavSnapshot` | None of these files exists. The components are `WalletHome`, `Send`, `Activity`, `More`, `Swap`, `Bridge`, `BridgeWithdraw`, `NavList`, `NavDetail` and others |
| D5 | Amount input is a positive integer | A decimal PFT amount, converted by R21 |
| D6 | A transfer falls back to `mempool_submit_signed_transfer` if the finality method is unavailable | No fallback (R16). The extension uses the plain method only |
| D7 | A memo payment is submitted with `mempool_submit_signed_payment_v2` | `mempool_submit_signed_payment_v2_finality` |
| D8 | `account_assets` takes `address`; the asset submit takes `signed_asset_json` | `account`; `signed_asset_transaction_json` |
| D9 | CSP is `script-src 'self' 'wasm-unsafe-eval'; object-src 'none'` | A longer policy, in production builds and the preview server only (Section 4) |
| D10 | "Rate limiting. Min 3s between sign attempts" as a general requirement | The Send screen only |
| D11 | The extension supports cross-app signing through `externally_connectable` | The manifest has no `externally_connectable` (R18) |
| D12 | Mnemonic support, NFT transactions and escrow transactions are out of scope | The module exports BIP-39 derivation (unused by the screens), NFT signing and escrow signing; the web app has an escrow send path |
| D13 | Numbers: nothing stated | Section 7 |
| D14 | "The server never sees seeds" stated as satisfied by design | True of the code as written (R10 adds a runtime guard), subject to limit 1 |

Two supporting documents also disagree with the code. `docs/specs/wallet-mnemonic-design.md` says no BIP-39 code exists in `crates/`; `crates/wallet_wasm/src/unified_kdf.rs` has it, and that code does not do the word-list and checksum validation the design asks for. `docs/specs/chrome-wallet.md` says PBKDF2 uses 100,000 iterations, that the background worker holds the decrypted seed, that the manifest has `host_permissions`, and that there is a `content_scripts` directory; the code uses 310,000, the worker holds no seed, and the manifest and the tree have neither.

## 9. Formal model

There is none, and the component keeps `proof_not_applicable`. Most of this component is user interface, storage and transport, where the rules are about which browser API is called.

One rule is decidable and small enough to model: **R21 with R24**, the function from a decimal string to atoms. A model would state that the result is the exact value rounded half up at the sixth decimal, that it is never above `MAX_U64` when accepted, and that `formatAmountInput` followed by `pftToAtoms` returns the same atoms. This is recorded as open item W15 and nothing has been written.

## 10. Open items and findings

Every item was found by reading or running the code at this commit. Severity is the author's reading, on this scale. **High:** funds can be sent in the wrong amount or to an address the key cannot spend from, or the user is locked out of a stored vault. **Medium:** a check or a test is missing; nothing is lost unless a second fault occurs. **Low:** hygiene, or a limit with no loss.

| # | Item | Where | Severity |
| --- | --- | --- | --- |
| W1 | The extension's chain id is the constant `postfiat-wan-devnet`. The same seed gives a different address than in the web app (Section 3.2), and a quote from a `postfiat-wan-devnet-2` server is refused by R12. The extension cannot send on the current network. | `wallet-extension/popup/popup.js:17` | high |
| W2 | Extension backup import keeps only `salt`, `iv` and `ciphertext` and drops `iterations`. By R7 the vault is then decrypted with 100,000 iterations. A backup exported from a vault made by the current extension (310,000) cannot be unlocked after import; the popup reports `Wrong passphrase`. Reproduced with `KeyStore` in Node: decryption of the stripped blob fails. The seed is not lost if the user still has the hex seed. | `wallet-extension/popup/popup.js:559` | high |
| W3 | Extension unlock uses the stored address without comparing it to the derived one. An imported backup file with a changed address makes the popup display, as the receive address, an address the key does not control. Signing is still refused by R11. | `wallet-extension/popup/popup.js:237` | high |
| W4 | The web app treats every issued asset as having six decimals. `formatAssetBalance` ignores its asset argument and the Send screen converts the typed amount with `pftToAtoms`. Assets carry their own `precision` (`crates/types/src/account_owned_asset_types.rs`). For an asset with precision 2, typing `1` signs 1,000,000 atoms, which is 10,000 units. The review screen shows the typed text. | `wallet-web/src/lib/utils.js:48`, `wallet-web/src/components/Send.jsx:316` and `:338` | high |
| W5 | The signed fee is the server's `minimum_fee` with no upper bound in JavaScript or in the module. The Send screen shows it before the user confirms. Flows that send without a review screen, such as the 1-atom self-transfer of `publishPublicKey`, sign it unseen. | `crates/wallet_wasm/src/lib.rs:369`, `wallet-web/src/lib/tx-builder.js:712` and `:781` | medium |
| W6 | `parse_rpc_response` rounds integers above `MAX_SAFE` (Section 7.5). Fixed by PR #466, which this commit does not contain. | `crates/wallet_wasm/src/lib.rs:1010` | medium; closed on `main` |
| W7 | The BIP-39 path accepts any 12 to 24 words: no word-list check and no checksum check. A mistyped phrase derives a different wallet without an error. The path is not reachable from either user interface. | `crates/wallet_wasm/src/unified_kdf.rs:140` | medium |
| W8 | `genesis_hash` and `protocol_version` in a transfer quote are signed as received. A wrong value produces a transaction for another network domain; this spec does not state what validators do with it. | `crates/wallet_wasm/src/lib.rs:365`, `wallet-web/src/lib/tx-builder.js:708` | low |
| W9 | The web and extension backup files have different shapes and the web vault has no `iterations` field. Neither wallet can read the other's backup. | `wallet-web/src/App.jsx:728`, `wallet-extension/popup/popup.js:520` | low |
| W10 | Only the swap-intent, NFT, identity and credential exports wrap the backup in a zeroizing type. `wallet_sign_transfer`, `wallet_sign_payment_v2`, the asset, escrow, offer and FastPay exports take `&str` and leave the parsed seed to the allocator. | `crates/wallet_wasm/src/lib.rs:331` to `:688` | low |
| W11 | A trust line limit above `MAX_SAFE` atoms cannot be set from the web app. | `wallet-web/src/lib/tx-builder.js:232` | low |
| W12 | At this commit `serde_value_to_js_lossless` assigns object keys with `Reflect::set`, so a key named `__proto__` sets the prototype of the returned object. Changed by PR #466. | `crates/wallet_wasm/src/lib.rs:190` | low; closed on `main` |
| W13 | Evidence gaps, complete against Section 2.1. No test at all: R1, R4, R8, R13, R14, R17, R18, R19, R25. Half untested: the WASM check of R11; the transfer checks of R12; the web side of R5 (no encrypt-then-decrypt test), R6 (the test reads source text) and R20; the extension side of R9. No test pins a seed to an address (R2, R3). No test at this commit loads the shipped WASM binary. The extension tests run in no CI workflow. | Section 2.1 | medium |
| W14 | The extension's background lock flag and idle timer protect nothing: the popup never reads the flag to grant access and never sends `poke`. | `wallet-extension/background.js`, `wallet-extension/popup/popup.js:90` | low |
| W15 | No formal model of amount parsing (Section 9). | — | low |
| W16 | Number handling in the market, bridge, private-payment and Ethereum code of `wallet-web` was not audited for this spec. | Section 1.2 | medium |
| W17 | The old spec and two supporting documents are out of date (Section 8). | `docs/specs/` | low |
| W18 | A typed PFT amount with more than six decimals is rounded half up, not refused, and the review screen shows the typed text. The signed amount can exceed the typed amount by up to half an atom. | `wallet-web/src/lib/utils.js:103` | low |
| W19 | The extension submits with the plain mempool method and shows `Confirmed!` for any receipt whose `accepted` is truthy. The web app requires the finality method and `accepted === true` (R16). | `wallet-extension/popup/popup.js:368` and `:389` | low |

## 11. How to check this spec

```bash
# Rust: the module's 12 tests, and the SDK test that restores an identity and signs a quoted transfer
cargo test -p postfiat-wallet-wasm
cargo test -p postfiat-rpc-sdk --lib wallet_sdk_creates_identity

# Web wallet (npm ci first, or vite-security.test.js cannot load)
cd wallet-web && npm ci && npm test

# Extension (no dependencies)
cd wallet-extension && npm test

# The two shipped binaries are identical and match the pinned hash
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

# Section 7.5: is PR #466 in the commit you are reading?
git merge-base --is-ancestor 5b7640b34 HEAD && echo "contains PR #466" || echo "before PR #466"

# The extension manifest (R18)
cat wallet-extension/manifest.json
```

## 12. History

| Date | Change | Reference |
| --- | --- | --- |
| 2026-05-21 | Mnemonic design written. It is a design only. | `docs/specs/wallet-mnemonic-design.md` |
| 2026-08-01 | The old web wallet spec is amended to say the implementation has moved past it. | `docs/specs/web-wallet.md` |
| 2026-12-01 | Genesis supply becomes configurable up to 100 billion PFT. The web app, the extension and the module's return path move to exact integers. | PR #391, `6b45fa224` |
| 2026-12-02 | `parse_rpc_response` is made exact and object keys are defined, not assigned. Merged to `main`; not in the commit this spec describes. | PR #466, `5b7640b34` |
| 2026-12-02 | This spec is written. It replaces `docs/specs/web-wallet.md` as the spec of the `wallet` component. The old document stays as a supporting document. | this document, v1 |
