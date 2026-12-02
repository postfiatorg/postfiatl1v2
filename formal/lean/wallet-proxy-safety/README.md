# Wallet Proxy Safety: Lean 4 model and proofs

This package is a hand-written Lean 4 model of the fail-closed HTTP/RPC
authorization boundary, non-loopback exposure guards, local-session checks,
per-principal mutation admission bounds, and durable FastPay certificate outbox
state machine from `wallet-proxy/server.js` and
`wallet-proxy/fastpay-certificate-outbox.js`.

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
- **Case-sensitive comparisons vs. JS lowercasing:** `isLoopbackRemoteAddress`
  and `localSessionRequestAllowed` compare `remoteAddr` and `secFetchSite`
  case-sensitively in Lean, whereas `wallet-proxy/server.js:226,268` lowercases
  both inputs before comparing.
- **Admission release guard and map eviction:** `AuthPolicy.lean` models
  per-principal fixed-window counters (`windows : List (String × PrincipalWindow)`)
  and the global concurrency cap (`active ≤ concurrencyCap`). Unlike
  `wallet-proxy/server.js:748-756`, where each returned `release()` closure is
  guarded by a one-shot `released` boolean flag, `releaseAdmission` in Lean is
  an unguarded saturating decrement. Constant-time token comparison
  (`crypto.timingSafeEqual`) and memory eviction of expired principal entries
  are also outside the model.
- **Outbox retention window, compaction, persistence, and v3 acks omitted:**
  `CertificateOutbox.lean` models pending/completed disjointness, idempotent
  enqueue, conflict rejection, capacity bound, and terminal-before-complete in
  memory without TTL/cap compaction. In JavaScript, `complete()` calls
  `compact()` (`wallet-proxy/fastpay-certificate-outbox.js:342,353-374`), so
  completed-ID conflict rejection holds **only while the completed record
  remains inside the retention window** (7 days / 1024 entries); once compacted
  out, the same `certificate_id` with a different operation is accepted by
  `enqueue()` (`fastpay-certificate-outbox.js:243-262`). Disk fsync/rename
  atomicity, 16 MiB file size caps, and v3 signed acknowledgement quorum checks
  (`validateTerminalResult`) are also outside the model.
- **Transport, TLS, Caddy, and job drivers omitted:** WebSocket framing,
  `ws` library behavior, Caddy reverse-proxy config (`wallet-caddy/`), static
  file `realpath` checks, ML-DSA-65 native sessions (`native-session.js`),
  `private-actions.js`, and NAVSwap/bridge relay drivers are outside this
  package.

## Main proved properties

### `WalletProxySafety/AuthPolicy.lean`
- `named_mutating_post_paths_require_auth`: `decide` verification that all 14
  named mutating HTTP `POST` routes from `navswap-persistence-http.js` are
  absent from `publicReadOnlyPostPaths` and require authentication.
- `named_mutating_rpc_methods_require_auth`: `decide` verification that all 9
  named mutating/sensitive JSON-RPC methods (`owned_sign_v3`, `owned_apply_v3`,
  `owned_unwrap_sign_v3`, `owned_unwrap_apply_v3`, `private_action_submit`,
  `private_action_receipt`, `private_account_lines`, `private_pool_receipts`,
  `consensus_v2_timeout_vote`) are absent from `publicReadRpcMethods` and
  require authentication.
- `removed_rpc_methods_require_auth`: `decide` verification that removed legacy
  wallet signing methods (`wallet_sign_owned_transfer`,
  `wallet_sign_owned_unwrap`) require authentication under
  `rpcRequestRequiresAuth` (and are rejected pre-auth in `server.js`).
- `admission_preserves_valid`: acquiring an admission slot preserves
  `AdmissionState.Valid` (`active ≤ concurrencyCap` and every principal's window
  count `≤ rateLimit`) and leaves every other principal's window untouched.
- `release_preserves_valid`: releasing an admission slot preserves
  `AdmissionState.Valid`.

### `WalletProxySafety/CertificateOutbox.lean`
- `initOutbox_valid`: an empty outbox satisfies `ValidOutbox`.
- `enqueue_idempotent_pending`: re-enqueueing an existing pending certificate
  with matching `(method, operationDigest)` leaves state unchanged.
- `enqueue_preserves_valid`, `markTerminal_preserves_valid`,
  `complete_preserves_valid`: every transition preserves `ValidOutbox` (unique
  and disjoint pending/completed IDs, every completed record has a terminal
  digest, and pending length `≤ maxPending`).

## Guard checks

The following theorems are definitional or one-step unfoldings of guards:

- `post_unclassified_requires_auth`, `rpc_nonpublic_requires_auth`: definitional
  fail-closed properties for any path/method absent from the allowlist.
- `validLocalSessionConfig_requires_loopback_and_known`,
  `nonloopback_requires_tokens_and_origins`: config-guard unfoldings.
- `local_session_forbidden_nonloopback_host`,
  `local_session_forbidden_nonloopback_remote`,
  `local_session_requires_same_origin`: local-session guard unfoldings.
- `admission_rejects_empty_principal`, `admission_rejects_rate_exceeded`,
  `admission_rejects_concurrency_exceeded`: admission guard unfoldings.
- `enqueue_rejects_pending_conflict`, `enqueue_rejects_when_full`,
  `markTerminal_rejects_digest_conflict`, `complete_requires_terminal`:
  single-step outbox guard unfoldings.
