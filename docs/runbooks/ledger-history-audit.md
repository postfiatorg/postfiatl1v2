# Audit an exported ledger history

Run this read-only check on **copies from the same snapshot**, using a finalized checkpoint verification report obtained independently from a trusted operator. Run from the repository root with Python 3. No endpoint, credentials, or installed packages are required.

```sh
scripts/ledger-history-audit --history blocks.json --tip chain_tip.json --checkpoint checkpoint-report.json
```

Supply the legacy JSON block log (or an equivalent JSON export), the node's chain tip, and the JSON output of finalized checkpoint verification. The audit checks these projections of the upstream formats:

| Input | Fields and checks |
| --- | --- |
| Block log | Walk `blocks[].header` in file order. Heights advance by one. The first parent is `genesis` for full history or the checkpoint hash for retained history. Every later parent equals the preceding block hash. |
| Chain tip | Require schema `postfiat-chain-tip-v1`. Compare chain ID, genesis hash and protocol version with the report. Compare the last height, block hash and state root with the tip. |
| Checkpoint report | Require schema `postfiat.finalized_checkpoint_verification.v1` and `verified: true`. For full history, the reported positive height must exist, and its hash, state root and certificate ID must match the header. For a pruned log, require the report at exactly `history_base_height`; its hash anchors the first retained parent. If no blocks remain, compare its hash and state root directly to the tip. |

A report for a different chain, height or snapshot can legitimately fail these comparisons. Check the reported location and export provenance before investigating a node. The utility compares recorded identities and links. Validating signatures, recomputing block hashes or state roots, and authenticating the supplied report require the node's verification tools. A genesis-only chain has no finalized block to anchor. Inputs must be regular UTF-8 JSON files within 64 MiB for history and 1 MiB each for tip and report. Larger histories require another verification method.

With a valid invocation, stdout is one stable JSON line. Exit 0 means all comparisons passed. Exit 1 identifies the first consistency mismatch. Exit 2 indicates an unreadable, malformed, oversized, or unsupported input. Incorrect command-line usage also exits 2 and prints argparse help on stderr. After input decoding the comparison order is schema, verified flag, domain, checkpoint range, ordered headers, then final tip.

## Reproduce the fixture matrix

```sh
AUDIT_EVIDENCE_DIR="$PWD/audit-evidence" python3 -m unittest discover -s python/tests -p test_ledger_history_audit.py -v
(cd audit-evidence/valid && ../../scripts/ledger-history-audit --history history.json --tip tip.json --checkpoint checkpoint.json)
```

Each case directory contains all three inputs and the stdout, stderr and exit code from two CLI processes. The harness checks byte equality and forbids socket creation and file writes inside each CLI process. The synthetic headers and checkpoint exercise consistency only. The harness writes evidence outside node state.

The upstream definitions are `BlockLog`, `BlockHeader` and `ChainTipState` in `crates/types/src/core_chain.rs`, the tip reconstruction in `crates/node/src/storage_commit.rs`, and the finalized checkpoint verification report in `crates/node/src/batch_snapshot.rs`.
