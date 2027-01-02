//! Offline new-devnet wallet formats. Root and everyday backups must be kept separately.
pub mod deposit;
pub mod objects;
pub mod phrase;
use hkdf::Hkdf;
use postfiat_crypto_provider::{
    bytes_to_hex,
    signature::{self, SignatureKeyPair},
};
use postfiat_types::root_accounts::{ChainHash, Result, RootAddress, EVERYDAY, ROOT};
use serde::{Deserialize, Serialize};
use sha2::Sha384;
use zeroize::{Zeroize, Zeroizing};

#[derive(Debug, Clone)]
pub struct Domain {
    pub chain_id: String,
    pub chain_hash: ChainHash,
    pub genesis: [u8; 48],
    pub protocol_version: u32,
}
impl Domain {
    pub fn validate(&self) -> Result<()> {
        if self.protocol_version == 0
            || self.chain_id.is_empty()
            || self.chain_id.len() > 64
            || self.chain_id.bytes().any(|b| b.is_ascii_control())
        {
            return Err("invalid chain domain");
        }
        Ok(())
    }
}

pub enum Operation {
    Appoint(postfiat_types::EverydayKeyAppointment),
    Replace(postfiat_types::EverydayKeyAppointment),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RootBackup {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    origin: Option<String>,
    profile: u8,
    chain_id: String,
    genesis_hex: String,
    protocol_version: u32,
    general_hash: ChainHash,
    #[serde(with = "display_address")]
    pub address: RootAddress,
    entropy: [u8; 32],
}
mod display_address {
    use super::*;
    use serde::{Deserializer, Serializer};
    pub fn serialize<S: Serializer>(
        addr: &RootAddress,
        s: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(&addr.checksummed())
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(
        d: D,
    ) -> std::result::Result<RootAddress, D::Error> {
        let s = String::deserialize(d)?;
        let a: RootAddress = s.parse().map_err(serde::de::Error::custom)?;
        if s != a.checksummed() {
            return Err(serde::de::Error::custom("expected checksummed address"));
        }
        Ok(a)
    }
}
impl Zeroize for RootBackup {
    fn zeroize(&mut self) {
        self.entropy.zeroize()
    }
}
impl zeroize::ZeroizeOnDrop for RootBackup {}
impl Drop for RootBackup {
    fn drop(&mut self) {
        self.zeroize()
    }
}
fn root_seeds(entropy: &[u8; 32]) -> Zeroizing<[u8; 96]> {
    let mut seeds = Zeroizing::new([0; 96]);
    let (mut prk, hkdf) = Hkdf::<Sha384>::extract(Some(b"postfiat.root-backup.v1"), entropy);
    prk.as_mut_slice().zeroize();
    hkdf.expand(b"SLH-DSA-SHA2-256s", seeds.as_mut())
        .expect("valid HKDF output length");
    seeds
}
fn random_entropy() -> Result<Zeroizing<[u8; 32]>> {
    let mut entropy = Zeroizing::new([0; 32]);
    getrandom::getrandom(entropy.as_mut())
        .map_err(|_| "operating system randomness unavailable")?;
    Ok(entropy)
}
impl RootBackup {
    pub fn generate(domain: &Domain) -> Result<Self> {
        let entropy = random_entropy()?;
        Self::from_entropy(domain, &entropy)
    }
    pub fn from_entropy(domain: &Domain, entropy: &[u8; 32]) -> Result<Self> {
        domain.validate()?;
        let key = signature::root_key_from_seeds(&root_seeds(entropy));
        let address = RootAddress::derive(
            domain.chain_hash,
            key.public_key
                .as_slice()
                .try_into()
                .expect("root public key size"),
        );
        Ok(Self {
            origin: None,
            profile: 1,
            chain_id: domain.chain_id.clone(),
            genesis_hex: bytes_to_hex(&domain.genesis),
            protocol_version: domain.protocol_version,
            general_hash: domain.chain_hash,
            address,
            entropy: *entropy,
        })
    }
    pub fn chain_hash(&self) -> ChainHash {
        self.general_hash
    }
    pub fn public_key(&self, domain: &Domain) -> Result<Vec<u8>> {
        Ok(self.restore(domain)?.public_key)
    }
    /// Derive the canonical 32-byte X-Wing message-key seed (Contract C1 §4.3)
    /// from the root backup's 32-byte master entropy via RFC 5869 HKDF-SHA256:
    /// `HKDF-SHA256(ikm = entropy, salt = chain_id, info = "postfiat-l1-v2/message-key/v1", L = 32)`.
    pub fn derive_message_key_seed(&self, chain_id: &str) -> Result<Zeroizing<[u8; 32]>> {
        if self.profile != 1
            || chain_id.is_empty()
            || chain_id.len() > 255
            || self.chain_id != chain_id
        {
            return Err("backup domain or chain_id mismatch");
        }
        let key = signature::root_key_from_seeds(&root_seeds(&self.entropy));
        if RootAddress::derive(
            self.general_hash,
            key.public_key
                .as_slice()
                .try_into()
                .expect("root public key size"),
        ) != self.address
        {
            return Err("backup address mismatch");
        }
        let mut seed = Zeroizing::new([0u8; 32]);
        let (mut prk, hkdf) =
            Hkdf::<sha2::Sha256>::extract(Some(chain_id.as_bytes()), &self.entropy);
        prk.as_mut_slice().zeroize();
        hkdf.expand(b"postfiat-l1-v2/message-key/v1", seed.as_mut())
            .expect("valid HKDF output length");
        Ok(seed)
    }
    pub fn sign_governance_relay(
        &self,
        domain: &Domain,
        epoch: u64,
        body: &[u8; 48],
    ) -> Result<Vec<u8>> {
        let key = self.restore(domain)?;
        sign_hash_witness(
            &key.private_key,
            &postfiat_types::root_accounts::everyday_context(epoch),
            &postfiat_types::root_accounts::GovernanceRelayFee::signed_message(body),
        )
        .map_err(|_| "governance recovery relay signing failed")
    }
    /// Attach the incoming root's proof to a replacement. The outgoing
    /// root signs the whole control with sign_control. Keep the returned
    /// backup for use only after the replacement is finalized.
    pub fn accept_rotation(
        mut self,
        domain: &Domain,
        origin: &[u8; 64],
        current: &[u8; 64],
        op: &mut postfiat_types::EverydayKeyAppointment,
    ) -> Result<Self> {
        use base64::{engine::general_purpose::STANDARD, Engine};
        let key = self.restore(domain)?;
        let owner = RootAddress::derive(domain.chain_hash, origin);
        if self.origin.is_some()
            || op.epoch == 0
            || op.account != owner.to_string()
            || key.public_key == current
            || key.public_key == origin
        {
            return Err("invalid root replacement");
        }
        let next = bytes_to_hex(&key.public_key);
        let body = op.rotation_bytes(
            &domain.chain_id,
            &bytes_to_hex(&domain.genesis),
            domain.protocol_version,
            &bytes_to_hex(current),
            &next,
        );
        let proof = sign_hash_witness(
            &key.private_key,
            postfiat_types::root_accounts::ROTATION_CONTEXT,
            &body,
        )
        .map_err(|_| "cannot sign root replacement")?;
        op.rotation = Some(postfiat_types::root_accounts::RootRotation {
            next_root_hex: next,
            acceptance_base64: STANDARD.encode(proof),
        });
        self.address = owner;
        self.origin = Some(bytes_to_hex(origin));
        self.profile = 2;
        Ok(self)
    }

    fn restore(&self, domain: &Domain) -> Result<SignatureKeyPair> {
        if self.profile != if self.origin.is_some() { 2 } else { 1 }
            || self.general_hash != domain.chain_hash
            || self.chain_id != domain.chain_id
            || self.protocol_version != domain.protocol_version
            || self.genesis_hex != bytes_to_hex(&domain.genesis)
        {
            return Err("backup domain or version mismatch");
        }
        let key = signature::root_key_from_seeds(&root_seeds(&self.entropy));
        let address_key = match &self.origin {
            None => key.public_key.clone(),
            Some(origin) => postfiat_crypto_provider::hex_to_bytes(origin)
                .map_err(|_| "invalid original root")?,
        };
        if RootAddress::derive(
            self.general_hash,
            address_key
                .as_slice()
                .try_into()
                .map_err(|_| "invalid original root width")?,
        ) != self.address
        {
            return Err("backup address mismatch");
        }
        Ok(key)
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EverydayBackup {
    profile: u8,
    scheme: String,
    seed: [u8; 32],
    public_hex: String,
}
impl Zeroize for EverydayBackup {
    fn zeroize(&mut self) {
        self.seed.zeroize()
    }
}
impl zeroize::ZeroizeOnDrop for EverydayBackup {}
impl Drop for EverydayBackup {
    fn drop(&mut self) {
        self.zeroize()
    }
}
impl EverydayBackup {
    pub fn generate() -> Result<Self> {
        Self::generate_for(EVERYDAY.algorithm_id())
    }

    pub fn generate_for(id: &str) -> Result<Self> {
        let seed = random_entropy()?;
        Self::from_seed_for(id, &seed)
    }

    pub fn from_seed(seed: &[u8; 32]) -> Result<Self> {
        Self::from_seed_for(EVERYDAY.algorithm_id(), seed)
    }

    pub fn from_seed_for(id: &str, seed: &[u8; 32]) -> Result<Self> {
        let scheme =
            postfiat_types::root_accounts::everyday_scheme(id).ok_or("unknown everyday scheme")?;
        let key = Self::derive(scheme, seed)?;
        Ok(Self {
            profile: if scheme == EVERYDAY { 1 } else { 2 },
            scheme: scheme.algorithm_id().into(),
            seed: *seed,
            public_hex: bytes_to_hex(&key.public_key),
        })
    }
    fn derive(scheme: signature::SignatureScheme, seed: &[u8; 32]) -> Result<SignatureKeyPair> {
        if scheme == EVERYDAY {
            return signature::keygen_from_seed(scheme, seed)
                .map_err(|_| "everyday restore failed");
        }
        let mut seeds = Zeroizing::new([0; 96]);
        let (mut prk, hkdf) =
            Hkdf::<Sha384>::extract(Some(b"postfiat.everyday.successor.v1"), seed);
        prk.as_mut_slice().zeroize();
        hkdf.expand(scheme.algorithm_id().as_bytes(), seeds.as_mut())
            .map_err(|_| "everyday restore failed")?;
        Ok(signature::successor_key_from_seeds(&seeds))
    }

    pub fn consent(
        &self,
        domain: &Domain,
        owner: RootAddress,
        epoch: u64,
    ) -> Result<postfiat_types::EverydayKeyAppointment> {
        use base64::{engine::general_purpose::STANDARD, Engine};
        domain.validate()?;
        let key = self.restore()?;
        let mut appointment = postfiat_types::EverydayKeyAppointment {
            rotation: None,
            everyday_scheme: (key.scheme != EVERYDAY).then(|| key.scheme.algorithm_id().into()),
            initial_limit: None,
            account: owner.to_string(),
            epoch,
            everyday_public_key_base64: STANDARD.encode(&key.public_key),
            consent_signature_base64: String::new(),
        };
        let message = appointment.consent_bytes(
            &domain.chain_id,
            &bytes_to_hex(&domain.genesis),
            domain.protocol_version,
        );
        let signature = signature::sign(
            key.scheme,
            &key.private_key,
            postfiat_types::root_accounts::CONSENT_CONTEXT,
            &message,
        )
        .map_err(|_| "cannot authorize appointment")?;
        appointment.consent_signature_base64 = STANDARD.encode(signature);
        Ok(appointment)
    }

    pub fn restore(&self) -> Result<SignatureKeyPair> {
        let scheme = postfiat_types::root_accounts::everyday_scheme(&self.scheme)
            .ok_or("invalid everyday backup")?;
        if self.profile != if scheme == EVERYDAY { 1 } else { 2 } {
            return Err("invalid everyday backup");
        }
        let key = Self::derive(scheme, &self.seed)?;
        if bytes_to_hex(&key.public_key) != self.public_hex {
            return Err("everyday backup key mismatch");
        }
        Ok(key)
    }
}
pub fn sign_control(
    backup: &RootBackup,
    domain: &Domain,
    op: Operation,
    sequence: u64,
    epoch: u64,
    fee: u64,
) -> Result<Vec<u8>> {
    use postfiat_types::AssetTransactionOperation;
    let (appointment, first) = match op {
        Operation::Appoint(consent) if epoch == 0 => (consent, true),
        Operation::Replace(consent) if (1..u64::MAX).contains(&epoch) => (consent, false),
        _ => return Err("invalid key epoch"),
    };
    if appointment.account != backup.address.to_string()
        || appointment.epoch != epoch
        || (first && sequence != 1)
        || sequence <= epoch
    {
        return Err("consent does not name the expected root account and epoch");
    }
    appointment
        .verify_consent(
            &domain.chain_id,
            &bytes_to_hex(&domain.genesis),
            domain.protocol_version,
        )
        .map_err(|_| "invalid appointment consent")?;
    let operation = if first {
        AssetTransactionOperation::AppointEverydayKey(appointment)
    } else {
        AssetTransactionOperation::ReplaceEverydayKey(appointment)
    };
    sign_root_operation(backup, domain, operation, sequence, fee)
}

pub fn sign_owned_recovery(
    root: &RootBackup,
    domain: &Domain,
    object: postfiat_types::RecoverOwnedObject,
    sequence: u64,
    fee: u64,
) -> Result<Vec<u8>> {
    if object.account != root.address.to_string() {
        return Err("object must name this root account");
    }
    sign_root_operation(
        root,
        domain,
        postfiat_types::AssetTransactionOperation::RecoverOwnedObject(object),
        sequence,
        fee,
    )
}

pub fn sign_fastpay_guard(
    backup: &RootBackup,
    domain: &Domain,
    epoch: u64,
    enabled: bool,
    fee: u64,
) -> Result<Vec<u8>> {
    sign_spending_guard(
        backup,
        domain,
        epoch,
        epoch.checked_add(1).ok_or("key epoch exhausted")?,
        enabled,
        None,
        fee,
    )
}

pub fn sign_spending_guard(
    backup: &RootBackup,
    domain: &Domain,
    epoch: u64,
    sequence: u64,
    enabled: bool,
    limit: Option<u64>,
    fee: u64,
) -> Result<Vec<u8>> {
    if epoch == 0 {
        return Err("guard requires an appointed account");
    }
    if sequence <= epoch {
        return Err("invalid root sequence");
    }
    let operation = postfiat_types::AssetTransactionOperation::SetFastPayGuard(
        postfiat_types::FastPayGuardEdit {
            limit: enabled.then_some(limit.unwrap_or(0)),
            account: backup.address.to_string(),
            epoch,
            enabled,
        },
    );
    sign_root_operation(backup, domain, operation, sequence, fee)
}

fn sign_hash_witness(
    secret: &[u8],
    context: &[u8],
    message: &[u8],
) -> std::result::Result<Vec<u8>, signature::SignatureError> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let started = std::time::Instant::now();
        let result = signature::sign(ROOT, secret, context, message);
        if std::env::var_os("POSTFIAT_ROOT_SIGN_TIMING").is_some() {
            eprintln!(
                "root_signature_microseconds={}",
                started.elapsed().as_micros()
            );
        }
        result
    }
    #[cfg(target_arch = "wasm32")]
    {
        signature::sign(ROOT, secret, context, message)
    }
}

fn sign_root_operation(
    backup: &RootBackup,
    domain: &Domain,
    operation: postfiat_types::AssetTransactionOperation,
    sequence: u64,
    fee: u64,
) -> Result<Vec<u8>> {
    use postfiat_types::{UnsignedAssetTransaction, ADDRESS_NAMESPACE};
    let unsigned = UnsignedAssetTransaction {
        everyday_intent: None,
        root_business: None,
        chain_id: domain.chain_id.clone(),
        genesis_hash: bytes_to_hex(&domain.genesis),
        protocol_version: domain.protocol_version,
        address_namespace: ADDRESS_NAMESPACE.into(),
        transaction_kind: operation.transaction_kind().into(),
        signature_algorithm_id: ROOT.algorithm_id().into(),
        source: backup.address.to_string(),
        fee,
        sequence,
        operation,
    };
    sign_root_unsigned(backup, domain, unsigned)
}

pub fn sign_root_unsigned(
    backup: &RootBackup,
    domain: &Domain,
    unsigned: postfiat_types::UnsignedAssetTransaction,
) -> Result<Vec<u8>> {
    use postfiat_types::SignedAssetTransaction;
    if unsigned.source != backup.address.to_string()
        || unsigned.chain_id != domain.chain_id
        || unsigned.genesis_hash != bytes_to_hex(&domain.genesis)
        || unsigned.protocol_version != domain.protocol_version
        || !unsigned.uses_root_authority()
        || unsigned.signature_algorithm_id != ROOT.algorithm_id()
    {
        return Err("root business authorization domain or source mismatch");
    }
    unsigned.validate().map_err(|_| "invalid root control")?;
    let root = backup.restore(domain)?;
    let sig = sign_hash_witness(
        &root.private_key,
        postfiat_crypto_provider::TX_SIGNATURE_CONTEXT,
        &unsigned.signing_bytes(),
    )
    .map_err(|_| "cannot sign root control")?;
    serde_json::to_vec(&SignedAssetTransaction {
        unsigned,
        algorithm_id: ROOT.algorithm_id().into(),
        public_key_hex: backup
            .origin
            .clone()
            .unwrap_or_else(|| bytes_to_hex(&root.public_key)),
        signature_hex: bytes_to_hex(&sig),
    })
    .map_err(|_| "cannot encode root control")
}
impl EverydayBackup {
    /// Sign the existing transaction preimage at the account's current appointment.
    pub fn sign(&self, epoch: u64, preimage: &[u8]) -> Result<Vec<u8>> {
        if epoch == 0 {
            return Err("missing everyday appointment");
        }
        let key = self.restore()?;
        let context = postfiat_types::root_accounts::everyday_context(epoch);
        signature::sign(key.scheme, &key.private_key, &context, preimage)
            .map_err(|_| "cannot sign transaction")
    }
}

/// Sign an existing typed transaction on the everyday device. An atomic swap
/// returns one authorization that the two parties can assemble in its envelope.
pub fn sign_everyday_transaction(
    backup: &EverydayBackup,
    epoch: u64,
    family: &str,
    input: &[u8],
) -> std::result::Result<Vec<u8>, String> {
    sign_transaction_with_object_key(backup, epoch, family, input, None)
}

pub fn sign_transaction_with_object_key(
    backup: &EverydayBackup,
    epoch: u64,
    family: &str,
    input: &[u8],
    descriptor: Option<&[u8]>,
) -> std::result::Result<Vec<u8>, String> {
    sign_account_input(backup, epoch, family, input, descriptor, None)
}

/// Sign using the chain hash selected by the caller. An explicit descriptor
/// in the prepared transaction must agree with the selected genesis.
pub fn sign_everyday_transaction_for_hash(
    backup: &EverydayBackup,
    epoch: u64,
    family: &str,
    input: &[u8],
    hash: ChainHash,
) -> std::result::Result<Vec<u8>, String> {
    sign_account_input(backup, epoch, family, input, None, Some(hash))
}

fn sign_account_input(
    backup: &EverydayBackup,
    epoch: u64,
    family: &str,
    input: &[u8],
    descriptor: Option<&[u8]>,
    hash: Option<ChainHash>,
) -> std::result::Result<Vec<u8>, String> {
    use postfiat_types::root_accounts::object_key::ObjectKey;
    use postfiat_types::*;
    let key = backup.restore()?;
    if let Some(encoded) = descriptor {
        let object = ObjectKey::decode(encoded).ok_or("invalid object receive descriptor")?;
        if object.public_key != key.public_key
            || object.scheme != key.scheme
            || !family.starts_with("fastpay-")
        {
            return Err("object credential does not match the order signer".into());
        }
    }
    let sign = |scheme: &str, source: &str, bytes: &[u8]| -> std::result::Result<String, String> {
        if epoch == 0 || scheme != key.scheme.algorithm_id() || !RootAddress::is_canonical(source) {
            return Err("expected an appointed root-profile account".into());
        }
        signature::sign(
            key.scheme,
            &key.private_key,
            &postfiat_types::root_accounts::everyday_context(epoch),
            bytes,
        )
        .map(|sig| bytes_to_hex(&sig))
        .map_err(|err| err.to_string())
    };
    let signing_intent = |prepared: Option<postfiat_types::root_accounts::EverydayIntent>| {
        if prepared.is_some_and(|intent| {
            intent.epoch != epoch || hash.is_some_and(|selected| selected != intent.chain_hash)
        }) {
            return Err("prepared intent differs from the signing domain".to_string());
        }
        Ok(postfiat_types::root_accounts::EverydayIntent {
            chain_hash: hash.unwrap_or_else(|| prepared.unwrap_or_default().chain_hash),
            epoch,
        })
    };
    macro_rules! account_tx {
        ($unsigned:ty, $signed:ident, $source:ident, $destinations:expr $(, $intent:ident)?) => {{
            let unsigned: $unsigned = serde_json::from_slice(input).map_err(|e| e.to_string())?;
            $(
                let mut unsigned = unsigned;
                unsigned.$intent = Some(signing_intent(unsigned.$intent)?);
            )?
            unsigned.validate()?;
            let signature_hex = sign(
                &unsigned.signature_algorithm_id,
                &unsigned.$source,
                &unsigned.signing_bytes(),
            )?;
            let signed = $signed {
                unsigned,
                signature_hex,
                algorithm_id: key.scheme.algorithm_id().into(),
                public_key_hex: bytes_to_hex(&key.public_key),
            };
            if $destinations(&signed)
                .iter()
                .any(|(_, dest)| !RootAddress::is_canonical(dest))
            {
                return Err("expected a canonical root account destination".into());
            }
            serde_json::to_vec(&signed).map_err(|e| e.to_string())
        }};
    }
    macro_rules! fastpay_order {
        ($order:ty, $signed:ident, $lock:path, $bytes:path, $context:path) => {{
            let mut order: $order = serde_json::from_slice(input).map_err(|e| e.to_string())?;
            if order.recovery.lock_id.is_empty() {
                order.recovery.lock_id = $lock(&order);
            }
            let eligible_epoch = order.recovery.owner_key_epoch.is_some_and(|original| {
                original != 0
                    && (original == epoch
                        || (family.starts_with("fastpay-cancel-") && original < epoch))
            });
            if !eligible_epoch || order.recovery.lock_id != $lock(&order) {
                return Err("FastPay owner epoch or lock does not match the order".into());
            }
            let context = postfiat_types::root_accounts::everyday_lane_context($context, epoch);
            let order_bytes = $bytes(&order);
            let message = match descriptor {
                Some(encoded) => ObjectKey::order_message(encoded, &order_bytes),
                None => order_bytes,
            };
            let signature = signature::sign(key.scheme, &key.private_key, &context, &message)
                .map_err(|e| e.to_string())?;
            serde_json::to_vec(&$signed {
                order,
                owner_pubkey_hex: bytes_to_hex(descriptor.unwrap_or(&key.public_key)),
                owner_signature_hex: bytes_to_hex(&signature),
            })
            .map_err(|e| e.to_string())
        }};
    }
    match family {
        "owned-deposit" | "fastpay-deposit" => {
            let deposit: OwnedDepositV1 =
                serde_json::from_slice(input).map_err(|e| e.to_string())?;
            let owner = deposit
                .source_address
                .parse()
                .map_err(|_| "invalid deposit owner")?;
            let chain = deposit.domain.chain_id.clone();
            let digest = bytes_to_hex(&deposit.domain.genesis_hash.0);
            let account = crate::WalletAccount::Appointed {
                chain_hash: signing_intent(deposit.everyday_intent)?.chain_hash,
                backup,
                chain_id: &chain,
                genesis_hash: &digest,
                protocol_version: deposit.domain.protocol_version,
                owner,
                epoch,
            };
            let signed =
                crate::wallet_sign_owned_deposit(account, deposit).map_err(|e| e.to_string())?;
            serde_json::to_vec(&signed).map_err(|e| e.to_string())
        }
        "fastpay-transfer" | "fastpay-cancel-transfer" => fastpay_order!(
            OwnedTransferOrderV3,
            SignedOwnedTransferOrderV3,
            fastpay_transfer_lock_id_v1,
            postfiat_execution::owned_transfer_v3_signing_bytes,
            postfiat_execution::OWNED_TRANSFER_CONTEXT_V3
        ),
        "fastpay-unwrap" | "fastpay-cancel-unwrap" => fastpay_order!(
            OwnedUnwrapOrderV3,
            SignedOwnedUnwrapOrderV3,
            fastpay_unwrap_lock_id_v1,
            postfiat_execution::owned_unwrap_v3_signing_bytes,
            postfiat_execution::OWNED_UNWRAP_CONTEXT_V3
        ),
        "transfer" => account_tx!(
            UnsignedTransfer,
            SignedTransfer,
            from,
            postfiat_execution::transfer_destination_addresses,
            everyday_intent
        ),
        "payment" => account_tx!(
            UnsignedPaymentV2,
            SignedPaymentV2,
            from,
            postfiat_execution::payment_v2_destination_addresses,
            everyday_intent
        ),
        "escrow" => account_tx!(
            UnsignedEscrowTransaction,
            SignedEscrowTransaction,
            source,
            postfiat_execution::escrow_transaction_destination_addresses,
            everyday_intent
        ),
        "nft" => account_tx!(
            UnsignedNftTransaction,
            SignedNftTransaction,
            source,
            postfiat_execution::nft_transaction_destination_addresses,
            everyday_intent
        ),
        "offer" => account_tx!(
            UnsignedOfferTransaction,
            SignedOfferTransaction,
            source,
            |_tx: &SignedOfferTransaction| Vec::<(&str, &str)>::new(),
            everyday_intent
        ),
        "asset" => {
            let unsigned: UnsignedAssetTransaction =
                serde_json::from_slice(input).map_err(|e| e.to_string())?;
            if unsigned.operation.is_root_control() {
                return Err("root controls require the offline root device".into());
            }
            account_tx!(
                UnsignedAssetTransaction,
                SignedAssetTransaction,
                source,
                postfiat_execution::asset_transaction_destination_addresses,
                everyday_intent
            )
        }
        "swap-leg-0" | "swap-leg-1" => {
            let unsigned: UnsignedAtomicSwapTransaction =
                serde_json::from_slice(input).map_err(|e| e.to_string())?;
            unsigned.validate()?;
            let leg = if family == "swap-leg-0" {
                &unsigned.leg_0
            } else {
                &unsigned.leg_1
            };
            if leg.root_authority.is_some() {
                return Err("swap leg requires its declared root approval".into());
            }
            if signing_intent(leg.everyday_intent)? != leg.everyday_intent.unwrap_or_default() {
                return Err("prepare the shared swap with the signing appointment".into());
            }
            let owner = &leg.owner;
            let auth = AtomicSwapAuthorization {
                everyday_approval: None,
                owner: owner.clone(),
                algorithm_id: key.scheme.algorithm_id().into(),
                public_key_hex: bytes_to_hex(&key.public_key),
                signature_hex: sign(
                    &unsigned.signature_algorithm_id,
                    owner,
                    &unsigned.signing_bytes(),
                )?,
            };
            serde_json::to_vec(&auth).map_err(|e| e.to_string())
        }
        _ => Err("unknown transaction family".into()),
    }
}

/// Verify the everyday signature before adding offline root approval to a
/// FastPay wrap deposit. The root never needs the everyday backup.
pub fn cosign_owned_deposit(
    backup: &RootBackup,
    domain: &Domain,
    epoch: u64,
    signed: &mut postfiat_types::SignedOwnedDepositV1,
) -> std::result::Result<(), String> {
    let chain = &signed.deposit.domain;
    if chain.chain_id != domain.chain_id
        || chain.protocol_version != domain.protocol_version
        || chain.genesis_hash.0 != domain.genesis
        || epoch == 0
    {
        return Err("guard approval domain mismatch".into());
    }
    if signed.algorithm_id != EVERYDAY.algorithm_id() {
        return Err("wrap approval requires everyday signature".into());
    }
    if signed.deposit.source_address != backup.address.to_string() {
        return Err("guard approval source account mismatch".into());
    }
    let bytes = signed
        .deposit
        .signing_bytes()
        .map_err(|e| format!("{e:?}"))?;
    let ctx = postfiat_types::root_accounts::everyday_lane_context(
        postfiat_types::OWNED_DEPOSIT_CONTEXT_V1,
        epoch,
    );
    signature::verify(
        EVERYDAY,
        &signed.deposit.source_pubkey,
        &ctx,
        &bytes,
        &signed.signature,
    )
    .map_err(|e| e.to_string())?;
    let root = backup.restore(domain)?;
    let approval =
        signature::sign(ROOT, &root.private_key, &ctx, &bytes).map_err(|e| e.to_string())?;
    signed.signature.extend_from_slice(&approval);
    Ok(())
}

pub fn approve_payment(
    key: &EverydayBackup,
    domain: &Domain,
    payment: &mut postfiat_types::RootPayment,
    sequence: u64,
    fee: u64,
) -> Result<()> {
    let message = payment.approval_bytes(
        &domain.chain_id,
        &bytes_to_hex(&domain.genesis),
        domain.protocol_version,
        sequence,
        fee,
    );
    let key = key.restore()?;
    let sig = signature::sign(
        key.scheme,
        &key.private_key,
        b"postfiat.account.payment.approval.v1",
        &message,
    )
    .map_err(|_| "cannot approve payment")?;
    payment.everyday_approval = Some(bytes_to_hex(&sig));
    Ok(())
}

pub fn approve_business(
    backup: &EverydayBackup,
    tx: &mut postfiat_types::UnsignedAssetTransaction,
    epoch: u64,
) -> Result<()> {
    if epoch == 0 || tx.root_business.is_some() || tx.operation.is_root_control() {
        return Err("expected a business operation for an appointed account");
    }
    tx.everyday_intent = None;
    tx.signature_algorithm_id = ROOT.algorithm_id().into();
    let key = backup.restore()?;
    let approval = signature::sign(
        key.scheme,
        &key.private_key,
        b"postfiat.account.business.approval.v1",
        &tx.business_approval_bytes(epoch),
    )
    .map_err(|_| "cannot sign business approval")?;
    tx.root_business = Some(postfiat_types::RootBusinessAuthorization {
        epoch,
        everyday_approval: Some(bytes_to_hex(&approval)),
    });
    tx.validate()
        .map_err(|_| "invalid approved business operation")
}

pub fn sign_root_payment(
    root: &RootBackup,
    domain: &Domain,
    payment: postfiat_types::RootPayment,
    sequence: u64,
    fee: u64,
) -> Result<Vec<u8>> {
    if payment.account != root.address.to_string() || sequence == 0 {
        return Err("payment must name the signing account and a positive sequence");
    }
    sign_root_operation(
        root,
        domain,
        postfiat_types::AssetTransactionOperation::RootPayment(payment),
        sequence,
        fee,
    )
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GovernanceBackup {
    entropy: [u8; 32],
}

impl Drop for GovernanceBackup {
    fn drop(&mut self) {
        self.entropy.zeroize();
    }
}

impl GovernanceBackup {
    pub fn generate() -> Result<Self> {
        Ok(Self {
            entropy: *random_entropy()?,
        })
    }

    fn key(&self) -> SignatureKeyPair {
        let mut seeds = Zeroizing::new([0; 96]);
        let (mut prk, hkdf) =
            Hkdf::<Sha384>::extract(Some(b"postfiat.governance-backup.v1"), &self.entropy);
        prk.as_mut_slice().zeroize();
        hkdf.expand(ROOT.algorithm_id().as_bytes(), seeds.as_mut())
            .expect("valid HKDF length");
        signature::root_key_from_seeds(&seeds)
    }

    pub fn member(&self, id: String) -> postfiat_types::root_accounts::GovernanceMember {
        postfiat_types::root_accounts::GovernanceMember {
            id,
            public_key_hex: bytes_to_hex(&self.key().public_key),
        }
    }

    pub fn approve(
        &self,
        domain: &Domain,
        batch: &mut postfiat_types::GovernanceActionBatch,
        id: &str,
        position: u16,
    ) -> std::result::Result<(), String> {
        use postfiat_types::root_accounts::{
            governance_body, governance_member_message, GovernanceWitness, GOVERNANCE_CONTEXT,
        };
        let body = governance_body(domain.chain_hash, &domain.genesis, batch)?;
        let auth = batch
            .root_approval
            .as_mut()
            .ok_or("missing governance proposal")?;
        if auth
            .witnesses
            .last()
            .is_some_and(|w| w.position >= position)
        {
            return Err("sign in increasing roster order".into());
        }
        let sig = sign_hash_witness(
            &self.key().private_key,
            GOVERNANCE_CONTEXT,
            &governance_member_message(&body, id),
        )
        .map_err(|e| e.to_string())?;
        auth.witnesses.push(GovernanceWitness {
            position,
            signature_hex: bytes_to_hex(&sig),
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    #[test]
    fn everyday_wallet_binds_selected_hash_and_epoch_before_signing() {
        let key = EverydayBackup::generate().unwrap();
        let public = key.restore().unwrap().public_key;
        let mut input = serde_json::json!({
            "chain_id": "wallet-hash", "genesis_hash": "01".repeat(48), "protocol_version": 1,
            "address_namespace": "postfiat.address.v1", "transaction_kind": "transparent_transfer",
            "signature_algorithm_id": EVERYDAY.algorithm_id(), "from": RootAddress([1; 32]).to_string(),
            "to": RootAddress([2; 32]).to_string(), "amount": 1, "fee": 100, "sequence": 1
        });
        let hash = ChainHash::Sha384;
        let sign = |body: &serde_json::Value| {
            sign_everyday_transaction_for_hash(
                &key,
                4,
                "transfer",
                &serde_json::to_vec(body).unwrap(),
                hash,
            )
        };
        let first: postfiat_types::SignedTransfer =
            serde_json::from_slice(&sign(&input).unwrap()).unwrap();
        let intent = first.unsigned.everyday_intent.unwrap();
        assert_eq!((intent.chain_hash, intent.epoch), (hash, 4));
        input["everyday_intent"] = serde_json::to_value(intent).unwrap();
        let second: postfiat_types::SignedTransfer =
            serde_json::from_slice(&sign(&input).unwrap()).unwrap();
        assert_ne!(first.signature_hex, second.signature_hex);
        for tx in [&first, &second] {
            signature::verify(
                EVERYDAY,
                &public,
                &postfiat_types::root_accounts::everyday_context(4),
                &tx.unsigned.signing_bytes(),
                &postfiat_crypto_provider::hex_to_bytes(&tx.signature_hex).unwrap(),
            )
            .unwrap();
        }
        assert_eq!(
            postfiat_execution::transfer_tx_id(&first),
            postfiat_execution::transfer_tx_id(&second)
        );
        input["everyday_intent"]["chain_hash"] = "SHA3-384".into();
        assert!(sign(&input).is_err());
        input["everyday_intent"]["chain_hash"] = "SHA-384".into();
        input["everyday_intent"]["epoch"] = 3.into();
        assert!(sign(&input).is_err());
    }

    #[test]
    fn restore_profile_one_spec_vector() {
        // The HKDF expansion object holds keyed SHA-384 states.
        fn wiped_on_drop<T: zeroize::ZeroizeOnDrop>() {}
        wiped_on_drop::<sha2::block_api::Sha512VarCore>();
        let seeds = root_seeds(&std::array::from_fn(|i| i as u8));
        assert_eq!(
            bytes_to_hex(&Sha256::digest(&seeds[..])),
            "407f89c07fe0ba784a74d1b93bb84d293b42ea5012af4a238abeee4920204402"
        );
        // Checked independently with Python HKDF and PQClean SHA2-256s key generation.
        let public = "c8c8de22101ce134665b4e71bed9851bf256df8d90ed1639f87029ca402aa9b6dc9d3f6cfaf527c1387632728ea1266079a2c383b0db31bcd6a541f6f3ed7eae";
        for (chain_hash, expected) in [
            (
                ChainHash::Sha384,
                "pf7762168c7ff3049cdf94546c760e11369aa0f1695912f941639d527b697605d6",
            ),
            (
                ChainHash::Sha3_384,
                "pfa16c83e4e57c2ea39e67992eff78323c42635f687eaf2746cd260970baa5415e",
            ),
        ] {
            let domain = Domain {
                chain_id: "restore-vector".into(),
                genesis: [1; 48],
                protocol_version: 1,
                chain_hash,
            };
            let root =
                RootBackup::from_entropy(&domain, &std::array::from_fn(|i| i as u8)).unwrap();
            assert_eq!(root.address.to_string(), expected);
            assert_eq!(bytes_to_hex(&root.public_key(&domain).unwrap()), public);
        }
    }
}
