import WalletProxySafety

open WalletProxySafety

private def assertTrue (label : String) (cond : Bool) : IO Unit :=
  if cond then
    IO.println s!"  [PASS] {label}"
  else
    throw (IO.userError s!"[FAIL] {label}")

def main : IO Unit := do
  IO.println "=== Post Fiat Wallet Proxy Safety Model Executable Checks ==="

  -- 1. Auth policy & exposure checks
  assertTrue "unclassified POST route requires auth"
    (httpRequestRequiresAuth .post "/api/future-unclassified-write")
  assertTrue "classified read-only POST route is public"
    (!httpRequestRequiresAuth .post "/api/navswap/quotes")
  assertTrue "sensitive GET job listing requires auth"
    (httpRequestRequiresAuth .get "/api/bridge/jobs")
  assertTrue "removed wallet signing RPC methods require auth"
    (rpcRequestRequiresAuth "wallet_sign_owned_transfer" && rpcRequestRequiresAuth "wallet_sign_owned_unwrap")
  assertTrue "non-loopback without tokens is rejected"
    (!validExposureConfig "0.0.0.0" ["https://wallet.example"] 0)
  assertTrue "non-loopback with token and origin is accepted"
    (validExposureConfig "0.0.0.0" ["https://wallet.example"] 1)
  assertTrue "local session blocked on cross-site Sec-Fetch-Site"
    (!localSessionRequestAllowed "127.0.0.1" "local" "127.0.0.1" true "cross-site")
  assertTrue "local session allowed on loopback + same-origin"
    (localSessionRequestAllowed "127.0.0.1" "local" "127.0.0.1" true "same-origin")

  -- 2. Per-principal mutation admission checks
  let st0 : AdmissionState := {
    rateLimit := 2, rateWindowMs := 60000, concurrencyCap := 1, active := 0, windows := []
  }
  assertTrue "empty principal rejected" (acquireAdmission st0 "" 1000 == none)
  match acquireAdmission st0 "alice" 1000 with
  | some st1 =>
    assertTrue "concurrency cap blocks second in-flight mutation (same principal)"
      (acquireAdmission st1 "alice" 1001 == none)
    assertTrue "concurrency cap blocks second in-flight mutation (other principal)"
      (acquireAdmission st1 "bob" 1001 == none)
    let st2 := releaseAdmission st1
    match acquireAdmission st2 "alice" 2000 with
    | some st3 =>
      let st4 := releaseAdmission st3
      assertTrue "rate limit blocks third mutation for alice inside window"
        (acquireAdmission st4 "alice" 3000 == none)
      assertTrue "bob still admitted in independent principal bucket"
        ((acquireAdmission st4 "bob" 3000).isSome)
      assertTrue "alice admitted again after window expires"
        ((acquireAdmission st4 "alice" 61000).isSome)
    | none => throw (IO.userError "[FAIL] expected second acquire after release")
  | none => throw (IO.userError "[FAIL] expected first acquire")

  -- 3. FastPay certificate outbox lifecycle checks
  let ob0 := initOutbox 2
  match enqueue ob0 "cert-1" "owned_apply_v3" "op-digest-1" with
  | some ob1 =>
    assertTrue "idempotent enqueue succeeds" (enqueue ob1 "cert-1" "owned_apply_v3" "op-digest-1" == some ob1)
    assertTrue "conflicting enqueue rejected" (enqueue ob1 "cert-1" "owned_apply_v3" "other-digest" == none)
    assertTrue "complete before terminal result rejected" (complete ob1 "cert-1" == none)
    match markTerminal ob1 "cert-1" "term-digest-1" with
    | some ob2 =>
      assertTrue "conflicting terminal digest rejected" (markTerminal ob2 "cert-1" "term-digest-2" == none)
      match complete ob2 "cert-1" with
      | some ob3 =>
        assertTrue "completed cert removed from pending" (ob3.pending.isEmpty)
        assertTrue "completed cert present in completed" (ob3.completed.length == 1)
        assertTrue "complete is idempotent" (complete ob3 "cert-1" == some ob3)
      | none => throw (IO.userError "[FAIL] expected complete to succeed")
    | none => throw (IO.userError "[FAIL] expected markTerminal to succeed")
  | none => throw (IO.userError "[FAIL] expected enqueue to succeed")

  IO.println "=== ALL WALLET PROXY SAFETY MODEL CHECKS PASSED ==="
