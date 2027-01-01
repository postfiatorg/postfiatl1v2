# Payment timings

Use Node 22 and two dedicated Option D test wallets. Install the existing proxy dependencies with `npm ci --prefix wallet-proxy`. Run the offline suite with `node --test benchmarks/feature-payments/*.test.mjs`.

Each pair of root and everyday JSON backups must belong to the network being measured. Keep them outside the checkout. Fund wallet 1 first. Start with an empty wallet 2 and no other activity on these accounts. The default cycle sends 2,000 atoms to wallet 2, moves 20,000 atoms from wallet 1 into FastPay, sends 2,000 there and withdraws **all** of wallet 2's FastPay PFT to its ordinary balance. Wallet 1 keeps its FastPay change. Each account gets its everyday key appointed once when needed.

```sh
benchmarks/feature-payments/run --proxy "$PROXY_URL" \
  --root-1 "$KEYS/wallet-1-root.json" --everyday-1 "$KEYS/wallet-1-everyday.json" \
  --root-2 "$KEYS/wallet-2-root.json" --everyday-2 "$KEYS/wallet-2-everyday.json" \
  --source simulated --release "$RELEASE" --commit "$REVISION" --machines "one machine" \
  --max-fee-atoms 1800 --max-total-atoms 36800 --out "$RUN_DIR" --dry-run
```

- For a direct proxy use a `wss://` URL or loopback `ws://`. Supply the proxy's `WALLET_PROXY_API_TOKEN` through the environment and set `WALLET_PROXY_ORIGIN` if its allowed origin differs from the proxy origin.
- For a signed-in Chromium session replace `--proxy "$PROXY_URL"` with `--cdp-port PORT`. Leave one existing Task Node page open. The page opens its same-origin wallet socket. Keys and signing stay in Node. Set `--source live`, the deployed release and revision and `--machines separate` for the public test network.
- Dry runs quote and sign locally where inputs exist. A missing appointment or FastPay object is reported as a prerequisite. Later fee previews assume one transfer input and one withdrawal input per payment in the cycle. No vote, submission or measurement file is produced. Remove `--dry-run` to spend test funds.
- `--count N` repeats a cycle or the selected `--step`. Choose `normal-payment`, `into-fastpay`, `fast-payment` or `out-of-fastpay` for just one step. With the default `all`, `--payments-per-cycle N` sends N ordinary and N fast payments per deposit and withdrawal. Adjust `--amount-atoms` and `--wrap-atoms` for fees and change. Keep each inventory within 16 objects.
- Operations are serial with a 1,000 ms gap by default. Allow more time with `--gap-ms` for shared proxy limits. One FastPay operation requests votes concurrently. Its order starts one block before the height read, but not before the committee or the appointed key was active. A validator that still refuses it as too early gets the same signed order again, at most three times. The fee cap applies to each signature, including setup. The total cap counts each movement plus fees, including the same funds moving again. Transfers, appointments and FastPay orders use network quotes. For deposits the network exposes only general fee policy. The benchmark checks the reserve and uses the larger of the wallet's 1,000 atoms and the policy floor.

## Restart and results

Use a fresh output directory for a new run. Resume with the same directory, wallets, network, limits, series and route (`--proxy` or `--cdp-port`). Keep all files together. The runner saves the transaction ID or FastPay lock before sending and saves the certificate digest before apply. A lost reply triggers lookup. An unresolved ID, missing quorum or balance mismatch stops progress without resubmitting. Before apply, an interrupted vote can resume only for the identical lock ID after checking for an existing certificate. An expired order needs independent recovery. An explicit negative receipt stops the series.

`measurements.jsonl` and standard output contain one `feature-measurement-v1` line per attempted step with a final result. Nearest-rank percentiles use confirmed, timed results. Setup is separate in `samples.jsonl`. A mixed fee or missing timing is null. `state.json` stores the cursor, gross total and any unresolved operation.

Each sample's `client_proxy` counts UTF-8 bytes in the original WebSocket messages (`upload_bytes`, `download_bytes`) and matched request/reply pairs (`exchanges`). The summary gives the number of confirmed samples with counts and nearest-rank p50 and p95 for each field. Counts start at submission, including parallel votes, late vote replies, CERT if requested, apply, retries, error replies and receipt lookups. A sent request without a reply adds only upload bytes. Preparation, balance checks, later block monitoring, browser control traffic and WebSocket/TLS/network overhead are excluded. A resumed pending payment has null counts. Concurrent exchanges can share a network round trip. These totals cannot tell how many TCP round trips an upload took.

For the other hop, start the proxy with `FASTPAY_TRAFFIC_LOG=1` (off by default). Sum `fastpay_traffic` log lines by `lock_id` matching the FastPay sample's `id`, after replication finishes. Each line counts one sign or apply attempt, including retries. JSON includes the newline, V2 includes the five-byte header before TLS. V2 codes 1, 2 and 3 mean sign, votes-only apply and full-order fallback. An unanswered write has zero exchanges. Keep logs private because the lock ID links requests. Background reads and convergence checks are outside these totals.

The clock starts at submission and stops at a matching accepted receipt. FastPay starts at the first vote request and ends at a verified quorum of distinct signed apply acknowledgements. Balance visibility is checked afterwards. The proxy's later committee reports give an upper bound on the block height of inclusion. Before spending a FastPay output, the runner waits separately for a quorum to report it in a block. Run a block producer on private chains. Resume after a timeout with the same command. Recovery by later block inclusion carries no FastPay latency.

## Release speed check

`release-speed-floor.mjs` checks the payment series that rule R4 of the [payment speed spec](../../docs/specs/payment-latency-v1.md) asks for. Measure both payment types in one run. Four cycles of 13 give 52 of each and keep wallet 2 within 16 objects. Use the arguments above without `--dry-run`, set `--source live --machines separate` and the deployed release and revision, add `--count 4 --payments-per-cycle 13 --wrap-atoms 50000` and use `--max-total-atoms 710000`, which covers every fee up to the 1,800 cap. Then pass the output directory:

```bash
node benchmarks/feature-payments/release-speed-floor.mjs --layout "client on the proxy host" "$RUN_DIR"
```

It exits with 1 unless both types have 50 different payments, every step is confirmed and timed, the run finished, and each median is within 120% of the R4 table. For normal payments alone, run `--step normal-payment --count 50`. The check prints that result and still exits with 1, because R4 needs both. `--layout` is part of one layout name in that table, because the run files don't record where the client was.

It only sees the run you pass. Report every run you made for the release, including a failed one. It does not check the settings in R4.

## Call timings

Add `--trace "$RUN_DIR/trace.jsonl"` to either route. Choose a new trace filename on restart. Each line records a call in completion order with its start sequence, method, start and end in milliseconds on the process clock, success and route refusal flags. Signing calls use a stable slot number per validator within the run. The trace keeps numeric proxy and validator timings, attempt counts and the number of apply acknowledgements. It omits RPC arguments, validator IDs, addresses, signatures and error text. A dry run can trace reads.

Where timings are available, samples include `substeps_ms` and summaries include `substeps` with their own sample counts and nearest-rank times, even without a trace file.

- FastPay sends and withdrawals measure the first signing request through the vote that reaches quorum (five of six here). The proxy agreement check on that reply is **inside** this interval. Parallel checks overlap. Applying runs from the apply request to its reply. The full time also includes local certificate work and acknowledgement checks.
- For a normal payment, admission is `mempool_submit_ms` and the wait for certification is `certified_round_ms`. The route is the rest of the client wait, including any readiness and local overhead. It is not a measure of network travel alone. A later receipt lookup or missing validator timings leave this breakdown absent.

## Normal payment forwarding on 17 December 2026

For [six validators](results/2026-12-17/spread-normal/) and [25 validators](results/2026-12-17/spread-25-normal/), match each sample to its timeline by transaction `id`. The `phase` identifies the switch settings in the [forwarding report](../../docs/status/normal-payment-forwarding-20261217.md). Both sets have 50 payments each with the switches `off` and `both-on`. Only the six-validator test includes refresh alone and forced forwarding. Its last six measurement rows time parts of the same 44 forwarded payments.

## Link signature test on 18 December 2026

The [25-machine results](results/2026-12-18/spread-25-link-signature/) follow the [report](../../docs/status/link-signature-cause-test-20261218.md) in run order. `measurements.jsonl` gives client waits for the two signed baselines (`B1`, `B2`) and the series with the link signature off (`U`). For empty rounds (`E`) it gives the proposer's time through return. The network label is `spread-25-20261218`.

- Join `samples.jsonl`, `timeline.jsonl` and `sends.jsonl` by `id`, the payment number across all three series (1–150). Payment 147 confirmed without a client time and has no timeline. Add `clock_offset_ms` to the client start time in milliseconds to compare it with proposer timestamps.
- Each row in `sends.jsonl` groups the admitting validator's first attempt per peer, its repeat attempts and other validators' sends under `first`, `repeat` and `other`. Each attempt is `[ok, key_lookup_ms, sign_ms, connect_ms, write_ms, answer_ms]`. Pool attempts before taking the median.
- `empty-rounds.jsonl` has the 20 scheduled empty rounds. Both this file and the payment timelines give `round_ms` through return and `phase_split` through logging. Use the former for the gap calculation.

## Session copies on 21 December 2026

The [25-machine results](https://github.com/postfiatorg/postfiatl1v2/tree/main/benchmarks/feature-payments/results/2026-12-21/spread-25-session-copies) follow the [report](../../docs/status/session-copies-25-validators-20261221.md) in run order. The `note` in `measurements.jsonl` identifies each series (`OFF1`, `ON1`, `E`, `ON2`, `OFF2`). Pool the two series for each setting by individual payment time and use nearest rank for the median and percentiles.

- Join `samples.jsonl`, `timeline.jsonl` and `sends.jsonl` by payment number `id` (1–100). Add `clock_offset_ms` to the client start time in milliseconds to compare it with proposer timestamps.
- In `sends.jsonl`, `first`, `repeat` and `other` group attempts as on 18 December. Each attempt is `[ok, key_lookup_ms, sign_ms, connect_ms, write_ms, answer_ms, path, attempt, queue_wait_ms, gate_wait_ms, total_ms, sent, received]`. The last two flags indicate matching send and receive logs.
- `empty-rounds.jsonl` contains the 20 scheduled heartbeats. For both empty and payment rounds, `round_ms` ends at return and `phase_split` ends at logging.

## Normal payment speed on 22 December 2026

The [25-machine results](https://github.com/postfiatorg/postfiatl1v2/tree/main/benchmarks/feature-payments/results/2026-12-22/spread-25-payment-speed) follow the [report](../../docs/status/payment-speed-25-validators-20261222.md) in run order. The `note` in `measurements.jsonl` identifies each series (`BASE1`, `BOTH1`, `A2`, `BOTH2`, `BASE2`, `E`). Session copies were on throughout. Pool individual waits for main (`BASE`) and for #853 and #854 together (`BOTH`) separately. Use nearest rank for the median and percentiles. I ran #853 alone (`A2`) once.

- Join `samples.jsonl`, `timeline.jsonl` and `sends.jsonl` by payment number `id` (1–125). Add `clock_offset_ms` to the client start time in milliseconds to compare it with proposer timestamps.
- In `sends.jsonl`, `first`, `repeat` and `other` use the same groups and fields as on 21 December.
- `empty-rounds.jsonl` contains 20 scheduled heartbeats (`E`) with both changes. For both empty and payment rounds, `round_ms` ends at return and `phase_split` ends at logging.

## Durable FastPay clock

Add `--cert` for transfers on a proxy with `FASTPAY_CERTIFY_ENABLED=true`.
The runner verifies each vote before counting it. It saves the certificate
digest, requests durable enqueue, checks the receipt against that digest
and joins delivery with the identical certificate. On an unavailable apply
quorum it can rejoin twice at two-second intervals. APPLY includes those
waits. The proxy continues delivery independently. Leave the option off
for older proxies. Use a new run directory when changing modes.

`samples.jsonl` records `clocks_ms.CERT` and `clocks_ms.APPLY` from the first
vote, or `clocks_ms.L1` for ordinary transfers. FastPay `wait_ms` remains
APPLY. The clock summaries include sample counts, nearest-rank p95 and, for
a separate 200-sample series, p99. Keep the trace for every APPLY over
1,000 ms. The client trace includes proxy vote, verification, enqueue,
durable quorum and grouped ack times when available. Ack time is contained
in quorum time. A deferred terminal write is timed in the proxy log by
certificate ID. It can occur after the client has received its result.

## Payment times on 17 December 2026

The [report](../../docs/status/feature-payments-20261217.md) uses nearest ranks. Each folder contains `measurements.jsonl` and `samples.jsonl`. Each live folder also has a `trace.jsonl` with its own call sequence and clock.

- [Live trial](results/2026-12-17/live-trial/) is separate from the 85 timed operations.
- [Live FastPay](results/2026-12-17/live-fastpay/) has both clocks for the same 50 sends. The trace starts with the first deposit counted in the deposit series.
- [Live normal payments](results/2026-12-17/live-normal/) has 25 accepted receipts.
- [Live deposits and withdrawals](results/2026-12-17/live-series/) has five of each. Its trace covers the remaining four deposits and all five withdrawals.
- FastPay on [six rented validators](results/2026-12-17/spread-fastpay/) and [25 rented validators](results/2026-12-17/spread-25-fastpay/) has ten cycles per network of one deposit, five payments and one withdrawal. Only APPLY was timed for transfers. The network labels are `spread-six-20261217` and `spread-25-20261217`.
