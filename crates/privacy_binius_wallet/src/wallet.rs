use crate::{
    keys::{self, Network},
    storage::private_file,
    tree::{digest, History},
    Result,
};
use pft_binius_shielded::{
    payment::{create_profiled_tx, ShieldedWallet, SpendInput, StealthAddress},
    shake256::nullifier,
};
use postfiat_crypto_provider::address_from_public_key;
use postfiat_privacy_binius::{sign_l1_shield, verify_l1, ShieldOutputIntent};
use postfiat_types::pq_payment::{
    self as pq, Mode, PqAsset, PqPair, PqPayment, Terms, PQ_CAPACITY,
};
use rand::{rngs::OsRng, RngCore};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader, Read},
    path::Path,
    time::Instant,
};

#[derive(Clone, Serialize, Deserialize)]
pub struct Point {
    pub network: Network,
    pub height: u64,
    pub block_hash: String,
    pub state_root: String,
    pub pairs: u64,
    pub last_page: String,
    pub assets: BTreeMap<String, PqAsset>,
}
impl Point {
    pub fn validate(&self) -> Result<()> {
        self.network.genesis()?;
        digest(&self.state_root)?;
        if self.height != 0 || self.block_hash != "genesis" {
            digest(&self.block_hash)?;
        }
        if self.pairs > 0 {
            digest(&self.last_page)?;
        } else if !self.last_page.is_empty() {
            return Err("invalid empty checkpoint".into());
        }
        for (asset, a) in &self.assets {
            digest(asset)?;
            if Some(&hex::encode(a.writable.frontier_root()?)) != a.writable.anchors.back() {
                return Err("invalid finalized frontier".into());
            }
        }
        Ok(())
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Recovery {
    pub version: u8,
    seed: String,
    pub account: u32,
    pub first: u32,
    pub count: u32,
    pub birthday: Point,
}
#[derive(Serialize, Deserialize)]
struct Note {
    index: u32,
    key: u32,
    value: u64,
    blind: String,
    epoch: u64,
    asset: String,
}
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
enum Phase {
    Prepared,
    // Older wallets may already have disclosed their pending proof.
    #[default]
    Submitted,
    Final,
    Replaced,
}

#[derive(Serialize, Deserialize)]
struct Pending {
    payment: PqPayment,
    asset: String,
    delta: i128,
    serials: [String; 2],
    #[serde(default)]
    phase: Phase,
    #[serde(default)]
    conflict_final: bool,
    #[serde(default)]
    shared_input: Option<String>,
    #[serde(default)]
    other_shared_input: Option<String>,
    #[serde(default)]
    supersedes: Vec<String>,
    #[serde(default)]
    order_id: Option<String>,
    #[serde(default)]
    review_terms: Option<Value>,
    #[serde(default)]
    migration: Option<String>,
}
// This local record has no conversion to a submittable action.
#[derive(Serialize, Deserialize)]
struct LegacyPending {
    payment: Value,
    asset: String,
    serials: [String; 2],
    delta: i128,
    #[serde(flatten)]
    other: BTreeMap<String, Value>,
}

impl LegacyPending {
    fn check_retired(&self) -> Result<()> {
        use base64::{engine::general_purpose::STANDARD, Engine};
        let body = self.payment["body"]
            .as_str()
            .ok_or("invalid legacy payment")?;
        if body.len() > pq::ARCHIVE_LIMIT.div_ceil(3) * 4 {
            return Err("oversize legacy payment".into());
        }
        let wire = STANDARD.decode(body)?;
        if wire.len() < 72
            || wire.len() > pq::ARCHIVE_LIMIT
            || &wire[..6] != b"PFPQ\x01\x01"
            || !matches!(wire[6], 0 | 2)
            || wire[71] != 1
            || wire[7..55] == [0; 48]
            || hex::encode(&wire[7..55]) != self.asset
        {
            return Err("invalid legacy payment".into());
        }
        for sn in &self.serials {
            digest(sn)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyRingExhaustedError {
    pub first: u32,
    pub count: u32,
    pub next_offset: u32,
}

impl std::fmt::Display for KeyRingExhaustedError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "wallet change key range exhausted (first {}, count {}, next offset {})",
            self.first, self.count, self.next_offset
        )
    }
}

impl std::error::Error for KeyRingExhaustedError {}

#[derive(Serialize, Deserialize)]
pub struct Wallet {
    pub recovery: Recovery,
    pub point: Point,
    trees: BTreeMap<String, BTreeMap<u64, History>>,
    notes: BTreeMap<String, Note>,
    // Old wallet file format. Imported conservatively on open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pending: Option<LegacyPending>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    quarantined: Option<LegacyPending>,
    #[serde(default)]
    attempts: BTreeMap<String, Pending>,
    #[serde(default)]
    latest: Option<String>,
    /// Offset for the next Shield or change note. The count marks exhaustion.
    #[serde(default)]
    next_change_offset: u32,
}
impl Recovery {
    pub fn new(birthday: Point, account: u32, first: u32, count: u32) -> Result<Self> {
        let mut seed = [0; 48];
        OsRng.fill_bytes(&mut seed);
        Self::from_seed(seed, birthday, account, first, count)
    }
    pub fn from_seed(
        seed: [u8; 48],
        birthday: Point,
        account: u32,
        first: u32,
        count: u32,
    ) -> Result<Self> {
        let r = Self {
            version: 1,
            seed: hex::encode(seed),
            birthday,
            account,
            first,
            count,
        };
        r.validate()?;
        Ok(r)
    }
    fn validate(&self) -> Result<()> {
        if self.version != 1
            || !(1..=256).contains(&self.count)
            || self.first.checked_add(self.count - 1).is_none()
        {
            return Err("invalid recovery range or version".into());
        }
        digest(&self.seed)?;
        self.birthday.validate()
    }
    fn key(&self, index: u32) -> Result<ShieldedWallet> {
        if index < self.first || index - self.first >= self.count {
            return Err("address outside backed-up range".into());
        }
        Ok(keys::derive(
            &digest(&self.seed)?,
            &self.birthday.network,
            self.account,
            index,
        )?)
    }
}
impl Wallet {
    pub fn restore(r: Recovery) -> Result<Self> {
        r.validate()?;
        let mut trees = BTreeMap::new();
        for (asset, state) in &r.birthday.assets {
            trees.insert(
                asset.clone(),
                BTreeMap::from([(
                    state.epoch,
                    History {
                        start: state.writable.clone(),
                        leaves: vec![],
                        terminal: None,
                    },
                )]),
            );
        }
        Ok(Self {
            point: r.birthday.clone(),
            recovery: r,
            trees,
            notes: Default::default(),
            pending: None,
            quarantined: None,
            attempts: BTreeMap::new(),
            latest: None,
            next_change_offset: 0,
        })
    }
    // Stage the cursor alongside the address. Commit only with a verified payment.
    fn next_own_stealth_address(&self, allow_reuse: bool) -> Result<(StealthAddress, u32)> {
        let first = self.recovery.first;
        let count = self.recovery.count;
        let next_offset = self.next_change_offset;
        let (offset, next) = if next_offset < count {
            (next_offset, next_offset + 1)
        } else if allow_reuse && count > 0 {
            // Cycle in the exhausted range so consent only covers this order.
            let reuse_offset = (next_offset - count) % count;
            (
                reuse_offset,
                count.saturating_add((reuse_offset + 1) % count),
            )
        } else {
            return Err(Box::new(KeyRingExhaustedError {
                first,
                count,
                next_offset,
            }));
        };
        Ok((self.recovery.key(first + offset)?.stealth_address(), next))
    }
    pub fn address(&self, index: u32) -> Result<String> {
        Ok(keys::address(
            &self.point.network,
            &self.recovery.key(index)?.stealth_address(),
        )?)
    }
    pub fn import_pending(&mut self) -> Result<bool> {
        if let Some(record) = &self.pending {
            let pending: Pending = match serde_json::from_slice(&serde_json::to_vec(record)?) {
                Ok(pending) => pending,
                Err(_) if self.quarantined.is_none() => {
                    record.check_retired()?;
                    self.quarantined = self.pending.take();
                    return Ok(true);
                }
                Err(error) => return Err(error.into()),
            };
            let action = postfiat_types::ShieldedAction::PqPaymentV1(pending.payment.clone());
            let hash = postfiat_types::private_action_hash(&action)?;
            self.latest = Some(hash.clone());
            self.attempts.insert(hash, pending);
            self.pending = None;
            return Ok(true);
        }
        Ok(false)
    }
    pub fn balance(&self) -> Value {
        let mut totals = BTreeMap::<&str, i128>::new();
        for n in self.notes.values() {
            *totals.entry(&n.asset).or_default() += i128::from(n.value);
        }
        let delta = self
            .latest
            .as_ref().and_then(|id| self.attempts.get(id))
            .filter(|p| matches!(p.phase, Phase::Prepared | Phase::Submitted))
            .map(|p| json!({"asset":p.asset,"delta":p.delta,"after_pending":totals.get(p.asset.as_str()).copied().unwrap_or(0)+p.delta}));
        let attempts: Vec<_> = self
            .attempts
            .iter()
            .map(|(id, p)| json!({"action_hash":id,"phase":p.phase,"asset":p.asset,
                "unresolved":!p.conflict_final,"supersedes":p.supersedes,"unknown_order":!p.conflict_final && p.order_id.is_none() && p.payment.parts().is_ok_and(|parts| parts.0.mode != Mode::Shield)}))
            .collect();
        json!({"quarantined":self.quarantined.as_ref().map(|p| json!({"asset":p.asset, "message":"Retired issued spend saved locally. Check finalized history and the original order before making another payment."})), "attempts":attempts,"finalized":totals,"pending":delta,"height":self.point.height,"pairs":self.point.pairs,"keys":self.recovery.count,
            "key_ring_exhausted": self.next_change_offset >= self.recovery.count.max(1)})
    }
    pub fn sync(&mut self, target: Point, rows: &Path) -> Result<Value> {
        let mut reader = BufReader::new(private_file(rows)?);
        let mut line = String::new();
        let mut page_rows = Vec::new();
        while {
            line.clear();
            reader.by_ref().take(1_048_577).read_line(&mut line)? != 0
        } {
            if line.len() > 1_048_576 {
                return Err("oversize public page".into());
            }
            let pairs: Vec<PqPair> = serde_json::from_str(&line)?;
            if pairs.is_empty() {
                return Err("empty intermediate page".into());
            }
            page_rows.push(pairs);
        }
        self.sync_pages(target, &page_rows)
    }
    pub fn sync_pages(&mut self, target: Point, page_rows: &[Vec<PqPair>]) -> Result<Value> {
        self.import_pending()?;
        target.validate()?;
        if target.network != self.point.network
            || target.height < self.point.height
            || (target.height == self.point.height
                && (target.state_root != self.point.state_root
                    || target.block_hash != self.point.block_hash))
        {
            return Err("checkpoint identity mismatch".into());
        }
        let keys = (self.recovery.first..=self.recovery.first + (self.recovery.count - 1))
            .map(|i| Ok((i, self.recovery.key(i)?)))
            .collect::<Result<Vec<_>>>()?;
        let mut scanned = 0;
        let mut trial_time = std::time::Duration::ZERO;
        let mut pages = 0;
        // Stage only changes since the checkpoint. A truncated page or invalid
        // root must not release reservations, even for an in-memory caller.
        let mut point = self.point.clone();
        let mut appended = BTreeMap::<(String, u64), History>::new();
        // Include older wallets and notes spent later in this same scan.
        let after_key = |key: u32| {
            key.checked_sub(self.recovery.first)
                .map(|i| i.saturating_add(1))
        };
        let mut observed_next = self
            .notes
            .values()
            .filter_map(|note| after_key(note.key))
            .max();
        let mut note_changes = BTreeMap::new();
        let mut resolutions = BTreeMap::new();
        for pairs in page_rows {
            if pairs.is_empty() {
                return Err("empty intermediate page".into());
            }
            let last = postfiat_rpc_sdk::validate_pq_pairs(pairs, &point.last_page, target.height)?;
            for pair in pairs {
                if pair.height <= self.recovery.birthday.height
                    || pair.height < point.height
                    || point.pairs >= target.pairs
                {
                    return Err("pair out of coverage".into());
                }
                let terminal = crate::tree::advance(
                    point.assets.entry(pair.asset.clone()).or_default(),
                    pair,
                )?;
                let base_count = self
                    .trees
                    .get(&pair.asset)
                    .and_then(|epochs| epochs.get(&pair.epoch))
                    .map_or(0, History::count);
                let history = appended
                    .entry((pair.asset.clone(), pair.epoch))
                    .or_default();
                let position = base_count + history.leaves.len();
                if position != pair.first_index as usize || position > PQ_CAPACITY as usize - 2 {
                    return Err("output position mismatch".into());
                }
                for serial in &pair.serials {
                    if self.notes.contains_key(serial) || note_changes.contains_key(serial) {
                        note_changes.insert(serial.clone(), None);
                    }
                }
                for (id, attempt) in &self.attempts {
                    if attempt.conflict_final
                        || resolutions.contains_key(id)
                        || !attempt.serials.iter().any(|sn| pair.serials.contains(sn))
                    {
                        continue;
                    }
                    let (_, _, wire) = attempt.payment.parts()?;
                    let matches = attempt.serials == pair.serials
                        && pair.outputs[0].commitment == hex::encode(&wire[208..256])
                        && pair.outputs[1].commitment == hex::encode(&wire[256..304]);
                    let phase = if matches {
                        Phase::Final
                    } else {
                        Phase::Replaced
                    };
                    resolutions.insert(id.clone(), phase);
                }
                for output in &pair.outputs {
                    let coin = digest(&output.commitment)?;
                    let envelope = output.envelope()?.try_into().map_err(|_| "envelope size")?;
                    let start = Instant::now();
                    for (i, k) in &keys {
                        if let Some((value, blind)) = k.try_scan_output(&coin, &envelope) {
                            if value > 0 {
                                observed_next = observed_next.max(after_key(*i));
                                note_changes.insert(
                                    hex::encode(nullifier(&k.r_pk, &coin)),
                                    Some(Note {
                                        index: (base_count + history.leaves.len()) as u32,
                                        key: *i,
                                        value,
                                        blind: hex::encode(blind),
                                        epoch: pair.epoch,
                                        asset: pair.asset.clone(),
                                    }),
                                );
                            }
                            break;
                        }
                    }
                    trial_time += start.elapsed();
                    scanned += 1;
                    history.leaves.push(output.commitment.clone());
                }
                history.terminal = terminal;
                point.height = pair.height;
                point.pairs += 1;
            }
            point.last_page = last;
            pages += 1;
        }
        if target.pairs != point.pairs || target.last_page != point.last_page {
            return Err("incomplete public history".into());
        }
        if target.assets.len() != point.assets.len() {
            return Err("asset coverage mismatch".into());
        }
        for (asset, a) in &target.assets {
            let rebuilt = point.assets.get(asset).ok_or("missing asset")?;
            if rebuilt.epoch != a.epoch
                || rebuilt.writable != a.writable
                || rebuilt.frozen_epochs_root != a.frozen_epochs_root
            {
                return Err("finalized root mismatch".into());
            }
        }
        for ((asset, epoch), mut addition) in appended {
            let history = self
                .trees
                .entry(asset)
                .or_default()
                .entry(epoch)
                .or_default();
            history.leaves.append(&mut addition.leaves);
            history.terminal = addition.terminal;
        }
        for (serial, change) in note_changes {
            if let Some(note) = change {
                self.notes.insert(serial, note);
            } else {
                self.notes.remove(&serial);
            }
        }
        for (id, phase) in resolutions {
            let attempt = self.attempts.get_mut(&id).expect("scanned wallet attempt");
            attempt.phase = phase;
            attempt.conflict_final = true;
        }
        self.next_change_offset = self.next_change_offset.max(observed_next.unwrap_or(0));
        self.point = target;
        Ok(
            json!({"height":self.point.height,"keys":keys.len(),"pages":pages,"outputs":scanned,"trial_seconds":trial_time.as_secs_f64(),"lag_at_snapshot":0}),
        )
    }
    pub fn submitted(&mut self, hash: &str) -> Result<()> {
        let attempt = self.attempts.get_mut(hash).ok_or("unknown payment")?;
        if attempt.phase == Phase::Prepared {
            attempt.phase = Phase::Submitted;
        }
        Ok(())
    }
    pub fn saved_review(&self, id: &str, entered: Option<&Value>) -> Result<Value> {
        use sha2::{Digest, Sha384};
        let p = self.attempts.get(id).ok_or("unknown payment")?;
        let (public, _, inner) = p.payment.parts()?;
        let net = &self.point.network;
        let chain = pq::Chain {
            id: &net.chain_id,
            genesis: net.genesis()?,
            protocol: net.protocol_version,
        };
        let mut raw = Sha384::new();
        raw.update(b"PFT-SH-TXCTX-V3");
        raw.update(&inner[..pq::UNSIGNED_HEADER_LEN]);
        let statement_id = hex::encode(public.statement_context(chain, raw.finalize().into()));
        let terms = if let Some(terms) = &p.review_terms {
            terms.clone()
        } else {
            // Old internal wires expose neither private output. Where possible
            // authenticate the user's recollection with the original order ID.
            let atoms = |start| u64::from_le_bytes(inner[start..start + 8].try_into().unwrap());
            let mut amount = match public.mode {
                Mode::Internal => None,
                Mode::Shield => Some(atoms(56)),
                Mode::Exit => Some(atoms(64)),
            };
            let mut recipient =
                (public.mode == Mode::Exit).then(|| format!("pf{}", hex::encode(&inner[84..104])));
            if public.mode == Mode::Internal && p.order_id.is_some() {
                if let Some(entered) = entered {
                    let n = entered["amount"]
                        .as_str()
                        .ok_or("enter the original amount")?
                        .parse::<u64>()?;
                    recipient = Some(
                        entered["recipient"]
                            .as_str()
                            .ok_or("enter the original recipient")?
                            .to_owned(),
                    );
                    let order = serde_json::to_vec(&(public.mode, &p.asset, n, &recipient))?;
                    if p.order_id.as_deref()
                        != Some(&postfiat_crypto_provider::hash_hex(
                            "postfiat.wallet.payment-order.v1",
                            &order,
                        ))
                    {
                        return Err("amount or recipient differs from the saved order".into());
                    }
                    amount = Some(n);
                }
            }
            json!({"mode":public.mode,"asset":p.asset,"amount":amount.map(|n| n.to_string()),
                "recipient":recipient,"fee":public.public_fee.checked_add(atoms(104)).ok_or("invalid payment fee")?.to_string(),
                "payer":public.account.as_ref().map(|a| format!("pf{}",hex::encode(a.id))),
                "sequence":public.account.as_ref().map(|a| a.sequence.to_string()),"migration":false,
                "needs_original":public.mode == Mode::Internal && p.order_id.is_some() && amount.is_none()})
        };
        Ok(
            json!({"action":self.prepared(Some(id))?,"terms":terms,"statement_id":statement_id,"migration":p.migration}),
        )
    }

    pub fn prepared(&self, hash: Option<&str>) -> Result<Value> {
        let id = hash
            .or(self.latest.as_deref())
            .ok_or("no pending payment")?;
        let p = self.attempts.get(id).ok_or("unknown payment")?;
        Ok(serde_json::to_value(
            postfiat_types::ShieldedAction::PqPaymentV1(p.payment.clone()),
        )?)
    }
}

#[derive(Deserialize)]
pub struct Order {
    /// Explicit consent to wrap an exhausted change-key range.
    #[serde(default)]
    pub allow_key_reuse: bool,
    #[serde(default)]
    pub replace: Option<String>,
    #[serde(default)]
    pub different_payment: bool,
    #[serde(default)]
    pub also_replace: Option<String>,
    #[serde(default)]
    pub migration: Option<String>,
    pub mode: Mode,
    pub asset: String,
    pub amount: u64,
    pub fee: u64,
    pub recipient: Option<String>,
    pub payer: Option<String>,
    pub account_key: Option<std::path::PathBuf>,
    pub sequence: Option<u64>,
}
#[derive(Deserialize)]
struct SigningKey {
    public_key_hex: String,
    private_key_hex: String,
}
impl Wallet {
    pub fn prove(&mut self, o: Order) -> Result<Value> {
        self.prove_with_key(o, None)
    }
    pub fn prove_with_key(&mut self, o: Order, inline_key: Option<(&str, &str)>) -> Result<Value> {
        self.import_pending()?;
        if o.also_replace.is_some() && (o.replace.is_none() || o.also_replace == o.replace) {
            return Err("select two distinct payments for joint recovery".into());
        }
        let supersedes: Vec<_> = o.replace.iter().chain(&o.also_replace).cloned().collect();
        let mut required = Vec::new();
        let mut parent_inputs = Vec::new();
        for id in &supersedes {
            let p = self.attempts.get(id).ok_or("unknown replacement payment")?;
            if o.mode == Mode::Shield
                || p.payment.parts()?.0.mode == Mode::Shield
                || p.conflict_final
                || p.asset != o.asset
            {
                return Err("replacement requires an unresolved spend of the same asset".into());
            }
            let mut pins: Vec<_> = p
                .shared_input
                .iter()
                .chain(&p.other_shared_input)
                .cloned()
                .collect();
            if pins.is_empty() {
                let sn = p
                    .serials
                    .iter()
                    .filter_map(|sn| self.notes.get(sn).map(|n| (n.value, sn)))
                    .max_by_key(|(value, _)| *value)
                    .ok_or("replacement input is spent")?
                    .1;
                pins.push(sn.clone());
            }
            for sn in &pins {
                if !required.contains(sn) {
                    required.push(sn.clone());
                }
            }
            parent_inputs.push(pins);
        }
        if required.len() > 2 {
            return Err("these groups require more than two distinct inputs".into());
        }
        let conflicts = |id: &String, p: &Pending| {
            supersedes.contains(id) || p.serials.iter().any(|sn| required.contains(sn))
        };
        // Retrying the same CLI command after a lost reply must not silently
        // create a second transfer from other funded notes.
        let order_id = if o.mode == Mode::Shield {
            None
        } else {
            let terms = serde_json::to_vec(&(o.mode, &o.asset, o.amount, &o.recipient))?;
            Some(postfiat_crypto_provider::hash_hex(
                "postfiat.wallet.payment-order.v1",
                &terms,
            ))
        };
        if order_id.is_some() && !o.different_payment {
            if self.quarantined.as_ref().is_some_and(|p| {
                p.asset == o.asset && p.serials.iter().any(|sn| self.notes.contains_key(sn))
            }) {
                return Err("Retired issued spend is quarantined. Check its original order and confirm this is a different payment.".into());
            }
            for (id, p) in &self.attempts {
                if p.asset == o.asset
                    && !p.conflict_final
                    && p.order_id.is_none()
                    && p.payment.parts()?.0.mode != Mode::Shield
                    && !conflicts(id, p)
                {
                    return Err(format!("Imported spend {id} is unresolved. Retry its bytes, select it for a replacement sharing an input, or confirm this is a different payment.").into());
                }
            }
        }
        if let Some((id, _)) = self.attempts.iter().find(|(id, attempt)| {
            order_id.is_some()
                && attempt.order_id == order_id
                && !attempt.conflict_final
                && !conflicts(id, attempt)
        }) {
            return Err(format!(
                "matching payment {id} is unresolved; retry its bytes or select it for replacement"
            )
            .into());
        }
        if o.amount == 0 || o.fee == 0 {
            return Err("amount and network fee must be positive".into());
        }
        let asset = digest(&o.asset)?;
        if hex::encode(asset) != o.asset {
            return Err("asset ID must use canonical lowercase hex".into());
        }
        let issued = asset != [0; 48];
        let public = o.mode == Mode::Shield;
        let public_fee = if issued && public { o.fee } else { 0 };
        let inner_fee = o.fee - public_fee;
        let net = &self.point.network;
        let chain = pq::Chain {
            id: &net.chain_id,
            genesis: net.genesis()?,
            protocol: net.protocol_version,
        };
        let recipient = match o.mode {
            Mode::Internal => Some(keys::decode(
                net,
                o.recipient.as_deref().ok_or("missing receive address")?,
            )?),
            _ => None,
        };
        let dest = if o.mode == Mode::Exit {
            pq::destination(o.recipient.as_deref().ok_or("missing public recipient")?)?
        } else {
            [0; 32]
        };
        let signing = match (&o.account_key, inline_key, &o.payer, o.sequence, public) {
            (Some(path), None, Some(payer), Some(seq), true) if seq > 0 => {
                let key: SigningKey = serde_json::from_reader(private_file(path)?.take(32768))
                    .map_err(|_| "invalid local signing key")?;
                let pk = hex::decode(key.public_key_hex)?;
                if address_from_public_key(&pk) != *payer {
                    return Err("public payer mismatch".into());
                }
                Some((
                    pq::Account {
                        id: pq::destination(payer)?[12..].try_into()?,
                        sequence: seq,
                        public_key: Box::new(pk.try_into().map_err(|_| "invalid payer key")?),
                    },
                    hex::decode(key.private_key_hex)?,
                ))
            }
            (None, Some((public_key_hex, private_key_hex)), Some(payer), Some(seq), true)
                if seq > 0 =>
            {
                let pk = hex::decode(public_key_hex)?;
                if address_from_public_key(&pk) != *payer {
                    return Err("public payer mismatch".into());
                }
                Some((
                    pq::Account {
                        id: pq::destination(payer)?[12..].try_into()?,
                        sequence: seq,
                        public_key: Box::new(pk.try_into().map_err(|_| "invalid payer key")?),
                    },
                    hex::decode(private_key_hex)?,
                ))
            }
            (None, None, None, None, false) => None,
            _ => {
                return Err(
                    "supply exactly the required public payer, signing key and next sequence"
                        .into(),
                )
            }
        };
        let mint = if o.mode == Mode::Shield { o.amount } else { 0 };
        let exit = if o.mode == Mode::Exit { o.amount } else { 0 };
        let spend = if mint > 0 {
            0
        } else {
            o.amount.checked_add(inner_fee).ok_or("amount overflow")?
        };
        let mut selected = vec![];
        let mut epoch = self.point.assets.get(&o.asset).map_or(0, |a| a.epoch);
        if spend > 0 {
            let mut groups = BTreeMap::<u64, Vec<&Note>>::new();
            let shared = required
                .iter()
                .map(|sn| self.notes.get(sn).ok_or("replacement input is spent"))
                .collect::<std::result::Result<Vec<_>, _>>()?;
            for (sn, n) in self.notes.iter().filter(|(_, n)| n.asset == o.asset) {
                if self
                    .quarantined
                    .as_ref()
                    .is_some_and(|p| p.serials.contains(sn))
                {
                    continue;
                }
                if required.contains(sn) {
                    groups.entry(n.epoch).or_default();
                } else if !self
                    .attempts
                    .iter()
                    .any(|(id, p)| !p.conflict_final && !conflicts(id, p) && p.serials.contains(sn))
                {
                    groups.entry(n.epoch).or_default().push(n);
                }
            }
            for (e, mut notes) in groups {
                if shared.iter().any(|n| n.epoch != e) {
                    continue;
                }
                notes.sort_by_key(|n| std::cmp::Reverse(n.value));
                notes.splice(0..0, shared.iter().copied());
                notes.truncate(2);
                if notes.iter().map(|n| u128::from(n.value)).sum::<u128>() >= u128::from(spend) {
                    if required.len() < 2 && notes[0].value >= spend {
                        notes.truncate(1);
                    }
                    selected = notes;
                    epoch = e;
                    break;
                }
            }
            if selected.is_empty() {
                return Err("insufficient funds in two notes sharing an epoch".into());
            }
        }
        let empty = History::default();
        let h = self
            .trees
            .get(&o.asset)
            .and_then(|t| t.get(&epoch))
            .unwrap_or(&empty);
        let opening_root = pq::PqEpoch::default();
        let root = h
            .terminal
            .as_ref()
            .or_else(|| {
                self.point
                    .assets
                    .get(&o.asset)
                    .and_then(|a| a.writable.anchors.back())
            })
            .unwrap_or_else(|| opening_root.anchors.back().unwrap());
        let tree = h.tree(digest(root)?);
        let mut inputs = [SpendInput::Dummy, SpendInput::Dummy];
        let mut total = u128::from(mint);
        for (slot, n) in inputs.iter_mut().zip(selected) {
            *slot = SpendInput::Real {
                leaf_index: n.index as usize,
                spend_secret: self.recovery.key(n.key)?.spend_secret,
                value: n.value,
                r_blind: hex::decode(&n.blind)?
                    .try_into()
                    .map_err(|_| "invalid opening")?,
            };
            total += u128::from(n.value);
        }
        let value = match o.mode {
            Mode::Shield => {
                if mint <= inner_fee {
                    return Err("mint must exceed network fee".into());
                }
                mint - inner_fee
            }
            Mode::Internal => o.amount,
            Mode::Exit => 0,
        };
        let change = u64::try_from(
            total
                .checked_sub(u128::from(value) + u128::from(exit) + u128::from(inner_fee))
                .ok_or("invalid payment balance")?,
        )?;
        // Randomly shuffle both input slots and output slots so 1-input spends never
        // leak real-vs-dummy slot positions on-chain.
        if OsRng.next_u32() & 1 == 1 {
            inputs.swap(0, 1);
        }
        // A Shield has no change. An Exit has no private recipient. Neither
        // dummy output needs to be recoverable from the backed-up keys.
        let dummy = || ShieldedWallet::from_seed(&mut OsRng).stealth_address();
        let (own, next_offset) = if public || change > 0 {
            self.next_own_stealth_address(o.allow_key_reuse)?
        } else {
            (dummy(), self.next_change_offset)
        };
        let mut outs = if public {
            [(own, value), (dummy(), 0)]
        } else {
            [(recipient.unwrap_or_else(dummy), value), (own, change)]
        };
        if OsRng.next_u32() & 1 == 1 {
            outs.swap(0, 1);
        }
        let terms = Terms {
            mode: o.mode,
            asset,
            epoch,
            public_fee,
            account: signing.as_ref().map(|(a, _)| a.clone()),
        };
        let [i0, i1] = inputs;
        let start = Instant::now();
        let (tx, b0, b1) = create_profiled_tx(
            &tree,
            i0,
            i1,
            &outs[0].0,
            outs[0].1,
            &outs[1].0,
            outs[1].1,
            mint,
            exit,
            dest,
            inner_fee,
            None,
            Some(&|raw| terms.statement_context(chain, raw)),
            &mut OsRng,
        )
        .map_err(|_| "local proof construction failed")?;
        let seconds = start.elapsed().as_secs_f64();
        let inner = tx.to_bytes();
        let payment = match signing {
            Some((_, sk)) => sign_l1_shield(
                chain,
                &terms,
                &inner,
                mint,
                inner_fee,
                [
                    ShieldOutputIntent {
                        owner: &outs[0].0.addr,
                        value: outs[0].1,
                        blinder: &b0,
                        envelope: &tx.env0,
                    },
                    ShieldOutputIntent {
                        owner: &outs[1].0.addr,
                        value: outs[1].1,
                        blinder: &b1,
                        envelope: &tx.env1,
                    },
                ],
                &sk,
            )?,
            None => PqPayment::encode(&terms, None, &inner)?,
        };
        verify_l1(&payment, chain).map_err(|_| "local L1 proof verification failed")?;
        let self_pay = o.mode == Mode::Internal
            && (self.recovery.first..=self.recovery.first + (self.recovery.count - 1))
                .any(|i| self.address(i).ok().as_ref() == o.recipient.as_ref());
        let delta = match o.mode {
            Mode::Shield => i128::from(value),
            Mode::Internal if self_pay => -i128::from(inner_fee),
            _ => -i128::from(spend),
        };
        let hash = postfiat_types::private_action_hash(
            &postfiat_types::ShieldedAction::PqPaymentV1(payment.clone()),
        )?;
        let statement_id = hex::encode(terms.statement_context(chain, tx.statement().tx_ctx));
        let serials = [hex::encode(tx.sn0), hex::encode(tx.sn1)];
        if !required.iter().all(|sn| serials.contains(sn)) {
            return Err("replacement lacks a required shared input".into());
        }
        self.next_change_offset = next_offset;
        for (id, pins) in supersedes.iter().zip(parent_inputs) {
            let parent = self.attempts.get_mut(id).expect("validated replacement");
            parent.shared_input = pins.first().cloned();
            parent.other_shared_input = pins.get(1).cloned();
            parent.phase = Phase::Replaced;
        }
        let mut review_terms = json!({"mode":o.mode,"asset":o.asset,"amount":o.amount.to_string(),
            "fee":o.fee.to_string(),"recipient":o.recipient,"payer":o.payer,
            "sequence":o.sequence.map(|n| n.to_string()),"migration":o.migration.is_some()});
        if let Some(id) = &o.replace {
            review_terms["replace"] = json!(id);
        }
        if let Some(id) = &o.also_replace {
            review_terms["also_replace"] = json!(id);
        }
        if o.different_payment {
            review_terms["different_payment"] = json!(true);
        }
        if o.allow_key_reuse {
            review_terms["allow_key_reuse"] = json!(true);
        }
        self.latest = Some(hash.clone());
        self.attempts.insert(
            hash.clone(),
            Pending {
                phase: Phase::Prepared,
                conflict_final: false,
                shared_input: required.first().cloned(),
                other_shared_input: required.get(1).cloned(),
                supersedes,
                order_id,
                review_terms: Some(review_terms),
                migration: o.migration,
                payment,
                asset: o.asset,
                delta,
                serials,
            },
        );
        Ok(json!({"prove_seconds":seconds,"action_hash":hash,"statement_id":statement_id}))
    }
}
