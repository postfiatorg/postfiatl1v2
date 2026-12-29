# Bridge Core Specification v1

**Baseline** `db159c4e1ab2c84f4ade3bad07a0671ba6effac1` · **Component** `bridge-core` · **Scope** `crates/bridge`, `crates/proofs` and the guests in `programs/`.

A bridge transfer changes two ledgers. To decide whether to credit value, the receiving ledger needs to know
which source state it can trust, what happened in that state and whether the transfer has already settled.

**V2 Ethereum evidence.** The [shared Beacon updater](../BRIDGE-PROTOCOL-V2-SECURITY.md) and native state and receipt checks below extend the baseline. The transaction dispatcher enforces genesis-selected inbound activation (§2). The activation gates in §8 still apply.

**Scope since 28 December 2026.** Bridge transfers use Solana only. The Ethereum pfUSDC guest, prover and contracts remain for A666 and [legacy vaults](https://github.com/postfiatorg/postfiatl1v2/blob/main/deployments/README.md#legacy-evm-vaults-and-a651).
References below to the Beacon, pfETH, Sepolia and Arc guests describe the [archived programs](https://github.com/postfiatorg/postfiatl1v2/tree/8a59736d05e75561b8b755121d1852b0b6bb6c2c/programs).

## Terminology & Notation

| Term | Meaning in this specification |
| --- | --- |
| `PFTL` | Post Fiat Layer 1, the ledger that receives deposits and originates withdrawals and exports. |
| `pfUSDC` | A PFTL receipt for USDC locked in a source vault. Ethereum and Solana have separate backing and receipt series. |
| `NAVCoin` | A floating-value asset whose issuance and redemption depend on reserve evidence and net asset value (NAV). |
| `BMNRC` | BMNR Carry NAVCoin, the asset on the testnet primary market route discussed in §7. |
| `FastSwapCommitteeV1` | The governed roster of validators whose votes certify an external checkpoint. |
| `BFT_CHECKPOINT` | The receiver authenticates an external receipts root through a committee quorum and checks an event under that root. |
| `TRUSTLESS_FINALITY` | The V2 outbound class in which Ethereum verifies a proof of PFTL finality and the source receipt. |
| `CONTROLLED` | A V1 rehearsal route that relies on operator evidence. Strict validation forbids live value and a checkpoint policy. |
| `Option D` | The root-account design in which genesis determines whether Solana deposits must use 32-byte PFTL recipients. |
| `PFSOLRC2` | The eight-byte prefix of the Solana vault's 144-byte root-recipient receipt. |
| `PFSOLDP1..4` | Four Solana deposit journal prefixes. The prefix selects the recipient width and how to locate the signing slot (§3.2). |
| Guest, journal | A guest is a program whose execution the SP1 virtual machine proves. Its journal contains the public values committed by that execution. |
| `ELF` | The compiled guest executable in Executable and Linkable Format. |
| `program_vkey` | The program-specific SP1 verification key used to check a proof against the intended guest. |
| `K(x)`, <code>x &#124;&#124; y</code>, `[a,b)` | Ethereum Keccak-256, byte concatenation and a byte range starting at `a` and ending just before `b`, respectively. |

**Deployment boundary.** The December testnet-1 record shows a live BMNRC primary route.
It leaves the active guest keys and end-to-end Ethereum export unverified. The November USDC audit covers devnet-2.
Section 7 separates those network observations from the artifacts retained at this commit. Handling external mainnet assets establishes no claim of PFTL mainnet readiness.

## 1. What authorizes a transfer?

The direction of travel determines what the receiver must verify. For example, an Ethereum deposit is a claim
about persistent contract state. A refund is a claim that a particular cancellation event occurred.

| Direction | Evidence required on the strict path | State protected |
| --- | --- | --- |
| Ethereum USDC → PFTL | Beacon-finalized account and storage inclusion (§3.1) | Deposit proposal, beacon anchor, single claim |
| Solana USDC → PFTL | Certified block and vault receipt under an authenticated epoch set (§3.2) | Deposit IDs, source series and cap |
| PFTL pfUSDC → external vault | Finalized accepted burn and exit leaf (§3.3) | Withdrawal authorization distinct from checkpoint maintenance |
| PFTL NAVCoin → Ethereum → PFTL | Source export receipt for V2 mint or cancellation, then certified Ethereum logs for PFTL settlement (§§4–5) | A debited packet can settle as consumed or refunded once. A return requires a separate burn. |
| Base → PFTL | Certified lock log under the lane policy (§4) | Lock nonce, release window and native balance |

**Settlement rule.** The receiver verifies the evidence against the authorized route and starting state before crediting value.
It checks the transfer's identity so that changing the proof bytes cannot make the same transfer spendable twice.
If a mint has not been reported, the packet remains unresolved until affirmative evidence arrives (§5). Simulation, historical replay exceptions and debug proofs have no role in live authorization.

## 2. Trust-Class Taxonomy

Following [Zamyatin et al., SoK, ePrint 2019/1128](https://eprint.iacr.org/2019/1128), this taxonomy groups transfers by whose
assertions the receiver accepts. A trusted third party (TTP) can affect **safety** by authorizing a false statement.
It can affect **liveness** by preventing a true statement from settling. These descriptive classes leave the wire values unchanged.

| Class | What safety depends on | Who or what can delay settlement |
| --- | --- | --- |
| Ethereum light client | The initial beacon header and committee must be correct. Ethereum finality and sufficient honest sync committee participation must hold. | Committee participation, witness providers, prover and submitter |
| Solana stake certificate | The governed anchor and handoffs must identify the right stake and validators. Governed safety profiles verify BLS proofs of possession. Honest voting remains an assumption. | Certificate signers, data capture, handoff and deposit provers |
| PFTL finality proof | The verifier must start from the right chain, authority and checkpoint. It relies on PFTL consensus, guest ancestry and application checks, and the destination contract. | Validators, prover, relay and destination inclusion |
| Committee checkpoint | Honest members must attest only canonical, sufficiently deep blocks and the correct receipts root and observed head. | Loss of quorum, missing block receipts or an unavailable authorized submitter |
| Controlled rehearsal | The operator supplies the evidence. Strict V1 confines this class to rehearsal. | Operator |

### How much agreement does the receiver check?

**Ethereum.** The witness selects the mainnet specification. The `helios_consensus_core` client verifies aggregate
signatures and branches for a **512-member Beacon sync committee**. Applying a supermajority update requires
`3 × participants ≥ 2 × 512`, so at least 342 members must participate. The client does not replay the full validator set.

**Solana.** Fast finality requires notarization by at least 80% of stake. The slow path requires both notarization of
the block and finalization of its slot, each by at least 60%. Fallback votes do not count.
Two 60% sets intersect in at least 20% of stake, which motivates the conservative assumption of **<20% Byzantine stake**.
The guest measures signing stake. It cannot measure the actual Byzantine fraction (`programs/pfusdc-sol-mainnet-ingress/src/certificate.rs:3-16,188-204`).

**Committee checkpoints.** At the minimum roster size, three of four members can sign a false root.
Even a correct inclusion proof will then authenticate only what those signers committed to. Section 4.1 explains how the receiver checks both the votes and the inclusion proof.

### Why the V2 trust class changes with direction

Ethereum accepts a V2 export under `TRUSTLESS_FINALITY` without asking a separate external committee to attest the export.
This still relies on PFTL consensus, the starting authority, the program and the verifier.
When current dispatch confirms consumption, refunds a cancelled export or imports a return, it relies on `BFT_CHECKPOINT`. A round trip therefore depends on **both** trust models.

These labels apply to the NAVCoin route. They do not classify every pfUSDC transfer. Strict V1 accepts only `CONTROLLED` or `BFT_CHECKPOINT`. V2 requires the two directional classes above,
starts with live value disabled and can enable it at epoch advance (`crates/execution/src/pftl_uniswap_ethereum_verification.rs:82-119,121-161,178-274,630-665`).

### Shared authorities and dependencies

**Governance and operators.** PFTL governance controls route profiles, proof keys, anchors and committee admission.
Height and expiry checks constrain profiles, but an incorrect key or anchor changes which statements pass.
The NAV issuer or reserve operator can advance policy and pause the route. Ethereum bridge policy updates require
the issuer and the next authority epoch. These checks guarantee neither a universal upgrade timelock nor a user exit window or slashing remedy.

**SP1 and setup.** Proof safety depends on the zkVM, recursion, BN254 Groth16 setup and verifier, including the
circuit key and `program_vkey`. The three USDC guest packages lock `sp1-zkvm` at **6.3.1**. Execution declares `sp1-verifier = "6.3.1"` and the workspace resolves **6.10.0**.
Execution checks the proof kind, nonempty inputs and byte limits before verifying the journal with the program key
and `GROTH16_VK_BYTES`. ML-DSA signatures do not make the Groth16 wrapper post-quantum.

**Build and delivery.** Verification with a given key cannot establish which source produced the ELF.
Until reviewers independently reproduce the deployed identity, the builder and release custodian remain safety TTPs.
A sound proof can come from an untrusted prover. Someone still has to obtain the data, pay for proving,
relay the result and secure inclusion. Operators and the signing quorum can fail independently.

### Design choices relative to zkBridge

[zkBridge, §§3.2.2, 4–6 and Appendix G](https://arxiv.org/pdf/2210.00264) separates a header updater from application proofs.
Its relay argument assumes an honest relay participant and sound light-client verification.
PFTL makes different implementation choices, so the paper's guarantees and benchmarks do not transfer automatically.

| PFTL design choice | Benefit and cost |
| --- | --- |
| Run Rust on the general-purpose SP1 RISC-V zkVM in place of bespoke deVirgo/Gnark circuits. | The guest can express source checks directly, including ML-DSA-65 verification for PFTL finality. The receiver relies on the SP1 stack. |
| Combine finality and asset checks in a single v1 statement. | The legacy receiver checks one proof per submission, even when Solana aggregates internal proofs. This repeats proving work, ties key changes to assets and creates contention on shared anchors. |
| Use the Groth16 wrapper even for native ingress. | A common succinct verifier carries a trusted setup dependency. |
| Enforce reserve pricing, caps and pauses in consensus. | These rules limit exposure independently of the relay while retaining operator authority. |

### V2 shared Ethereum headers and native application proofs

The V2 verifier implements the split in zkBridge Protocol 2. An updater proves a Beacon transition independently of any token, route or deposit. Applications can reuse a retained finalized execution header without advancing the anchor. A competing update can invalidate an updater proof, but cannot invalidate a read against a still-retained block.

**Update.** [`programs/ethereum-beacon-header/src/lib.rs`](https://github.com/postfiatorg/postfiatl1v2/blob/8a59736d05e75561b8b755121d1852b0b6bb6c2c/programs/ethereum-beacon-header/src/lib.rs) pins Ethereum mainnet genesis and forks, rejects contract storage and reconstructs the Helios store with only the finalized header and current sync committee. It verifies up to eight updates and a finality update, including BLS signatures and execution payload inclusion. The guest publishes the two anchors and the execution block number, state root, receipts root and parent hash from the same finalized payload. Each anchor includes the slot, Beacon root and sync committee root.

**Commit.** `BeaconHeaderRegistry::update` in `crates/execution/src/ethereum_beacon.rs` reconstructs the 283-byte public journal with its own prior anchor. It checks the bounded Groth16 proof under the configured program key before updating the registry. Both slot and execution height must strictly increase. Replays, overwrites and stale proofs fail. A bounded ordered map evicts the oldest entry while retaining the latest anchor. Bootstrap values alone never authorize reads.

**Batch.** One proof covers up to 256 consecutive execution blocks. For example, if the last stored block is 100 and the next finalized payload is 132, the relayer supplies execution headers 131 down to 101. Starting from the proof-bound parent hash, `verify_parent_header` checks Keccak-256 of each full RLP header and requires consecutive numbers. This authenticates both trie roots at every intermediate block, including a cancellation in block 107. The slot identifies the finalizing checkpoint. The cancellation has its own execution height and time. No second header proof or committee vote is needed for that event.

The registry rejects missing or reordered headers, batches that exceed retention, and gaps over 256 blocks. Larger gaps require an earlier finalized checkpoint first. A header is bounded to 4 KiB. The batch is installed atomically after all checks. `state_commitment()` hashes a domain, the pinned key, capacity, current anchor, height and all retained entries in ascending height order. Replicated-state integration must bind this commitment and enforce a retention window covering the full claim and refund horizon.

**Read.** `get_header(block_number)` resolves only the requested retained block. The following consumers require no external checkpoint committee.

| Consumer | Native check | Authorization boundary |
| --- | --- | --- |
| Vault or token | `FinalizedHeader::verify_account` and `VerifiedAccount::verify_storage` in execution and `crates/bridge/src/ethereum_state.rs` authenticate the two secure trie keys described in §3.1. They decode the included account and derive its storage root directly. | Use authorized contracts, code hashes and independently derived layout keys. Inclusion alone cannot authorize a credit. |
| NAVCoin | `verify_beacon_navcoin_event` in `crates/execution/src/pftl_uniswap_ethereum_verification.rs` authenticates a successful receipt by RLP transaction index under the retained receipts root. It checks the expected controller and every V2 consumption, cancellation or return field. Cancellation must match the containing block. | Derive expected values from route and packet state. Keep deadline, replay, burn ID, supply and accounting checks in settlement. A missing header fails without a certificate fallback. |

**Evidence and limits.** The native guest test checks Ethereum slot 14,861,312 and block 25,624,516 from the archived mainnet witness and rejects either substituted payload root. Bridge tests authenticate both contracts and all six slots. Execution tests exercise all three event types, conflicting updates and eviction. Successful registry transition tests isolate the proof boundary. No production proof or deployed key is claimed.

#### Settlement rules for activation

**Inbound activation.** The shared registry above supports batched reads. The transaction dispatcher uses an inline proof against the genesis anchor. Set `inbound_proof_height` to the first mandatory height. `Genesis::for_new_chain` selects 1. Historical genesis files without this field preserve replay. Pin the SP1 program key, trusted Beacon slot, root and sync committee in `inbound_bootstrap`. Missing configuration or unavailable proofs halt affected settlements.

- At and after the sunset, destination consumption, return import, source refunds and external lane releases require `ethereum_beacon::require_inbound`. Reject committee-only evidence and controlled shortcuts even under compatibility replay. Retain route quorum, event inclusion, packet matching and spent-ID checks.
- Authenticate the 283-byte Helios journal against the pinned bootstrap and require a newer finalized slot. For Ethereum use the finalized execution number as the observed head. Follow 1–256 consecutive parent headers by Keccak and RLP to the exact checkpoint hash, height and receipts root. Verify both controller and token EIP-1186 account paths and governed runtimes against its state root.
- For Base (8453), governance must pin an Ethereum contract that records **finalized** Base block hashes. Prove its code hash and nonzero storage word at `keccak256(BE256(head) || mappingSlot)` under the finalized Ethereum state root. Begin with that Base header, then follow the same chain and account checks. Base inherits the adapter's finality and upgrade assumptions. A sequencer head or an unfinalized output cannot serve as this pin.
- **Permissionless evidence.** Any relayer may supply an update or a proof. The ledger determines the controller, recipient, amount and token. Replaying a proof cannot redirect funds. A copied proof conveys no payment right. Paying provers requires a separate transcript-bound payout mechanism.
- **Cancellation and consumption.** For a pending debit, accept exactly one matching terminal event. Anyone may prove a cancellation from the pinned controller, strictly after expiry and subject to the local refund height. Credit only the original debit owner. Require no additional issuer assertion of non-consumption on this path. A missing event, absent storage slot or elapsed deadline cannot independently authorize a refund.
- **Returns and deposits.** Consume the proven burn ID or deposit nullifier exactly once in the same transaction as credit. Preserve reserve checks and exposure limits. Derive vault and token keys from the governed contract layout and require both authenticated runtime hashes before checking balances. Multiple deposits under one retained state root must leave the header cursor unchanged.

Activation requires end-to-end evidence for these rules, including recovery after a gap longer than 256 blocks, independent header and proof providers, and retention across the longest settlement window. The bounded registry by itself gives no liveness guarantee.

## 3. Guest statements and settlement

### 3.1 Ethereum mainnet USDC ingress

The guest proves that a finalized Ethereum state contains the specified deposit and sufficient backing at the policy key.
It reads a CBOR `EthIngressWitnessV1` and aborts on any failed check. On success it commits CBOR `EthIngressPublicValuesV1`.

#### Establish the execution state root

1. **Bind the route.** The guest checks `ethereum-mainnet-usdc-v1`, chain 1, the genesis validators root, the mainnet fork schedule and the anchor's route binding. The auxiliary Helios contract list must be empty.
2. **Reconstruct the light client.** The finalized header root, slot and current sync committee root must match the anchor. The guest discards the witness's next committee, best update and participation counters.
3. **Advance finality.** The guest verifies and applies up to eight committee updates (`MAX_UPDATES`) followed by a finality update. The finalized slot must increase. The resulting execution header supplies the block hash, number and `stateRoot`.

The supplied current slot must equal the finality update's signature slot. That equality gives no wall-clock freshness guarantee (`programs/pfusdc-eth-mainnet-ingress/src/lib.rs:323-413`).

#### Follow an EIP-1186 proof from root to slot

The CBOR fields correspond to [EIP-1186 account and storage proofs](https://eips.ethereum.org/EIPS/eip-1186#specification).
For each contract, `sp1_helios_primitives::verify_storage_slot_proofs` follows `accountProof` and then `storageProof` through two Merkle Patricia tries (MPTs).
Both accounts start at the **same finalized state root**. Each account authenticates its own storage root.

```
stateRoot
  ├─ accountProof at K(vault_address_20) → vault storageHash
  │    └─ storageProof at K(slot_key_32) for each of 0, b, b+1, b+2, b+3
  └─ accountProof at K(token_address_20) → token storageHash
       └─ storageProof at K(slot_key_32) for policy.token_balance_storage_key
```

1. **Account inclusion.** The guest checks the address and policy code hash. The helper unpacks `K(address_20)` into nibbles and requires the exact RLP encoding of the supplied `TrieAccount`, ordered as `[nonce, balance, storageHash, codeHash]`. Equality with the included value authenticates all four fields. Decoding the last RPC node alone would not establish that binding.
2. **Storage inclusion.** Starting from the authenticated `storage_root` (`storageHash`), the helper follows the nibbles of `K(slot_key_32)` and requires the RLP encoding of the supplied integer. Alloy checks node references from the root through branches, extensions and leaves, then compares the final path and bytes.

Here `K` is the EIP's “SHA3”. The account's native balance and the ERC-20 balance in the token trie are separate values.
For a deposit, `DEPOSIT_MAPPING_SLOT = 1` and `b = K(deposit_id || uint256_be(1))`.
The table lists the keys before hashing, in witness order, alongside node counts from the archived mainnet deposit (§6.2). The guest uses checked addition for each offset
(`programs/pfusdc-eth-mainnet-ingress/src/lib.rs:206-270,458-470`).

| Contract | Slot key | Meaning of the included value | Fixture nodes |
| --- | --- | --- | ---: |
| Vault | `0` | Total obligations | 3 |
| Vault | `b` | Depositor in the low 160 bits and amount in the upper bits | 2 |
| Vault | `b+1` | PFTL recipient hash | 4 |
| Vault | `b+2` | Route binding | 3 |
| Vault | `b+3` | Nonce | 2 |
| Token | `policy.token_balance_storage_key` | Token value used in the backing check | 8 |

The guest compares the fields with the evidence, recomputes the deposit ID and requires `token value ≥ obligations ≥ amount`
for USDC. Consensus requires a positive amount, so a zero token value cannot back a deposit.
The execution block hash must match and `log_index` must be zero. The guest parses `tx_hash` as metadata. This statement establishes neither transaction nor log inclusion.

#### Bounds and non-existence

**Proof limits apply per array.** After CBOR decoding, the guest enforces `MAX_MPT_NODES = 64` independently
on each account proof and each slot proof. Each serialized node must fit `MAX_MPT_NODE_BYTES = 16_384`.
Two account arrays, five vault slot arrays and one token slot array give at most 512 nodes and 8 MiB of node payload.
These derived maxima do not bound the entire witness (`programs/pfusdc-eth-mainnet-ingress/src/lib.rs:491-519`).

**Absence cannot prove zero.** Both levels request `Some(encoded_value)`, including for integer zero.
An empty trie, a missing branch child or a divergent leaf cannot satisfy that request. A missing account or an absent
mapping entry therefore fails. A zero claim would require actual inclusion of its encoding. For slot `b+3`, `verify_witness_for_route` compares the nonce with the supplied evidence (`programs/pfusdc-eth-mainnet-ingress/src/lib.rs:240-253`). That comparison does not enforce a nonzero nonce. A source contract permitting zero could therefore produce an absent storage slot that this inclusion-only path cannot use.

The empty-code hash is `K("") = 0xc5d2460186f7233c927e7db2dcc703c0e500b653ca82273b7bfad8045d85a470`.
The policy rejects all-zero runtime hashes and the guest compares the remaining hashes with the proven accounts.
There is no separate exclusion for this nonzero sentinel. An empty storage trie still fails the required inclusions.

#### What the USDC policy binds

The guest proves the value at the **supplied policy key**. Only the WETH branch derives and checks a balance mapping
key from the vault address at slot 3. For USDC, the journal carries both runtime hashes and the supplied manifest hash but omits the balance key.

Execution checks the route and evidence and matches the manifest hash to `profile.valuation_policy_hash`.
That matcher neither reconstructs the manifest from these inputs nor independently compares both code hashes
(`crates/execution/src/nav_vault_asset_execution.rs:9459-9505`). The binding to USDC `balanceOf(vault)` therefore needs separate evidence before promotion (§8).

#### From proposal to claim

1. **Admit the proof.** Execution checks proof and journal commitments, verifies Groth16 and decodes canonical public values. A generic `sp1-groth16` vault profile requires Ethereum mainnet or Sepolia and a `sp1-ethereum-finality-v1` proof. The 29-field journal must start at the governance-pinned route epoch, root, slot and committee. Execution rejects the legacy 26-field layout and routes without an anchor.
2. **Record the deposit.** Execution checks the deposit ID, evidence and source nullifier `K(route_domain || manifest_hash || deposit_id)` for replay. An accepted anchored proposal advances the stored anchor, so competing proofs from the old anchor need refreshing.
3. **Settle the claim.** The claim requires finalized, unexpired evidence under the pinned policy and sufficient unallocated receipt capacity. Settlement allocates that capacity and credits the recipient's trustline or places the credit on hold (§5).

The `vault_bridge_deposit_liveness_v1` gate allows an eligible stale, unclaimed record to be renewed in place with identical evidence. Once the claim has an allocation, renewal is unavailable.

### 3.2 Solana mainnet USDC ingress

A Solana deposit needs both a vault receipt in the reconstructed block and a certificate from an authenticated signing set.
If the certificate names a descendant, its signing slot can fall in a different epoch from the deposit.

Safety profiles require distinct BLS keys ranked by descending stake, with ascending compressed keys for ties.
Governance checks each proof of possession and both anchor commitments. Before credit, execution checks
expiry, permanent exclusions and gross cumulative and rolling limits across profile revisions.
See [Solana admission and refunds](pfusdc-solana-alpenglow-ingress-spec.md#11-formal-verification-boundary-and-regression-evidence).

#### Authenticate the signing set and block

1. **Authenticate a new epoch when needed.** The handoff guest verifies finality under the recorded next set. Overlapping signers must represent at least `old_total − floor(old_total / 3)` of prior stake. For slow finality, only validators who signed both votes contribute to this overlap.
2. **Apply the handoff.** The receiver checks the recorder, epoch schedule and predecessor set and key-table hashes. A same-epoch replacement must increase listed stake while preserving total stake and the predecessor.
3. **Reconstruct the block.** The deposit guest assembles shreds, splits components on `DATA_COMPLETE` and requires exactly one footer. The footer's bank hash must match the state reconstructed from the account lattice-hash delta.
4. **Verify finality.** The certificate must cover the reconstructed block ID or a descendant linked back to that block. The signing slot determines which epoch's client supplies the validator set and total stake (§2).

The monolithic guest checks the whole witness. In the recursive path, each shard covers an ordered range of **account changes**.
The aggregate reads frames, verifies each journal's SHA-256 digest against `LEAF_KEY` with `verify_sp1_proof`,
then reads the header and combines the ranges. Key-table and handoff guests are separate.
Execution rejects superseded revisions, selects the active profile's deposit or handoff key and verifies the outer proof before dispatch.

#### Option D wire example (#571)

The vault receipt and the deposit journal encode the same recipient at different offsets. A receipt claim requires a newly funded, vault-owned, non-executable account with the expected prefix, route,
length and positive amount. Numeric fields below use little-endian encoding. Offsets are relative to the named structure.

| Structure | Byte ranges and contents |
| --- | --- |
| Vault receipt, 144 bytes | `[0,8)` `PFSOLRC2`, `[8,40)` route, `[40,72)` root recipient, `[72,80)` amount, `[80,112)` nonce, `[112,144)` depositor |
| Journal header, 235 bytes | `[0,8)` magic, `[8,40)` validator set hash, `[40,56)` total stake, byte 56 `fast_finality`, `[57,65)` deposit slot, `[65,97)` block ID, `[97,99)` shred version |
| Header continued | `[99,131)` bank hash, `[131,163)` parent bank hash, `[163,195)` vault program, `[195,227)` route, `[227,231)` changed accounts, `[231,235)` receipt count |
| Each v3 row, 168 bytes | `[0,32)` deposit ID, `[32,64)` receipt address, `[64,96)` root recipient, `[96,104)` amount, `[104,136)` nonce, `[136,168)` depositor |
| v3 trailer (`PFSOLDP4` only) | An eight-byte certificate slot after all rows must be strictly greater than the deposit slot. |

For one receipt, `PFSOLDP3` occupies `235 + 168 = 403` bytes and uses the deposit slot as its certificate slot.
`PFSOLDP4` occupies `403 + 8 = 411` bytes and uses the appended descendant slot. The decoder requires a nonzero row count no larger than the changed-account count and an exact body length (`crates/types/src/solana_bridge.rs:190-300`).

Root-account genesis requires this v3 pair. Execution renders the 32-byte recipient as `pf` plus 64 lowercase hex digits.
Legacy genesis rejects v3 and uses `PFSOLDP1` or `PFSOLDP2`, with 20-byte recipients in 156-byte rows. The first uses the deposit slot and the second appends a descendant slot.

#### Epoch history and finality mode (#664)

Byte 56 preserves the finality mode. Zero means slow and one means fast. Either can settle, and other values fail decoding.
The lag check and history pruning start at a positive configured activation height, with genesis taking precedence over compatibility settings.

After activation the receiver requires `certificate_epoch ≥ client.epoch.saturating_sub(MAX_EPOCH_LAG)` with
`MAX_EPOCH_LAG = 16`. The regression fixture advances the client from epoch 10 to 30, giving a cutoff of 14 (`crates/execution/src/solana_bridge.rs:2619-2628,2659-2759`).

| Certificate epoch | Lag | Result at client epoch 30 |
| --- | --- | --- |
| 14 | 16 | Equality passes the age check. The authenticated client must still exist. |
| 13 | 17 | The certificate fails even if its client remains in history. |
| 10 | 20 | Pruning retains the governed anchor, but it cannot authorize this stale deposit. |

Historical handoffs use the same cutoff. Bounded handoffs prune older entries except the anchor. Before activation, neither pruning nor rejection for lag applies.
To settle, execution also matches the signing client's set hash and total stake, the route and the shred version.
It rejects duplicate IDs within the batch and already credited deposits before settlement and cap accounting.

### 3.3 PFTL egress and checkpoint proofs

The pfUSDC guest decodes CBOR `PfUsdcEgressProgramInputV1`. Both branches bound the witness and verify finality
from the prior checkpoint through the ancestry segment to the target. They commit canonical bytes excluding the self-commitment. **A checkpoint alone cannot authorize a withdrawal.**

1. **Establish the signed domain (#586).** The validated genesis hash, chain ID and protocol version must match the signed domain. Genesis supplies the compact-vote activation height. The guest's committee constructor requires ML-DSA-65 entries. The verifier selects the merged timeout-QC rule from genesis, and `verify_consensus_v2_commit` binds height, parent, state and application roots, block ID and view.
2. **Authenticate committee changes (#608).** A transition requires a governance block that advances one epoch and carries exactly one registry update. The raw JSON key allowlist excludes `root_approval`, `validator_change`, `profile_approval` and unknown keys. The update must bind the old and new committees.
3. **Authorize the withdrawal.** The block must reach the witness's bridge-exit activation height. The guest checks the literal burn code `accepted`, transaction ID and receipt membership. The `bridge_exit_root` Merkle leaf binds the asset, burn, withdrawal, bucket, amount, recipient, destination, evidence and height. The packet digests and active route must also match.
4. **Verify at the destination.** The withdrawal journal carries a proof nullifier. Ethereum V1 checks the proof with the pinned program key and tracks nullifiers. Solana checks its embedded key and the BN254 proof.

**Transition rules differ by generation.** Both modes require the common action lists to be empty.
Only `ActivatedBelowProposal` also requires empty Cobalt authority transitions and storage commitment activations
and cancellations. The original pfUSDC path uses `BlockDomainEpoch` (`crates/pfusdc_proofs/src/lib.rs:58,223,597-662,690-727`).

## 4. Certified receipts and consensus accounting

A storage snapshot can establish the permanent deposit record in §3.1. To establish consumption, cancellation,
a burn or a lock, the receiver needs a successful transaction and a specific log from the expected contract.
These routes verify events under a certified receipts root. Before sunset the signers select the external checkpoint. From sunset onward §2 also requires independent authentication of that same root. Rebuilding the trie still requires the block receipts.

### 4.1 Authenticate the root, then the event

1. **Validate the equal-weight roster.** For `4 ≤ n ≤ FASTSWAP_MAX_VALIDATORS = 25`, quorum is `q = floor(2n/3) + 1`. Validator IDs must be strictly ordered and the recomputed roster root must match. The schema selects ML-DSA-65 or, with `new-devnet-accounts`, the active ML-DSA-87 profile. This selection is independent of the guest in §3.3.
2. **Authenticate the checkpoint.** The PFTL domain, authority epoch and committee root must match. The equal-weight certificate needs at least `q` strictly ordered member votes. For schema 2 weighted committees apply the power and signer tests in [Return certificates](#what-a-return-certificate-establishes). The verifier checks every signature over the checkpoint-bound vote under `ETHEREUM_CHECKPOINT_VOTE_CONTEXT_V1`.
3. **Prove receipt inclusion.** The path uses the nibbles of `RLP(transaction_index)` directly. The parser follows branches and compact extension or leaf paths. Child references must be byte strings. It compares 32-byte references by Keccak and 1–31-byte references by byte equality. Nested lists fail this check. The path must yield the exact receipt bytes with no trailing nodes.
4. **Decode the receipt.** The parser accepts a legacy list or strips one type byte in `0x01..=0x7f`. It rejects type zero. A valid receipt has four fields, status `[1]`, a 256-byte bloom and an in-range log index.
5. **Decode the event.** The decoder checks the emitter, four topics, event signature, ABI widths and applicable dynamic offsets, padding and tails. The receiver can now compare the event fields with its own ledger.

The receipt, proof and individual nodes must be nonempty. The limits are **1 MiB per receipt, 64 nodes per proof, 64 KiB per node**. Each exact RLP parse has a depth limit of 8 and an item limit of 4,096.
Length checks reject noncanonical encodings and trailing bytes. These limits are separate from the state proofs in §3.1.

### 4.2 Bind evidence to the receiving ledger

**NAVCoin.** Strict dispatch runs the external verifier before applying the transition. Historical replay has an explicit bypass.
Committee lookup binds the chain, genesis, protocol, key profile, epoch and root. The checkpoint must match the route
and contract policy. The compact V2 events omit some fields carried by the full V1 events.

| Action | Checks and effect |
| --- | --- |
| Subscribe | Execution checks the finalized NAV epoch and reserve packet against policy. |
| Export | The route must be enabled and unpaused. Ethereum spendable supply plus outstanding claims plus the new export must fit the route cap. |
| Confirm consumption | The source commitment, packet digest, recipient and amount must match the export. |
| Refund | The cancellation must identify the expired packet and satisfy the timing rules in §5. |
| Import a return | The burn ID, sender, nonce, recipient and amount must match. Reused burn IDs fail. Imports remain available during a pause because they reduce exposure. |

**Base.** The receiver checks the head distance, committee and lane policy, including chain, depth, lock and token
identities and code hashes. It decodes `Locked` at the policy lock contract and matches the nonce, amount,
recipient bytes and their Keccak hash. The verified lock feeds the capped release and native balance update.

### 4.3 Solidity V2 tip advancement

The V2 verifier must allow distinct receipts from one canonical block while preventing a retired tip from introducing
a new branch. It checks ancestry and replay identifiers before deciding whether to advance the tip.

1. **Check ancestry.** The prior commitment must have the recorded height and starting authority. The segment and resulting authority must be nonzero, and `finalizedHeight > priorHeight`. A receipt must have an unused receipt identifier and proof nullifier.
2. **If the result is known (#372), check the record.** Another receipt can share that result only if both its finalized height and resulting authority match the record. The tip stays unchanged.
3. **If the result is new (#373), require the current tip.** The prior commitment must equal `pinnedTipCommitment`. Recording rejects an already recorded commitment and requires `finalizedHeight > pinnedTipHeight` before storing the new height and authority and advancing the tip.

Standalone `advanceCheckpoint` also requires the current tip and an unused proof nullifier. It calls the recording path
directly (`crates/ethereum-contracts/src/PFTLReceiptFinalityVerifierV2.sol:246-272,314-347,353-393`).
The retired-anchor tests use a verifier stub. Deployment and real-proof validation remain open gates.

## 5. Expiry, liveness and privacy

### 5.1 NAVCoin packet lifecycle

A V2 export debits PFTL before Ethereum chooses between minting and cancellation. Ethereum's decision and PFTL's
confirmation are separate transitions. The Ethereum cancellation event version follows the controller lineage, as checked in `verify_cancellation_log`. The PFTL packet remains `source_debited` until the refund succeeds.

```
PFTL export                     Ethereum event            PFTL terminal status
                              ┌─ PacketConsumed  ───────→ destination_consumed
Export → source_debited ──────┤
                              └─ PacketCancelled ───────→ source_refunded
```

1. **Export.** The owner signs a nonzero destination deadline in seconds and a nonzero refund delay in PFTL blocks. Subject to §4.2, PFTL debits the owner and records `refund_not_before_height = export_height + refund_delay_blocks` using checked addition.
2. **Mint or cancel.** Both paths require the accepted source receipt and spend the same replay keys for the packet digest, source packet and source receipt. Anyone can relay `verifyAndCancelExpired` after expiry, even while minting is paused. The verifier checks the proof and calls the market while the receipt is active.
3. **Certify the event.** The committee attests the Ethereum block and observed head. PFTL checks the confirmation distance and verifies the receipt and log under the certified root (§4.1).
4. **Settle on PFTL.** Consumption and refund both require `source_debited`. Each writes a different terminal status, so neither can follow the other. A later return of minted value requires a separate burn.

### 5.2 Three clocks govern settlement

| Clock | Condition | Boundary case |
| --- | --- | --- |
| Ethereum timestamp | Mint while `block.timestamp ≤ packet.deadline`. Cancel only when `block.timestamp > packet.deadline`. | At equality, a mint can still succeed and a cancellation must fail. |
| External block height | `observed_head_number ≥ block_number + minimum_confirmations` with checked addition. NAVCoin requires `minimum_confirmations = return_finality_blocks > 0`. | The exact required depth suffices. Consume and return heights must match the certificate. Base uses its own lane depth. |
| PFTL block height | `block_height ≥ refund_not_before_height` | Equality opens the refund window. A certified cancellation is still required. |

For a refund, the issuer or reserve operator must supply the canonical non-consumption commitment.
The certified `PacketCancelled` must match the packet digest, source commitment and deadline, with `cancelled_at > deadline`
(`crates/execution/src/pftl_uniswap_ethereum_verification.rs:363-482`). Neither silence nor expiry proves cancellation.
A false head attestation or a reorganization deeper than the confirmation window can defeat the depth assumption.

**Synchrony requirement.** Let `t` be the Ethereum timestamp at the start of the export and `Δ` the seconds from `t` to the mint block's timestamp.
For a timely mint, `Δ ≤ packet.deadline − t`. Operators must fit source finality, queueing, proving, relay and inclusion into that budget.
A mint included at the deadline can be reported later. Refund requires **both** the PFTL height and a sufficiently confirmed cancellation relayed to PFTL.

The protocol supplies no conversion between these clocks, upper bound on proving latency or automatic refund.
Loss of quorum, prover availability or operator submission can strand a debit. The historical pfUSDC proving schedule in §7 supplies no NAVCoin timeout bound.

### 5.3 What observers can link

Ethereum ingress publishes the depositor, PFTL recipient, amount, nonce and deposit identifiers. Solana receipts expose
the recipient, amount and depositor. Egress exposes the burn, withdrawal, bucket, recipient, amount and destination hash.
Observers can correlate the two legs through exact amounts, identifiers and timing.

The claim path includes Orchard balances in supply accounting and may settle to a trustline or hold. Neither that accounting nor a later shielded transfer erases public bridge metadata.

## 6. Local libraries and assurance

### 6.1 Code outside the strict authorization path

**Local accounting.** `PftlUniswapBridgeLedger` checks that spendable supply on PFTL, Ethereum and other venues,
plus outstanding claims and pending returns, equals authorized supply within the cap. Primary quotes round the NAV
amount down and retain dust. Local consume, refund and return routines update accounting. The refund digest alone cannot authenticate an Ethereum event.

Local return recording requires an enabled, unpaused route, whereas consensus permits return imports during a pause.
Local replay rejects partial primary refunds. The local verifier-mode substring check even matches “indirect”.
Simulated transfers check domain, replay, pause, caps and witness attestations without establishing external finality.

**Debug proofs.** `ProofSystem` defines proving and verification. `DebugProofSystem` hashes length-prefixed
statement fields with SHA3-384 and uses a deterministic debug digest for test mint and spend schemas.
The convenience constructor uses local defaults. The genesis check requires only 96 lowercase hex characters.

The chain ID must match `postfiat-local`, `postfiat-test`, `postfiat-vector-test`, `postfiat-wallet-sign-transfer`
or `postfiat-wan-devnet` exactly. Both testnet-1 and devnet-2 fail this check. Debug artifacts must never authorize value. Execution calls the production SP1 verifier directly (§2).

### 6.2 What the tests establish

The two core crates contain **71 Rust test declarations**. These counts measure source coverage only.

| Test group | Count | Coverage |
| --- | ---: | --- |
| Checkpoint | 3 | Quorum, field binding and alternate checkpoints |
| Quorum | 5 | Roster binding, concentration, signer floor and strict supermajority in `crates/bridge/src/quorum.rs` |
| Receipt | 7 | Single-leaf inclusion and malformed input, V2 consume, cancellation and V1/V2 returns |
| Bridge | 32 | Quotes, route configuration, accounting, replay, simulation and authority |
| Integration | 5 | Offline replay of selected-state fixtures |
| Adapter | 19 | Chain gate, schema, statement hash and tampering |

**Parser safety.** The consensus parser returns `EthereumProofError`, checks lengths and uses checked arithmetic.
CI requests 256 iterations per seeded target. The harness mutates a receipt, wraps each candidate in a fresh single leaf,
catches unwinding and checks the valid seed. It also rejects an oversized receipt and a proof with 65 nodes. This gives limited trie and ABI coverage and provides no proof of panic freedom.

**Cross-layer tests.** Node tests build 260 receipts and sample seven indices, reaching a missing-log error after
inclusion succeeds. A separate test decodes `Locked`. Execution tests cover tampering, cancellation, refund and a conflicting consume. The direct bridge-crate cases listed in §8 remain open. The differential test `q01_v1_differential_all_sizes_and_vote_counts` in `crates/bridge/src/ethereum_checkpoint.rs` compares the legacy quorum behavior.

**Ethereum fixture.** A native test calls `verify_witness` on an archived mainnet deposit. Both account proofs have
nine nodes. In §3.1 slot order, the vault proofs have 3, 2, 4, 3 and 2 nodes and the token proof has eight.
This exercises multi-node inclusion without generating an SP1 proof. Other tests cover forks, WETH policy, slot arithmetic and committee rollover.

**Regression tests.** Solana cases cover the receipt layout, finality byte, pre-activation replay, retained stale
anchor and inclusive epoch boundary. PFTL proof tests exercise extra transition keys and genesis substitution.

### 6.3 Lean 4 proof coverage and source drift

The Wave A review covers Rust at `117110071`. The [Lean manifest](../../formal/lean/bridge-finality/lean-check.toml) pins 125 theorem statements, their local dependencies and the modeled sources. The following results use the `BridgeFinality` namespace.

| Boundary | Theorems and scope |
| --- | --- |
| Checkpoints and packet accounting | `CheckpointAuthority.commit_spec`, `consumed_receipt_rejected` and `consumed_proof_rejected` cover successful controller calls. `ExportRefund.l1_supply_conservation` and `l1_export_refund_mutual_exclusion` cover packet balances and terminal states. Historical V2 ancestry assumes `ProofSound`. |
| Solana (§3.2) | `GovernedIngress.anchor_authenticated`, `no_duplicate_credit`, `no_overmint`, `credit_before_expiry` and `refund_excludes_credit` cover the safety profile. Epoch authentication assumes `HandoffProofSound`. |
| Arc with an era floor | `Arc.rotation_bound`, `eviction_moves_floor`, `evicted_interval_rejected`, `historical_signer_bound` and `historical_finality_unchanged` cover 64 retained rotations. Each interval is open at its floor and closed at its rotation. Rotation blocks require the recorded hash and both sets. `historical_hash_pinned` requires a prior hash for ordinary historical blocks. `stale_header_rejected` excludes proofs more than 256 blocks behind the tip. `era_conservation` and `no_era_replay` use a separate single-use deposit ledger. The finality table alone permits multiple deposits per block. |
| Ethereum (§2) | `Beacon.verified_advance` and `header_replay_rejected` cover consecutive single-block updates. `retained_mpt_binding` requires the expected event under the retained receipts root. `retained_storage_binding` binds a nonzero slot value through the account's storage root to the retained state root. |

[The differential test](../../crates/execution/tests/lean_bridge_finality_conformance.rs) compares every modeled pre-state, action, outcome and post-state with the [Lean trace](../../formal/lean/bridge-finality/BridgeFinality/Conformance.lean).
The 140 rows exercise Rust BLS and MPT checks, Solana credit and exclusion, Arc rotation and proof admission, and controlled-route packet accounting. Eight mutated traces must fail at their changed rows.
Lean treats cryptographic verification as an input. The trace uses synthetic positive SP1 journals and single-block Beacon commits. It leaves Helios internals, multi-block ancestry, parser correctness and live settlement outside the proof.

## 7. Deployment evidence and artifact identity

### 7.1 What the network records show

**`postfiat-testnet-1`, 9–11 December 2026.** The handoffs report a warm Solana prover and FastSwap committee
acceptance at height 172. At height 173, route `pftl-bmnrc-testnet1-primary-v1` was initialized and advanced with
live value enabled using Solana PFUSDC. Six validators later answered status at heights 2225–2226.

Those observations leave the active SP1 keys, #664 activation and Ethereum V2 settlement unverified. ML-DSA-87 verification inside the PFTL bridge guest remained follow-up work.

**`postfiat-wan-devnet-2`, November 2026.** The height-1739 audit records Ethereum ingress epoch 11 and Solana
revision 7. The 26–27 November reports describe a planned daily 17:00–19:00 UTC window for Solana deposits and
both chains' withdrawals. That plan gave no service guarantee. The audit cannot establish current custody, the current proving schedule or testnet-1 pins.

### 7.2 Which binaries can be checked?

An ELF SHA-256 identifies bytes. A program key tells the verifier which guest statement to accept. Matching a retained file, independently rebuilding source, generating a proof and observing an active verifier are separate checks.

| Guest and record | SHA-256 or program key |
| --- | --- |
| Ethereum USDC ingress, committed ELF | `b6a06cb90ee81477a33c9a5902458db5b379cc40b765988cebb0ec46d08766fe` |
| Ethereum USDC ingress, November audit key | `0x00d8cbf06d5640adde0fef863b3c689c4ab3442b0dc91d28ac4cc5f9c9b2ccbb` |
| pfUSDC egress, frozen ELF expected by proof host | `4d5f84493c9b02b0d2a082c446229e30ce6645210a00c271dfb125b2761c67e0` |
| pfUSDC egress, committed ELF | `0ea4dbabc8a36b44824c861cf2e1ae90454df2a6e4bb8a357f9d3a8672696d83` |
| pfUSDC egress, historical key also embedded in the Solana verifier | `0x0015b046ba4b80c0ca7e2d9429a1f5fd88bc6d1d328cca6acec29ffdf48a9d87` |
| Solana USDC ingress, November aggregate key | `0x00503a8b7322a326ebd7a347b388641c9916e573328ba7f665808d7627a932f6` |
| Solana USDC ingress, v3 aggregate key | `0x0008c4d8abed7c608aec72b44bd29c6aceac9ea850619af9c68b55e3e21aef27` |
| PFT lane export, committed ELF | `b2fb27328c2bab9ec4efea5de06c430eaf57ec6914e905c2529df3980e1915b7` |
| PFT lane export, recorded key | `0x007c289a2b0977d4506fa385aef8082a5baae02fd530637a5d15db75f2efe050` |

**USDC guests.** A clean rebuild of Ethereum ingress from this source remains unverified. The committed egress
ELF differs from the image expected by the proof host, and the frozen image is absent here.
The Solana v3 aggregate key differs from November's. The v3 manifest records byte-identical **local** rebuilds
only for deposit, shard and aggregate. Key table and handoff retain archived bytes. All five ELFs are external, and the manifest reports no proof generated.

**PFT lane export.** The lane record above covers `545b5e74c` after #723 and #726 changed linked code.
The [release history](../../programs/pft-lane-export/releases.json) records the build provenance. Verifier pins remain empty. No proof was generated for the identity refresh.

**Recheck retained bytes** from a clean checkout of the revision under review.

```sh
for guest in pfusdc-eth-mainnet-ingress pfusdc-egress pft-lane-export
do
  git show "HEAD:programs/$guest/elf/$guest-program" | sha256sum
done
python3 -B scripts/test-proof-public-input-inventory
python3 -B scripts/check-lean-formal-proofs --check-sources --strict-sources
```

### 7.3 Build coverage and other packages

- The lane workflow builds two clean trees with Docker, compares bytes, derives the key and checks the record. `arc-proof-identities.yml` checks the Arc v2 and pfETH v1 withdrawal releases. The [earlier workflow](https://github.com/postfiatorg/postfiatl1v2/blob/8a59736d05e75561b8b755121d1852b0b6bb6c2c/.github/workflows/arc-proof-identities.yml) also checked Arc ingress.
- The inventory check reports **8 systems, 208 public fields, 120 source hashes**.
- Uniswap V1 records an ELF and key with no Groth16 proof generated. V2 has its own entry point and identity record. Neither record establishes a deployed contract.
- A separate package covers older Solana ingress. Its presence establishes source scope only.

#### Arbitrum retirement

The consensus setting `arbitrum_bridge_retirement_v1_activation_height` defaults to
`None`. Validators can schedule it with
`postfiat-node ratify-arbitrum-bridge-retirement-v1-activation-height` and the usual
signed governance process. The earliest committed positive height wins and must be
strictly later than the amendment block. Outstanding supply, pending claims and
redemptions do not block ratification. Until activation, execution and replay use the
historical rules, including for deposits made after ratification.

**Choose an activation height that gives operators time to finish both steps.**

- Close all paths for new Arbitrum deposits and claim open deposits before activation.
  If a deposit has reached Arbitrum but has no proposal on Post Fiat at activation,
  it cannot be credited. An expired deposit cannot be renewed at or after activation.
- Settle or move Arbitrum-backed NAVCoin positions that may redeem above their
  entry value. The gain requires unallocated value from counted receipts in the
  same bucket. From activation onward, operators cannot submit new Arbitrum
  receipts for counting to cover a shortfall.

At and after activation, the network rejects new profile registrations, route
activations, verifier updates, deposit proposals (including renewals) and direct
receipt submissions for either Arbitrum SP1 verifier kind or an Arbitrum One or
Sepolia source (42161 or 421614). It also rejects `VaultBridgeMintFromReceipts`
for Arbitrum buckets. Retiring the latest route never reactivates an older route.

An issuer can still bind an asset to an existing Arbitrum profile. If several profiles
share the bucket's source and route policy, rebind to the intended profile before
burning to disambiguate the exit. Rebinding does not reopen ingress.

Deposits admitted before activation can still finalize and be claimed under their
pinned rules. Holders can continue to use `VaultBridgeBurnToRedeem` against their
backed buckets, prove withdrawals with the shared pfUSDC egress guest and settle
redemptions. Conservation reports still include retired vaults and outstanding
claims. Ethereum, Arc and Solana routes keep their existing rules.

The deposit CLI and wallet proxy no longer start Arbitrum ingress jobs. The proxy
warns and skips a leftover `arbitrum-one-usdc-v1` row. The Nitro and bonded ingress
guests and capture commands have been removed. Retain the prover needed to complete
any existing bonded lifecycle and keep withdrawal proving available until exits finish.
Reconcile [legacy vaults and claims](../runbooks/pfusdc-backing-headroom.md) against
each deployment. Governance leaves EVM custody unchanged. Obtain separate founder
approval for custody changes, withdrawals, drains or pauses. A V2 vault pause also
blocks proof withdrawals.

## 8. Open Gaps & Pre-Mainnet Promotion Gates

These gates cover deployment and assurance for the affected routes. No automated release block or current mainnet deployment is implied.

| Scope | Evidence still needed before promotion |
| --- | --- |
| **Artifact identity** (§7) | Rebuild every proposed value-bearing ELF from public pinned source in independent clean Docker environments. Compare bytes and derived keys with actual route and contract reads. Resolve the frozen egress mismatch and stale pfETH build, rotating keys through the applicable authority where necessary. |
| **Ethereum backing** (§3.1) | Demonstrate an independently enforced binding from the authorized USDC implementation and vault to the balance slot and runtime hashes. Extend the archived inclusion test with wrong account/slot, empty trie, empty branch, divergent leaf, zero and empty-code vectors against the release guest. |
| **PFTL authority and V2** (§§3.3, 4.3) | Demonstrate the intended validator profile and transitions with real proofs. Verify deployed bytecode and keys, rejection of height overwrite and retired-tip advancement, shared-block receipts, expiry and refund. A testnet route flag cannot close this gate. |
| **Committee and governance** (§§2, 4) | Record actual signer sets, rotation powers, upgrade delays, user exit opportunities, pause authority, cap exposure and recovery on quorum loss. Explicitly accept the weaker return trust model or change it before relying on light-client security in both directions. |
| **Parser assurance** (§6) | Add direct bridge-crate branch, extension, short-reference and malformed termination vectors plus positive V1 consume and `Locked` cases. Require sustained corpus fuzzing and panic review across MPT, RLP and ABI. |
| **Settlement availability** (§5) | Measure queue, proof, quorum and inclusion delays against each route's own clock. Demonstrate redundant continuous service or disclose and enforce bounded windows. Permissionless fee-based proving would also require proof unstealability, for example by binding the prover identity to the proof transcript. Deposit replay protection alone gives no fee entitlement. |
| **Architecture and setup** (§§2–3) | Commit the shared registry to replicated state and govern its key, bootstrap, retention, recovery and activation height. Verify real header proofs, batch costs, retention and replay through the cutover. Measure stale-anchor costs. Native STARK verification remains open. Groth16 requires a trusted setup. |
| **Local boundaries** (§6.1) | Keep accounting-only mutations and debug proofs isolated. Test both network IDs explicitly, replace substring-based verifier classification and resolve local pause and partial-fill replay differences before using the tools for reconciliation. |

## Source & Verification Traceability Appendix

Paths refer to the baseline unless a dependency revision or version follows `@`. The Ethereum guest lockfile selects
`a16z/helios@204c998` and `succinctlabs/sp1-helios@b9bdddf`. Section 8 draws on the checks and limitations in the sections named in each gate.

| Section | Check | Source and line ranges |
| --- | --- | --- |
| §1 | Asset definitions | `docs/start/glossary.md:159-163,178-184,197-201` |
| §2 | Ethereum and Solana thresholds | `sp1-helios@b9bdddf/primitives/src/types.rs:12-19`<br>`helios@204c998/ethereum/consensus-core/src/consensus_spec.rs:59-64`<br>`helios@204c998/ethereum/consensus-core/src/consensus_core.rs:158-192,253-365`<br>`programs/pfusdc-sol-mainnet-ingress/src/certificate.rs:3-16,188-204`<br>`crates/types/src/solana_bridge.rs:18-41,134-164` |
| §2 | Directional verification classes | `crates/types/src/market_nav_asset_types.rs:2409`<br>`crates/execution/src/pftl_uniswap_ethereum_verification.rs:82-119,121-161,178-274,630-665`<br>`crates/execution/src/nav_vault_asset_execution.rs:6579-6580`<br>`crates/ethereum-contracts/src/PFTLReceiptFinalityVerifierV2.sol:237-285,425-435` |
| §2 | Governance and operator powers | `crates/types/src/shielded_bridge_governance.rs:1858-1907,2976-2995`<br>`crates/types/src/account_owned_asset_types.rs:162-194,289-296`<br>`crates/execution/src/solana_bridge.rs:22-79`<br>`crates/execution/src/nav_vault_asset_execution.rs:6498-6525,6603-6633,6669-6705,7581-7601` |
| §2 | SP1 versions and verification | `programs/pfusdc-eth-mainnet-ingress/Cargo.lock:3741-3744`<br>`programs/pfusdc-sol-mainnet-ingress/Cargo.lock:894-895`<br>`programs/pfusdc-egress/Cargo.lock:1177-1178`<br>`crates/execution/Cargo.toml:24`<br>`Cargo.lock:5174-5177`<br>`crates/execution/src/nav_sp1_verifier.rs:93-151`<br>`sp1-verifier@6.10.0/src/lib.rs:16-23`<br>`sp1-verifier@6.10.0/src/groth16/ark_converter.rs:1` |
| §2 | Guest design | `scripts/a666-mainnet-pfusdc-proof-egress.sh:73`<br>`programs/pfusdc-egress/src/main.rs:3-26` |
| §3.1 | Finality and dependencies | `programs/pfusdc-eth-mainnet-ingress/src/main.rs:4-13`<br>`programs/pfusdc-eth-mainnet-ingress/src/lib.rs:16-59,152-190,323-413`<br>`programs/pfusdc-eth-mainnet-ingress/Cargo.lock:283-286,592-595,2098-2100,3689-3691` |
| §3.1 | Account inclusion | `programs/pfusdc-eth-mainnet-ingress/src/lib.rs:191-204,415-427`<br>`sp1-helios@b9bdddf/primitives/src/types.rs:22-38`<br>`sp1-helios@b9bdddf/primitives/src/lib.rs:14-39`<br>`alloy-trie@0.9.5/src/account.rs:5-20` |
| §3.1 | Storage inclusion and bounds | `sp1-helios@b9bdddf/primitives/src/lib.rs:41-70`<br>`alloy-trie@0.9.5/src/proof/verify.rs:46-72,100-121,125-191`<br>`programs/pfusdc-eth-mainnet-ingress/src/lib.rs:30-33,156,328-333,491-519` |
| §3.1 | Absence and empty code | `sp1-helios@b9bdddf/primitives/src/lib.rs:28-33,54-59`<br>`alloy-trie@0.9.5/src/proof/verify.rs:14-44,62-72,115-118,130-139,185-191`<br>`alloy-primitives@1.5.7/src/utils/mod.rs:26-27`<br>`programs/pfusdc-eth-mainnet-ingress/src/lib.rs:161-172,422-426` |
| §3.1 | Slot keys and backing | `programs/pfusdc-eth-mainnet-ingress/src/lib.rs:33,129-134,206-270,458-470`<br>`crates/types/src/pfusdc_tier4_types.rs:104-111,132-139` |
| §3.1 | Policy binding | `programs/pfusdc-eth-mainnet-ingress/src/lib.rs:35-48,61-92,170-172,228-230,278-308,429-448`<br>`crates/execution/src/nav_vault_asset_execution.rs:9459-9505` |
| §3.1 | Proposal and anchor | `crates/execution/src/nav_vault_asset_execution.rs:1629-1648,1800-1817,1869-1886,9126-9197,9438-9457`<br>`crates/types/src/b23_ingress_anchor.rs:5-47`<br>`crates/types/src/pfusdc_tier4_types.rs:47-96,308-342` |
| §3.1 | Replay and renewal | `programs/pfusdc-eth-mainnet-ingress/src/lib.rs:136-141,272-276`<br>`crates/execution/src/nav_vault_asset_execution.rs:1591-1624,1818-1844,1893-1898,1906-1951,3149-3162` |
| §3.1 | Claim and allocation | `crates/execution/src/nav_vault_asset_execution.rs:2814-2853,3339-3397` |
| §3.2 | Block and ancestry | `programs/pfusdc-sol-mainnet-ingress/src/shreds.rs:22,54-59,101-172`<br>`programs/pfusdc-sol-mainnet-ingress/src/lib.rs:267-295,420-446,508-523`<br>`programs/pfusdc-sol-mainnet-ingress/src/ancestry.rs:1-41` |
| §3.2 | Proof composition | `programs/pfusdc-sol-mainnet-ingress/src/main.rs:5-10`<br>`programs/pfusdc-sol-mainnet-ingress/src/shard_guest.rs:4-8`<br>`programs/pfusdc-sol-mainnet-ingress/src/shards.rs:34-56,71-100,118-120`<br>`programs/pfusdc-sol-mainnet-ingress/src/aggregate_guest.rs:7-18`<br>`programs/pfusdc-sol-mainnet-ingress/src/handoff.rs:169-186,219-282`<br>`crates/execution/src/solana_bridge.rs:22-102` |
| §3.2 | Handoffs | `programs/pfusdc-sol-mainnet-ingress/src/handoff.rs:233-282`<br>`crates/types/src/solana_bridge.rs:453-512` |
| §3.2 | Receipt and journal | `solana/pfusdc-vault/src/lib.rs:18-19,232-244`<br>`programs/pfusdc-sol-mainnet-ingress/src/lib.rs:34-39,297-324,467-482`<br>`crates/types/src/solana_bridge.rs:190-300`<br>`crates/execution/src/solana_bridge.rs:130-225,231-257,281-365`<br>`programs/pfusdc-sol-mainnet-ingress/src/lib.rs:200-218,395-401` |
| §3.2 | Epoch bounds | `crates/types/src/solana_bridge.rs:5-7,117-132,210-228,383-400,413-446`<br>`crates/execution/src/nft_escrow_asset_execution.rs:1707-1716`<br>`crates/execution/src/solana_bridge.rs:89-94,143-169,2659-2675,2693-2759` |
| §3.3 | Proof branches and finality | `programs/pfusdc-egress/src/main.rs:9-27`<br>`crates/pfusdc_proofs/src/lib.rs:28-60,201-247,364-473` |
| §3.3 | Genesis and committee | `crates/pfusdc_proofs/src/lib.rs:253-266,518-543,555-594`<br>`crates/pftl_uniswap_proofs/src/lib.rs:199-214,267-282`<br>`crates/pft_lane_proofs/src/lib.rs:29-57` |
| §3.3 | Transition exclusivity | `crates/pfusdc_proofs/src/lib.rs:58,223,597-662,690-727`<br>`crates/pftl_uniswap_proofs/src/lib.rs:251-259`<br>`crates/pftl_uniswap_proofs/src/v2.rs:230-243` |
| §3.3 | Withdrawal and destination | `crates/types/src/pfusdc_tier4_types.rs:18,1547-1586,1634-1637`<br>`crates/pfusdc_proofs/src/lib.rs:35-42,64-115,126-175`<br>`crates/ethereum-contracts/src/PFTLFinalityVerifierV1.sol:189-215,229-248`<br>`solana/pfusdc-egress-verifier/src/groth16.rs:1-51` |
| §4 | Receipts root and trie builder | `crates/types/src/ethereum_bridge_types.rs:45-62,111-134`<br>`crates/node/src/ethereum_receipt_proof_builder.rs:83-106,148-166,252-294` |
| §4.1 | Roster and signatures | `crates/types/src/fastswap_types.rs:9-10,24,81-124,141-174`<br>`crates/types/src/validator_profile.rs:224`<br>`crates/types/src/ethereum_bridge_types.rs:1-2,151-195`<br>`crates/bridge/src/ethereum_checkpoint.rs:25-111` |
| §4.1 | Trie, RLP and ABI | `crates/bridge/src/ethereum_receipt.rs:4-11,174-182,195-209,769-955`<br>`crates/bridge/src/ethereum_receipt.rs:219-324,334-435,466-525,635-767,957-1051,1053-1198` |
| §4.2 | Dispatch and NAVCoin events | `crates/execution/src/nft_escrow_asset_execution.rs:1065,1121,4591-4678`<br>`crates/execution/src/pftl_uniswap_ethereum_verification.rs:300-344,566-624,630-863` |
| §4.2 | Subscription, caps and returns | `crates/execution/src/nav_vault_asset_execution.rs:5564-5575,5602-5620,5666-5674,6780-6785,6843-6865,7291-7308,7323-7355,7568-7578` |
| §4.2 | Base lock and release | `crates/execution/src/external_lane_release.rs:167-193,217-253,265-290,541-549,565-626` |
| §4.3 | Tip guards and stub tests | `crates/ethereum-contracts/src/PFTLReceiptFinalityVerifierV2.sol:246-272,314-347,353-393`<br>`crates/ethereum-contracts/test/PFTLReceiptFinalityVerifierV2.t.sol:42-52,576-606` |
| §5.1 | Export and terminal states | `crates/types/src/market_nav_asset_types.rs:2399-2403`<br>`crates/execution/src/nav_vault_asset_execution.rs:6903-6983,7141-7148,7238-7245` |
| §5.1 | Mint and cancellation | `crates/ethereum-contracts/src/PFTLUniswapPrimaryMarketV2.sol:172-200,212-241,281-285,313-326`<br>`crates/ethereum-contracts/src/PFTLReceiptFinalityVerifierV2.sol:220-245,265-289,301-311`<br>`crates/ethereum-contracts/src/PFTLUniswapHandoffController.sol:1668-1689,1823-1840` |
| §5.2 | Confirmation depth | `crates/types/src/ethereum_bridge_types.rs:17-29,97-107`<br>`crates/execution/src/pftl_uniswap_ethereum_verification.rs:101-108,155-170,205-212,300-305,583-592,827-879`<br>`crates/execution/src/external_lane_release.rs:176-193,228-237` |
| §5.2 | Refund and exclusion | `crates/types/src/transactions_mempool_receipts.rs:3667-3692`<br>`crates/execution/src/nav_vault_asset_execution.rs:6903-6909,6955-6973,7090-7141,7214-7240,7594-7601`<br>`crates/execution/src/pftl_uniswap_ethereum_verification.rs:363-482` |
| §5.3 | Public fields and settlement | `programs/pfusdc-eth-mainnet-ingress/src/lib.rs:80-91`<br>`programs/pfusdc-sol-mainnet-ingress/src/lib.rs:200-218`<br>`crates/pfusdc_proofs/src/lib.rs:157-168`<br>`crates/execution/src/nav_vault_asset_execution.rs:2782-2791,3063-3106,3236-3262` |
| §6.1 | Accounting and simulation | `crates/bridge/src/lib.rs:248-269,1367-1392,1618-1633,2228-2259,2508-2543,2572-2612,2668-2676,3111-3119,3816-3830,3942-3945`<br>`crates/bridge/src/lib.rs:809-919,953-1018,1173-1203` |
| §6.1 | Debug proofs | `crates/proofs/src/lib.rs:5-17,73-104,147-216,244-269,332-345`<br>`crates/crypto_provider/src/lib.rs:246-255` |
| §6.2 | CI and test counts | `.github/workflows/rust-ci.yml:315-325,441-461`<br>`crates/bridge/src/ethereum_checkpoint.rs:211-399`<br>`crates/bridge/src/ethereum_receipt.rs:1328-1749`<br>`crates/bridge/src/pftl_uniswap_tests.rs:292-1820`<br>`crates/bridge/tests/z3_g2_selected_state_replay.rs:70-224`<br>`crates/proofs/src/lib.rs:385-598` |
| §6.2 | Parser and fuzz harness | `crates/bridge/src/ethereum_receipt.rs:141-163,571-602,676-767,1065-1198`<br>`crates/fuzz_harness/src/main.rs:150-162,3180-3242` |
| §6.2 | Cross-layer tests | `crates/node/src/ethereum_receipt_proof_builder.rs:839-878`<br>`crates/node/src/tests/external_lane_checkpoint_source_tests.rs:783-803`<br>`crates/execution/src/market_nav_execution_tests.rs:4935-4980,5023-5107` |
| §6.2 | Ethereum fixture | `programs/pfusdc-eth-mainnet-ingress/src/b23_ingress_tests.rs:7-24,63-82,209-222,253-264`<br>`programs/pfusdc-eth-mainnet-ingress/tests/fixtures/mainnet-deposit.json:1`<br>`programs/pfusdc-eth-mainnet-ingress/src/lib.rs:565-668` |
| §6.2 | Regression tests | `solana/pfusdc-vault/src/lib.rs:252-266`<br>`crates/types/src/tests.rs:4645-4656`<br>`crates/execution/src/solana_bridge.rs:2619-2628,2659-2759`<br>`crates/pfusdc_proofs/src/tests.rs:944-1039,1139-1168,1195-1225` |
| §6.3 | Lean manifest and assumptions | `formal/lean/bridge-finality/lean-check.toml [theorems]`<br>`formal/lean/bridge-finality/BridgeFinality/VerifierV2.lean:448-461,855-865,980-991`<br>`formal/lean/bridge-finality/BridgeFinality/ExportRefund.lean:790-827,1480-1491`<br>`formal/lean/bridge-finality/BridgeFinality/SolanaBridge.lean:373-385,616-630,945-956` |
| §6.3 | Option D | `formal/lean/bridge-finality/BridgeFinality/OptionDSolanaAndGenesis.lean:180-226,337-354,575-625,810-818,903-912,967-1008,1520-1550` |
| §6.3 | Drift checks | `formal/lean/bridge-finality/lean-check.toml [sources]`<br>`scripts/check-lean-formal-proofs:969-1004`<br>`.github/workflows/lean-formal-verification.yml (lean-models and lean-source-drift)` |
| §7.1 | December testnet | `docs/handoffs/2026-12-09___postfiatchad__navcoins_b24_bmnrc_lean4_gates_zoz_and_devnet_tasknode.md:15-20,67-75,87-89`<br>`docs/handoffs/2026-12-11___dravlic__validator_3_started_677_merged_r9_install_note_604_cut_to_its_core.md:28-32,125-126` |
| §7.1 | November devnet | `docs/status/bridge-audit-map.md:5-14,27-29,192-196`<br>`docs/status/network-status.md:100-114,121-142` |
| §7.2 | Ethereum ingress and egress | `docs/status/bridge-audit-map.md:175-177,188`<br>`ops/withdraw/proof_host.rs:8-14,43`<br>`solana/pfusdc-egress-verifier/src/groth16.rs:10-11`<br>`docs/status/bridge-audit-map.md:178-188` |
| §7.2 | Solana ingress | `docs/status/bridge-audit-map.md:98-108`<br>`programs/pfusdc-sol-mainnet-ingress/program-info.json:3-15,17-64` |
| §7.2 | PFT lane export | `programs/pft-lane-export/src/main.rs:13-27`<br>`programs/pft-lane-export/releases.json:1-6,608-669`<br>`programs/pft-lane-export/program-info.json:4-24`<br>`docs/handoffs/2026-12-11___dravlic__validator_3_started_677_merged_r9_install_note_604_cut_to_its_core.md:87-89` |
| §7.3 | Build workflows and inventory | `.github/workflows/pft-lane-export-identity.yml:74-114,135-155`<br>`.github/workflows/arc-proof-identities.yml:28-30,54-81,84-110,135-142` at `8a59736d0`<br>`scripts/test-proof-public-input-inventory:35-76,129-165,253-274,297-302`<br>[`programs/pfeth-eth-mainnet-ingress/src/main.rs:5-12`](https://github.com/postfiatorg/postfiatl1v2/blob/8a59736d05e75561b8b755121d1852b0b6bb6c2c/programs/pfeth-eth-mainnet-ingress/src/main.rs#L5) |
| §7.3 | Uniswap packages | `programs/pftl-uniswap-receipt/src/main.rs:11-25`<br>`programs/pftl-uniswap-receipt/program-info.json:3-21`<br>`programs/pftl-uniswap-receipt-v2/src/main.rs:5-10`<br>`programs/pftl-uniswap-receipt-v2/program-info.json:1-5` |
| §7.3 | Other guests | [`programs/pfusdc-eth-ingress/src/lib.rs:286-299`](https://github.com/postfiatorg/postfiatl1v2/blob/8a59736d05e75561b8b755121d1852b0b6bb6c2c/programs/pfusdc-eth-ingress/src/lib.rs#L286)<br>`programs/pfusdc-sol-ingress/src/main.rs:5-10`<br>[`programs/pfusdc-arc-ingress/src/main.rs:4-11`](https://github.com/postfiatorg/postfiatl1v2/blob/8a59736d05e75561b8b755121d1852b0b6bb6c2c/programs/pfusdc-arc-ingress/src/main.rs#L4)<br>[`programs/pfusdc-arc-ingress/src/header_sync.rs:3-9`](https://github.com/postfiatorg/postfiatl1v2/blob/8a59736d05e75561b8b755121d1852b0b6bb6c2c/programs/pfusdc-arc-ingress/src/header_sync.rs#L3)<br>`programs/pfusdc-egress/src/arc_refund.rs:4-7` |

## What a return certificate establishes

Choose the authority from the route and its binding at the execution height. In
`crates/execution/src/pftl_uniswap_ethereum_verification.rs`, `resolve_ethereum_authority`
and `verify` select the legacy committee or the weighted verifier. For the latter,
`verify_weighted_ethereum_checkpoint_certificate` in `crates/bridge/src/ethereum_checkpoint.rs`
requires schema 2 and `BridgeQuorumPolicy::ETHEREUM`. The signed checkpoint binds the
domain, authority epoch and roster root. Weight does not authenticate an external chain.

| Decision | Check at the receiver | Regression |
| --- | --- | --- |
| Is the weighted roster admissible? | `crates/types/src/bridge_quorum_types.rs` sets the Ethereum policy to 2/3, three distinct signers and 3,333 basis points maximum single power. `validate_bridge_committee` checks the computed root, concentration and remaining power after removing any one member. | `crates/bridge/src/quorum.rs` · `q04_concentration_residual_and_overflow`, `q09_ethereum_never_accepts_small_sets` |
| Can it authorize this log? | `verify_bridge_checkpoint_certificate` in the same file checks distinct known signers and signatures. Both the count floor and `3 × signed_power > 2 × total_power` must hold. Exact equality fails. Three of four equal members is one example. | `q03_strict_supermajority_and_no_count_veto`, `q08_signer_floor_is_independent_of_power` |
| Can this packet be refunded? | `verify_source_refund` requires the height tuple exactly for hardened, externally verified routes. `verify_cancellation_log` selects the event by controller lineage. V2 binds block, digest, receipt, route, sender, recipient, both assets, amount and positive settlement value. Cancellation must be strictly after the deadline. Controlled rehearsal supplies no external evidence. | `crates/bridge/src/ethereum_receipt.rs` · `cancellation_v2_exact_abi_and_proof_boundaries` and `crates/execution/src/refund_guardrail_tests.rs` · `check_primary_cancellation_bindings` |

A transfer can wait indefinitely even when all local predicates are correct. A proof
constructed from a superseded anchor may need rebuilding. The packet deadline supplies
neither a proving budget nor a reorg probability. No bound on relay inclusion, exclusive
relay compensation, independent reproduction of a deployed guest, governance exit delay
or guaranteed refund under quorum loss follows from these checks. Treat amount, time,
route and public endpoints as correlatable even if a later transfer is shielded.

## Appendix: Academic Literature & Standards

1. [SoK: Communication Across Distributed Ledgers](https://eprint.iacr.org/2019/1128) — Alexei Zamyatin, Mustafa Al-Bassam, Dionysis Zindros, Eleftherios Kokoris-Kogias, Pedro Moreno-Sanchez, Aggelos Kiayias, William J. Knottenbelt (2021).
2. [zkBridge: Trustless Cross-chain Bridges Made Practical](https://arxiv.org/pdf/2210.00264) — Tiancheng Xie, Jiaheng Zhang, Zerui Cheng, Fan Zhang, Yupeng Zhang, Yongzheng Jia, Dan Boneh, Dawn Song (2022).
3. [EIP-1186: RPC-Method to Get Merkle Proofs (eth_getProof)](https://eips.ethereum.org/EIPS/eip-1186) — Christoph Jentzsch, Simon Jentzsch (2018).

| Paper invariant or design objective | Post Fiat design | Code location | Honest gap |
| --- | --- | --- | --- |
| 1. A receiver needs evidence for each direction and an explicit trust model. | The outbound proof and inbound checkpoint have different authorities. | `crates/execution/src/pftl_uniswap_ethereum_verification.rs` · `verified_external_log` | Before sunset the committee selects the root. After sunset settlement also requires the finalized chain and account proofs. No atomic time bound spans both chains. |
| 2. A light client authenticates header transitions before an application consumes state. | The V2 header guest authenticates both execution roots once for native readers. | [`programs/ethereum-beacon-header/src/lib.rs`](https://github.com/postfiatorg/postfiatl1v2/blob/8a59736d05e75561b8b755121d1852b0b6bb6c2c/programs/ethereum-beacon-header/src/lib.rs) · `crates/execution/src/ethereum_beacon.rs` | The updater needs governed activation. Existing ingress still combines finality and storage. |
| 3. Authenticate the account under the state root, then the requested slot under its storage root. Absence differs from a positive deposit. | The guest checks witness keys against policy. WETH derives slot 3 from the vault. | `programs/pfusdc-eth-mainnet-ingress/src/lib.rs` · `verify_contract`, `validate_weth_policy`, `address_mapping_slot` | USDC still needs an independent token implementation, code hash and balance layout binding. A valid trie path alone cannot establish those semantics. |
