use super::*;
use crate::cobalt_authority::{
    tests::{switch_network, test_votes},
    verify_at, TEST_RELEASE,
};

fn signed_window(conflict: bool) {
    let (genesis, keys) = switch_network();
    let g = genesis.clone();
    let mut s = g.initial_governance();
    let (_, _, mut ledger) = initial(&postfiat_crypto_provider::ml_dsa_65_keygen_from_seed(
        &[81; 32],
    ));
    s.apply(amendment(
        GOVERNANCE_KIND_VAULT_BRIDGE_ROUTE_AUTHORITY_ACTIVATION_HEIGHT,
        1,
        0,
    ));
    s.apply(amendment(SOLANA_ACTIVATION_HEIGHT, 10, 0));
    let profile = registered_key_profile();
    assert!(activate_route(&mut s, &mut ledger, &profile).accepted);
    let mut pins = profile.solana.unwrap();
    pins.anchor_slot = pins.slots_per_epoch;
    pins.anchor.epoch = 1;
    let stake = pins.anchor.total_stake.parse::<u64>().unwrap();
    let set = hex_to_bytes(&pins.anchor.validator_set_hash).unwrap();
    let journal = [
        b"PFSOLHP3".to_vec(),
        hex_to_bytes(&pins.recorder_program).unwrap(),
        pins.anchor_slot.to_le_bytes().to_vec(),
        pins.shred_version.to_le_bytes().to_vec(),
        pins.slots_per_epoch.to_le_bytes().to_vec(),
        vec![u8::from(pins.epoch_warmup)],
        1u64.to_le_bytes().to_vec(),
        set.clone(),
        if conflict { vec![7; 32] } else { set },
        stake.to_le_bytes().to_vec(),
        stake.to_le_bytes().to_vec(),
        hex_to_bytes(&pins.anchor.known_key_table_hash).unwrap(),
    ]
    .concat();
    ledger
        .solana_route
        .as_mut()
        .unwrap()
        .apply_verified_handoff_with_bounds(&journal, true)
        .unwrap();
    TEST_RELEASE.set(Some(100));
    let parent = "12".repeat(48);
    s.policy_cutover = fixture().1.policy_cutover;
    let ids = active_validator_ids(&s).unwrap();
    crate::policy::test_keys(&ids);
    let draft = prepare(&g, &s, &pins, 132).unwrap();
    let statement = crate::policy::statement(&g, &s, &draft, 132, &parent).unwrap();
    let votes = test_votes(&statement, &ids, keys, 0..5);
    let b = crate::policy::assemble(&g, &s, draft, 132, &parent, votes).unwrap();
    let reg = ValidatorRegistry { validators: vec![] };
    assert!(verify_at(&g, &s, &reg, &b, 196, &parent).is_err());
    let precheck = |batch| {
        crate::solana_exit_governance::verify_rotation_interlock(&g, &s, &ledger, None, batch, 195)
    };
    assert_eq!(precheck(&b).is_err(), conflict);
    if !conflict {
        let mut future = b.clone();
        let pins = future.vault_bridge_route_profile_activations[0]
            .profile
            .solana
            .as_mut()
            .unwrap();
        pins.anchor.epoch += 1;
        pins.anchor_slot += pins.slots_per_epoch;
        assert!(precheck(&future).is_err());
    }
    let run = |historical| {
        let mut state = s.clone();
        let mut l = ledger.clone();
        let permit = verify_at(&g, &state, &reg, &b, 195, &parent).unwrap();
        let receipts = crate::execution_actions::execute_authorized_governance(
            &mut state,
            Some(&mut l),
            Some(&g),
            &b,
            195,
            historical,
            &[],
            Some(&reg),
            &parent,
            permit,
        );
        assert_eq!(receipts[0].accepted, !conflict, "{receipts:?}");
        if conflict {
            assert!(receipts[0]
                .message
                .contains("conflicts with authenticated epoch"));
            assert_eq!(l, ledger);
            assert_eq!(
                state.vault_bridge_route_profiles,
                s.vault_bridge_route_profiles
            );
        } else {
            let installed = state.vault_bridge_route_profiles.last().unwrap();
            assert_eq!(
                (
                    installed.profile.activation_height,
                    installed.authorized_height,
                    installed.profile.expires_at_height
                ),
                (132, 195, 132 + RENEWAL_TERM_BLOCKS)
            );
        }
        (state, l, receipts)
    };
    assert_eq!(run(false), run(true));
    TEST_RELEASE.set(None);
}

#[test]
fn last_signed_height_replays() {
    signed_window(false)
}

#[test]
fn renewal_respects_authenticated_set() {
    signed_window(true)
}
