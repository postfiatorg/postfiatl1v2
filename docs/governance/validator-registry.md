# Validator Registry

The validator registry is governed state. Live changes require distinct
ML-DSA-65 authorizations from the active old-rule registry and consensus
ordering; unsigned legacy support lists have historical-replay authority only.

## Responsibilities

- bind validator identities to protocol keys;
- track validator registry roots;
- support old-rule-authorized registry transitions while keeping Cobalt
  ratification as a separately bounded target;
- reject stale membership artifacts after activation;
- make governance history replayable.

## Transition Rules

Validator changes must be:

1. proposed as governance state;
2. bound to the chain, current registry/epoch, operation, proposal slot,
   activation height, expiry, and complete payload;
3. authorized by the required distinct keys from the old registry (on chains
   past `governance_bft_quorum_v1_activation_height`, on `main` since #386,
   at least ⌊2n/3⌋ + 1 of the `n` active validators; before that height a
   node accepts the quorum the update declares, see the
   [activation runbook](../runbooks/governance-bft-quorum-v1-activation.md));
4. ordered by consensus and activated at a valid height (past the same
   height, on `main` since #401, one update at a time: a new update is refused
   while another is pending, and an update must be able to activate on the
   current registry within 100,000 blocks; a pending update cannot be
   cancelled);
5. replayable from ordered lifecycle records.

Cobalt trust-graph and transition checks describe the stronger target
ratification path. They do not replace the implemented signature boundary.

Since the Solana withdrawal release, `main` also refuses a committee change
that the frozen Solana payout checker cannot follow while the Solana exit is
registered and not retired. Such a change is accepted only after burns were
opened once and then closed, with no Solana redemption pending, no outstanding
claim in any custody bucket, and no route that can still receive deposits;
otherwise it is refused with the reason. A batch with one registry update in the form the
checker accepts, at its own activation height, is not refused
(`verify_rotation_interlock` and `require_change_allowed` in
`crates/node/src/solana_exit_governance.rs`; checked on 25 November 2026).

## Validator Lifecycle

```mermaid
flowchart TD
  Launch[Launch certificate<br/>genesis registry root<br/>trust graph root<br/>checker root<br/>safety profile root<br/>evidence root<br/>ratifier signatures]
  Launch --> Admission[Admission<br/>evidence packet<br/>deterministic selector<br/>admit, hold, or reject]
  Admission -->|admit| Active[Active operation<br/>propose blocks<br/>vote on certificates<br/>serve read RPC<br/>retain configured history]
  Admission -->|hold or reject| Pending[Pending or rejected<br/>no quorum weight]
  Active --> Removal[Removal<br/>signed old-rule transition<br/>old rules validate new registry]
  Active --> KeyRotation[Key rotation<br/>stage new key<br/>bind old and new key evidence<br/>signed registry update]
  KeyRotation --> Active
  Removal --> Removed[Removed from registry<br/>excluded from quorum arithmetic]
```

## Admission Policy V1

Validator admission now has an executable deterministic policy in
`postfiat-consensus-cobalt`. It is a pure selector: it does not call a model,
the network, the clock, or a private committee.

Input:

```text
ValidatorAdmissionEvidencePacket {
  registry_root,
  candidate,
  active_validators,
  evidence_refs,
  model_output
}
```

Output:

```text
ValidatorAdmissionDecision {
  action: admit | hold | reject,
  reason_codes,
  failed_fields,
  correlation_cluster,
  required_followup_evidence,
  registry_delta_candidate
}
```

The controlled-testnet v1 floors are:

| Gate | Rule |
| --- | --- |
| Reliability | `validator.performance.uptime_window_bps >= 9950` |
| Accountability | `validator.admission.accountability_score >= 70` |
| Correlation | `validator.admission.rho_score <= 0` |
| Control groups | no shared operator, release-manager, key-management, or funding-source group |
| Domain/accountability | signed operator manifest and proved key-domain binding |
| Cobalt | `validator.cobalt.linkedness_safe == true` |
| Model input | replay-bound `operator_independence_classification` may hold, never admit by itself |

Missing or stale required evidence holds. Conflicting required evidence holds.
Values below floors or above caps reject. Unknown model-cited fields hold. Only
a clean pass emits an `add` registry-delta candidate.

That candidate is decision support, not authority. It changes registry state
only after the old-rule authorization and consensus-admission checks above.

The fixture report is generated with:

```bash
REPORT=reports/validator-admission-policy-v1-report.json \
  cargo run -q -p postfiat-consensus-cobalt --example validator_admission_policy
```

Current report hash:

```text
f635501520fdce00602528f82b2daf6874af12adb2273a4922826442bea3904cf5d476b66f9ad340a0d45920cd24057b
```

The report covers: clean independent admit, shared-control reject,
missing-domain hold, contradictory-evidence hold, and unknown model-field hold.

## Qwen/Cobalt Controlled Live-Effect Drill

The Qwen/Cobalt path now has one controlled internal live-effect drill:

```bash
# HISTORICAL: this command was archived outside the repository during the
# open-source cleanup; see scripts/README.md.
scripts/qwen-cobalt-live-registry-authority-drill --verify-report
```

That drill starts a local project-controlled chain, admits `validator-3`
through a validator-registry governance batch, stages and validates its key,
then applies an `authority_mode` governance amendment from `0` (`foundation`)
to `1` (`cobalt-ratified`). The report is:

```text
reports/verifiable-constitution/vc-110-qwen-cobalt-live-registry-authority-drill-report.json
```

This proves the implementation path can perform a governed local registry
mutation and controlled authority transfer. It does not mutate public testnet,
mainnet, or external validator state.

## Public Topology Evidence

Controlled testnet can run on project-controlled hosts and reused machines.
Public launch requires stronger placement evidence across hosts, operators,
legal domains, jurisdictions, and funding domains.

The strict topology gate exists to make that public launch requirement
machine-checkable. It is not the same thing as controlled-testnet Cobalt
correctness.

## Sources

- `docs/governance/full-cobalt-shipping-plan.md`
- `docs/examples/controlled-testnet-placement-manifest.example.json`
- `docs/status/controlled-testnet-placement-manifest.json`
- `scripts/testnet-cobalt-topology-diversity-gate` *(archived outside this repository; see `scripts/README.md`)*
- `scripts/testnet-cobalt-placement-preflight` *(archived outside this repository; see `scripts/README.md`)*
