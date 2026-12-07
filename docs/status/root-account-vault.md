# Root-account profile implementation inventory

Baseline `07cfd0694`. The [signature specification](https://github.com/postfiatorg/postfiatl1v2/blob/b62033ff907a3a2ffac37fc87d106062b54747af/docs/specs/signatures-multischeme-v1.md) assigns the following account-side work.

| Area | Remaining at the baseline |
|---|---|
| Guard policy and accounting (§ Spending guard) | Select a positive genesis window, sign the initial or edited native limit, commit window and u128 gross usage. Include fees, encumbrances and self-transfers even while off. Preserve usage across edits and replacements. Reject excess or overflow atomically. |
| Signer roles and rights (authority table, all 47 rows) | Apply Count, Free, Root and Control to every payer and principal at admission, execution and fee claim. Support dual authorization for discretionary rights, mixed-mode swap legs and nested deposits. Preserve fixed obligations, issuer terms, expiries and bounded grants across epoch changes. Existing FastPay epoch records carry a Boolean guard. |
| Authorization formats (§ Account authority and replay) | Cover the two-witness and direct root recovery modes, role-separated signatures, independent root and spend counters, stable unsigned intent IDs, per-intent object IDs, typed direct deposits and per-leg swap descriptors. Keep protective edits ahead of conflicting spends and revalidate queued operations against the executing overlay. |
| Fees and capacity (§ Protective fees and Sizes) | Qualify zero-fee tightening, reserve-first payment with a spendable remainder, canonical signed-byte and per-verifier pricing, per-block byte and work limits, and two-payer atomic failed fees. The baseline uses exclusively protected funds for paid post-appointment edits. |
| Hash-based governance (§ Governance) | Commit an ordered independent SLH roster and threshold at genesis. Bind each action and effective height to the shared next governance nonce, including roster and threshold changes and legacy batches. Authenticate cancellation selectors, retain unrelated emergency slots and apply coincident schedules in specified order. |
| Account suite retirement (§ Wallet and retirement) | Apply the first-effective cutoff across all holder authorities, fee claims and pending work. Retain historical verification and finalized rights. Support root-only spend, first binding after retirement, original proof/claim conditions and successor appointment. Keep account, vote and auxiliary retirement separately scoped. |
| FastPay | Join chain-wide retirement to the existing signed retirement boundary. Retain historical key intervals, current-key voting, strict closed-epoch start and settlement bounds, address-based ownership and current authority for uncertified cancellation. |
| Wallet | Expose policy, remaining allowance, outstanding rights, mode-specific signing, verified restore and loss recovery. Rehearse the commands against six local processes and measure each root signature and encoded transaction. |
| Proof interfaces | Solana deposit and PQ funding/exit need new authenticated statements and wallet/prover/verifier vectors. Private note recovery also needs the committed recovery binding and original note witnesses. |
| Profile qualification | Independent address/state/intent vectors, archive replay, operation inventory and receipt-level exercise of guard and retirement boundaries. The baseline operation inventory includes a bonded fast-ingress business rejection. |

## Running the account wallet

Build the node and wallet with `new-devnet-accounts`. The offline signer lists its arguments with `postfiat-root-account --help`. The Python client lists its RPC commands with `python -m postfiat_rpc.root_account --help`.

* Use `payment-limit` to sign a native allowance or turn the guard off. `inspect` in the Python client shows the committed window, usage and remaining allowance.
* Use `approve-business` on the everyday device, then `cosign-business` on the root device. For escrow, offers, NFTs and swap legs, use `approve-object` and `cosign-object`. Both owners sign the same swap terms before `assemble-swap`.
* A withdrawal observer signs its own entry with `approve-observation` and `cosign-observation` before the settlement payer signs. The grant names the redemption and payer and expires at the signed height.
* After the retirement height a holder can use `recover-payment`. To install the listed successor, generate a new everyday backup with `everyday … SLH-DSA-SHAKE-256s`, obtain its `consent`, then use the root backup with `replace`.
* Run `scripts/test-root-account-wallet-cli BINARY_DIRECTORY` for the seven-block spending rehearsal. `scripts/test-root-account-retirement BINARY_DIRECTORY` exercises future roster and suite activation, named cancellation, wallet recovery and replay with disposable local keys.


### Fund an issued-asset Orchard note

Use `postfiat-node asset-orchard-ingress-create` with the appointed key and a private note-file directory. On the account profile the burn binds the pool, asset, amount, note commitment, encrypted output and optional commitment opening. A guarded holder runs `postfiat-root-account orchard-burn-intent` with the next root sequence and signed fee, approves that intent with `approve-business`, then signs with `cosign-business`. Use `assemble-orchard-ingress` to attach the signed burn to the original delivery. Submit the resulting file with `shield-batch-asset-orchard-ingress`. The CLI rehearsal in `scripts/test-root-account-wallet-cli` includes the funding, submission and replay commands.

To check an offline backup before funding, run `postfiat-root-account verify-backup CHAIN GENESIS_HEX VERSION ROOT_BACKUP EXPECTED_ADDRESS` with the independently recorded address. The command returns the restored public key, checksummed address and chain hash.

For a new FastLane holder permit, use `postfiat-root-account bind-holder-permit EXPECTED_OWNER_ADDRESS OWNER_PUBLIC_KEY_FILE PERMIT_JSON OUTPUT_JSON` before registering it. The permit ID commits to the recovery owner, issued asset, holder key, receipt and validity interval.
