# Governance BFT Quorum v1 Activation

This runbook switches on `governance_bft_quorum_v1` on a running network. It
is a consensus change behind a governed activation height. Before the height,
and while no height is set, governance is checked as before, so archived
blocks replay to the same state roots.

## What changes at the activation height `H`

From block `H` on, every signed governance action needs a declared quorum of
at least ⌊2n/3⌋ + 1 and signatures from at least that many of the `n` active
validators (5 of 6, 5 of 7, 7 of 10). Before `H` a node accepted any declared
quorum, so one validator could sign an amendment that declared a quorum of 1.
This covers:

- every amendment kind (activation heights, fees, lane caps and committee
  moves, Solana exit decisions, pauses);
- validator registry updates: removal, admission, suspension, restore and key
  rotation. A rotation is authorized by the set before the change;
- FastSwap governance bootstraps, FastPay recovery committee installs and
  vault bridge route activations.

From `H` on, only one validator registry update can be pending at a time
(#401). Each update names the registry root it was signed against, so a second
one recorded before the first activates could never activate. A governance
batch may carry one registry update, a new one is refused while another
recorded update has not activated, and an update is refused unless it would
activate on the current registry (previous root, resulting registry and
declared new root) at a height no more than 100,000 blocks ahead. These are
checked when the batch is admitted and again when it executes (receipt codes
`validator_registry_update_pending` and
`validator_registry_update_cannot_activate`). A pending update cannot be
cancelled: a wrong one blocks registry changes until its height.

Unsigned governance agent dry-run records in a governance batch are refused
from `H` on. A batch below the quorum is refused when it is proposed, voted on,
applied, followed and replayed (`governance_bft_quorum_v1: ...`).

A genesis can set it from the first block:
`"governance_bft_quorum_v1_activation_height": 1`.

## Not behind the height

These need no height, because they do not change any block already on the
chain:

- **The committee of a block is the governed active set.** The proposer's vote
  targets, the consensus v2 validator set and domain, the owned lane and the
  FastSwap control signer now read the active set and registry keys that
  certify the next block, with every registry update due at that height
  applied. Before, they read the genesis validator names
  (`validator-0 .. validator-{n-1}`) and the committed set. Block replay
  already checks each certificate against the governed set. On
  `postfiat-wan-devnet-2` the two derivations give the same ids and keys at
  every block, across the validator-5 key rotation (test
  `live_committee_derivation_old_and_new_agree_on_every_block`). They differ
  only once a validator is removed, admitted, suspended or restored, where
  the old derivation stalled the chain. Make no such change until every
  validator runs this release.
- **An owned input lock holds across committees.** See invariant 6 in
  [FastPay for agents](../integrate/fastpay-for-agents.md). It is each
  validator's local signing rule; it changes no block or state root. On first
  open, a node upgrades its local `owned_locks.wal` one-way to the v2 format
  (and exported snapshots carry that marker), so an older release refuses the
  lock file rather than signing the same input version under another committee
  root.

## Before the amendment

Every validator runs the release that knows `governance_bft_quorum_v1`. An
old node accepts a governance batch below the quorum after `H` and forks at
the first such batch. Check the release against the archived chain:

```bash
scripts/release-replay-check CANDIDATE_BINARY --work-dir /tmp/replay-check
```

It must exit 0.

## Set the height through governance

1. Pick `H` well after the block that will carry the amendment.
2. Draft the amendment on any validator:

   ```bash
   postfiat-node ratify-governance-bft-quorum-v1-activation-height \
     --validators validator-0,validator-1,validator-2,validator-3,validator-4,validator-5 \
     --height H --amendment-file amendment.json
   ```

   The gate is not active yet, so the tool drafts it with a quorum of 6: all
   six live validators must sign it. Before the gate a node accepts any
   declared quorum, so only a unanimous amendment is safe to rely on.
3. Each of the six signs it with `governance-authorization-sign`
   (`--proposal-slot` is the block it will be proposed in), then
   `governance-amendment-assemble` with the six authorization files,
   `governance-batch --amendment-file`, and a governance round.

A height at or before the amendment's own block is refused
(`invalid_governance_bft_quorum_v1_activation_height`).

Once the gate is active at the next block, the drafting tools
(`ratify-*` amendments, `ratify-validator-set`,
`fastswap-governance-bootstrap`, `vault-bridge-route-profile-governance`,
`validator-registry-update`) draft at ⌊2n/3⌋ + 1, so one offline validator no
longer blocks a change. A Solana exit decision keeps its own quorum (its
first opening stays unanimous).
`fastpay-recovery-governance-bootstrap` still drafts unanimous; the chain
accepts it at ⌊2n/3⌋ + 1 either way.

## Check it

- `postfiat-node verify-governance` passes on every validator, and the
  governance state lists the amendment with value `H`.
- After `H`, an amendment signed by 4 of 6 is refused; 5 of 6 is accepted.
- After `H`, `verify-blocks` passes on each validator.

## The way back

The activation height is the lowest nonzero committed value. A later
amendment can move it earlier, never later. Before the amendment's block, do
not submit it or ratify it `--paused`. After `H` only a release can undo it.
