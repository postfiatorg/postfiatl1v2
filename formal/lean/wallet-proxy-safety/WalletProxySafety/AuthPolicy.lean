/-
  Hand-written model of HTTP/RPC fail-closed authorization, non-loopback exposure
  guards, local-session gating, and per-principal mutation admission bounds from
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

/-- Named mutating HTTP POST routes handled in `wallet-proxy/navswap-persistence-http.js`. -/
def namedMutatingPostPaths : List String := [
  "/api/a666-roundtrip/start",
  "/api/bridge/withdrawals",
  "/api/bridge/jobs",
  "/api/bridge/relay",
  "/api/pftl-private-swap/quotes",
  "/api/pftl-private-swap/jobs",
  "/api/pnok-fix/jobs",
  "/api/pnok-fix/test-restore-jobs",
  "/api/shielded-nav-swap/ingress",
  "/api/shielded-nav-swap/swap",
  "/api/shielded-nav-swap/egress",
  "/api/navswap/devnet-fund-pfusdc",
  "/api/navswap/runs",
  "/api/navswap/atomic-templates"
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

/-- Named mutating / sensitive JSON-RPC methods verified in
    `wallet-proxy/test_public_auth_boundary_regression.js`. -/
def namedMutatingRpcMethods : List String := [
  "owned_sign_v3",
  "owned_apply_v3",
  "owned_unwrap_sign_v3",
  "owned_unwrap_apply_v3",
  "private_action_submit",
  "private_action_receipt",
  "private_account_lines",
  "private_pool_receipts",
  "consensus_v2_timeout_vote"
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

/-- Models `isLoopbackRemoteAddress` in `wallet-proxy/server.js`
    (case-sensitive in Lean; JS lowercases at `server.js:226`). -/
def isLoopbackRemoteAddress (addr : String) : Bool :=
  addr == "127.0.0.1" || addr == "::1" || addr == "::ffff:127.0.0.1"

/-- Models `validateProxyExposureConfig` in `wallet-proxy/server.js`. -/
def validExposureConfig (listenHost : String) (allowedOrigins : List String) (tokenCount : Nat) : Bool :=
  isLoopbackHost listenHost || (tokenCount > 0 && !allowedOrigins.isEmpty)

/-- Models `validateLocalSessionConfig` in `wallet-proxy/server.js`. -/
def validLocalSessionConfig (listenHost : String) (principal : String) (configuredPrincipals : List String) : Bool :=
  if principal.isEmpty then true
  else isLoopbackHost listenHost && (principal ∈ configuredPrincipals)

/-- Models `localSessionRequestAllowed` in `wallet-proxy/server.js`
    (case-sensitive in Lean; JS lowercases `sec-fetch-site` at `server.js:268`). -/
def localSessionRequestAllowed
    (listenHost : String) (localPrincipal : String)
    (remoteAddr : String) (authorityOk : Bool) (secFetchSite : String) : Bool :=
  !localPrincipal.isEmpty &&
  isLoopbackHost listenHost &&
  isLoopbackRemoteAddress remoteAddr &&
  authorityOk &&
  secFetchSite == "same-origin"

/-- Per-principal fixed-window counter matching `mutationAdmissionByPrincipal` entries
    in `wallet-proxy/server.js:727-731`. -/
structure PrincipalWindow where
  startedAtMs : Nat
  count : Nat
  deriving DecidableEq, Repr

/-- Models per-principal mutation admission state (`acquireMutationAdmission` in `wallet-proxy/server.js`). -/
structure AdmissionState where
  rateLimit : Nat
  rateWindowMs : Nat
  concurrencyCap : Nat
  active : Nat
  windows : List (String × PrincipalWindow)
  deriving DecidableEq, Repr

def lookupWindow : List (String × PrincipalWindow) → String → Option PrincipalWindow
  | [], _ => none
  | (k, v) :: rest, p => if k == p then some v else lookupWindow rest p

def upsertWindow : List (String × PrincipalWindow) → String → PrincipalWindow → List (String × PrincipalWindow)
  | [], p, w => [(p, w)]
  | (k, v) :: rest, p, w => if k == p then (k, w) :: rest else (k, v) :: upsertWindow rest p w

/-- Admission invariant: global active mutations stay within `concurrencyCap` and
    every tracked principal's window count stays within `rateLimit`. -/
def AdmissionState.Valid (st : AdmissionState) : Prop :=
  st.active ≤ st.concurrencyCap ∧
  ∀ p w, lookupWindow st.windows p = some w → w.count ≤ st.rateLimit

/-- Computes the active fixed window for `key` at `nowMs`, matching `wallet-proxy/server.js:728`:
    keeps the existing window if `nowMs < w.startedAtMs` or `nowMs - w.startedAtMs < st.rateWindowMs`,
    and resets only when absent or `nowMs ≥ w.startedAtMs ∧ nowMs - w.startedAtMs ≥ st.rateWindowMs`. -/
def activeWindow (st : AdmissionState) (key : String) (nowMs : Nat) : PrincipalWindow :=
  match lookupWindow st.windows key with
  | some w =>
    if nowMs < w.startedAtMs || nowMs - w.startedAtMs < st.rateWindowMs then w
    else { startedAtMs := nowMs, count := 0 }
  | none => { startedAtMs := nowMs, count := 0 }

/-- Attempts to acquire one mutation admission slot for `principal` at time `nowMs`,
    matching the per-principal window reset and rate/concurrency checks in
    `wallet-proxy/server.js:722-748`. -/
def acquireAdmission (st : AdmissionState) (principal : String) (nowMs : Nat) : Option AdmissionState :=
  let key := principal.trim
  if key.isEmpty then none
  else
    let win := activeWindow st key nowMs
    if win.count ≥ st.rateLimit then none
    else if st.active ≥ st.concurrencyCap then none
    else
      let win' := { win with count := win.count + 1 }
      some { st with
        active := st.active + 1
        windows := upsertWindow st.windows key win'
      }

/-- Releases one active mutation admission slot (unguarded saturating decrement;
    JS guards each closure with a one-shot `released` flag at `server.js:748-756`). -/
def releaseAdmission (st : AdmissionState) : AdmissionState :=
  { st with active := st.active - 1 }

private theorem lookupWindow_upsert_self (xs : List (String × PrincipalWindow)) (p : String) (w : PrincipalWindow) :
    lookupWindow (upsertWindow xs p w) p = some w := by
  induction xs with
  | nil => simp [upsertWindow, lookupWindow]
  | cons hd tl ih =>
    rcases hd with ⟨k, v⟩
    unfold upsertWindow
    by_cases hk : (k == p) = true
    · simp [hk, lookupWindow]
    · simp [hk, lookupWindow, ih]

private theorem lookupWindow_upsert_other (xs : List (String × PrincipalWindow)) (p q : String) (w : PrincipalWindow)
    (hne : p ≠ q) :
    lookupWindow (upsertWindow xs p w) q = lookupWindow xs q := by
  induction xs with
  | nil =>
    have hbeq : (p == q) = false := beq_false_of_ne hne
    simp [upsertWindow, lookupWindow, hbeq]
  | cons hd tl ih =>
    rcases hd with ⟨k, v⟩
    unfold upsertWindow
    by_cases hkp : (k == p) = true
    · have hk_eq : k = p := beq_iff_eq.mp hkp
      subst hk_eq
      have hkq : (k == q) = false := beq_false_of_ne hne
      simp [hkp, lookupWindow, hkq]
    · simp only [hkp, ↓reduceIte]
      unfold lookupWindow
      by_cases hkq : (k == q) = true
      · simp [hkq]
      · simp [hkq, ih]

theorem named_mutating_post_paths_require_auth :
    ∀ p ∈ namedMutatingPostPaths, httpRequestRequiresAuth .post p = true := by
  decide

theorem named_mutating_rpc_methods_require_auth :
    ∀ m ∈ namedMutatingRpcMethods, rpcRequestRequiresAuth m = true := by
  decide

theorem removed_rpc_methods_require_auth :
    ∀ m ∈ removedPublicRpcMethods, rpcRequestRequiresAuth m = true := by
  decide

theorem post_unclassified_requires_auth (pathname : String)
    (hNotPublic : pathname ∉ publicReadOnlyPostPaths) :
    httpRequestRequiresAuth .post pathname = true := by
  simp [httpRequestRequiresAuth, hNotPublic]

theorem rpc_nonpublic_requires_auth (method : String)
    (hNotPublic : method ∉ publicReadRpcMethods) :
    rpcRequestRequiresAuth method = true := by
  simp [rpcRequestRequiresAuth, hNotPublic]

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

theorem admission_rejects_empty_principal (st : AdmissionState) (principal : String) (nowMs : Nat)
    (hEmpty : principal.trim.isEmpty = true) :
    acquireAdmission st principal nowMs = none := by
  simp [acquireAdmission, hEmpty]

theorem admission_rejects_rate_exceeded (st : AdmissionState) (principal : String) (nowMs : Nat)
    (w : PrincipalWindow)
    (hLook : lookupWindow st.windows principal.trim = some w)
    (hInWin : nowMs < w.startedAtMs ∨ nowMs - w.startedAtMs < st.rateWindowMs)
    (hRate : w.count ≥ st.rateLimit) :
    acquireAdmission st principal nowMs = none := by
  have hWin : activeWindow st principal.trim nowMs = w := by
    unfold activeWindow
    rw [hLook]
    have hCond : (decide (nowMs < w.startedAtMs) || decide (nowMs - w.startedAtMs < st.rateWindowMs)) = true := by
      rcases hInWin with hlt | hwin
      · simp [hlt]
      · simp [hwin]
    simp [hCond]
  unfold acquireAdmission
  dsimp only
  split
  · rfl
  · rw [hWin]
    simp [hRate]

theorem admission_rejects_concurrency_exceeded (st : AdmissionState) (principal : String) (nowMs : Nat)
    (hConc : st.active ≥ st.concurrencyCap) :
    acquireAdmission st principal nowMs = none := by
  unfold acquireAdmission
  dsimp only
  split
  · rfl
  · split
    · rfl
    · simp [hConc]

/-- Acquiring an admission slot preserves `AdmissionState.Valid` across all principals
    and global concurrency, and leaves every other principal's window untouched. -/
theorem admission_preserves_valid (st next : AdmissionState) (principal : String) (nowMs : Nat)
    (hValid : st.Valid)
    (hAcquire : acquireAdmission st principal nowMs = some next) :
    next.Valid ∧
    ∀ q, q ≠ principal.trim → lookupWindow next.windows q = lookupWindow st.windows q := by
  unfold acquireAdmission at hAcquire
  dsimp only at hAcquire
  split at hAcquire
  · contradiction
  · rename_i hNonEmpty
    split at hAcquire
    · contradiction
    · rename_i hRateLt
      split at hAcquire
      · contradiction
      · rename_i hConcLt
        injection hAcquire with hEq
        subst hEq
        refine ⟨⟨?_, ?_⟩, ?_⟩
        · dsimp only; omega
        · intro q w hq
          dsimp only at hq
          by_cases hqp : principal.trim = q
          · subst hqp
            rw [lookupWindow_upsert_self] at hq
            injection hq with hw
            subst hw
            dsimp only
            omega
          · rw [lookupWindow_upsert_other _ _ _ _ hqp] at hq
            exact hValid.2 q w hq
        · intro q hne
          dsimp only
          exact lookupWindow_upsert_other _ _ _ _ (Ne.symm hne)

theorem release_preserves_valid (st : AdmissionState) (hValid : st.Valid) :
    (releaseAdmission st).Valid := by
  rcases hValid with ⟨hConc, hWin⟩
  refine ⟨?_, ?_⟩
  · simp only [releaseAdmission]; omega
  · intro p w hlook
    exact hWin p w hlook

end WalletProxySafety
