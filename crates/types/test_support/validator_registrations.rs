use postfiat_crypto_provider::{
    bytes_to_hex,
    signature::{keygen, sign, SignatureKeyPair},
};
use postfiat_types::{validator_profile::*, Genesis};
pub type ValidatorKeys = (SignatureKeyPair, SignatureKeyPair, SignatureKeyPair);
#[allow(dead_code)]
pub type RegisteredProfileKeys = (
    SignatureKeyPair,
    Option<SignatureKeyPair>,
    Vec<ValidatorKeys>,
);
#[allow(dead_code)]
pub fn register(
    g: &mut Genesis,
) -> Result<(SignatureKeyPair, Vec<ValidatorKeys>), Box<dyn std::error::Error>> {
    let (gov, _, keys) = register_with_account_governor(g)?;
    Ok((gov, keys))
}

#[allow(dead_code)]
pub fn register_with_account_governor(
    g: &mut Genesis,
) -> Result<RegisteredProfileKeys, Box<dyn std::error::Error>> {
    g.consensus_v2_activation_height = Some(1);
    g.compact_vote_activation_height = Some(1);
    let mut account_gov_key = None;
    if g.root_account_hash.is_some() && g.account_governance.is_none() {
        let account_gov = keygen(postfiat_types::root_accounts::ROOT)?;
        g.account_governance = Some(postfiat_types::root_accounts::GovernanceRoster {
            members: vec![postfiat_types::root_accounts::GovernanceMember {
                id: "account-governor-0".into(),
                public_key_hex: bytes_to_hex(&account_gov.public_key),
            }],
            threshold: 1,
        });
        account_gov_key = Some(account_gov);
    }
    let gov = keygen(EMERGENCY)?;
    let mut profile = ValidatorGenesis {
        nonce_hex: bytes_to_hex(&gov.public_key[..32]),
        validators: vec![],
        governance: vec![ProfileGovernanceKey {
            member_id: "council-0".into(),
            public_key: bytes_to_hex(&gov.public_key),
        }],
        governance_threshold: 1,
    };
    let mut keys = vec![];
    let mut ids = (0..g.validator_count)
        .map(|i| format!("validator-{i}"))
        .collect::<Vec<_>>();
    ids.sort();
    for id in ids {
        let active = keygen(ACTIVE)?;
        let emergency = keygen(EMERGENCY)?;
        let link = keygen(EMERGENCY)?;
        profile.validators.push(ValidatorRegistration {
            binding: ValidatorBinding {
                validator_id: id,
                vote_key: bytes_to_hex(&active.public_key),
                emergency_key: bytes_to_hex(&emergency.public_key),
                link_key: bytes_to_hex(&link.public_key),
            },
            vote_proof: String::new(),
            emergency_proof: String::new(),
            link_proof: String::new(),
        });
        keys.push((active, emergency, link));
    }
    let descriptor = profile.descriptor_digest(g)?;
    for (m, (active, emergency, link)) in profile.validators.iter_mut().zip(&keys) {
        for (slot, key, proof) in [
            (0, active, &mut m.vote_proof),
            (2, emergency, &mut m.emergency_proof),
            (3, link, &mut m.link_proof),
        ] {
            let msg =
                ValidatorGenesis::registration_message(&g.chain_id, &descriptor, &m.binding, slot)?;
            *proof = bytes_to_hex(&sign(
                key.scheme,
                &key.private_key,
                REGISTRATION_CONTEXT,
                &msg,
            )?);
        }
    }
    g.validator_profile = Some(profile);
    g.validate()?;
    Ok((gov, account_gov_key, keys))
}
