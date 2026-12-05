# Vote bloat: state of the work

Updated 2026-12-05 UTC against `main` at `cd480946c`. The **Consensus (Cobalt)** box owns block size bloat under Network P0s. Pull request [#490](https://github.com/postfiatorg/postfiatl1v2/pull/490) added the compact vote spec and codec. The node still writes the existing format.

At six validators, three vote sets took 92% of a one-transfer block record with every vote kept. Each ML-DSA-65 prepare vote used 11,577 bytes and each precommit vote used 11,579. Both carry the public key and signature in hex. A block-certificate vote used 6,929 bytes. It carries the hex signature and takes the key from the registry. With ML-DSA-87 lengths, the model puts a prepare vote at 15,493 bytes and a block-certificate vote at 9,565. [Compact vote spec, sections 2 and 5](../specs/consensus-compact-vote-v1.md)

| Validators | ML-DSA-65 existing, measured | ML-DSA-65 compact, modeled | ML-DSA-87 existing, modeled | ML-DSA-87 compact, modeled |
|---:|---:|---:|---:|---:|
| 6 | 195,549 | 88,671 | 262,273 | 122,059 |
| 16 | 496,938 | 221,681 | 668,342 | 307,785 |
| 25 | 768,198 | 341,390 | 1,033,814 | 474,942 |

All figures are stored record bytes for one transfer with every vote kept. The batch is stored separately. The spec reports local ML-DSA-65 measurements from `scripts/block-byte-account`. The [size model](../../scripts/compact-vote-size-model) uses keys and signatures of the specified lengths and computes compact format (c). Its 307,785 bytes at 16 validators exceed the proposed 250 KB budget.

| Piece | State | What exists | What is missing |
|---|---|---|---|
| Vote format | Codec merged | The [codec](../../crates/types/src/compact_vote.rs) encodes a set with a committee position, scheme tag and binary signature for each signer. The [tests](../../crates/types/src/compact_vote/tests.rs) cover golden bytes, encoded sizes, round trips and rejection of duplicate signers. | Wire the format into node writers, verifiers, storage, transport and replay. |
| Activation | Proposed | The spec defines a new chain's `compact_vote_activation_height` and how to read blocks on either side of it. | Implement the height switch and verify that chains without it retain their original bytes and certificate IDs. |
| Measurements | Existing-format baseline and size model | The table covers 6, 16 and 25 validators. The model reproduces those three ML-DSA-65 baseline sizes. | Measure stored bytes and network bytes with compact votes active at **6, 16, 25 and 35 validators**. |
