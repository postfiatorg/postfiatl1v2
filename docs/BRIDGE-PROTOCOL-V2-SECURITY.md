# Bridge Protocol V2 security

## Ethereum header updater

An Ethereum application needs a fact about a specific finalized block. The shared updater verifies finality once. A vault can then prove a balance under the block's state root and a NAVCoin route can prove a cancellation under its receipts root. Neither read advances the light client.

**Status.** The guest, registry and native verifiers are available as code. The registry is in memory. Current dispatch still uses the combined Ethereum ingress guest and committee-certified NAVCoin receipts described in the [bridge specification](specs/bridge-core-v1.md). No existing route has changed authority.

1. Governance must pin the mainnet header program key, a trusted finalized Beacon header root and slot, its current sync committee root, the corresponding execution height and the retention limit. The bootstrap cannot authorize application reads.
2. The SP1 guest in [the archived Beacon updater](https://github.com/postfiatorg/postfiatl1v2/blob/8a59736d05e75561b8b755121d1852b0b6bb6c2c/programs/ethereum-beacon-header/src/lib.rs) checks the mainnet genesis validators root and fork schedule. It rebuilds the Helios store from the prior finalized header and committee, applies up to eight verified committee updates and a verified finality update, then reads the finalized execution payload. It accepts no contract storage. Helios checks the BLS signatures, finality branch and inclusion of the execution payload. Only a newer finalized slot can advance the store.
3. The registry in `crates/execution/src/ethereum_beacon.rs` reconstructs the 283-byte journal in `crates/bridge/src/ethereum_beacon.rs` from its current anchor and the proposed header. It verifies a bounded SP1 Groth16 proof under the pinned key. The journal binds the mainnet domain, prior and next anchors (slot, Beacon root, committee root), execution block number, state root, receipts root and parent hash. The block number must also increase. A failed update changes nothing.
4. A single update covers up to 256 consecutive execution blocks within the retention limit. Starting from the authenticated parent hash, execution checks every intervening RLP header (at most 4 KiB each) by Keccak-256 and exact descending block number. The finalizing slot belongs to the checkpoint. An event between checkpoints uses its own block's receipts root. Gaps, omissions and partial commits fail.
5. Applications call `get_header(block_number)`. Exact lookup prevents substituting the latest block for a missing one. Evicting the oldest entry leaves the advancement checks intact. Another updater may win a race and invalidate an outstanding header proof. Existing application proofs remain usable for as long as their block is retained.

## Native inclusion checks

| Request | Authenticated path | What the application must supply |
| --- | --- | --- |
| Account | `state_root → Keccak256(address[20]) → RLP([nonce, balance, storageRoot, codeHash])` | Governed address and expected implementation identity |
| Storage | `account.storageRoot → Keccak256(slot[32]) → RLP(uint256)` | Independently derived contract slot and value predicate |
| Log | `receipts_root → RLP(transaction_index) → exact receipt → log_index` | Successful receipt, expected controller, event signature and ledger fields |

State verification in `crates/bridge/src/ethereum_state.rs` follows hashed references and embedded short lists, consumes the complete compact path and rejects trailing nodes. Each inclusion allows at most 65 nodes of 16 KiB each. Missing values cannot prove zero or non-consumption. The receipt parser in `crates/bridge/src/ethereum_receipt.rs` retains its existing limits and typed and legacy receipt rules. Receipt keys use the transaction index directly in RLP form.

The NAVCoin adapter in `crates/execution/src/pftl_uniswap_ethereum_verification.rs` compares every decoded V2 consumption, cancellation or return field with the expected event. Cancellation also binds the block number. It takes no checkpoint certificate. Callers must derive the expected event from trusted route and packet state. A valid log alone cannot move balances, establish an expired deadline or spend a packet twice.

## Before activation

- Rebuild the header guest independently, derive and govern the key, and exercise real proofs against the release verifier. The guest locks SP1 6.3.1 and execution currently resolves 6.10.0. Native witness tests do not establish interoperability. Groth16 retains its trusted setup and pairing assumptions.
- Bind the registry’s deterministic `state_commitment()` to replicated state. It covers the key, retention limit, anchor, height and every retained entry in ascending order. Version the update operation, replay rules and route selection at an explicit activation height. Preserve historical certificates. After cutover a missing header or invalid proof must fail closed without a committee fallback.
- Size retention for the longest claim or refund window. Rehearse catch-up with earlier checkpoints and recovery if finality stalls longer than the batch limit. Test skipped slots, committee rollover, freshness and relay delays. A signature slot alone supplies no wall-clock bound.
- Preserve code and slot policy, nullifiers, caps, pause rules and supply accounting. Require one terminal transition per debit. Enabling permissionless refunds still requires changing operator authorization and preserving cancellation and deadline checks. Base needs its own rollup finality evidence.
- Verify failure and recovery on the activated path before moving value. Transparent proof verification and a relay fee bound to its prover remain open.

## Appendix: Academic Literature & Standards

1. [SoK: Communication Across Distributed Ledgers](https://eprint.iacr.org/2019/1128) — Alexei Zamyatin, Mustafa Al-Bassam, Dionysis Zindros, Eleftherios Kokoris-Kogias, Pedro Moreno-Sanchez, Aggelos Kiayias, William J. Knottenbelt (2021).
2. [zkBridge: Trustless Cross-chain Bridges Made Practical](https://arxiv.org/pdf/2210.00264) — Tiancheng Xie, Jiaheng Zhang, Zerui Cheng, Fan Zhang, Yupeng Zhang, Yongzheng Jia, Dan Boneh, Dawn Song (2022).
3. [EIP-1186: RPC-Method to Get Merkle Proofs (eth_getProof)](https://eips.ethereum.org/EIPS/eip-1186) — Christoph Jentzsch, Simon Jentzsch (2018).
