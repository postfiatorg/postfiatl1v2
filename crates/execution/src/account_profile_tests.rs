// Reuse the operation builders, ledger setup and business assertions of the existing suite.
// The runner selects the profile once per process. Committee fixture keys remain independent.
thread_local! {
    static HISTORICAL_FIXTURE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
/// An archived proof or a test for a historical scheme policy pins its original genesis.
#[must_use]
pub(crate) struct HistoricalFixtureScope(bool);

impl Drop for HistoricalFixtureScope {
    fn drop(&mut self) {
        HISTORICAL_FIXTURE.set(self.0);
    }
}

pub(crate) fn pin_historical_fixture() -> HistoricalFixtureScope {
    HistoricalFixtureScope(HISTORICAL_FIXTURE.replace(true))
}
pub(crate) fn root_fixture_enabled() -> bool {
    cfg!(feature = "new-devnet-accounts")
        && !HISTORICAL_FIXTURE.get()
        && std::env::var_os("PFT_TEST_ROOT_ACCOUNTS").is_some()
}

pub(crate) fn fixture_genesis(chain: impl Into<String>) -> Genesis {
    fixture_profile(Genesis::new(chain))
}

pub(crate) fn fixture_profile(mut genesis: Genesis) -> Genesis {
    if root_fixture_enabled() {
        genesis.root_account_hash = Some(postfiat_types::root_accounts::ChainHash::Sha3_384);
        #[cfg(feature = "new-devnet-accounts")]
        install_fixture_governance(&mut genesis);
    }
    genesis
}

#[cfg(feature = "new-devnet-accounts")]
pub(crate) fn fixture_vote_key(
    index: usize,
) -> postfiat_crypto_provider::signature::SignatureKeyPair {
    let mut seed = [0u8; 32];
    seed[0] = 0xa0u8.wrapping_add(index as u8);
    postfiat_crypto_provider::signature::keygen_from_seed(
        postfiat_types::validator_profile::ACTIVE,
        &seed,
    )
    .unwrap()
}

#[cfg(feature = "new-devnet-accounts")]
fn install_fixture_governance(genesis: &mut Genesis) {
    use postfiat_crypto_provider::signature;
    use postfiat_types::root_accounts::{GovernanceMember, GovernanceRoster};
    use postfiat_types::validator_profile::{
        ProfileGovernanceKey, ValidatorBinding, ValidatorGenesis, ValidatorRegistration, ACTIVE,
        EMERGENCY, REGISTRATION_CONTEXT,
    };
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};

    static ROSTER: OnceLock<GovernanceRoster> = OnceLock::new();
    genesis.account_governance = Some(
        ROSTER
            .get_or_init(|| {
                let key = signature::root_key_from_seeds(&[193; 96]);
                GovernanceRoster {
                    members: vec![GovernanceMember {
                        id: "fixture-governor".into(),
                        public_key_hex: bytes_to_hex(&key.public_key),
                    }],
                    threshold: 1,
                }
            })
            .clone(),
    );
    genesis.consensus_v2_activation_height = Some(1);
    genesis.compact_vote_activation_height = Some(1);
    if genesis.validator_profile.is_some() {
        return;
    }
    let cache_key = genesis.to_json().expect("fixture genesis JSON");
    static PROFILES: OnceLock<Mutex<HashMap<String, ValidatorGenesis>>> = OnceLock::new();
    let cache = PROFILES.get_or_init(Default::default);
    if let Some(cached) = cache.lock().unwrap().get(&cache_key).cloned() {
        genesis.validator_profile = Some(cached);
        return;
    }
    let gov = signature::root_key_from_seeds(&[194; 96]);
    let mut profile = ValidatorGenesis {
        nonce_hex: bytes_to_hex(&gov.public_key[..32]),
        validators: vec![],
        governance: vec![ProfileGovernanceKey {
            member_id: "fixture-council-0".into(),
            public_key: bytes_to_hex(&gov.public_key),
        }],
        governance_threshold: 1,
    };
    let mut keys = vec![];
    let mut ids = (0..genesis.validator_count)
        .map(|i| format!("validator-{i}"))
        .collect::<Vec<_>>();
    ids.sort();
    for (i, id) in ids.into_iter().enumerate() {
        let active = fixture_vote_key(i);
        let mut emergency_seed = [0u8; 96];
        emergency_seed[0] = 0xb0u8.wrapping_add(i as u8);
        // At index 16 the emergency seed would equal member 0's link seed.
        // Keep existing small rosters byte-identical.
        emergency_seed[1] = (i / 16) as u8;
        let emergency = signature::root_key_from_seeds(&emergency_seed);
        let mut link_seed = [0u8; 96];
        link_seed[0] = 0xc0u8.wrapping_add(i as u8);
        let link = signature::root_key_from_seeds(&link_seed);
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
    let descriptor = profile.descriptor_digest(genesis).unwrap();
    for (m, (active, emergency, link)) in profile.validators.iter_mut().zip(&keys) {
        for (slot, scheme, key, proof) in [
            (0, ACTIVE, active, &mut m.vote_proof),
            (2, EMERGENCY, emergency, &mut m.emergency_proof),
            (3, EMERGENCY, link, &mut m.link_proof),
        ] {
            let msg = ValidatorGenesis::registration_message(
                &genesis.chain_id,
                &descriptor,
                &m.binding,
                slot,
            )
            .unwrap();
            *proof = bytes_to_hex(
                &signature::sign(scheme, &key.private_key, REGISTRATION_CONTEXT, &msg).unwrap(),
            );
        }
    }
    cache.lock().unwrap().insert(cache_key, profile.clone());
    genesis.validator_profile = Some(profile);
}

pub(crate) fn fixture_algorithm() -> &'static str {
    if root_fixture_enabled() {
        postfiat_types::root_accounts::EVERYDAY.algorithm_id()
    } else {
        ML_DSA_65_ALGORITHM
    }
}

#[cfg(feature = "new-devnet-accounts")]
mod appointed_fixture {
    use postfiat_crypto_provider::{
        bytes_to_hex, hash_bytes,
        signature::{keygen_from_seed, root_key_from_seeds, SignatureKeyPair},
    };
    use postfiat_types::root_accounts::{ChainHash, RootAddress, EVERYDAY};
    use std::{cell::RefCell, collections::HashMap, rc::Rc};

    pub(super) struct Actor {
        pub(super) address: String,
        pub(super) root_public: String,
        pub(super) root_seeds: [u8; 96],
        pub(super) everyday: SignatureKeyPair,
    }
    thread_local! {
        static ACTORS: RefCell<HashMap<Vec<u8>, Rc<Actor>>> = RefCell::new(HashMap::new());
    }

    pub(super) fn actor(label: &[u8]) -> Rc<Actor> {
        ACTORS.with_borrow_mut(|actors| {
            actors
                .entry(label.to_vec())
                .or_insert_with(|| {
                    // Deterministic identities for the account fixture suite.
                    let mut seeds = [0; 96];
                    seeds[..48].copy_from_slice(&hash_bytes("fixture.root", label));
                    let public = root_key_from_seeds(&seeds).public_key;
                    let day_seed = hash_bytes("fixture.everyday", label);
                    Rc::new(Actor {
                        address: RootAddress::derive(
                            ChainHash::Sha3_384,
                            public.as_slice().try_into().unwrap(),
                        )
                        .to_string(),
                        root_public: bytes_to_hex(&public),
                        root_seeds: seeds,
                        everyday: keygen_from_seed(EVERYDAY, day_seed[..32].try_into().unwrap())
                            .unwrap(),
                    })
                })
                .clone()
        })
    }
    pub(super) fn by_address(address: &str) -> Option<Rc<Actor>> {
        ACTORS.with_borrow(|actors| actors.values().find(|a| a.address == address).cloned())
    }
}

pub(crate) fn initialize_appointment_index(ledger: &mut LedgerState) {
    for account in &mut ledger.accounts {
        if let (Some(auth), Some(key)) = (&mut account.root_authority, &account.public_key_hex) {
            if auth.epoch == 1 && auth.epochs.is_empty() {
                auth.epochs
                    .push(postfiat_types::root_accounts::EverydayEpoch {
                        rotated_root: None,
                        epoch: 1,
                        everyday_scheme: auth.everyday_scheme.clone(),
                        public_key_hex: key.clone(),
                        guard: false,
                        active_from_height: 0,
                        superseded_at_height: None,
                    });
            }
        }
    }
    ledger.everyday_key_owners = Some(
        ledger
            .accounts
            .iter()
            .filter_map(|a| {
                let key = hex_to_bytes(a.public_key_hex.as_ref()?).ok()?;
                let binding = postfiat_types::root_accounts::KeyAppointment {
                    owner: a.address.clone(),
                    epoch: a.root_authority.as_ref()?.epoch,
                };
                Some((
                    postfiat_types::root_accounts::everyday_key_fingerprint(&key),
                    binding,
                ))
            })
            .collect(),
    );
}

pub(crate) fn fixture_public(key: &MlDsa65KeyPair) -> String {
    #[cfg(feature = "new-devnet-accounts")]
    if root_fixture_enabled() {
        return bytes_to_hex(
            &appointed_fixture::actor(&key.public_key)
                .everyday
                .public_key,
        );
    }
    bytes_to_hex(&key.public_key)
}

pub(crate) fn fixture_destination(legacy: &str) -> String {
    #[cfg(feature = "new-devnet-accounts")]
    if root_fixture_enabled() {
        return appointed_fixture::actor(legacy.as_bytes()).address.clone();
    }
    legacy.to_owned()
}

pub(crate) fn fixture_address(key: &[u8]) -> String {
    #[cfg(feature = "new-devnet-accounts")]
    if root_fixture_enabled() {
        return appointed_fixture::actor(key).address.clone();
    }
    address_from_public_key(key)
}

pub(crate) fn fixture_account(
    address: impl Into<String>,
    balance: u64,
    key: Option<String>,
) -> Account {
    let address = address.into();
    #[cfg(feature = "new-devnet-accounts")]
    if root_fixture_enabled() {
        if let Some(actor) = appointed_fixture::by_address(&address) {
            let mut account = Account::new(
                address,
                balance,
                Some(bytes_to_hex(&actor.everyday.public_key)),
            );
            account.root_authority = Some(postfiat_types::RootAuthority {
                root_sequence: None,
                spending: Default::default(),
                epochs: Vec::new(),
                free_edit: false,
                protection_fees: 0,
                root_public_key_hex: actor.root_public.clone(),
                everyday_scheme: fixture_algorithm().into(),
                epoch: 1,
            });
            return account;
        }
    }
    Account::new(address, balance, key)
}

pub(crate) fn fixture_sign(key: &MlDsa65KeyPair, bytes: &[u8]) -> Result<Vec<u8>, String> {
    #[cfg(feature = "new-devnet-accounts")]
    if root_fixture_enabled() {
        use postfiat_types::root_accounts::{everyday_context, EVERYDAY};
        let actor = appointed_fixture::actor(&key.public_key);
        return postfiat_crypto_provider::signature::sign(
            EVERYDAY,
            &actor.everyday.private_key,
            &everyday_context(1),
            bytes,
        )
        .map_err(|e| e.to_string());
    }
    ml_dsa_65_sign(&key.private_key, bytes).map_err(|e| e.to_string())
}

pub(crate) fn fixture_context_sign(
    key: &MlDsa65KeyPair,
    context: &[u8],
    bytes: &[u8],
    account_epoch: bool,
) -> Vec<u8> {
    #[cfg(feature = "new-devnet-accounts")]
    if root_fixture_enabled() {
        use postfiat_types::root_accounts::{everyday_lane_context, EVERYDAY};
        let ctx = if account_epoch {
            everyday_lane_context(context, 1)
        } else {
            context.to_owned()
        };
        return postfiat_crypto_provider::signature::sign(
            EVERYDAY,
            &appointed_fixture::actor(&key.public_key)
                .everyday
                .private_key,
            &ctx,
            bytes,
        )
        .unwrap();
    }
    let _ = account_epoch;
    postfiat_crypto_provider::ml_dsa_65_sign_with_context(&key.private_key, bytes, context).unwrap()
}

// Record the actual receipt after production execution, including business rejections.
// Only signed ordinary fixtures on a root-profile genesis count towards coverage.
macro_rules! profile_entry {
    ($name:ident, $tx:ty, $kind:expr $(, $arg:ident: $ty:ty)*) => {
        pub(crate) fn $name(genesis: &Genesis, ledger: &mut LedgerState, tx: &$tx, $($arg: $ty),*) -> Receipt {
            let receipt = crate::$name(genesis, ledger, tx, $($arg),*);
            if root_fixture_enabled() && genesis.root_account_hash.is_some()
                && tx.unsigned.signature_algorithm_id == postfiat_types::root_accounts::EVERYDAY.algorithm_id()
            {
                eprintln!("PROFILE_RECEIPT\t{}\t{}\t{}\t{}", $kind(tx), receipt.accepted, receipt.code, receipt.message);
            }
            receipt
        }
    };
}
macro_rules! single_signer_entry {
    ($name:ident, $tx:ty $(, $arg:ident: $ty:ty)*) => {
        profile_entry!($name, $tx, |tx: &$tx| tx.unsigned.transaction_kind.clone() $(, $arg: $ty)*);
    };
}
single_signer_entry!(execute_transfer, SignedTransfer);
single_signer_entry!(execute_transfer_with_compatibility, SignedTransfer, height: u64, rules: AssetExecutionCompatibility);
single_signer_entry!(execute_payment_v2, SignedPaymentV2);
single_signer_entry!(execute_payment_v2_with_compatibility, SignedPaymentV2, height: u64, rules: AssetExecutionCompatibility);
macro_rules! asset_fixture_entry {
    ($name:ident, $height:ident: u64 $(, $arg:ident: $ty:ty)*; $rules:expr) => {
        pub(crate) fn $name(genesis: &Genesis, ledger: &mut LedgerState, tx: &SignedAssetTransaction, $height: u64, $($arg: $ty),*) -> Receipt {
            let execute = |g: &Genesis, l: &mut LedgerState, t: &SignedAssetTransaction| crate::$name(g, l, t, $height, $($arg),*);
            #[cfg(feature = "new-devnet-accounts")]
            let before = (std::env::var_os("PFT_TEST_REPLAY_ACCOUNT_FIXTURES").is_some() &&
                genesis.root_account_hash.is_none()).then(|| ledger.clone());
            #[cfg(feature = "new-devnet-accounts")]
            let role_snapshot = (genesis.root_account_hash.is_some() && role_probes_enabled()).then(|| ledger.clone());
            let receipt = execute(genesis, ledger, tx);
            #[cfg(feature = "new-devnet-accounts")]
            if receipt.accepted {
                if let Some(state) = role_snapshot {
                    probe_guarded_asset(genesis, &state, tx, $height, $rules, &execute);
                }
                if let Some(state) = before { probe_asset_fixture(genesis, &state, tx, $height, $rules, execute); }
            }
            if root_fixture_enabled() && genesis.root_account_hash.is_some() && tx.algorithm_id == postfiat_types::root_accounts::EVERYDAY.algorithm_id() {
                eprintln!("PROFILE_RECEIPT\t{}\t{}\t{}\t{}", tx.unsigned.transaction_kind, receipt.accepted, receipt.code, receipt.message);
            }
            receipt
        }
    };
}
asset_fixture_entry!(execute_asset_transaction, height: u64; AssetExecutionCompatibility::strict());
asset_fixture_entry!(execute_asset_transaction_with_compatibility, height: u64, rules: AssetExecutionCompatibility; rules);
asset_fixture_entry!(execute_asset_transaction_with_unverified_pftl_uniswap_fixture, height: u64; AssetExecutionCompatibility::strict().with_unverified_pftl_uniswap_bridge_fixture());
// Exercise the same signed fixture through ordinary and root-authorized execution.
macro_rules! object_fixture_entry {
    ($name:ident, $tx:ty, $fee:ident, $claim:ident, $txid:ident; $height:expr; $($arg:ident: $ty:ty),*) => {
        pub(crate) fn $name(genesis: &Genesis, ledger: &mut LedgerState, tx: &$tx, $($arg: $ty),*) -> Receipt {
            #[cfg(feature = "new-devnet-accounts")]
            let before = (role_probes_enabled() && root_fixture_enabled() && genesis.root_account_hash.is_some())
                .then(|| ledger.clone());
            let result = crate::$name(genesis, ledger, tx, $($arg),*);
            if result.accepted && root_fixture_enabled() && genesis.root_account_hash.is_some() {
                eprintln!("PROFILE_RECEIPT\t{}\ttrue\t{}\t{}", tx.unsigned.transaction_kind, result.code, result.message);
                #[cfg(feature = "new-devnet-accounts")]
                if let Some(mut state) = before {
                    use postfiat_types::root_accounts::{EVERYDAY, ROOT};
                    use postfiat_crypto_provider::signature;
                    let kind = &tx.unsigned.transaction_kind;
                    let Some(actor) = appointed_fixture::by_address(&tx.unsigned.source) else { return result; };
                    if tx.algorithm_id != EVERYDAY.algorithm_id() || !first_object_probe(kind) { return result; }
                    initialize_appointment_index(&mut state);
                    let auth = state.account_mut(&actor.address).unwrap().root_authority.as_mut().unwrap();
                    let mut other = tx.clone();
                    let body = tx.unsigned.signing_bytes();
                    let context = postfiat_types::root_accounts::everyday_context(auth.epoch);
                    let second = signature::sign(EVERYDAY, &actor.everyday.private_key, &context, &body).unwrap();
                    signature::verify(EVERYDAY, &actor.everyday.public_key, &context, &body, &second).unwrap();
                    other.signature_hex = bytes_to_hex(&second);
                    assert_ne!(other.signature_hex, tx.signature_hex);
                    assert_eq!(crate::$txid(&other), crate::$txid(tx));
                    auth.epochs.last_mut().unwrap().guard = true;
                    auth.spending.limit = Some(0);
                    let mut dual = tx.clone();
                    dual.unsigned.sequence = auth.root_sequence() + 1;
                    dual.algorithm_id = ROOT.algorithm_id().into();
                    dual.unsigned.signature_algorithm_id = dual.algorithm_id.clone();
                    dual.public_key_hex = actor.root_public.clone();
                    dual.signature_hex = "00".repeat(ROOT.signature_len());
                    let epoch = auth.epoch;
                    dual.unsigned.everyday_intent = None;
                    dual.unsigned.root_business = Some(postfiat_types::RootBusinessAuthorization {
                        epoch, everyday_approval: Some("00".repeat(EVERYDAY.signature_len())),
                    });
                    for _ in 0..3 {
                        dual.unsigned.fee = dual.unsigned.fee.max(object_fixture_entry!(@fee $fee, &state, &dual, $height));
                    }
                    // Preserve the business fixture's spendable funds after the larger signed fee.
                    let funding = dual.unsigned.fee - tx.unsigned.fee;
                    let payer = state.account_mut(&actor.address).unwrap();
                    payer.balance = payer.balance.checked_add(funding).unwrap();
                    let bytes = postfiat_types::RootBusinessAuthorization::approval_bytes(dual.unsigned.business_signing_bytes(), epoch);
                    let witness = signature::sign(EVERYDAY, &actor.everyday.private_key,
                        b"postfiat.account.business.approval.v1", &bytes).unwrap();
                    dual.unsigned.root_business.as_mut().unwrap().everyday_approval = Some(bytes_to_hex(&witness));
                    let root = signature::root_key_from_seeds(&actor.root_seeds);
                    dual.signature_hex = bytes_to_hex(&signature::sign(ROOT, &root.private_key, TX_SIGNATURE_CONTEXT,
                        &dual.unsigned.signing_bytes()).unwrap());
                    let height: u64 = $height;
                    let height = height.max(1);
                    let rules = AssetExecutionCompatibility::strict().with_rejected_tx_fee_activation_height(Some(1));
                    let failure = |t: &$tx| Receipt::rejected($txid(t), "insufficient_funds", "unable to settle");
                    let mut fees = state.clone();
                    assert_eq!(crate::$claim(genesis,&mut fees,tx,failure(tx),height,rules).fee_charged,0,"{kind}");
                    assert_eq!(fees,state);
                    let paired = crate::$name(genesis,&mut state.clone(),&dual,$($arg),*);
                    assert_eq!(crate::$claim(genesis,&mut fees,&dual,failure(&dual),height,rules).fee_charged,dual.unsigned.fee,
                        "{kind} execution {}: {}",paired.code,paired.message);
                    let mut day_state = state.clone();
                    let day = crate::$name(genesis,&mut day_state,tx,$($arg),*);
                    assert!(!day.accepted && day_state == state,"{kind}: zero allowance");
                    if let Some(dir) = std::env::var_os("PFT_TEST_AUTHORITY_FIXTURES") {
                        let file = std::fs::File::create(std::path::Path::new(&dir).join(format!("{kind}.json"))).unwrap();
                        serde_json::to_writer(file,&(genesis,&state,height,tx,&dual)).unwrap();
                    }
                    assert!(paired.accepted, "{kind}: {} {}", paired.code, paired.message);
                    eprintln!("PROFILE_ROLE_PAIR\t{kind}\t{}\t{}\t{}",day.code,paired.code,paired.accepted);
                }
            }
            result
        }
    };
    (@fee minimum_offer_transaction_fee_for_ledger, $state:expr, $tx:expr, $height:expr) => {
        minimum_offer_transaction_fee_for_ledger($state,$tx,$height)
    };
    (@fee $fee:ident, $state:expr, $tx:expr, $height:expr) => { $fee($state,$tx) };
}

#[cfg(feature = "new-devnet-accounts")]
fn first_object_probe(kind: &str) -> bool {
    static SEEN: std::sync::OnceLock<std::sync::Mutex<std::collections::BTreeSet<String>>> =
        std::sync::OnceLock::new();
    SEEN.get_or_init(Default::default)
        .lock()
        .unwrap()
        .insert(kind.into())
}

object_fixture_entry!(execute_escrow_transaction, SignedEscrowTransaction, minimum_escrow_transaction_fee_for_ledger, claim_rejected_escrow_transaction_fee, escrow_transaction_tx_id; height; height: u64);
object_fixture_entry!(execute_nft_transaction, SignedNftTransaction, minimum_nft_transaction_fee_for_ledger, claim_rejected_nft_transaction_fee, nft_transaction_tx_id; 1; );
object_fixture_entry!(execute_offer_transaction, SignedOfferTransaction, minimum_offer_transaction_fee_for_ledger, claim_rejected_offer_transaction_fee, offer_transaction_tx_id; height; height: u64);
object_fixture_entry!(execute_offer_transaction_with_compatibility, SignedOfferTransaction, minimum_offer_transaction_fee_for_ledger, claim_rejected_offer_transaction_fee, offer_transaction_tx_id; height; height: u64, rules: AssetExecutionCompatibility);
profile_entry!(execute_atomic_swap_transaction_with_compatibility, SignedAtomicSwapTransaction, |_: &SignedAtomicSwapTransaction| "atomic_swap", height: u64, rules: AssetExecutionCompatibility);

/// Some real-proof fixtures pin the genesis or issuer identity and cannot be rebuilt
/// on another genesis. Run their individual transactions against the corresponding
/// pre-state, translating the payer and keeping all third-party evidence intact.
#[cfg(feature = "new-devnet-accounts")]
fn probe_asset_fixture(
    genesis: &Genesis,
    ledger: &LedgerState,
    tx: &SignedAssetTransaction,
    height: u64,
    compatibility: AssetExecutionCompatibility,
    execute: impl Fn(&Genesis, &mut LedgerState, &SignedAssetTransaction) -> Receipt,
) {
    use postfiat_types::root_accounts::{everyday_context, ChainHash, EVERYDAY};
    use serde_json::Value;
    fn rename(value: &mut Value, old: &str, new: &str) {
        match value {
            Value::String(text) if text == old => *text = new.to_owned(),
            Value::Array(items) => items.iter_mut().for_each(|v| rename(v, old, new)),
            Value::Object(object) => {
                if let Some(v) = object.remove(old) {
                    assert!(object.insert(new.to_owned(), v).is_none());
                }
                object.values_mut().for_each(|v| rename(v, old, new));
            }
            _ => (),
        }
    }
    let mut genesis = genesis.clone();
    genesis.root_account_hash = Some(ChainHash::Sha3_384);
    install_fixture_governance(&mut genesis);
    let old = &tx.unsigned.source;
    let Ok(pk) = hex_to_bytes(&tx.public_key_hex) else {
        return;
    };
    if ledger.account(old).is_none() {
        return;
    }
    let actor = appointed_fixture::actor(&pk);
    let mut replacements = std::collections::BTreeMap::from([(old.clone(), actor.address.clone())]);
    for asset in &ledger.asset_definitions {
        if asset.issuer == *old && asset.source_series_id.is_empty() {
            let id = postfiat_types::issued_asset_id(
                &genesis.chain_id,
                &actor.address,
                &asset.code,
                asset.version,
            )
            .unwrap();
            replacements.insert(asset.asset_id.clone(), id);
        }
    }
    for line in &ledger.trustlines {
        let resolve = |v: &String| replacements.get(v).unwrap_or(v).clone();
        if let Ok(id) = postfiat_types::trustline_id(
            &resolve(&line.account),
            &resolve(&line.issuer),
            &resolve(&line.asset_id),
        ) {
            replacements.insert(line.trustline_id.clone(), id);
        }
    }
    for bucket in &ledger.vault_bridge_bucket_states {
        if let Some(asset) = replacements.get(&bucket.asset_id) {
            let next = postfiat_types::vault_bridge_bucket_id(
                asset,
                &bucket.source_domain,
                &bucket.policy_hash,
            )
            .unwrap();
            replacements.insert(bucket.bucket_id.clone(), next);
        }
    }
    let mut state = serde_json::to_value(ledger).unwrap();
    let mut fields = serde_json::to_value(&tx.unsigned).unwrap();
    for (from, to) in replacements {
        if from != to {
            rename(&mut state, &from, &to);
            rename(&mut fields, &from, &to);
        }
    }
    let mut trial: LedgerState = serde_json::from_value(state).unwrap();
    // Carry the fixture committee membership to the selected genesis.
    let fixture_hash = FastSwapOpaqueHashV1(
        hex_to_bytes(&genesis_hash(&genesis))
            .unwrap()
            .try_into()
            .unwrap(),
    );
    let mut committee_roots = std::collections::BTreeMap::new();
    for committee in &mut trial.fastswap_committees {
        let prior = committee.domain.committee_root;
        committee.domain.chain.genesis_hash = fixture_hash;
        committee.domain.fastswap_schema_version = 2;
        for member in &mut committee.validators {
            let seed = postfiat_crypto_provider::hash_bytes(
                "fixture.ethereum.checkpoint.validator",
                &member.public_key,
            );
            member.public_key = postfiat_crypto_provider::signature::keygen_from_seed(
                postfiat_types::validator_profile::ACTIVE,
                seed[..32].try_into().unwrap(),
            )
            .unwrap()
            .public_key;
        }
        committee.domain.committee_root = committee.computed_root().unwrap();
        committee_roots.insert(prior, committee.domain.committee_root);
    }
    for route in &mut trial.pftl_uniswap_routes {
        if let Some(policy) = &mut route.ethereum_verification_policy {
            if let Some(root) = committee_roots.get(&policy.committee_root) {
                policy.committee_root = *root;
            }
        }
        if let Some(v2) = &mut route.v2 {
            let policy = &mut v2.primary_market_policy;
            let hash = policy.computed_hash();
            rename(&mut fields, &policy.policy_hash, &hash);
            policy.policy_hash = hash;
        }
    }
    if !trial.pftl_uniswap_receipts.is_empty() {
        let route_hashes: std::collections::BTreeMap<String, String> = trial
            .pftl_uniswap_routes
            .iter()
            .map(|route| {
                (
                    route.route_id.clone(),
                    postfiat_types::pftl_uniswap_route_state_hash(route),
                )
            })
            .collect();
        let mut last_for_route: std::collections::BTreeMap<String, (u64, usize)> =
            std::collections::BTreeMap::new();
        for (index, receipt) in trial.pftl_uniswap_receipts.iter().enumerate() {
            last_for_route
                .entry(receipt.route_id.clone())
                .and_modify(|best| {
                    if (receipt.block_height, index) >= *best {
                        *best = (receipt.block_height, index);
                    }
                })
                .or_insert((receipt.block_height, index));
        }
        let mut receipts: Vec<postfiat_types::PftlUniswapConsensusReceipt> =
            trial.pftl_uniswap_receipts.iter().cloned().collect();
        for (index, receipt) in receipts.iter_mut().enumerate() {
            if last_for_route
                .get(&receipt.route_id)
                .is_some_and(|(_, last_index)| *last_index == index)
            {
                if let Some(hash) = route_hashes.get(&receipt.route_id) {
                    receipt.state_after_hash = hash.clone();
                }
            }
            receipt.receipt_hash =
                postfiat_types::pftl_uniswap_consensus_receipt_computed_hash(receipt);
        }
        trial.pftl_uniswap_receipts =
            serde_json::from_value(serde_json::to_value(receipts).unwrap()).unwrap();
        let _ = trial.rebuild_pftl_receipt_index();
    }
    let account = trial.account_mut(&actor.address).unwrap();
    account.public_key_hex = Some(bytes_to_hex(&actor.everyday.public_key));
    account.root_authority = Some(postfiat_types::RootAuthority {
        root_sequence: None,
        spending: Default::default(),
        epochs: Vec::new(),
        free_edit: false,
        protection_fees: 0,
        root_public_key_hex: actor.root_public.clone(),
        everyday_scheme: EVERYDAY.algorithm_id().into(),
        epoch: 1,
    });
    let mut unsigned: UnsignedAssetTransaction = serde_json::from_value(fields).unwrap();
    unsigned.genesis_hash = genesis_hash(&genesis);
    unsigned.signature_algorithm_id = EVERYDAY.algorithm_id().into();
    if let AssetTransactionOperation::PftlUniswapRouteInitV2(op) = &mut unsigned.operation {
        if let Some(root) = committee_roots.get(&op.ethereum_verification_policy.committee_root) {
            op.ethereum_verification_policy.committee_root = *root;
        }
    }
    let event = match &mut unsigned.operation {
        AssetTransactionOperation::PftlUniswapDestinationConsume(op) => {
            op.external_event_proof.as_mut()
        }
        AssetTransactionOperation::PftlUniswapRefundSource(op) => op.external_event_proof.as_mut(),
        AssetTransactionOperation::PftlUniswapReturnImport(op) => op.external_event_proof.as_mut(),
        _ => None,
    };
    if let Some(proof) = event {
        let mut checkpoint = proof.checkpoint_certificate.checkpoint.clone();
        if let Some(updated_root) = committee_roots.get(&checkpoint.committee_root) {
            checkpoint.committee_root = *updated_root;
        }
        let Some(committee) = trial.fastswap_committees.iter().find(|committee| {
            committee.domain.committee_root == checkpoint.committee_root
                && committee.domain.committee_epoch == checkpoint.authority_epoch
        }) else {
            return;
        };
        // Only the four deterministic keys of the local Ethereum receipt fixture
        // can attest its unchanged receipts root on this new fixture chain.
        let keys: Vec<_> = (0_u8..4)
            .map(|i| {
                let legacy = ml_dsa_65_keygen_from_seed(&[0x91 + i; 32]);
                let seed = postfiat_crypto_provider::hash_bytes(
                    "fixture.ethereum.checkpoint.validator",
                    &legacy.public_key,
                );
                postfiat_crypto_provider::signature::keygen_from_seed(
                    postfiat_types::validator_profile::ACTIVE,
                    seed[..32].try_into().unwrap(),
                )
                .unwrap()
            })
            .collect();
        if committee.validators.len() != keys.len()
            || !committee
                .validators
                .iter()
                .zip(&keys)
                .all(|(v, k)| v.public_key == k.public_key)
        {
            return;
        }
        checkpoint.pftl_domain = committee.domain.chain.clone();
        let votes = keys
            .iter()
            .enumerate()
            .take(usize::from(committee.domain.quorum))
            .map(|(index, key)| {
                let mut vote = EthereumCheckpointVoteV1 {
                    validator_id: committee.validators[index].validator_id.clone(),
                    signature: Vec::new(),
                };
                let signing_bytes = vote
                    .signing_bytes(&checkpoint)
                    .expect("checkpoint vote bytes");
                vote.signature = postfiat_crypto_provider::signature::sign(
                    postfiat_types::validator_profile::ACTIVE,
                    &key.private_key,
                    ETHEREUM_CHECKPOINT_VOTE_CONTEXT_V1,
                    &signing_bytes,
                )
                .expect("checkpoint vote signature");
                vote
            })
            .collect();
        proof.checkpoint_certificate = EthereumCheckpointCertificateV1 { checkpoint, votes };
    }
    let mut signed = SignedAssetTransaction {
        unsigned,
        algorithm_id: EVERYDAY.algorithm_id().into(),
        public_key_hex: bytes_to_hex(&actor.everyday.public_key),
        signature_hex: "00".repeat(EVERYDAY.signature_len()),
    };
    for _ in 0..3 {
        signed.unsigned.fee = signed
            .unsigned
            .fee
            .max(minimum_asset_transaction_fee_for_ledger(&trial, &signed));
    }
    signed.signature_hex = bytes_to_hex(
        &postfiat_crypto_provider::signature::sign(
            EVERYDAY,
            &actor.everyday.private_key,
            &everyday_context(1),
            &signed.unsigned.signing_bytes(),
        )
        .unwrap(),
    );
    let role_snapshot = role_probes_enabled().then(|| trial.clone());
    let result = execute(&genesis, &mut trial, &signed);
    if result.accepted {
        if let Some(state) = role_snapshot {
            probe_guarded_asset(&genesis, &state, &signed, height, compatibility, &execute);
        }
    }
    eprintln!(
        "PROFILE_PROBE\t{}\t{}\t{}\t{}",
        signed.unsigned.transaction_kind, result.accepted, result.code, result.message
    );
}

#[cfg(feature = "new-devnet-accounts")]
fn role_probes_enabled() -> bool {
    std::env::var_os("PFT_TEST_GUARDED_ASSET_ROLES").is_some()
}

/// Reuse each successful operation's actual pre-state and business inputs for the two signer devices.
#[cfg(feature = "new-devnet-accounts")]
fn probe_guarded_asset(
    genesis: &Genesis,
    ledger: &LedgerState,
    tx: &SignedAssetTransaction,
    height: u64,
    compatibility: AssetExecutionCompatibility,
    execute: &dyn Fn(&Genesis, &mut LedgerState, &SignedAssetTransaction) -> Receipt,
) {
    use postfiat_crypto_provider::signature::{self, root_key_from_seeds};
    use postfiat_types::root_accounts::{EVERYDAY, ROOT};
    use std::sync::{Mutex, OnceLock};
    static ATTEMPTED: OnceLock<Mutex<std::collections::BTreeSet<String>>> = OnceLock::new();
    if tx.algorithm_id != EVERYDAY.algorithm_id() || tx.unsigned.uses_root_authority() {
        return;
    }
    let Some(actor) = appointed_fixture::by_address(&tx.unsigned.source) else {
        return;
    };
    // Use the execution fixture with the checkpoint and inclusion witness when a
    // transition depends on Ethereum finality. A local-only simulation cannot
    // satisfy the admission test.
    match &tx.unsigned.operation {
        AssetTransactionOperation::PftlUniswapDestinationConsume(op)
            if op.external_event_proof.is_none() =>
        {
            return
        }
        AssetTransactionOperation::PftlUniswapRefundSource(op)
            if op.external_event_proof.is_none() =>
        {
            return
        }
        AssetTransactionOperation::PftlUniswapReturnImport(op)
            if op.external_event_proof.is_none() =>
        {
            return
        }
        _ => {}
    }
    let mut state = ledger.clone();
    initialize_appointment_index(&mut state);
    let Some(auth) = state
        .account_mut(&actor.address)
        .and_then(|a| a.root_authority.as_mut())
    else {
        return;
    };
    let Some(row) = auth.epochs.last_mut() else {
        return;
    };
    row.guard = true;
    auth.spending.limit = Some(0);
    let epoch = auth.epoch;
    let sequence = auth.root_sequence().checked_add(1).unwrap();
    let kind = &tx.unsigned.transaction_kind;
    let expiry = if let AssetTransactionOperation::PftlUniswapOrderRelease(release) =
        &tx.unsigned.operation
    {
        let route = state
            .pftl_uniswap_routes
            .iter()
            .find(|r| r.route_id == release.route_id)
            .and_then(|r| r.v2.as_ref())
            .unwrap();
        route
            .active_reservations
            .get(&release.reservation_id)
            .map(|r| r.expires_at_height)
            .or_else(|| {
                route
                    .export_entitlements
                    .get(&release.reservation_id)
                    .map(|r| r.expires_at_height)
            })
    } else {
        None
    };
    let label = if expiry.is_some_and(|e| height > e) {
        format!("{kind}.expired")
    } else if matches!(&tx.unsigned.operation, AssetTransactionOperation::VaultBridgeDepositClaim(op) if op.claimer != op.recipient && !crate::everyday_asset_needs_root(&state, &tx.unsigned.operation, height))
    {
        format!("{kind}.relay")
    } else {
        kind.clone()
    };
    if !ATTEMPTED
        .get_or_init(Default::default)
        .lock()
        .unwrap()
        .insert(label.clone())
    {
        return;
    }
    if let Some(next) = expiry
        .filter(|e| height <= *e)
        .and_then(|e| e.checked_add(1))
    {
        probe_guarded_asset(genesis, ledger, tx, next, compatibility, &|g, s, t| {
            crate::execute_asset_transaction_with_compatibility(g, s, t, next, compatibility)
        });
    }
    let mut other = tx.clone();
    let context = postfiat_types::root_accounts::everyday_context(epoch);
    let body = tx.unsigned.signing_bytes();
    let second = signature::sign(EVERYDAY, &actor.everyday.private_key, &context, &body).unwrap();
    signature::verify(
        EVERYDAY,
        &actor.everyday.public_key,
        &context,
        &body,
        &second,
    )
    .unwrap();
    other.signature_hex = bytes_to_hex(&second);
    assert_ne!(other.signature_hex, tx.signature_hex);
    assert_eq!(asset_transaction_tx_id(&other), asset_transaction_tx_id(tx));
    let mut repriced;
    let tx = if kind == "issued_payment_v2" {
        repriced = tx.clone();
        let rules = compatibility.with_asset_gate_v1_activation_height(Some(1));
        for _ in 0..3 {
            repriced.unsigned.fee = repriced.unsigned.fee.max(
                minimum_asset_transaction_fee_for_ledger_with_compatibility(
                    &state, &repriced, height, rules,
                ),
            );
        }
        repriced.signature_hex = bytes_to_hex(
            &signature::sign(
                EVERYDAY,
                &actor.everyday.private_key,
                &postfiat_types::root_accounts::everyday_context(epoch),
                &repriced.unsigned.signing_bytes(),
            )
            .unwrap(),
        );
        &repriced
    } else {
        tx
    };
    let mut day_state = state.clone();
    let day = execute(genesis, &mut day_state, tx);
    assert!(
        !day.accepted && day_state == state,
        "{kind}: everyday zero-limit refusal"
    );
    // A fixed beneficiary may collect with the everyday key when the signed fee fits.
    if !crate::everyday_asset_needs_root(&state, &tx.unsigned.operation, height)
        && !matches!(
            tx.unsigned.operation,
            AssetTransactionOperation::FundProtection(_)
        )
    {
        let mut allowed = state.clone();
        allowed
            .account_mut(&actor.address)
            .unwrap()
            .root_authority
            .as_mut()
            .unwrap()
            .spending
            .limit = Some(u64::MAX);
        let before = allowed.clone();
        let receipt = execute(genesis, &mut allowed, tx);
        assert!(receipt.accepted, "{kind}: {}", receipt.message);
        let used = allowed
            .account(&actor.address)
            .unwrap()
            .root_authority
            .as_ref()
            .unwrap()
            .spending
            .used;
        let expected = before
            .account(&actor.address)
            .unwrap()
            .root_authority
            .as_ref()
            .unwrap()
            .spending
            .after_debit(
                height.max(1),
                genesis
                    .account_window_blocks
                    .map_or(100, |width| width.get()),
                u128::from(tx.unsigned.fee),
            )
            .unwrap();
        assert_eq!(used, expected.used, "{kind}");
        let mut fees = before;
        let reason = Receipt::rejected(
            asset_transaction_tx_id(tx),
            "insufficient_funds",
            "unable to settle",
        );
        let claim = crate::claim_rejected_asset_transaction_fee(
            genesis,
            &mut fees,
            tx,
            reason,
            height.max(1),
            compatibility.with_rejected_tx_fee_activation_height(Some(1)),
        );
        assert_eq!(claim.fee_charged, tx.unsigned.fee, "{kind}");
        assert_eq!(
            fees.account(&actor.address)
                .unwrap()
                .root_authority
                .as_ref()
                .unwrap()
                .spending
                .used,
            expected.used
        );
    }
    let mut both = tx.clone();
    both.unsigned.sequence = sequence;
    both.algorithm_id = ROOT.algorithm_id().into();
    both.unsigned.signature_algorithm_id = both.algorithm_id.clone();
    both.public_key_hex = actor.root_public.clone();
    both.signature_hex = "00".repeat(ROOT.signature_len());
    both.unsigned.everyday_intent = None;
    both.unsigned.root_business = Some(postfiat_types::RootBusinessAuthorization {
        epoch,
        everyday_approval: Some("00".repeat(EVERYDAY.signature_len())),
    });
    for _ in 0..3 {
        both.unsigned.fee =
            both.unsigned
                .fee
                .max(minimum_asset_transaction_fee_for_ledger_with_compatibility(
                    &state,
                    &both,
                    height,
                    compatibility,
                ));
    }
    if kind == "issued_payment_v2" {
        let rules = compatibility.with_asset_gate_v1_activation_height(Some(1));
        both.unsigned.fee =
            both.unsigned
                .fee
                .max(minimum_asset_transaction_fee_for_ledger_with_compatibility(
                    &state, &both, height, rules,
                ));
    }
    let approval = signature::sign(
        EVERYDAY,
        &actor.everyday.private_key,
        b"postfiat.account.business.approval.v1",
        &both.unsigned.business_approval_bytes(epoch),
    )
    .unwrap();
    both.unsigned
        .root_business
        .as_mut()
        .unwrap()
        .everyday_approval = Some(bytes_to_hex(&approval));
    let root = root_key_from_seeds(&actor.root_seeds);
    both.signature_hex = bytes_to_hex(
        &signature::sign(
            ROOT,
            &root.private_key,
            TX_SIGNATURE_CONTEXT,
            &both.unsigned.signing_bytes(),
        )
        .unwrap(),
    );
    // Independently exercise fee authorization using a fee-eligible business rejection.
    let rules = compatibility.with_rejected_tx_fee_activation_height(Some(1));
    let business_failure = |tx: &SignedAssetTransaction| {
        Receipt::rejected(
            asset_transaction_tx_id(tx),
            "insufficient_funds",
            "business debit exceeds balance",
        )
    };
    let height = height.max(1);
    let mut fees = state.clone();
    let day_fee = crate::claim_rejected_asset_transaction_fee(
        genesis,
        &mut fees,
        tx,
        business_failure(tx),
        height,
        rules,
    );
    assert_eq!(day_fee.fee_charged, 0, "{kind}");
    assert_eq!(fees, state, "{kind}");
    let dual_fee = crate::claim_rejected_asset_transaction_fee(
        genesis,
        &mut fees,
        &both,
        business_failure(&both),
        height,
        rules,
    );
    assert_eq!(
        dual_fee.fee_charged, both.unsigned.fee,
        "{kind}: {}",
        dual_fee.code
    );
    let payer = fees.account(&actor.address).unwrap();
    assert_eq!(
        payer.root_authority.as_ref().unwrap().root_sequence(),
        sequence
    );
    assert_eq!(
        payer.sequence,
        state.account(&actor.address).unwrap().sequence
    );
    assert_eq!(
        payer.balance,
        state.account(&actor.address).unwrap().balance - both.unsigned.fee
    );
    if let Some(directory) = std::env::var_os("PFT_TEST_AUTHORITY_FIXTURES") {
        let path = std::path::Path::new(&directory).join(format!("{label}.json"));
        let file = std::fs::File::create(path).unwrap();
        serde_json::to_writer(file, &(genesis, &state, height, tx, &both)).unwrap();
    }
    let parent = state.clone();
    let result = execute(genesis, &mut state, &both);
    if matches!(
        both.unsigned.operation,
        AssetTransactionOperation::VaultBridgeFastIngressLifecycle(_)
    ) && !result.accepted
    {
        assert_eq!(
            result.code,
            "pfusdc_fast_ingress_lifecycle_public_values_invalid"
        );
        assert_eq!(state, parent);
        let refused = crate::claim_rejected_asset_transaction_fee(
            genesis,
            &mut state,
            tx,
            day.clone(),
            height,
            rules,
        );
        assert_eq!(refused.fee_charged, 0);
        assert_eq!(state, parent);
        let charged = crate::claim_rejected_asset_transaction_fee(
            genesis,
            &mut state,
            &both,
            result.clone(),
            height,
            rules,
        );
        assert_eq!(charged.fee_burned, both.unsigned.fee);
        assert_eq!(state, fees);
    }
    eprintln!(
        "PROFILE_ROLE_PAIR\t{label}\t{}\t{}\t{}",
        day.code, result.code, result.accepted
    );
}

#[test]
fn fast_ingress_lifecycle_requires_a_bonded_mint() {
    let genesis = fixture_genesis("postfiat-local");
    let key = ml_dsa_65_keygen_from_seed(&[71; 32]);
    let sender = fixture_address(&key.public_key);
    let mut ledger = LedgerState::new(vec![fixture_account(
        &sender,
        100_000,
        Some(fixture_public(&key)),
    )]);
    let asset = AssetDefinition::new(&genesis.chain_id, &sender, "pfUSDC", 1, 6).unwrap();
    ledger.nav_assets.push(
        NavTrackedAsset::new(
            &asset.asset_id,
            &sender,
            &sender,
            "fixture-profile",
            "USDC_ATOMS",
            &sender,
        )
        .unwrap(),
    );
    ledger.asset_definitions.push(asset.clone());
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../tests/fixtures/bonded_lifecycle_age_release.json"
    ))
    .unwrap();
    let proof = hex_to_bytes(fixture["groth16_proof_hex"].as_str().unwrap()).unwrap();
    let public_values = hex_to_bytes(fixture["public_values_hex"].as_str().unwrap()).unwrap();
    let vkey = fixture["program_vkey"].as_str().unwrap();
    crate::verify_bounded_sp1_groth16_with_config(
        NAV_PROFILE_VERIFIER_SP1_ARBITRUM_BONDED_V1,
        NAV_PROFILE_VERIFIER_SP1_ARBITRUM_BONDED_V1,
        vkey,
        4096,
        16384,
        &proof,
        &public_values,
    )
    .unwrap();
    let statement =
        postfiat_types::PfUsdcBondedLifecyclePublicValuesV1::from_canonical_bytes(&public_values)
            .unwrap();
    assert_ne!(statement.pftl_genesis_hash, genesis_hash(&genesis));
    let op = AssetTransactionOperation::VaultBridgeFastIngressLifecycle(
        postfiat_types::VaultBridgeFastIngressLifecycleOperation {
            operator: sender.clone(),
            asset_id: asset.asset_id.clone(),
            route_profile_hash: statement.route_profile_hash.clone(),
            source_assertion_id: statement.source_assertion_id.clone(),
            source_proof_kind: NAV_PROFILE_VERIFIER_SP1_ARBITRUM_BONDED_V1.into(),
            source_proof_hash: postfiat_types::pfusdc_ingress_proof_hash_v1(&[1]),
            source_public_values_hash: postfiat_types::pfusdc_ingress_public_values_hash_v1(&[2]),
            source_proof_bytes: vec![1],
            source_public_values: vec![2],
        },
    );
    let tx = signed_asset_transaction_with_minimum_fee(
        &genesis,
        &ledger,
        &key,
        op.transaction_kind(),
        1,
        op,
    );
    let initial = ledger.clone();
    let result = execute_asset_transaction(&genesis, &mut ledger, &tx, 10);
    assert_eq!(
        result.code, "pfusdc_fast_ingress_mint_missing",
        "{result:?}"
    );
    assert_eq!(initial, ledger);
    let evidence = vault_bridge_evidence(10, "33");
    let policy = statement.route_profile_hash;
    let profile = NavProofProfile::new(
        &sender,
        NAV_PROFILE_VERIFIER_SP1_ARBITRUM_FINALITY_V1,
        format!("vault_bridge:{}", evidence.source_domain()),
        100,
        2,
        100,
        0,
        0,
        0,
        0,
        "8a".repeat(32),
        format!("0x{}", "11".repeat(32)),
        NAV_SP1_PROOF_ENCODING_GROTH16,
        4096,
        16384,
    )
    .unwrap()
    .with_vault_bridge_route_policy_hash(&policy)
    .unwrap();
    ledger.nav_assets[0]
        .proof_profile
        .clone_from(&profile.profile_id);
    ledger.nav_proof_profiles.push(profile);
    ledger.vault_bridge_deposits.push(
        VaultBridgeDepositRecord::new(
            &asset.asset_id,
            vault_bridge_deposit_evidence_root(&evidence).unwrap(),
            evidence,
            policy,
            NAV_PROFILE_VERIFIER_SP1_ARBITRUM_BONDED_V1,
            "11".repeat(48),
            "22".repeat(48),
            &sender,
            1,
            100,
        )
        .unwrap(),
    );
    let parent = ledger.clone();
    #[cfg(feature = "new-devnet-accounts")]
    if root_fixture_enabled() && role_probes_enabled() {
        probe_guarded_asset(
            &genesis,
            &parent,
            &tx,
            10,
            AssetExecutionCompatibility::strict(),
            &|g, l, t| crate::execute_asset_transaction(g, l, t, 10),
        );
    }
    let mut foreign = tx.unsigned.operation.clone();
    let AssetTransactionOperation::VaultBridgeFastIngressLifecycle(op) = &mut foreign else {
        unreachable!()
    };
    op.source_proof_hash = postfiat_types::pfusdc_ingress_proof_hash_v1(&proof);
    op.source_public_values_hash =
        postfiat_types::pfusdc_ingress_public_values_hash_v1(&public_values);
    op.source_proof_bytes = proof;
    op.source_public_values = public_values;
    let foreign = signed_asset_transaction_with_minimum_fee(
        &genesis,
        &ledger,
        &key,
        foreign.transaction_kind(),
        1,
        foreign,
    );
    let wrong_chain = execute_asset_transaction(&genesis, &mut ledger, &foreign, 10);
    assert_eq!(
        wrong_chain.code,
        "pfusdc_fast_ingress_lifecycle_public_values_mismatch"
    );
    assert_eq!(ledger, parent);
    #[cfg(feature = "new-devnet-accounts")]
    if root_fixture_enabled() {
        check_seeded_lifecycle(&genesis, &key, &asset, &sender, &parent);
    }
    let reason = execute_asset_transaction(&genesis, &mut ledger, &tx, 10);
    assert_eq!(
        reason.code, "pfusdc_fast_ingress_lifecycle_public_values_invalid",
        "{reason:?}"
    );
    assert_eq!(parent, ledger);
    let rules =
        AssetExecutionCompatibility::strict().with_rejected_tx_fee_activation_height(Some(1));
    let receipt = crate::claim_rejected_asset_transaction_fee(
        &genesis,
        &mut ledger,
        &tx,
        reason.clone(),
        10,
        rules,
    );
    assert_eq!(receipt.fee_burned, tx.unsigned.fee);
    assert_eq!(receipt.fee_charged, tx.unsigned.fee);
    assert_eq!(ledger.vault_bridge_deposits, parent.vault_bridge_deposits);
    let charged = ledger.clone();
    let repeated =
        crate::claim_rejected_asset_transaction_fee(&genesis, &mut ledger, &tx, reason, 10, rules);
    assert_eq!(repeated.fee_charged, 0);
    assert_eq!(ledger, charged);
}

/// Start from an escrowed mint in the selected profile. The lifecycle proof authenticates
/// the age of its assertion; the fixture supplies the earlier deposit and checkpoint.
#[cfg(feature = "new-devnet-accounts")]
fn check_seeded_lifecycle(
    genesis: &Genesis,
    key: &postfiat_crypto_provider::MlDsa65KeyPair,
    asset: &AssetDefinition,
    payer: &str,
    starting: &LedgerState,
) {
    use postfiat_types::{
        EthereumArbitrumFinalityStateV2, FastIngressCampaignStateV1, FastIngressMintRecordV1,
    };
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../tests/fixtures/bonded_guarded_age_release.json"
    ))
    .unwrap();
    let finality: EthereumArbitrumFinalityStateV2 =
        serde_json::from_value(fixture["finality"].clone()).unwrap();
    finality.validate().unwrap();
    let verifier = finality.fast_ingress_verifier.as_ref().unwrap();
    let raw_bytes = hex_to_bytes(fixture["public_values_hex"].as_str().unwrap()).unwrap();
    let mut values =
        postfiat_types::PfUsdcBondedLifecyclePublicValuesV1::from_canonical_bytes(&raw_bytes)
            .unwrap();
    values.pftl_genesis_hash = genesis_hash(genesis);
    values.seal().unwrap();
    let bytes = values.canonical_bytes_without_commitment().unwrap();
    assert_eq!(values.pftl_genesis_hash, genesis_hash(genesis));
    assert_eq!(verifier.asset_id, asset.asset_id);
    let mut evidence = vault_bridge_evidence(10, "33");
    evidence.vault_address.clone_from(&finality.vault_address);
    evidence.token_address.clone_from(&finality.token_address);
    evidence.route_binding = postfiat_types::vault_bridge_route_binding(
        &values.route_profile_hash,
        values.route_epoch.try_into().unwrap(),
    )
    .unwrap();
    evidence.deposit_id = vault_bridge_deposit_id(&evidence).unwrap();
    let record = VaultBridgeDepositRecord::new(
        &asset.asset_id,
        vault_bridge_deposit_evidence_root(&evidence).unwrap(),
        evidence.clone(),
        &values.route_profile_hash,
        NAV_PROFILE_VERIFIER_SP1_ARBITRUM_BONDED_V1,
        "11".repeat(48),
        "22".repeat(48),
        payer,
        1,
        100,
    )
    .unwrap();
    let profile = NavProofProfile::new(
        payer,
        NAV_PROFILE_VERIFIER_SP1_ARBITRUM_FINALITY_V1,
        format!("vault_bridge:{}", evidence.source_domain()),
        100,
        2,
        100,
        0,
        0,
        0,
        0,
        "8a".repeat(32),
        format!("0x{}", "11".repeat(32)),
        NAV_SP1_PROOF_ENCODING_GROTH16,
        4096,
        16384,
    )
    .unwrap()
    .with_vault_bridge_route_policy_hash(&values.route_profile_hash)
    .unwrap();
    let mut state = starting.clone();
    state.nav_assets[0]
        .proof_profile
        .clone_from(&profile.profile_id);
    state.nav_proof_profiles = postfiat_types::ledger_vec(vec![profile]);
    state.vault_bridge_deposits = postfiat_types::ledger_vec(vec![record]);
    let mint = FastIngressMintRecordV1 {
        mint_id: "03".repeat(32),
        deposit_key: "04".repeat(32),
        source_chain_id: evidence.source_chain_id,
        vault_address: evidence.vault_address,
        deposit_id: evidence.deposit_id,
        amount_atoms: evidence.amount_atoms,
        recipient: evidence.pftl_recipient,
        route_id: fixture["route_id"].as_str().unwrap().into(),
        route_epoch: values.route_epoch,
        source_assertion_id: values.source_assertion_id.clone(),
        initial_latest_confirmed_assertion_id: values.latest_confirmed_assertion_id.clone(),
        source_l1_block_hash: "05".repeat(32),
        source_l2_block_hash: "06".repeat(32),
        accepted_height: 1,
        status: postfiat_types::FAST_INGRESS_MINT_STATUS_ESCROWED.into(),
        claimed: false,
    };
    let campaign = FastIngressCampaignStateV1 {
        schema: postfiat_types::FAST_INGRESS_CAMPAIGN_SCHEMA_V1.into(),
        route_profile_hash: values.route_profile_hash.clone(),
        route_epoch: values.route_epoch,
        manifest_hash: values.manifest_hash.clone(),
        asset_id: asset.asset_id.clone(),
        cap_atoms: verifier.cap_atoms,
        age_margin_blocks: verifier.age_margin_blocks,
        age_release_enabled: verifier.age_release_enabled,
        exposure_total_atoms: mint.amount_atoms,
        paused: false,
        mints: vec![mint],
    };
    let mut next_finality = finality.clone();
    next_finality
        .verify_and_advance_bonded_lifecycle(&values)
        .unwrap();
    let mut next_campaign = campaign.clone();
    assert_eq!(
        next_campaign.apply_age_release(&values).unwrap(),
        evidence.amount_atoms
    );
    assert_eq!(
        next_campaign.exposure_total_atoms,
        campaign.exposure_total_atoms
    );
    state.fast_ingress_campaigns = postfiat_types::ledger_vec(vec![campaign]);
    state.ethereum_arbitrum_finality_states = postfiat_types::ledger_vec(vec![finality]);
    let make = |proof: Vec<u8>| {
        let op = AssetTransactionOperation::VaultBridgeFastIngressLifecycle(
            postfiat_types::VaultBridgeFastIngressLifecycleOperation {
                operator: payer.into(),
                asset_id: asset.asset_id.clone(),
                route_profile_hash: values.route_profile_hash.clone(),
                source_assertion_id: values.source_assertion_id.clone(),
                source_proof_kind: NAV_PROFILE_VERIFIER_SP1_ARBITRUM_BONDED_V1.into(),
                source_proof_hash: postfiat_types::pfusdc_ingress_proof_hash_v1(&proof),
                source_public_values_hash: postfiat_types::pfusdc_ingress_public_values_hash_v1(
                    &bytes,
                ),
                source_proof_bytes: proof,
                source_public_values: bytes.clone(),
            },
        );
        signed_asset_transaction_with_minimum_fee(
            genesis,
            &state,
            key,
            op.transaction_kind(),
            1,
            op,
        )
    };
    let archived: serde_json::Value = serde_json::from_str(include_str!(
        "../tests/fixtures/bonded_lifecycle_age_release.json"
    ))
    .unwrap();
    let foreign = make(hex_to_bytes(archived["groth16_proof_hex"].as_str().unwrap()).unwrap());
    let mut trial = state.clone();
    let denied = crate::execute_asset_transaction(genesis, &mut trial, &foreign, 10);
    assert_eq!(denied.code, "sp1_proof_invalid");
    assert_eq!(trial, state);
}

#[cfg(feature = "new-devnet-accounts")]
mod appointment_invariants {
    use super::*;
    use postfiat_types::root_accounts::{ChainHash, RootAddress, EVERYDAY, ROOT};
    use postfiat_types::{EverydayKeyAppointment, RootAuthority};

    fn bound(address: &str, key: String) -> Account {
        let mut account = Account::new(address, 1000, Some(key));
        account.root_authority = Some(RootAuthority {
            root_sequence: None,
            spending: Default::default(),
            epochs: Vec::new(),
            free_edit: false,
            protection_fees: 0,
            root_public_key_hex: "12".repeat(64),
            everyday_scheme: EVERYDAY.algorithm_id().into(),
            epoch: 1,
        });
        account
    }

    #[test]
    fn discretionary_authority_and_fee_headroom_are_checked_separately() {
        let mut genesis = Genesis::new("account-window");
        genesis.root_account_hash = Some(ChainHash::Sha3_384);
        genesis.account_window_blocks = std::num::NonZeroU64::new(10);
        let mut payer = bound(&RootAddress([21; 32]).to_string(), "12".repeat(2592));
        let auth = payer.root_authority.as_mut().unwrap();
        auth.epochs
            .push(postfiat_types::root_accounts::EverydayEpoch {
                rotated_root: None,
                epoch: 1,
                everyday_scheme: EVERYDAY.algorithm_id().into(),
                public_key_hex: payer.public_key_hex.clone().unwrap(),
                guard: false,
                active_from_height: 1,
                superseded_at_height: None,
            });
        crate::check_guarded_debit(&genesis, &mut payer, 1, 60, true).unwrap();
        let auth = payer.root_authority.as_mut().unwrap();
        auth.epochs[0].guard = true;
        auth.spending.limit = Some(100);
        let before = payer.clone();
        assert_eq!(
            crate::check_guarded_debit(&genesis, &mut payer, 10, 1, true),
            Err("guard_requires_root")
        );
        assert_eq!(
            crate::check_guarded_debit(&genesis, &mut payer, 10, 41, false),
            Err("guard_limit_exceeded")
        );
        assert_eq!(payer, before);
        crate::check_guarded_debit(&genesis, &mut payer, 10, 40, false).unwrap();
        crate::check_guarded_debit(&genesis, &mut payer, 11, 100, false).unwrap();
        assert_eq!(payer.root_authority.unwrap().spending.used, 100);
    }

    #[test]
    fn appointment_requires_a_previously_unappointed_key() {
        let first = RootAddress([1; 32]).to_string();
        let second = RootAddress([2; 32]).to_string();
        let key = "00".repeat(EVERYDAY.public_key_len());
        for (address, epoch) in [(&first, 1), (&second, 0)] {
            let mut ledger = LedgerState::new(vec![
                bound(&first, key.clone()),
                Account::new(&second, 1000, None),
            ]);
            initialize_appointment_index(&mut ledger);
            let op = EverydayKeyAppointment {
                rotation: None,
                everyday_scheme: None,
                initial_limit: None,
                account: address.clone(),
                epoch,
                consent_signature_base64: String::new(),
                everyday_public_key_base64: "A".repeat(EVERYDAY.public_key_len() / 3 * 4),
            };
            let operation = if epoch == 0 {
                AssetTransactionOperation::AppointEverydayKey(op.clone())
            } else {
                AssetTransactionOperation::ReplaceEverydayKey(op.clone())
            };
            let tx = SignedAssetTransaction {
                unsigned: UnsignedAssetTransaction {
                    everyday_intent: None,
                    root_business: None,
                    chain_id: "test".into(),
                    genesis_hash: "00".repeat(48),
                    protocol_version: 1,
                    address_namespace: ADDRESS_NAMESPACE.into(),
                    transaction_kind: operation.transaction_kind().into(),
                    signature_algorithm_id: ROOT.algorithm_id().into(),
                    source: address.clone(),
                    fee: 400,
                    sequence: epoch + 1,
                    operation,
                },
                public_key_hex: "12".repeat(64),
                signature_hex: String::new(),
                algorithm_id: ROOT.algorithm_id().into(),
            };
            let before = ledger.clone();
            assert_eq!(
                crate::root_accounts::apply_control(&mut ledger, &tx, &op, 10)
                    .unwrap_err()
                    .0,
                "everyday_key_in_use"
            );
            assert_eq!(before, ledger);
        }
    }

    #[test]
    fn funding_the_protection_reserve_does_not_credit_spendable_balance() {
        if !root_fixture_enabled() {
            return;
        }
        let genesis = fixture_genesis("sponsorship");
        let sponsor = ml_dsa_65_keygen_from_seed(&[11; 32]);
        let recipient = ml_dsa_65_keygen_from_seed(&[12; 32]);
        let from = fixture_address(&sponsor.public_key);
        let to = fixture_address(&recipient.public_key);
        let mut ledger = LedgerState::new(vec![
            fixture_account(&from, 1000, None),
            fixture_account(&to, 100, None),
        ]);
        initialize_appointment_index(&mut ledger);
        let op = AssetTransactionOperation::FundProtection(postfiat_types::FundProtection {
            funder: from.clone(),
            recipient: to.clone(),
            amount: 100,
        });
        let signed = signed_asset_transaction_with_minimum_fee(
            &genesis,
            &ledger,
            &sponsor,
            "fund_protection",
            1,
            op,
        );
        assert!(execute_asset_transaction(&genesis, &mut ledger, &signed, 1).accepted);
        let receiver = ledger.account(&to).unwrap();
        assert_eq!(receiver.balance, 100);
        assert_eq!(
            receiver.root_authority.as_ref().unwrap().protection_fees,
            100
        );
        assert_eq!(
            ledger.account(&from).unwrap().balance,
            900 - signed.unsigned.fee
        );
    }

    #[test]
    fn root_destinations_require_the_genesis_address_width() {
        let mut genesis = Genesis::new("test");
        let legacy = format!("pf{}", "ab".repeat(20));
        let root = RootAddress([0xab; 32]).to_string();
        for (profile, valid, invalid) in [
            (None, &legacy, &root),
            (Some(ChainHash::Sha3_384), &root, &legacy),
        ] {
            genesis.root_account_hash = profile;
            assert!(
                destination_address_rejection_for_genesis(&genesis, &[("to", valid)]).is_none()
            );
            assert!(
                destination_address_rejection_for_genesis(&genesis, &[("to", invalid)]).is_some()
            );
        }
    }

    #[test]
    fn owned_unwrap_follows_the_current_appointment() {
        let address = RootAddress([3; 32]).to_string();
        let prior = "aa".repeat(EVERYDAY.public_key_len());
        let current = "bb".repeat(EVERYDAY.public_key_len());
        let mut ledger = LedgerState::new(vec![bound(&address, current.clone())]);
        initialize_appointment_index(&mut ledger);
        ledger.owned_objects.push(postfiat_types::OwnedObject {
            owner_address: Some(address.clone()),
            owner_pubkey_hex: prior.clone(),
            id: "test-object".into(),
            version: 1,
            value: 10,
            asset: OWNED_NATIVE_ASSET.into(),
        });
        let before = ledger.clone();
        assert_eq!(
            unwrap_from_owned(&mut ledger, "test-object", &prior, &address),
            Err(OwnedTransferError::NotOwner)
        );
        assert_eq!(before, ledger);
        assert_eq!(
            unwrap_from_owned(&mut ledger, "test-object", &current, &address),
            Ok(10)
        );
    }

    #[test]
    fn historical_fixture_override_restores_on_scope_exit() {
        let before = HISTORICAL_FIXTURE.get();
        {
            let _scope = pin_historical_fixture();
            assert!(HISTORICAL_FIXTURE.get());
        }
        assert_eq!(before, HISTORICAL_FIXTURE.get());
    }
}
