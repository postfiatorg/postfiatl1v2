# B24 Schwab NAV Reading

B24 is the NAVCoin backed by a Schwab brokerage account. Its NAV is updated on chain by a
reading: the account value is read inside an AWS Nitro enclave, the enclave's signed result is
proven with SP1, and three transactions record it on chain.

All the code for a reading is in this repository:

| Part | Path |
| --- | --- |
| Enclave package (runs inside Nitro) | `tools/nav-reserve-proof/schwab-tee/pftl_schwab_tee/` |
| Enclave image recipe and pins | `tools/nav-reserve-proof/schwab-tee/enclave/` |
| AWS operator runner, archive verification | `tools/nav-reserve-proof/schwab-tee/operator/` |
| Scripts run on the EC2 parent | `tools/nav-reserve-proof/schwab-tee/parent/` |
| Mint-side Schwab deposit reader (productionrpc) | `tools/nav-reserve-proof/schwab-tee/mint_reader/` |
| Reading job (schedule, lock, rehearsal, submit) | `ops/b24-live/daily.py` |
| Chain-copy rehearsal tool | `tools/b23-nav-canary/` (Rust, `postfiat-b23-nav-canary`) |
| Proof, qualification, submit helpers | `tools/b23-nav-canary/*.py`, `ops/b23-tee-nav/daily.py` |
| Timer and service | `ops/b24-live/b24-tee-nav-daily.{timer,service}` |

Run everything from the live checkout `~/repos/postfiatl1v2-live` with the ops interpreter:

```bash
python3 -m venv ~/repos/postfiatl1v2-live/.venv-ops
~/repos/postfiatl1v2-live/.venv-ops/bin/pip install -r ops/requirements-ops.txt
```

## Testnet-1 NAV jobs

Use this section on the testnet operator. The rest of this page describes the legacy route job.
The testnet job requires the six local validator RPC tunnels. It never opens a validator
shell, mints inventory or advances a market route. The initial zero inventory gives a NAV
of 1.000000 under the overlay rules. Read the attested reserve amount separately in
`nav_reserve_proof_status`. The runner refuses nonzero issued inventory.

The operator needs its existing issuer accounts, asset IDs, capture inputs, circuit checksums,
recovery key, cost ledgers and deployed B24 guest and binaries. Keep these outside Git. Use
a clean, detached r14 reader checkout inside the live repository at `.nav-reader-r14` with
`tools/nav-reserve-proof/schwab-tee`, `tools/b23-nav-canary` and `ops/colab-prover`.
This keeps the reviewed reader revision independent of edits to other operator scripts.

Build the verifier from this branch using
`cargo build --locked --release -p postfiat-execution --example nav_empty_overlay`.
Install it as `bin/nav_empty_overlay` in the operator's `pq-testnet-1-navcoins/r14` state
directory. Set `capture-root` there to the absolute path of a private build directory.
Set `B23_BUILD_ROOT` to a dedicated scratch directory when building the validator release rehearsal
tool. Verify its digest against the release file. The testnet path needs only the local copy.

After each validator roll run `ops/b24-live/check_release_pins.py` from the live checkout.
It reads the six RPCs and checks the shared B24 and BMNRC release table and local tool.
PFUSDC checks the chain, profile and signer separately. Exit 1 indicates a pin or tool
problem. Exit 2 means there is no verified fleet to pin. Resolve a split rollout first.

For a new release, check the staged `evidence/source-revision` and `evidence/binary.sha256`.
Run the printed build command once. If the live checkout lacks the source commit, set
`r14/rehearsal-repo` in the private state directory to the absolute path of the operator
checkout containing that commit and the reviewed tool lock. Compare the generated row
with the staged release, update the shared table and rerun the check. Keep the r14 reader,
guest and journal in place across validator rolls.

Select this job by placing the single line `postfiat-testnet-1` in `r14/enabled`.
From the live checkout use the ops interpreter for these commands.

- `ops/b24-live/daily.py --check` checks the inputs, credential file presence, GPU
  availability, budgets, release and chain state without renting, signing or capturing.
- `ops/b24-live/daily.py --bootstrap` starts the first B24 reading after step D.
  The measured profile is derived after two matching enclave builds. The issuer registers
  it and the NAV asset before the observation. Signing uses the in-place everyday key.
- The existing timer calls `--execute` at 17:55 UTC. It requires an existing finalized
  seed and skips a day already observed. The observation is bound near 18:15 UTC.
  A proof must land within ten blocks. Increasing the profile epoch gap to 4,320 blocks
  does not extend that deadline or the 100-block price-use window.
- After a missed window and explicit authorization for a paid observation, use
  `ops/b24-live/daily.py --now`. This takes a fresh reading at the actual time.
  It requires a finalized seed and refuses a second attempt or pending submission.
- Each GPU attempt reserves $5 against $40. A fresh instance key and a separate
  destruction timer are installed before proving. The AWS caps remain $9 per run,
  $250 per month and $250 cumulative. Reservations stay charged on failure.

For BMNRC, set `RESERVE_PROOF_CLI` to the pinned reserve proof executable and make the
reviewed tokenized equity adapter available on the Python path. Run
`ops/b24-live/bmnrc_reading.py check` after registration to verify the template, attestor commitments,
guest, six-validator release, committee and local and active registrations,
then `price` to check Felix freshness. The `register` command checks the active committee
and binds the issuer profile. The `read` command requires explicit permission for public
balance reads and the flag `--allow-public-balance-reads`. These are attested sources.
A stale market price must stop collection. Never reuse a pre-restart packet.

For weekday BMNRC readings, the operator must have clearance for the existing read-only
Ethereum balance checks. Configure a private `~/.config/postfiat/bmnrc-r14.env` with
absolute paths for `BMNRC_PYTHON`, `PYTHONPATH` (reviewed adapter), `RESERVE_PROOF_CLI`
and `TMPDIR` (private scratch). This SP1 CPU backend needs the local
`ghcr.io/succinctlabs/sp1-gnark:v6.1.0` image to finish Groth16 proofs. The service uses
`sg docker` for an operator already in that group and checks access before collection.
Use the same testnet selector as B24. After registration,
check the template and install the units from the live checkout.

```bash
install -m 644 ops/b24-live/bmnrc-nav.{service,timer} ~/.config/systemd/user/
systemctl --user daemon-reload
systemctl --user enable --now bmnrc-nav.timer
systemctl --user list-timers bmnrc-nav.timer
journalctl --user -u bmnrc-nav.service -n 20
```

The timer calls `scheduled --allow-public-balance-reads` every five minutes from
01:05 through 23:55 UTC Monday through Friday. A stale quote logs a deferral and leaves
the epoch open. Each new attempt collects fresh evidence. The job checks the 120-second
market and 1,800-second finalized-block limits before attestation and uses CPU proving.
A successful day skips subsequent triggers. A daily reading does not cover all 100-block
pricing windows.

Check the issuer's `BMNRC/epoch-N` directory for both receipts and `complete.json`.
A successful service exit alone can mean a deferral. Only a certified submit with a
matching pending packet on all six can resume at finalization.

Each operation writes an intent before submission. If an intent lacks finality, inspect
the issuer history and the certified transaction on all six nodes before any further action.
Never resubmit on a timeout. Stop the timer before changing networks. Preserve the journal
and all budget records.

## What a legacy reading does

`daily.py` runs these stages in order. Each failure writes `failure.json` with the stage name
in the run directory and stops; nothing retries on its own.

1. `pre-capture-runtime-check`: read all six release manifests, select the matching row in
   `ops/b24-live/known-releases.txt`, then check the running transport and RPC binaries on every host and the rehearsal tool on the job machine and validator-0.
2. `chain-read`: the next epoch must be `finalized_epoch + 1` under the expected proof profile,
   and the asset must not be halted.
3. `collector-plan`, `aws-preflight`, `budget`: reviewed plan, no leftover instance, a cost
   reservation within $9 per run and $250 per month and lane.
4. `capture`: one EC2 parent builds the enclave image twice (PCRs must match), the Schwab
   credentials are sealed to KMS for that enclave, and the enclave reads the account. The
   instance is torn down; `final-inventory.json` must show no billable compute left.
5. `archive-verification`, `reading-qualification`, `proof`: the encrypted archive is checked
   against the source bytes, negative readings are rejected, and the SP1 proof is generated on
   the GPU prover and verified.
6. `chain-lock`, `runtime-check`, `rehearsal`: under `b23-coord/chain.lock`, the three
   transactions are replayed on a copy of current chain state. A deliberately corrupted proof
   must be rejected and the real one accepted.
7. `submission`: `nav_reserve_submit`, `nav_epoch_finalize`, `pftl_uniswap_route_epoch_advance`,
   each checked for an accepted receipt and full ledger match on all six validators.
8. `landing-check`: the new epoch must read back as finalized with this reserve packet.
   The line `READING COMPLETE … epoch N, NAV x` is appended to `b23-coord/status/now.md`.

Run directories are under `b23-coord/evidence/tee/b24-daily/` (`daily-*` scheduled, `now-*`
on demand).

## Commands

```bash
cd ~/repos/postfiatl1v2-live
PY=.venv-ops/bin/python

$PY ops/b24-live/daily.py --check      # reads all six validators and checks executable hashes over SSH
$PY ops/b24-live/daily.py --now        # on-demand reading (refuses while the timer's run is active)
$PY ops/b24-live/daily.py --resume <run-dir>
```

The timer starts `--execute` at 17:55 UTC for a fixed 18:15 UTC measurement.
`--now` schedules an immediate reading with a short preparation lead.
`--check` needs RPC and SSH connectivity and makes zero AWS calls or chain writes.

`--resume` finishes a run that already has a capture and a verified proof. It never starts an
AWS instance.

- For an unsent reading, resume runs stages 6 to 8 only within 12 hours of the capture cutoff. After that, take a fresh reading.
- If only the submit landed, resume verifies acceptance on all six at the same tip before running finalize and pricing. This continuation precedes the age check. If finalize or pricing may also have landed, inspect the six receipts and the finalized packet before retrying. The continuation replays both remaining operations.
- It refuses if `complete.json` exists.

## When it fails

Read `failure.json` in the run directory first.

| Stage / message | Cause seen before | Fix |
| --- | --- | --- |
| Unreachable validator | Fleet release cannot be established | Restore RPC and SSH reachability to the named host and repeat `--check`. |
| Mixed release or process hash mismatch | Manifests or running processes disagree | Finish or roll back the operator-approved fleet rollout, verify both units on each affected host, then repeat `--check`. |
| Release missing from known releases | All six agree but the job lacks a matching row | Verify the release commit and node SHA. On the job machine run `ops/b24-live/rehearsal_tool.sh <release-name> <commit> <node-sha256>`, review and install its printed row in `ops/b24-live/known-releases.txt`, then repeat `--check`. |
| `collector-plan`: MINT reader path is unavailable | `mint_reader/observe_deposit.py` missing | It is in this repository; check the checkout |
| Rehearsal tool missing or digest mismatch | Wrong artifact or build machine | Rebuild with the release helper on the job machine, verify its printed hash and release row, then run `--check` to verify the local tool and validator-0 copy. |
| `submission`: `rpc_finality_submit_failed … Permission denied (os error 13)` | Root-owned entries in `/var/lib/postfiat/validator-N/certified-send-outbox/` | `chown` those entries to `postfiat`. Check whether the submit landed (six-validator receipt for the tx id in `live/01-daily-submit/expected-state.json`) before anything else, then `--resume` |

A failed run costs its AWS reservation. Use `--resume` rather than a fresh `--now` whenever the
run directory has `proof/public-values.bin` and `archive-verification.json`.

## Changing the enclave

Any change to `pftl_schwab_tee/` or `enclave/` changes the measured image, so its PCRs and the
proof profile change. Before the next capture:

1. Build twice and confirm identical PCRs.
2. Register the new profile with issuer-signed `nav_asset_register` on a chain copy, and qualify
   two hardware readings on it.
3. Prepare the rollback rebind.
4. Rebind live and take one `--now` reading, checked on all six validators.

Until that is done, a capture from changed code stops at `bind_measured_profile` ("Measured
daily profile differs") before any credential is released.
