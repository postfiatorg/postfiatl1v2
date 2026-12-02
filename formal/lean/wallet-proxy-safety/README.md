# Wallet Proxy Safety: Lean 4 model and proofs

This package is a hand-written Lean 4 model of the fail-closed HTTP/RPC
authorization boundary, non-loopback exposure guards, local-session checks,
mutation admission bounds, and durable FastPay certificate outbox state machine
from `wallet-proxy/server.js` and `wallet-proxy/fastpay-certificate-outbox.js`.

Run it with Lean 4.20.0:

```bash
cd formal/lean/wallet-proxy-safety
lake build --wfail
lake exe wallet_proxy_safety_check
```

Or run the repository checker from the repository root (with `LEAN4CHECKER` set
to the pinned `lean4checker v4.20.0` binary from `formal/lean/lean4checker.sha256`):

```bash
python3 scripts/check-lean-formal-proofs
```

`lean-check.toml` pins the SHA-256 fingerprint of every theorem statement and
every transitively referenced package-local definition for
`scripts/check-lean-formal-proofs`. Zero `sorry`, zero `admit`, zero
`native_decide`, zero custom axioms.

## Scope: what this does and does not show

**It is a model, not the code.** Every definition was written by hand from
`wallet-proxy/server.js` and `wallet-proxy/fastpay-certificate-outbox.js` (at
`superstructure/manifests` `bf29d01d7`). Nothing links the Lean model
mechanically to the JavaScript source: no code extraction, no generated code,
and no differential test. If the JavaScript changes, this model does not
automatically update.

**Known simplifications compared to JavaScript:**

- **Static route and method lists:** `AuthPolicy.lean` models the 7 public
  read-only POST paths, 5 static sensitive GET path checks (regex-matched
  `/api/navcoin/<route>/(export-jobs|return-jobs)` is omitted from the model),
  and the 40 unique public read-only JSON-RPC methods in `wallet-proxy/server.js`
  (`ATOMIC_QUOTE_METHOD` aliases `"atomic_swap_fee_quote"`). Note that
  `localSessionRequestAllowed` abstracts `localSessionAuthorityAllowed` to a
  `Bool` (`authorityOk`), and `removed_rpc_methods_require_auth` models
  `rpcRequestRequiresAuth` returning `true` for removed methods, whereas
  `server.js` intercepts removed methods earlier and unconditionally rejects
  them with `proxy_method_removed` before authentication.
- **Single-principal admission window:** `AuthPolicy.lean` models the rate and
  concurrency checks for one active principal window (`acquireAdmission`,
  `releaseAdmission`); multi-principal map eviction, wall-clock window reset,
  and constant-time token comparison (`crypto.timingSafeEqual`) are omitted.
- **Outbox persistence and v3 ack verification omitted:**
  `CertificateOutbox.lean` models the pending/completed disjointness,
  idempotent enqueue, conflict rejection, capacity bound, and terminal-before-complete
  state machine of `FastpayCertificateOutbox`. Disk fsync/rename atomicity,
  TTL compaction, 16 MiB file size caps, and v3 signed acknowledgement quorum
  checks (`validateTerminalResult`) are outside the model.
- **Transport, TLS, Caddy, and job drivers omitted:** WebSocket framing,
  `ws` library behavior, Caddy reverse-proxy config (`wallet-caddy/`), static
  file `realpath` checks, ML-DSA-65 native sessions (`native-session.js`), and
  NAVSwap/bridge relay drivers are outside this package.

## Main proved properties

### `WalletProxySafety/AuthPolicy.lean`
- `post_unclassified_requires_auth`: any HTTP `POST` path outside
  `publicReadOnlyPostPaths` requires authentication.
- `rpc_nonpublic_requires_auth`: any JSON-RPC method outside
  `publicReadRpcMethods` requires authentication.
- `removed_rpc_methods_require_auth`: removed legacy wallet signing methods
  (`wallet_sign_owned_transfer`, `wallet_sign_owned_unwrap`) always require
  authentication under `rpcRequestRequiresAuth` (and are rejected pre-auth in
  `server.js`).
- `validLocalSessionConfig_requires_loopback_and_known`: configuring a non-empty
  `WALLET_PROXY_LOCAL_SESSION_PRINCIPAL` requires a loopback `LISTEN_HOST` and
  membership in `WALLET_PROXY_API_TOKENS`.
- `nonloopback_requires_tokens_and_origins`: non-loopback `LISTEN_HOST` is
  valid only with at least one API token and a non-empty `ALLOWED_ORIGINS` list.
- `local_session_forbidden_nonloopback_host`,
  `local_session_forbidden_nonloopback_remote`,
  `local_session_requires_same_origin`: automatic local sessions fail closed
  unless `LISTEN_HOST` and remote address are loopback and `Sec-Fetch-Site` is
  `"same-origin"`.
- `admission_rejects_empty_principal`, `admission_rejects_rate_exceeded`,
  `admission_rejects_concurrency_exceeded`, `admission_preserves_bounds`,
  `release_preserves_concurrency_bound`: mutation admission never exceeds the
  per-principal rate limit or global concurrency cap.

### `WalletProxySafety/CertificateOutbox.lean`
- `initOutbox_valid`: an empty outbox satisfies `ValidOutbox`.
- `enqueue_rejects_pending_conflict`: re-enqueueing an existing pending
  `certificateId` with a different `method` or `operationDigest` is rejected.
- `enqueue_idempotent_pending`: re-enqueueing with matching `(method, operationDigest)`
  leaves state unchanged.
- `enqueue_rejects_when_full`: enqueueing a new certificate at `maxPending` is
  rejected.
- `enqueue_preserves_valid`, `markTerminal_preserves_valid`,
  `complete_preserves_valid`: every transition preserves `ValidOutbox` (unique
  and disjoint pending/completed IDs, every completed record has a terminal
  digest, and pending length `≤ maxPending`).
- `markTerminal_rejects_digest_conflict`: overwriting an existing terminal
  digest with a different value is rejected.
- `complete_requires_terminal`: a pending certificate without a terminal result
  cannot move to `completed`.
