# Scripts Directory

This directory keeps only core operational scripts. One-off smoke tests,
generated verification harnesses, and historical release probes were archived
outside the repository under `~/repos/postfiat-archive/postfiatl1v2/`.

## Retained Scripts

| Script | Description |
| --- | --- |
| `check` | Runs Rust formatting, workspace compilation, and shell syntax checks for retained scripts. |
| `lint-debt-report` | Measures per-crate Rust code-quality and lint debt (`--json`, `--with-clippy` for `too_many_lines`, `unwrap_used`, `expect_used`, `missing_docs`). |
| `node-init` | Initializes a single local `postfiat-node` data directory. |
| `node-run` | Runs a single local node from `DATA_DIR`. |
| `node-status` | Prints status for a single local node. |
| `node-faucet` | Runs the node faucet command for the selected local node. See `docs/runbooks/faucet-testnet-transactions.md` for the full faucet send flow. |
| `node-transfer` | Creates a simple transfer from the selected local node. |
| `node-account` | Reads account state for an address from the selected local node. |
| `node-helper-smoke` | Runs the single-node helper path end-to-end and verifies the devnet storage acknowledgement. |
| `pftl-transfer.py` | One-command Python wrapper for `request_faucet_pft` and `send_pft` with env/flag-driven defaults. |
| `run-prod-soak` | Runs a four-validator signed-transfer soak on Linux and emits the threshold-gated SOAK stage. See [production soak](../docs/evidence/latency.md#production-soak). |
| `devnet-up` | Builds and initializes a local multi-validator devnet. |
| `devnet-submit-transfer` | Submits and applies a transfer batch across the local devnet. |
| `devnet-cobalt-transition` | Exercises a local Cobalt validator-set transition batch. |
| `devnet-restart` | Restarts local devnet validators from existing data directories. |
| `devnet-status` | Checks local devnet validator height, root, and status convergence. |
| `devnet-down` | Removes local devnet data. |
| `devnet-helper-smoke` | Runs the local multi-validator devnet path end-to-end (`devnet-up`, `devnet-submit-transfer`, `devnet-restart`) on two validators and checks convergence. |
| `wan-devnet-transaction-preflight` | Read-only WAN transaction gate: checks validator RPC reachability, height/root convergence, mempool emptiness, finality capability, and optional SSH process/binary inventory before wallet or Python transaction tests run. |
| `wan-devnet-transaction-matrix` | Read-only Stage 7 matrix command: records current accepted evidence, wallet-facing read probes, disabled write surfaces, and open transaction categories without guessing schemas or mutating state. |
| `wan-devnet-latency-run` | Stage 8 latency evidence runner: gates on fleet health, then measures wallet-facing native PFT, memo `payment_v2`, and FastPay proxy-cycle latency into raw JSONL plus summary reports. |
| `wan-devnet-state-sync` | Fast controlled-WAN repair for a lagging validator: majority-checks the fleet, backs up the target, copies replicated state from a healthy validator, preserves local keys/topology, and restarts services. Use this instead of `rpc-catch-up` when historical proof-heavy blocks would replay slowly. |
| `testnet-readiness-gate` | Runs the local controlled-testnet readiness gate. |
| `testnet-p0-network-gate` | Runs the P0 network readiness gate for testnet infrastructure. |
| `testnet-node-run-peer-certified-smoke` | Runs the peer-certified batch smoke test. |
| `testnet-wallet-minimum-smoke` | Runs the minimum wallet flow smoke test. |
| `test-validator-doctor-invocations` | Checks every `testnet-validator-doctor` command in the fenced code blocks of `README.md` and `docs/` against the doctor's own parser and the unit names the deployments ship (`postfiat-validator-N.service`, `postfiat-validator-N-rpc.service`), runs the bad fixtures in `fixtures/validator-doctor-invocations/` as negative controls, and checks a malformed `node_id=unit` mapping is rejected before `cargo build`. Standard library only; exits 0 when all pass, 1 otherwise. |
| `repro-transfer-fee-quote-pending-recipient` | Regression check for issue #193: quotes and submits a transfer to a recipient a pending transfer creates, then checks the quote, the declared fee and the receipt agree. Exits 0 on main, 1 on a regression; `--control` runs the empty-mempool case. See `repro-transfer-fee-quote-pending-recipient.md`. |
| `rehearse-phase3-deployment-order.py` | Rehearses the Phase 3 deployment order on a local Anvil (chain id 84532, disposable keys): predicts the verifier and lock addresses from two dedicated deployers and their code hashes, pins the lock in a lane genesis read by `postfiat-node init`, deploys at the planned nonces, reads back every constructor value, runs one Lock and refuses a deployer nonce off by one. See `rehearse-phase3-deployment-order.md`. |
| `pft-lane-export-relay.py` | Takes a lane export from PFTL to the Base lock: `input` (the proof input once the block is final), `prove` (execute-only placeholder or an external prover), `release` (checks every readable revert, then sends; off a loopback Anvil it needs `--gas-limit` and `--max-fee-per-gas`), `advance-checkpoint` and `status`. |
| `rehearse-lane-roundtrip.py` | One local round trip of PFT: a Lock on Anvil released on a local PFTL chain, exported back and paid out of the same lock through the real verifier with a mock SP1 verifier. Record `docs/review/lane-roundtrip-rehearsal-20261110/`. |
| `test-validator-host-sandbox` | Tests the opt-in sandbox drop-ins for the validator RPC and transport services (`ops/validator-host/systemd/`): drop-in contents and `install.sh` with a stub `systemctl`; with root and a sha256-verified release binary, throwaway transient units before/after (replies, readiness, `systemctl show`, `systemd-analyze security`), one probe per directive and `--negative-controls`. See `docs/runbooks/validator-host-sandbox.md`. |
| `block-byte-account` | Where the bytes of one stored block go: each vote set (block certificate, prepare and precommit), the proposal, the header's other fields, one vote of each kind field by field, the transactions from the batch archive, and the certificate part's size in a transport frame against the 4 MB cap. Reads a data or snapshot folder or one block file; the parts add up to the record. |
| `block-byte-account-local` | Makes one-transfer blocks on a local chain of N validators with `tx-latency-benchmark` (all votes, as issue #356 measured), then runs `block-byte-account` on the last block. |
| `compact-vote-size-model` | Block sizes under today's vote format and the two options of `docs/specs/consensus-compact-vote-v1.md`, on ML-DSA-65 and ML-DSA-87, with all votes, quorum-only votes and fewer certificates, and the validator count at which a block's certificates stop fitting one 4 MB frame. Rebuilt from measured blocks; its first lines show it reproduces them. |
| `rehearse-lane-base-sepolia.py` | The Phase 3 deployment-order dry run on Base Sepolia as one resumable command; `--fork` runs it on a local Anvil fork and sends nothing. Runbook `docs/runbooks/lane-base-sepolia-dry-run.md`. |
