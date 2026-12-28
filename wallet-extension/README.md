# PostFiat Wallet — Chrome Extension

A post-quantum self-custody wallet for the PostFiat L1 v2 blockchain. All cryptographic
operations (ML-DSA-65 keygen, signing, address derivation) happen client-side in the
browser via WebAssembly. No keys ever leave the browser.

## Architecture

```
Browser Extension (Chrome MV3)
├── WASM Core (Rust → wasm-pack)
│   ├── ML-DSA-65 keygen/signing (fips204 crate, pure Rust)
│   ├── SHA3-384 address derivation
│   └── RPC request/response builders
├── WebSocket Proxy (Node.js)
│   └── Bridges browser WS ↔ raw TCP RPC server
└── Chrome Storage (encrypted at rest)
    └── AES-256-GCM via Web Crypto API
```

## Install (Developer Mode)

1. **Start the WebSocket proxy:**
   ```bash
   cd wallet-proxy
   npm install
   node server.js  # listens on :8080, forwards to testnet RPC
   ```

   For a local node:
   ```bash
   LISTEN_PORT=8081 RPC_HOST=127.0.0.1 RPC_PORT=27651 node server.js
   ```

2. **Load the extension:**
   - Open `chrome://extensions`
   - Enable "Developer mode" (top right toggle)
   - Click "Load unpacked"
   - Select the `wallet-extension/` directory
   - The PostFiat Wallet icon should appear in your toolbar

3. **Create a wallet:**
   - Click the extension icon
   - Enter an encryption passphrase of at least 10 characters
   - Click "Create Wallet"
   - **SAVE YOUR SEED** — it's your only recovery method
   - Check "I have saved my seed" and click Create again

## Wallet network and backup restore

New wallets and raw seed imports use `postfiat-wan-devnet-2`, including offline.
Import Backup File restores an encrypted wallet with its original passphrase.
On unlock, the extension verifies the stored address against the decrypted seed
and shows the signing network. A wallet created on `postfiat-wan-devnet` keeps
its original address and signs only on that network. Importing the same raw
seed into a separate profile derives its current-network address. Balances
stay with their original network and address.

The popup displays the chain ID and full genesis hash. It compares both with
the reviewed quote before signing. A legacy or custom-domain wallet with no
trusted genesis pin can unlock immediately. Enter the genesis hash from its
independent network configuration once to enable signing. A restored file is
staged until its passphrase decrypts it and its derived address matches.

## Cryptographic Parameters

| Parameter | Value |
|-----------|-------|
| Signature algorithm | ML-DSA-65 (FIPS 204, post-quantum) |
| Public key | 1952 bytes (3904 hex chars) |
| Signature | 3309 bytes (6618 hex chars) |
| Address | 42 chars (`pf` + 40 hex chars) |
| Key derivation | SHA3-384 domain-separated, truncate to 32 bytes |
| Encryption at rest | AES-256-GCM with Argon2id (64 MiB, three passes, four lanes) |

## RPC Methods Used

| Method | Purpose |
|--------|---------|
| `status` | Chain height, chain ID, validator count |
| `fee` | Transfer fee parameters |
| `account` | Wallet balance and sequence |
| `account_tx` | Transaction history |
| `transfer_fee_quote` | Get fee quote before signing |
| `mempool_submit_signed_transfer` | Submit signed transfer |
| `receipts` | Poll for transaction receipt |
| `validators` | Validator registry |

## Security

- **CSP:** `script-src 'self' 'wasm-unsafe-eval'; object-src 'none'` — no inline scripts, no remote scripts
- **Permissions:** Only `storage` — no tabs, cookies, or webRequest
- **Seed encryption:** Argon2id v19 and AES-256-GCM. Legacy PBKDF2 vaults upgrade on verified unlock. Export a new backup to protect the file with Argon2id.
- **Auto-lock:** Configurable 5/15/30/60 minute timeout, clears decrypted seed from memory
- **No plaintext seed** stored in chrome.storage at any point
- **No eval()** in any JavaScript file

## File Layout

```
wallet-extension/
├── manifest.json          # MV3 manifest
├── background.js          # Service worker (auto-lock, unlocked state)
├── popup/
│   ├── popup.html         # Wallet UI
│   └── popup.js           # Wallet logic
├── lib/
│   ├── rpc-client.js      # WebSocket RPC client
│   ├── keystore.js        # AES-256-GCM encryption + chrome.storage
│   └── tx-builder.js       # Quote → sign → submit → poll flow
├── wasm/
│   ├── postfiat_wallet_wasm.js     # WASM JS bindings
│   └── postfiat_wallet_wasm_bg.wasm  # Compiled Rust → WASM
└── icons/
    ├── icon16.png
    ├── icon48.png
    └── icon128.png
```

## Building WASM from Source

```bash
cd /path/to/postfiatl1v2
wasm-pack build crates/wallet_wasm --target web --out-dir pkg
cp crates/wallet_wasm/pkg/postfiat_wallet_wasm.js wallet-extension/wasm/
cp crates/wallet_wasm/pkg/postfiat_wallet_wasm_bg.wasm wallet-extension/wasm/
```

WASM binary size: ~377 KB
