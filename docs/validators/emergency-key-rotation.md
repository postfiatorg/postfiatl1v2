# Emergency Key Rotation

Emergency key rotation is a rehearsed operator workflow.

## Goals

- rotate validator identity or operational keys without silent divergence;
- preserve governance replayability;
- record evidence;
- fail closed if the transition cannot be verified.

## Emergency Rotation Procedure

```mermaid
flowchart TD
  Detect[Detect key incident<br/>compromise, loss, or algorithm emergency]
  Freeze[Freeze or constrain affected authority<br/>operator and governance notice]
  Generate[Generate replacement key<br/>protect private material]
  Evidence[Build rotation evidence<br/>old key binding if available<br/>operator manifest<br/>incident scope]
  Gate[Governance gate<br/>Cobalt registry update<br/>safety and quorum checks]
  Activate[Activate new key at governed height]
  RejectOld[Reject old key after activation]
  Audit[Retain redaction-safe evidence<br/>and replay packet]
  Fail[Fail closed<br/>keep old registry or suspend validator]

  Detect --> Freeze --> Generate --> Evidence --> Gate
  Gate -->|accepted| Activate --> RejectOld --> Audit
  Gate -->|rejected or incomplete| Fail
```

## Root-key chain profile

A selected genesis registers each validator’s active ML-DSA-87 key, its SLH-DSA-SHA2-256s emergency voting key and a separate SLH peer identity. Each key signs its own slot in the genesis descriptor. The independent governance threshold and public keys are also pinned at genesis.

Build the public action tool with `cargo build --release -p postfiat-node --features new-devnet-accounts --bin validator-profile-action`. Point it at a verified local chain store. It opens the store read-only. The example prepares a rotation for validator 0 at height 100.

```bash
validator-profile-action "$data_dir" rotate 100 validator-0 "$new_public_key_hex" > change.json
validator-profile-action "$data_dir" requests change.json > signing-requests.json
```

1. On each designated signer, decode its context and message from hex and sign with the listed scheme. Place the replacement key’s signature in `replacement_proof`. Place the registered fallback key’s signature in `fallback_approval`. Both fields contain lowercase hexadecimal.
2. Run `requests` on the updated change. Each governance signer receives a member-specific message covering the rotation and both proofs. Enter its signature as `{"position": 0, "signature": "..."}` in the `governance` array at its actual position. Sort entries by position and meet the genesis threshold.
3. Run `validator-profile-action "$data_dir" assemble change.json > rotation.batch.json`. The tool checks the proofs, historical roster, next governance nonce and effective height. Submit the resulting batch through the normal certified round with batch kind `governance`. Stage the replacement key for the first effective height.
4. Query the `validators` RPC at the preceding height and at the effective height. Earlier certificates retain their original roster. New votes from the effective height require the replacement key.

To schedule committee-wide voting retirement, use `retire FIRST_EFFECTIVE` in place of `rotate`. The template commits to the SLH roster. Obtain the governance quorum with `requests` and use `assemble` as above. When superseding a pending roster change, supply its nonce as the final argument to `retire`. Independent FastPay and FastSwap committees follow their own governed epochs.

## Source

- `docs/runbooks/validator-emergency-key-rotation.md`
- `scripts/testnet-remote-emergency-key-rotation-rehearsal` and its reports *(archived outside this repository; see `scripts/README.md` and `reports/README.md`)*

### Reproduce the six-validator rehearsal

Use a fresh local directory on a machine with Rust and Python. The checkpoint fixture uses the Python packages `rlp`, `eth-abi` and `eth-hash` with a Keccak backend. The commands start disposable loopback peers and generate their keys locally.

```bash
work=$(mktemp -d)
target=${CARGO_TARGET_DIR:-target}
cargo build --locked --release -p postfiat-node --features new-devnet-accounts \
  --bin postfiat-node --example validator_profile_network
cargo build --locked --release -p postfiat-rpc-sdk --features new-devnet-accounts \
  --bin postfiat-root-account
"$target/release/examples/validator_profile_network" "$work/fixture" --external-lane-extended
python3 scripts/devnet-validator-profile-check --binary "$target/release/postfiat-node" \
  --work-dir "$work" --fixture-dir "$work/fixture" --root-wallet "$target/release/postfiat-root-account" \
  --fixture-tool "$target/release/examples/validator_profile_network" --rehearse --extended-accounts --external-lane
```

The sixth validator joins from genesis at height 4, when the replacement key takes effect. Another validator restarts at height 5. The emergency voting suite takes effect at height 8. The rehearsal checks each peer’s block hash and state root across the completed history. Its output directory contains disposable signing keys along with the public evidence.

Use the fixture option `--external-lane-extended-ml` to keep ML-DSA-87 voting active through the extended workload. This fixture binds the governed Solana handoff to the test asset and retires ML-DSA-87 voting at height 129.

The checkpoint rehearsal obtains the six FastSwap services’ final checkpoint votes and anchors five matching votes. The prior committee then certifies its successor. Once outstanding route claims settle, the issuer can move the route to the new committee root.
