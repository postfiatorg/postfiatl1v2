# Wallet proxy v1

**Source scope at `4c467cf3f`.** The wallet edge translates browser requests
to validator RPC, coordinates multi-validator calls and keeps selected recovery
records. HTTP and WebSocket behavior below comes from `wallet-proxy/server.js`.
`wallet-caddy/Caddyfile.production` describes a possible front end. Neither
file proves what a particular host serves.

The wallet signs locally. A proxy admission decision allows dispatch. It
cannot establish asset ownership, transaction validity, finality or the
accuracy of a validator's response. A compromised serving origin can also
replace client code. Local signing alone cannot defend against that origin.

A wallet must clear three separate checks. The HTTP upgrade allocates a
socket. Each RPC message establishes a principal and method permission.
A job lookup then checks its recorded owner. For example, a browser can
hold an anonymous socket, make an authenticated request as Alice and still
receive a denial when asking for Bob's job.

## 1. Connection admission

The listener checks the raw path before normalization. WebSocket upgrades
require GET on `/`, `/rpc` or `/ws`, `Upgrade: websocket` and
`Sec-WebSocket-Version: 13`. The `ws` library checks the handshake key and
framing. Clients may omit the subprotocol. If offered, it must be exactly
`postfiat-local-rpc-v1`. Credentials in query parameters are rejected.

With explicit `ALLOWED_ORIGINS`, every upgrade needs an exact listed Origin.
This includes non-browser clients making public reads such as
`asset_fee_quote`. A bearer token cannot replace Origin.
Include each web, extension and native origin in that list. Non-loopback
listeners require a nonempty list and configured API tokens. Only the
implicit local profile accepts originless reads and HTTP(S) origins matching
the request authority. Protected RPC calls always require Origin. Use TLS
at the edge and protect the validator hop separately.

`resolveWsClientIp` uses the socket peer for both transports. Only a trusted
peer can supply forwarded addresses. The proxy walks the chain from the
right to the first untrusted address. Configure trusted peers explicitly
and sanitize forwarded headers at the edge.

| Pool | Global maximum | Per IP | Maximum anonymous occupancy with credentials enabled |
| --- | --- | --- | --- |
| Open WebSockets | `MAX_WS_CONNECTIONS` 256 | `MAX_WS_CONNECTIONS_PER_IP` 32 | 224 global, 28 per IP |
| In-flight HTTP requests | `MAX_HTTP_REQUESTS` 256 | `MAX_HTTP_REQUESTS_PER_IP` 32 | 224 global, 28 per IP |

`admission.js` counts total and anonymous occupancy separately. With API
tokens or native sessions enabled, the proxy reserves one eighth of each
limit, rounded up, for authenticated callers. A limit of one reserves the
entire pool. Exhaustion returns HTTP 429. Release is idempotent on close
or HTTP completion. The HTTP limit applies after header parsing. Configure
TCP and slow-client limits at the front end.

To claim a reserved socket, send `Authorization: Bearer <token>` with the
upgrade. The Python WebSocket client does this for a configured proxy token.
Browser WebSockets using only `proxy_auth_token` in messages enter through
the anonymous pool. Their authenticated messages use the principal budget.
A bearer sent after connection cannot reserve a slot retroactively.

### What a browser sees at capacity

Suppose 28 anonymous sockets already share one IP and the default limits
apply with tokens enabled. Another browser using the normal WebSocket API
cannot supply an Authorization header. Its upgrade fails with HTTP 429 at
the proxy, before its first message can name a principal. A client with a
valid upgrade bearer can still connect if the total, IP and rate budgets
permit. At 32 open sockets for that IP, both fail. The reservation protects
header-authenticated upgrades. It cannot guarantee browser availability.

`server.on('upgrade')` evaluates the following checks in order. The server
uses `http.createServer`. An external TLS terminator must provide `wss://`
for remote wallets. An Origin check provides no encryption.

| First failing check | HTTP response before the WebSocket opens |
| --- | --- |
| Raw path outside the three allowed paths | 404 |
| URL, query credentials, method, Upgrade, version or subprotocol | 400 |
| Origin | 403 |
| Authorization header present without a valid principal | 401 |
| Four-unit request charge or connection pool | 429 |

This is a narrow [RFC 6455](https://datatracker.ietf.org/doc/html/rfc6455)
profile. The precheck rejects a comma-separated protocol list even when
one entry matches. Its version error closes the connection with an empty
400 response and no supported-version advertisement. The server sets
`noServer` and `maxPayload` on `WebSocketServer` and does not enable
per-message compression. The library performs the remaining handshake
and frame checks after the pool admits the request.

## 2. Application protocol and dispatch

`wallet-proxy/authorization.js` is the route and method inventory.
`server.js` checks the verb, path and permitted handler or exact RPC name
before dispatch. Unknown HTTP paths return 404, wrong verbs return 405
and unlisted RPC methods return `proxy_method_not_allowed` even with an
operator token. OPTIONS only grants preflight for registered adapter routes.

| Policy | HTTP | WebSocket RPC |
| --- | --- | --- |
| `public-read` | Health, wallet index and assets, listed readiness, market and quote reads, planner and action preparation. Bootstrap routes have separate checks below. | Only `PUBLIC_READ_RPC_METHODS`, including ledger account data, fee quotes and public recovery evidence |
| `principal-scoped` | Bridge and NAVCoin jobs, withdrawals and retries, pNOK jobs, NAVSwap runs, funding and templates, private and PQ actions | Listed authenticated methods including signed submissions, Fastpay votes and applications, wallet subscriptions |
| `operator-auth` | Shared resident services including A666 and PFTL private swap, shielded balances and note capability, legacy certification, restore jobs and Solana relay job access | Listed restricted validator queries including private receipts, private account lines and egress witnesses |

Configure `WALLET_PROXY_OPERATOR_PRINCIPAL` with a principal from the token
map. A sole configured principal is the default operator. With multiple
principals and no designation, operator access is disabled. Native installs
cannot become operators. Static bearer checks compare fixed-size SHA-256
digests against every configured entry using `crypto.timingSafeEqual`.

Each WebSocket message carries one object in a Post Fiat envelope. The
handler decodes the payload as UTF-8 and calls `parseJsonWithBigInts`.
It makes no separate binary-message dispatch decision.
It needs version `postfiat-local-rpc-v1`, a nonempty string method and a
nonempty string ID of at most 192 UTF-8 bytes. Each message revalidates
its credential. An explicit message token must resolve to the same principal as any
upgrade bearer. The proxy removes the token before forwarding.

| Input | Result at the gateway |
| --- | --- |
| Invalid JSON | `proxy_invalid_json`, placeholder ID `proxy-error` |
| Array, wrong version or missing required field | `proxy_invalid_request` |
| Numeric ID or overlong string | `proxy_request_id_not_string` or `proxy_request_id_too_long` |
| Retired signing method | `proxy_method_removed` before dispatch |
| Protected method without Origin | `proxy_origin_required` |
| Missing or rejected credential | `proxy_auth_required` or the specific authentication error |

Responses carry `version`, `id`, `ok`, `result`, `error` and `events`.
Do not correlate a placeholder error with a successful transaction. The
request may have failed before a usable ID existed.

### HTTP and object scope

Protected HTTP requests carry the bearer header and an allowed Origin.
Same-origin browser GETs may use `Sec-Fetch-Site: same-origin` when Origin
is absent. The local session bootstrap checks direct loopback, authority
and browser metadata and rejects forwarding headers. Production Caddy
blocks it. Native session info and signed open use their own handlers.

Withdrawal, bridge, NAVCoin, pNOK and NAVSwap stores record the authenticated
creator as `proxy_principal`, separate from the request and economic ID.
The principal must match on replay, status, retry, events, receipts and
stream access. Lists filter by principal before applying limits. A wallet
address or job ID alone grants no access. Existing unbound records require
the operator. Even operators cannot read another principal's bound jobs.
Use distinct stable principal IDs for tenants and keep IDs stable across
token rotations. A shared token represents a single principal.

On a protected route with an allowed Origin, missing authentication returns
401 and a scope mismatch returns 403. For example, an unauthenticated
`POST /api/navswap/devnet-fund-pfusdc` returns 401. The unregistered
`POST /api/navswap/fund-pfusdc` returns 404 before authentication.

Adapter exceptions return bounded codes and generic messages. Private
action journals retain their own session or payerless capability checks.
Wallet subscriptions belong to both the socket and the creating principal.
The proxy does not infer ledger ownership from a bearer or submitted address.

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

| Additional bound | Default |
| --- | --- |
| `WALLET_PROXY_ANONYMOUS_RATE` and `WALLET_PROXY_PRINCIPAL_RATE` | 1,200 units per anonymous IP and 2,400 per authenticated principal per fixed minute across HTTP and WS |
| `WALLET_PROXY_WS_MESSAGES_PER_MINUTE` | 600 delivered messages per socket including invalid JSON, then close with 1008 |
| `WALLET_PROXY_SUBSCRIPTIONS_PER_MINUTE` | 60 subscription attempts per principal |
| `MAX_WALLET_SUBSCRIPTIONS_PER_WS` and `MAX_WALLET_SUBSCRIPTIONS_GLOBAL` | 4 active per socket and 256 total, with 750 ms minimum scheduled interval |
| `MAX_TCP_PER_WS` | 32 concurrent forwarded operations per socket |
| `WALLET_PROXY_MAX_READ_FANOUT` | 64 validator RPC attempts per public read or subscription poll, including retries and fallbacks through `rpcTcpRequestLine` |
| Message and outbound buffer | 1 MiB payload and 4 MiB default buffered output |

**Message and close behavior.** The `ws` parser handles wire violations
and the 1 MiB limit before the message callback. A fragmented message
delivered once consumes one message unit. A JSON syntax error consumes
that unit and gets an application error. Neither event implies a mutation.
`safeWsSend` closes with 1008 if output is already at the cap or the next
send would exceed it. Graceful shutdown requests 1001 before forced
termination. A close code alone cannot establish whether a prior submission
reached a validator.

Upgrades and HTTP POSTs cost four units. Fence reads and subscription
starts cost the larger of four and the configured fleet size. Other
admitted calls cost one. Each rate map holds up to 16,384 keys and
refuses new keys at capacity until the next minute. These limits are
process-local. The read ceiling does not cover signed mutation workflows,
background reconciliation or external service calls.

### Limits across processes

The [OWASP API Security Top 10](https://owasp.org/API-Security/) distinguishes
access to objects (API1), resource consumption (API4) and function access
(API5). A stored owner, a budget and a method grant answer those questions
independently. For example, two independent replicas can each admit 120
covered mutations for the same principal in a minute. A restart forgets
local rate counters. The native nonce cache likewise cannot prove that
another process has never seen a request. Size upstream capacity for all
replicas and account separately for work outside the read budget.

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

Run `npm ci` and `npm test` in `wallet-proxy/`. These checks exercise local behavior only.

| File | Boundary |
| --- | --- |
| `test_authorization.js`, `test_trustless_bridge_http_v2.js` | Token comparisons, cross-principal denial, durable ownership and replay |
| `test_partitioned_admission.js` | Upgrade checks, anonymous saturation, authenticated capacity, subscription ownership and read budgets |
| `test_wave2_security_hardening.js` | `testTrustedProxyForwardedHostGate`, `testLocalSessionProxyHeaderRejection`, `testGracefulWsShutdownAndZombieSweep`, `testCaddyProductionHardening` |
| `test_http_route_auth_inventory.js`, `test_native_session.js` | Route classification and install session acceptance or refusal |
| `test_websocket_mutation_concurrency.js`, `test_mutation_admission_queue.js` | Concurrent dispatch, waiting limits and slot reclamation |
| `test_fastpay_certificate_outbox.js` | Persistence, conflict and replay handling |

## Appendix: Academic Literature & Standards

1. [RFC 6455: The WebSocket Protocol](https://datatracker.ietf.org/doc/html/rfc6455) — Ian Fette, Alexey Melnikov (2011).
2. [OWASP API Security Top 10](https://owasp.org/API-Security/) — OWASP Foundation (2023).

| Paper invariant | Post Fiat design | Code location | Honest gap |
| --- | --- | --- | --- |
| [1] HTTP upgrade establishes a framed channel with control and close semantics | Check raw paths, origins, versions and any offered subprotocol before upgrade | `wallet-proxy/server.js` · `WebSocketServer`, `safeWsSend`, `sweepZombieWsClients` | Clients without upgrade credentials share anonymous capacity |
| [2] Authorize each object and function and bound resource consumption | Explicit route and method grants, durable job ownership, reserved slots and read budgets | `authorization.js`, `admission.js`, `server.js`, `rpc-routing.js` | Shared credentials cannot distinguish tenants. Quotas and nonce caches are local to one process |
