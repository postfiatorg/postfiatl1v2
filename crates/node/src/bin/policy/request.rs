//! Portable approval request. No caller-supplied display text is trusted.
use super::*;
use postfiat_types::{
    root_accounts::{ChainHash, LaneControlChange},
    BridgeAction, RouteAction,
};
use serde::{Deserialize, Serialize};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Request {
    pub statement: Statement,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seats: Vec<(String, String)>,
    pub hash: Option<ChainHash>,
    pub payload: Option<policy::Terms>,
}

#[derive(Serialize)]
pub(super) struct Decoded {
    pub meaning: String,
    context: String,
    bytes_to_sign: String,
}

impl Request {
    pub fn decode(&self, position: u16, member: &str) -> Result<Decoded> {
        let s = &self.statement;
        let meaning = match (&s.action, &self.payload, self.hash) {
            (
                Action::Release {
                    source,
                    binary,
                    operator,
                    timing,
                    recovery,
                },
                None,
                None,
            ) => {
                let purpose = recovery.as_ref().map_or_else(
                    || format!("release at height {}", s.switch),
                    |digest| {
                        format!(
                            "recovery {digest} after checkpoint {} {}",
                            s.ancestor_height, s.ancestor
                        )
                    },
                );
                format!("Approve the {purpose} for {} genesis {} roster {} decision key table {} ({}) with source {source}, node {binary}, operator {operator} and timing {timing}.",s.chain,s.genesis,s.roster,s.policy_keys,s.fingerprints(&self.seats)?)
            }
            (
                Action::Execute {
                    nonce,
                    first,
                    last,
                    terms,
                    route_action,
                    reference,
                },
                Some(t),
                Some(hash),
            ) => {
                if policy::digest_terms(hash, t)? != *terms || t.0.validator_decision_v2.is_some() {
                    return Err("decision digest and decoded terms must match".into());
                }
                let action = explain(t, route_action.as_ref(), reference.is_some())?;
                let suffix = reference.as_ref().map_or(String::new(), |id| {
                    format!(" and consume pending record {id}")
                });
                format!(
                    "On {} at heights {first} through {last}, {action}{suffix} (nonce {nonce}).",
                    s.chain
                )
            }
            _ => return Err("request role and payload must match".into()),
        };
        Ok(Decoded {
            meaning,
            context: std::str::from_utf8(s.context())?.into(),
            bytes_to_sign: bytes_to_hex(&s.message(position, member)?),
        })
    }
}

fn explain(
    (b, bridge): &policy::Terms,
    route: Option<&RouteAction>,
    reference: bool,
) -> Result<String> {
    let mut actions = vec![];
    if !b.validator_registry_updates.is_empty()
        || !b.cobalt_authority_transitions.is_empty()
        || b.validator_change.is_some()
        || b.profile_approval.is_some()
        || b.validator_decision_v1.is_some()
        || !b.governance_agent_dry_runs.is_empty()
    {
        return Err("unsupported policy request".into());
    }
    if let Some(a) = bridge {
        actions.push(match a {
            BridgeAction::Domain(d) => format!(
                "set bridge domain {} with inbound cap {} and outbound cap {}",
                d.domain_id, d.inbound_cap, d.outbound_cap
            ),
            BridgeAction::Pause(p) => format!(
                "{} bridge domain {}",
                if p.paused { "pause" } else { "resume" },
                p.domain_id
            ),
            BridgeAction::Transfer(_) => return Err("transfer must be refused".into()),
        });
    }
    if let Some(a) = &b.root_approval {
        if a.next_roster.is_some()
            || a.cancel_roster_nonce.is_some()
            || a.roster_effective_height.is_some()
            || !a.witnesses.is_empty()
        {
            return Err("unsupported account request".into());
        }
        if let Some(h) = a.retire_everyday_at {
            let cancel = a.cancel_parameter_nonce.map_or(String::new(), |n| {
                format!(" and cancel account parameter change {n}")
            });
            actions.push(format!("retire everyday keys at height {h}{cancel}"));
        } else if a.cancel_parameter_nonce.is_some() {
            return Err("cancellation requires a retirement height".into());
        }
        if let Some(p) = &a.successor {
            actions.push(format!(
                "activate {} for everyday keys at height {}",
                p.scheme, p.effective_height
            ));
        }
        if let Some(l) = &a.lane_control {
            actions.push(match l {
                LaneControlChange::Cancel { scheduled_nonce } => {
                    format!("cancel lane change {scheduled_nonce}")
                }
                LaneControlChange::Schedule {
                    effective_height, ..
                } => format!("schedule the specified lane control at height {effective_height}"),
                LaneControlChange::StopPrepare { policy_epoch, .. } => {
                    format!("stop lane prepares for policy epoch {policy_epoch}")
                }
            });
        }
        if let Some(f) = &a.relay_fee {
            let text = actions.last_mut().ok_or("missing relay action")?;
            text.push_str(&format!(" with relay fee {}", f.fee));
        }
    }
    for row in &b.fastpay_recovery_bootstraps {
        let c = &row.payload.committee;
        actions.push(format!(
            "install FastPay committee {} from height {} through {}",
            c.committee_epoch, c.valid_from_height, c.new_orders_through_height
        ));
    }
    for row in &b.fastswap_bootstraps {
        actions.push(format!(
            "activate the specified FastSwap committee and {} policies at height {}",
            row.payload.policies.len(),
            row.payload.activation_height
        ));
    }
    for row in &b.vault_bridge_route_profile_activations {
        let p = &row.profile;
        let verb = if route == Some(&RouteAction::Renew) {
            "renew"
        } else {
            "install"
        };
        actions.push(format!(
            "{verb} route {} for asset {} at epoch {} from height {} until {}",
            p.route_id, p.asset_id, p.route_epoch, p.activation_height, p.expires_at_height
        ));
    }
    for row in &b.storage_commitment_activations {
        actions.push(format!(
            "activate storage commitment {} at height {}",
            row.new_commitment_version, row.activation_height
        ));
    }
    for row in &b.storage_commitment_cancellations {
        actions.push(format!("cancel storage activation {}", row.activation_id));
    }
    if b.storage_commitment_activations.is_empty() && b.storage_commitment_cancellations.is_empty()
    {
        if route == Some(&RouteAction::RecordPayouts) {
            let mut rows = vec![];
            for a in &b.amendments {
                let p = postfiat_types::solana_exit::payout_fields(&a.kind)?;
                if a.value != 1 || a.paused || a.veto_until_height != 0 || p.index != 0 {
                    return Err("invalid payout".into());
                }
                rows.push(format!(
                    "packet {} paid by {} at slot {}",
                    p.packet_hash, p.signature_hex, p.slot
                ));
            }
            if !rows.is_empty() {
                actions.push(format!("record {}", rows.join(", ")));
            }
        } else {
            for a in &b.amendments {
                actions.push(format!(
                    "set {} to {} (activation {}, veto through {}, paused {})",
                    a.kind, a.value, a.activation_height, a.veto_until_height, a.paused
                ));
            }
        }
    } else if b.amendments.len() != 1 {
        return Err("require one storage authorization".into());
    }
    if route == Some(&RouteAction::DisablePayouts) {
        actions.push("disable automatic Solana payout records".into());
    }
    if route == Some(&RouteAction::DisableRenewal) {
        actions.push("disable automatic Solana route renewal".into());
    }
    if actions.is_empty() && reference {
        actions.push("dismiss the filing".into());
    }
    if actions.len() != 1 {
        return Err("require exactly one action".into());
    }
    Ok(actions.remove(0))
}

#[test]
fn approval_examples_must_match() -> Result<()> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/runbooks/policy-examples");
    let mut count = 0;
    for file in fs::read_dir(folder)? {
        let path = file?.path();
        let example: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
        let mut request: Request = serde_json::from_value(example["input"].clone())?;
        let position = serde_json::from_value(example["position"].clone())?;
        let member = example["member"].as_str().unwrap();
        let decoded = request.decode(position, member)?;
        assert_eq!(
            serde_json::to_value(decoded)?,
            example["decoded"],
            "{}",
            path.display()
        );
        if let Some((b, _)) = &mut request.payload {
            b.batch_id.push('x');
            assert!(
                request.decode(position, member).is_err(),
                "altered terms must be refused"
            );
        }
        count += 1;
    }
    assert_eq!(count, 29);
    Ok(())
}
