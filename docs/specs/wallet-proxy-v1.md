# Wallet proxy v1

**Source scope at `db159c4e1`.** The wallet edge translates browser requests
to validator RPC, coordinates multi-validator calls and keeps selected recovery
records. HTTP and WebSocket behavior below comes from `wallet-proxy/server.js`.
`wallet-caddy/Caddyfile.production` describes a possible front end. Neither
file proves what a particular host serves.

The wallet signs locally. A proxy admission decision allows dispatch. It
cannot establish asset ownership, transaction validity, finality or the
accuracy of a validator's response. A compromised serving origin can also
replace client code. Local signing alone cannot defend against that origin.

## 1. Connection admission

| Step | Implemented rule | Operational consequence |
| --- | --- | --- |
| Origin | `websocketOriginAllowed` accepts an absent Origin, an explicit allowlist match or an HTTP(S) origin whose host and port match the request authority. `requestHostForOriginCheck` considers forwarded host only from a trusted peer. | Origin constrains browsers. It cannot authenticate an install or user. The host comparison alone does not enforce HTTPS. |
| Address | `resolveWsClientIp` starts at the socket peer. For a trusted peer it walks forwarded hops from the right, skips trusted hops and checks the first remaining address. | Configure the direct proxy explicitly and sanitize forwarded fields at the edge. Without a usable chain, multiple clients can share the peer's budget. |
| Capacity | The upgrade handler (1794–1841) checks `MAX_WS_CONNECTIONS` and `MAX_WS_CONNECTIONS_PER_IP` before `handleUpgrade`. Defaults are 256 and 32. Both socket and WebSocket close handlers share an idempotent slot release. | Request authentication occurs later. The global pool has no reserved capacity for authenticated traffic. |
| Framing | `WebSocketServer` runs with `noServer` and `MAX_WS_MESSAGE_BYTES` of 1 MiB. `safeWsSend` checks backpressure against a default 4 MiB outbound threshold. | Frame parsing is delegated to the WebSocket library. The payload bound is per message, independent of the cost of the requested operation. |

Clients use `/rpc`. The upgrade handler itself does not restrict the pathname
or require an application subprotocol. A deployment promising a single route
needs an explicit path check at the listener or a verified upstream rule.
Use a protected transport on both hops. Browser TLS termination gives no
assurance about the separate validator connection.

## 2. Application protocol and dispatch

One WebSocket message carries one object. `parseJsonWithBigInts` preserves
large integer values. The required fields are a nonempty string `version`,
`id` and `method`. `PROXY_MAX_CLIENT_ID_BYTES` is 192 UTF-8 bytes. The
presence check at lines 1982–1996 does not compare the version against an
exact allowlist. Send `postfiat-local-rpc-v1`. This is a custom protocol.
Standard JSON-RPC 2.0 batch, notification, numeric ID and error conventions
do not apply.

| Input | Result at the gateway |
| --- | --- |
| Invalid JSON | `proxy_invalid_json`, placeholder ID `proxy-error` |
| Array or missing required field | `proxy_invalid_request` |
| Numeric ID or overlong string | `proxy_request_id_not_string` or `proxy_request_id_too_long` |
| Retired signing method | `proxy_method_removed` before dispatch |
| Protected method without Origin | `proxy_origin_required` |
| Missing or rejected credential | `proxy_auth_required` or the specific authentication error |

Responses carry `version`, `id`, `ok`, `result`, `error` and `events`.
Do not correlate a placeholder error with a successful transaction. The
request may have failed before a usable ID existed.

`rpcRequestRequiresAuth` permits listed `PUBLIC_READ_RPC_METHODS` without
a credential. Protected methods use `rpcRequestAuthentication` and
`credentialAuthentication`. The handler removes the proxy credential before
forwarding. A connection is reusable, but authorization is per message.
Possession of a bearer credential identifies a principal for admission.
It does not bind every requested object to that principal.

### HTTP and sessions

The HTTP listener (1678–1717) parses the URL and rejects recognized credentials
in the query. It dispatches native session open/info, local session, PQ and
other private actions, retired legacy routes, NAVSwap, static assets and
health in that order. An unmatched request receives 404. The health response
only proves that the handler responded.

`httpRequestRequiresAuth` protects the enumerated job discovery and status
reads and defaults POST to protected except `PUBLIC_READ_ONLY_POST_PATHS`.
Check the individual handler as well. This classifier cannot prove the
authorization policy of earlier dispatch branches. Some single-job lookups
use possession of the job identifier. Treat these references as confidential.
The production Caddy configuration denies the local session path.
`localSessionRequestAllowed` checks the direct request separately.

`wallet-proxy/native-session.js` · `createNativeSessions` verifies the signed
install request in `openSession`, checks time and tracks nonces with
`rememberNonce`. A repeated nonce returns 409 and a full nonce cache returns
503. `DEFAULT_MAX_ACTIVE_INSTALLS` is 256. Installation slots, socket slots
and request slots are separate. Install authentication cannot substitute
for an account signature. In-memory admission history is process-local.

## 3. Work limits and overload

`mutationRateRefusal`, `acquireMutationAdmission`, `queueMutationAdmission`
and `admitWaitingMutations` implement admission for covered operations. The
defaults are 120 per 60 seconds per principal, 16 concurrent mutations,
64 queued waiters and a 10-second wait. `MUTATION_QUEUE_LIMIT_PER_PRINCIPAL`
caps a principal's waiting share. `cancelMutationAdmissionWaiters` removes
work for a departing owner. Restarting a process is not a durable rate reset
protocol. Separate replicas cannot infer each other's outstanding demand.

One accepted operation may trigger many upstream requests. A mutation count
does not bound aggregate validator work, public read cost, subscriptions or
connection churn. Before treating the edge as tenant-isolated, require a
method and resource policy per principal, separate connection reservations,
bounded upstream fan-out, read budgets and per-tenant overload measurements.
Verify denial across principals and recovery after a worker restart. These
are open controls.

## 4. Persistence, restart and reconciliation

`wallet-proxy/fastpay-certificate-outbox.js` · `FastpayCertificateOutbox`
tracks pending and completed records. `enqueue` and `assertMatchingOperation`
associate the certificate with its operation. `markApplied` records validator
progress. `markTerminal` and `complete` handle terminal evidence. `persist`
writes a temporary file, syncs it, renames it and syncs the parent directory.
`MAX_OUTBOX_BYTES` is 16 MiB. The pending and completed count ceilings are
1,024 each. This is bounded local recovery state. It does not replicate a
ledger or preserve an indefinite audit history.

On uncertain delivery, retrieve the signed transaction or certificate ID,
reconcile it with validator state and resume the same operation if permitted.
Do not create a second payment merely because the socket closed. A cached
read, successful enqueue or partial acknowledgement cannot establish
settlement. The outbox procedure does not describe every bridge job store.

`sweepZombieWsClients` checks liveness with ping and pong. The default
`WS_HEARTBEAT_INTERVAL_MS` is 30,000. `closeWebSocketClientsGracefully`
allows `WS_SHUTDOWN_GRACE_MS` of 500 by default. On reconnect, refresh
subscriptions and state, use bounded randomized backoff and reconcile pending
IDs. The server timeout does not guarantee that a final response reached
the wallet.

## 5. Focused evidence

Run the following files with Node from `wallet-proxy/` after installing the
locked dependencies. These checks exercise local behavior only.

| File | Boundary |
| --- | --- |
| `test_wave2_security_hardening.js` | `testTrustedProxyForwardedHostGate`, `testLocalSessionProxyHeaderRejection`, `testGracefulWsShutdownAndZombieSweep`, `testCaddyProductionHardening` |
| `test_http_route_auth_inventory.js`, `test_native_session.js` | Route classification and install session acceptance or refusal |
| `test_websocket_mutation_concurrency.js`, `test_mutation_admission_queue.js` | Concurrent dispatch, waiting limits and slot reclamation |
| `test_fastpay_certificate_outbox.js` | Persistence, conflict and replay handling |

## Appendix: Academic Literature & Standards

1. [RFC 6455: The WebSocket Protocol](https://datatracker.ietf.org/doc/html/rfc6455) — Ian Fette, Alexey Melnikov (2011).
2. [OWASP API Security Top 10](https://owasp.org/API-Security/) — OWASP Foundation (2023).

| Paper invariant | Post Fiat design | Code location | Honest gap |
| --- | --- | --- | --- |
| [1] HTTP upgrade establishes a framed channel with control and close semantics | Delegate framing to the library and bound messages, queues and shutdown | `wallet-proxy/server.js` · `WebSocketServer`, `safeWsSend`, `sweepZombieWsClients` | No mandatory path or subprotocol check. Upgrade alone grants no application identity |
| [2] Authorize each object and function and bound resource consumption | Classify protected calls and meter mutations by principal | `httpRequestRequiresAuth`, `rpcRequestRequiresAuth`, `queueMutationAdmission` | No general object-level policy or end-to-end work budget for all public and fan-out routes |
