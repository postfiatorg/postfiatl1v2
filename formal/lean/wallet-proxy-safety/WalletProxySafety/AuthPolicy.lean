/-
  Hand-written model of HTTP/RPC fail-closed authorization, non-loopback exposure
  guards, local-session gating, and mutation admission bounds from
  `wallet-proxy/server.js`.

  This is a model, not verification of the JavaScript code. See `README.md`.
-/

namespace WalletProxySafety

/-- HTTP methods classified by `httpRequestRequiresAuth`. -/
inductive HttpMethod where
  | get
  | head
  | post
  | other
  deriving DecidableEq, Repr

/-- The 7 explicitly classified public read-only HTTP POST paths in `wallet-proxy/server.js`. -/
def publicReadOnlyPostPaths : List String := [
  "/api/shielded-nav-swap/quote",
  "/api/shielded-nav-swap/preflight",
  "/api/navswap/planner-inputs",
  "/api/navswap/quotes",
  "/api/navswap/readiness",
  "/api/navswap/actions/prepare",
  "/api/navswap/actions/prepare-batch"
]

/-- Sensitive GET paths that require proxy authentication in `wallet-proxy/server.js`. -/
def isAuthRequiredGetPath (pathname : String) : Bool :=
  pathname == "/api/bridge/jobs" ||
  pathname == "/api/bridge/withdrawals" ||
  pathname == "/api/a666-roundtrip/status" ||
  pathname == "/api/pftl-private-swap/readiness" ||
  pathname.startsWith "/api/pftl-private-swap/jobs/"

/-- Models `httpRequestRequiresAuth` in `wallet-proxy/server.js` (fail-closed on POST). -/
def httpRequestRequiresAuth (method : HttpMethod) (pathname : String) : Bool :=
  match method with
  | .get => isAuthRequiredGetPath pathname
  | .post => !(pathname ∈ publicReadOnlyPostPaths)
  | _ => false

/-- Removed legacy public RPC methods (`REMOVED_PUBLIC_RPC_METHODS` in `wallet-proxy/server.js`). -/
def removedPublicRpcMethods : List String := [
  "wallet_sign_owned_transfer",
  "wallet_sign_owned_unwrap"
]

/-- Explicit public read-only JSON-RPC methods (`PUBLIC_READ_RPC_METHODS` in `wallet-proxy/server.js`). -/
def publicReadRpcMethods : List String := [
  "status", "fee", "validators", "server_info",
  "account", "account_assets", "account_lines", "account_tx",
  "asset_info", "fx_fix_list", "fx_fix_info", "fx_fix_reservation_info",
  "asset_orchard_action_status", "private_readiness", "private_pool_snapshot",
  "private_pool_page", "asset_orchard_private_egress_binding", "external_lane_info",
  "fx_fix_quote", "vault_bridge_route", "vault_bridge_status",
  "navcoin_bridge_routes", "navcoin_bridge_supply_status", "nav_reserve_proof_status",
  "escrow_info", "owned_objects", "owned_recovery_capabilities",
  "owned_certificate", "owned_recovery_status", "owned_fence_status",
  "fastpay_recovery_committee", "blocks", "receipt", "mempool",
  "transfer_fee_quote", "asset_fee_quote", "escrow_fee_quote",
  "nft_fee_quote", "offer_fee_quote", "atomic_swap_fee_quote"
]

/-- Models `rpcRequestRequiresAuth` in `wallet-proxy/server.js` (fail-closed default). -/
def rpcRequestRequiresAuth (method : String) : Bool :=
  !(method ∈ publicReadRpcMethods)

/-- Models `isLoopbackHost` in `wallet-proxy/server.js`. -/
def isLoopbackHost (host : String) : Bool :=
  host == "127.0.0.1" || host == "::1"

/-- Models `isLoopbackRemoteAddress` in `wallet-proxy/server.js`. -/
def isLoopbackRemoteAddress (addr : String) : Bool :=
  addr == "127.0.0.1" || addr == "::1" || addr == "::ffff:127.0.0.1"

/-- Models `validateProxyExposureConfig` in `wallet-proxy/server.js`. -/
def validExposureConfig (listenHost : String) (allowedOrigins : List String) (tokenCount : Nat) : Bool :=
  isLoopbackHost listenHost || (tokenCount > 0 && !allowedOrigins.isEmpty)

/-- Models `validateLocalSessionConfig` in `wallet-proxy/server.js`. -/
def validLocalSessionConfig (listenHost : String) (principal : String) (configuredPrincipals : List String) : Bool :=
  if principal.isEmpty then true
  else isLoopbackHost listenHost && (principal ∈ configuredPrincipals)

/-- Models `localSessionRequestAllowed` in `wallet-proxy/server.js`. -/
def localSessionRequestAllowed
    (listenHost : String) (localPrincipal : String)
    (remoteAddr : String) (authorityOk : Bool) (secFetchSite : String) : Bool :=
  !localPrincipal.isEmpty &&
  isLoopbackHost listenHost &&
  isLoopbackRemoteAddress remoteAddr &&
  authorityOk &&
  secFetchSite == "same-origin"

/-- Models mutation admission state (`acquireMutationAdmission` in `wallet-proxy/server.js`). -/
structure AdmissionState where
  rateLimit : Nat
  concurrencyCap : Nat
  active : Nat
  principalCount : Nat
  deriving DecidableEq, Repr

/-- Attempts to acquire one mutation admission slot for `principal`. -/
def acquireAdmission (st : AdmissionState) (principal : String) : Option AdmissionState :=
  if principal.trim.isEmpty then none
  else if st.principalCount ≥ st.rateLimit then none
  else if st.active ≥ st.concurrencyCap then none
  else some { st with active := st.active + 1, principalCount := st.principalCount + 1 }

/-- Releases one active mutation admission slot (saturating at 0). -/
def releaseAdmission (st : AdmissionState) : AdmissionState :=
  { st with active := st.active - 1 }

theorem post_unclassified_requires_auth (pathname : String)
    (hNotPublic : pathname ∉ publicReadOnlyPostPaths) :
    httpRequestRequiresAuth .post pathname = true := by
  simp [httpRequestRequiresAuth, hNotPublic]

theorem rpc_nonpublic_requires_auth (method : String)
    (hNotPublic : method ∉ publicReadRpcMethods) :
    rpcRequestRequiresAuth method = true := by
  simp [rpcRequestRequiresAuth, hNotPublic]

theorem removed_rpc_methods_require_auth :
    ∀ m ∈ removedPublicRpcMethods, rpcRequestRequiresAuth m = true := by
  decide

theorem validLocalSessionConfig_requires_loopback_and_known
    (listenHost principal : String) (configuredPrincipals : List String)
    (hnonempty : principal.isEmpty = false)
    (hvalid : validLocalSessionConfig listenHost principal configuredPrincipals = true) :
    isLoopbackHost listenHost = true ∧ principal ∈ configuredPrincipals := by
  unfold validLocalSessionConfig at hvalid
  simp only [hnonempty, Bool.false_eq_true, ↓reduceIte, Bool.and_eq_true, decide_eq_true_eq] at hvalid
  exact hvalid

theorem nonloopback_requires_tokens_and_origins
    (listenHost : String) (allowedOrigins : List String) (tokenCount : Nat)
    (hNonLoopback : isLoopbackHost listenHost = false)
    (hValid : validExposureConfig listenHost allowedOrigins tokenCount = true) :
    tokenCount > 0 ∧ allowedOrigins ≠ [] := by
  simp only [validExposureConfig, hNonLoopback, Bool.false_or, Bool.and_eq_true,
    decide_eq_true_eq, Bool.not_eq_true', List.isEmpty_eq_false_iff] at hValid
  exact hValid

theorem local_session_forbidden_nonloopback_host
    (listenHost localPrincipal remoteAddr secFetchSite : String) (authorityOk : Bool)
    (hNonLoopback : isLoopbackHost listenHost = false) :
    localSessionRequestAllowed listenHost localPrincipal remoteAddr authorityOk secFetchSite = false := by
  simp [localSessionRequestAllowed, hNonLoopback]

theorem local_session_forbidden_nonloopback_remote
    (listenHost localPrincipal remoteAddr secFetchSite : String) (authorityOk : Bool)
    (hNonLoopback : isLoopbackRemoteAddress remoteAddr = false) :
    localSessionRequestAllowed listenHost localPrincipal remoteAddr authorityOk secFetchSite = false := by
  simp [localSessionRequestAllowed, hNonLoopback]

theorem local_session_requires_same_origin
    (listenHost localPrincipal remoteAddr secFetchSite : String) (authorityOk : Bool)
    (hAllowed : localSessionRequestAllowed listenHost localPrincipal remoteAddr authorityOk secFetchSite = true) :
    secFetchSite = "same-origin" := by
  simp only [localSessionRequestAllowed, Bool.and_eq_true, beq_iff_eq] at hAllowed
  exact hAllowed.2

theorem admission_rejects_empty_principal (st : AdmissionState) (principal : String)
    (hEmpty : principal.trim.isEmpty = true) :
    acquireAdmission st principal = none := by
  simp [acquireAdmission, hEmpty]

theorem admission_rejects_rate_exceeded (st : AdmissionState) (principal : String)
    (hRate : st.principalCount ≥ st.rateLimit) :
    acquireAdmission st principal = none := by
  unfold acquireAdmission
  split
  · rfl
  · simp [hRate]

theorem admission_rejects_concurrency_exceeded (st : AdmissionState) (principal : String)
    (hConc : st.active ≥ st.concurrencyCap) :
    acquireAdmission st principal = none := by
  unfold acquireAdmission
  split
  · rfl
  · split
    · rfl
    · simp [hConc]

theorem admission_preserves_bounds (st next : AdmissionState) (principal : String)
    (hAcquire : acquireAdmission st principal = some next) :
    next.active ≤ next.concurrencyCap ∧ next.principalCount ≤ next.rateLimit := by
  unfold acquireAdmission at hAcquire
  split at hAcquire
  · contradiction
  · split at hAcquire
    · contradiction
    · split at hAcquire
      · contradiction
      · injection hAcquire with hEq
        subst hEq
        dsimp only
        omega

theorem release_preserves_concurrency_bound (st : AdmissionState)
    (hBound : st.active ≤ st.concurrencyCap) :
    (releaseAdmission st).active ≤ (releaseAdmission st).concurrencyCap := by
  simp only [releaseAdmission]
  omega

end WalletProxySafety
