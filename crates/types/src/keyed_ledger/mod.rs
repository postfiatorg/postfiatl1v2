//! Identity-keyed projection of the existing LedgerState.
mod certificates;
mod identity;
mod order;
mod tracked;
use super::LedgerState;
pub use identity::LedgerRecord;
pub(crate) use identity::{fence_key, pair_key};
pub use order::ORDER_FIELDS;
use serde::{de::DeserializeOwned, Serialize};
use std::{collections::BTreeMap, io, sync::Arc};
pub use tracked::{CollectionVersion, LedgerMap, LedgerOption, LedgerVec};

pub type Rows = imbl::OrdMap<Vec<u8>, Vec<u8>>;
pub type Changes = BTreeMap<Vec<u8>, Option<Vec<u8>>>;

fn bad(reason: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}
fn encode<T: Serialize>(value: &T) -> io::Result<Vec<u8>> {
    Ok(serde_json::to_vec(value)?)
}
pub(crate) fn read<T: DeserializeOwned + Serialize>(raw: &[u8]) -> io::Result<T> {
    let value: T = serde_json::from_slice(raw)?;
    if encode(&value)? != raw {
        return Err(bad("noncanonical ledger row value"));
    }
    Ok(value)
}
fn key(tag: u8, suffix: &[u8]) -> Vec<u8> {
    let mut k = Vec::with_capacity(1 + suffix.len());
    k.push(tag);
    k.extend_from_slice(suffix);
    k
}
trait Field {
    fn attached(&self, _: &Arc<()>, _: u8) -> bool {
        false
    }

    fn all(&self, tag: u8, out: &mut Rows) -> io::Result<()>;
    fn restore(&mut self, suffix: &[u8], value: &[u8]) -> io::Result<()>;
    fn arm_field(&mut self, epoch: &Arc<()>, tag: u8);
    fn changes(&self, tag: u8, mirror: &Mirror, out: &mut Changes) -> io::Result<()>;
}
fn replaced(field: &impl Field, tag: u8, mirror: &Mirror, out: &mut Changes) -> io::Result<()> {
    // An entire collection can arrive by assignment or deserialization. Only
    // that namespace needs comparing. This also detects swapping two fields.
    let mut current = Rows::new();
    field.all(tag, &mut current)?;
    mirror.compare_namespace(tag, &current, out);
    for (k, v) in current {
        mirror.compare(k, Some(v), out);
    }
    Ok(())
}
impl<T: LedgerRecord> Field for LedgerVec<T> {
    fn all(&self, tag: u8, out: &mut Rows) -> io::Result<()> {
        for value in self {
            value.write_rows(tag, out)?;
        }
        Ok(())
    }
    fn restore(&mut self, suffix: &[u8], value: &[u8]) -> io::Result<()> {
        let record: T = read(value)?;
        if record.identity()? != suffix {
            return Err(bad("wrong record identity"));
        }
        self.push(record);
        Ok(())
    }
    fn attached(&self, epoch: &Arc<()>, tag: u8) -> bool {
        self.touched(epoch, tag).is_some()
    }
    fn arm_field(&mut self, epoch: &Arc<()>, tag: u8) {
        self.arm(epoch, tag);
    }
    fn changes(&self, tag: u8, mirror: &Mirror, out: &mut Changes) -> io::Result<()> {
        let Some((slots, old)) = self.edits(&mirror.epoch, tag) else {
            let mut current = Rows::new();
            self.all(tag, &mut current)?;
            mirror.compare_namespace(tag, &current, out);
            for (k, v) in current {
                mirror.compare_record(k, v, out)?;
            }
            return Ok(());
        };
        let mut current = Rows::new();
        for &slot in slots {
            self[slot].write_rows(tag, &mut current)?;
        }
        for k in old {
            if !current.contains_key(k) {
                mirror.compare(k.clone(), None, out);
            }
        }
        for (k, v) in current {
            if k[0] != certificates::BODY && mirror.rows.contains_key(&k) && !old.contains(&k) {
                return Err(bad("duplicate ledger record identity"));
            }
            mirror.compare_record(k, v, out)?;
        }
        Ok(())
    }
}
impl<T: Clone + Serialize + DeserializeOwned> Field for LedgerMap<T> {
    fn all(&self, tag: u8, out: &mut Rows) -> io::Result<()> {
        for (k, v) in self.iter() {
            out.insert(key(tag, k.as_bytes()), encode(v)?);
        }
        Ok(())
    }
    fn restore(&mut self, suffix: &[u8], value: &[u8]) -> io::Result<()> {
        let k = std::str::from_utf8(suffix).map_err(|_| bad("invalid ledger map key"))?;
        self.insert(k.to_owned(), read(value)?);
        Ok(())
    }
    fn attached(&self, epoch: &Arc<()>, tag: u8) -> bool {
        self.touched(epoch, tag).is_some()
    }
    fn arm_field(&mut self, epoch: &Arc<()>, tag: u8) {
        self.arm(epoch, tag);
    }
    fn changes(&self, tag: u8, mirror: &Mirror, out: &mut Changes) -> io::Result<()> {
        let Some(keys) = self.touched(&mirror.epoch, tag) else {
            return replaced(self, tag, mirror, out);
        };
        for k in keys {
            mirror.compare(
                key(tag, k.as_bytes()),
                self.get(k).map(encode).transpose()?,
                out,
            );
        }
        Ok(())
    }
}
// 0xff is not a UTF-8 map key. This marker distinguishes an active, empty
// index from the absent index on all historical ledgers.
const APPOINTMENTS_PRESENT: &[u8] = &[0xff];

impl Field for Option<LedgerMap<crate::root_accounts::KeyAppointment>> {
    fn all(&self, tag: u8, out: &mut Rows) -> io::Result<()> {
        if let Some(map) = self {
            if !cfg!(feature = "new-devnet-accounts") {
                return Err(bad("appointment rows require new-devnet-accounts"));
            }
            map.all(tag, out)?;
            out.insert(key(tag, APPOINTMENTS_PRESENT), Vec::new());
        }
        Ok(())
    }
    fn restore(&mut self, suffix: &[u8], value: &[u8]) -> io::Result<()> {
        if !cfg!(feature = "new-devnet-accounts") {
            return Err(bad("appointment rows require new-devnet-accounts"));
        }
        let map = self.get_or_insert_with(Default::default);
        if suffix == APPOINTMENTS_PRESENT {
            if !value.is_empty() {
                return Err(bad("invalid appointment index marker"));
            }
            Ok(())
        } else {
            map.restore(suffix, value)
        }
    }
    fn attached(&self, epoch: &Arc<()>, tag: u8) -> bool {
        self.as_ref().is_some_and(|map| map.attached(epoch, tag))
    }
    fn arm_field(&mut self, epoch: &Arc<()>, tag: u8) {
        if let Some(map) = self {
            map.arm_field(epoch, tag);
        }
    }
    fn changes(&self, tag: u8, mirror: &Mirror, out: &mut Changes) -> io::Result<()> {
        match self {
            Some(map) if map.attached(&mirror.epoch, tag) => map.changes(tag, mirror, out),
            None if !mirror.rows.contains_key(&key(tag, APPOINTMENTS_PRESENT)) => Ok(()),
            _ => replaced(self, tag, mirror, out),
        }
    }
}
// Scalar options occupy one row. Appointment maps keep each binding independently addressable.
trait Scalar: Serialize + DeserializeOwned {}
impl Scalar for u64 {}
impl Scalar for crate::FastPayRecoveryPolicyV1 {}
impl Scalar for crate::SolanaRouteState {}
impl Scalar for crate::root_accounts::ScheduledAccountParameters {}
impl Scalar for crate::root_accounts::ScheduledLaneControl {}

fn root_scalar_all<T: Scalar>(value: &Option<T>, tag: u8, out: &mut Rows) -> io::Result<()> {
    if let Some(v) = value {
        if !cfg!(feature = "new-devnet-accounts") {
            return Err(bad("root account rows require new-devnet-accounts"));
        }
        out.insert(vec![tag], encode(v)?);
    }
    Ok(())
}

fn root_scalar_restore<T: Scalar>(
    slot: &mut Option<T>,
    suffix: &[u8],
    value: &[u8],
) -> io::Result<()> {
    if !cfg!(feature = "new-devnet-accounts") {
        return Err(bad("root account rows require new-devnet-accounts"));
    }
    if !suffix.is_empty() {
        return Err(bad("invalid ledger option key"));
    }
    *slot = Some(read(value)?);
    Ok(())
}

fn root_scalar_changes<T: Scalar>(
    value: &Option<T>,
    tag: u8,
    mirror: &Mirror,
    out: &mut Changes,
) -> io::Result<()> {
    if value.is_some() && !cfg!(feature = "new-devnet-accounts") {
        return Err(bad("root account rows require new-devnet-accounts"));
    }
    mirror.compare(vec![tag], value.as_ref().map(encode).transpose()?, out);
    Ok(())
}

impl<T: Scalar> Field for Option<T> {
    fn all(&self, tag: u8, out: &mut Rows) -> io::Result<()> {
        if let Some(v) = self {
            out.insert(vec![tag], encode(v)?);
        }
        Ok(())
    }
    fn restore(&mut self, suffix: &[u8], value: &[u8]) -> io::Result<()> {
        if !suffix.is_empty() {
            return Err(bad("invalid ledger option key"));
        }
        *self = Some(read(value)?);
        Ok(())
    }
    fn arm_field(&mut self, _: &Arc<()>, _: u8) {}
    fn changes(&self, tag: u8, mirror: &Mirror, out: &mut Changes) -> io::Result<()> {
        mirror.compare(vec![tag], self.as_ref().map(encode).transpose()?, out);
        Ok(())
    }
}
impl<T: Scalar> Field for LedgerOption<T> {
    fn all(&self, tag: u8, out: &mut Rows) -> io::Result<()> {
        (**self).all(tag, out)
    }
    fn restore(&mut self, suffix: &[u8], value: &[u8]) -> io::Result<()> {
        let mut option = None;
        option.restore(suffix, value)?;
        *self = option.into();
        Ok(())
    }
    fn attached(&self, epoch: &Arc<()>, tag: u8) -> bool {
        self.touched(epoch, tag).is_some()
    }
    fn arm_field(&mut self, epoch: &Arc<()>, tag: u8) {
        self.arm(epoch, tag);
    }
    fn changes(&self, tag: u8, mirror: &Mirror, out: &mut Changes) -> io::Result<()> {
        if self
            .touched(&mirror.epoch, tag)
            .is_some_and(|keys| keys.is_empty())
        {
            return Ok(());
        }
        (**self).changes(tag, mirror, out)
    }
}

/// Byte image of the last projected ledger. The epoch binds per-field journals
/// to that exact parent. A branch from any older epoch is still diffed safely.
#[derive(Clone)]
pub struct Mirror {
    epoch: Arc<()>,
    rows: Rows,
    // Key and value bytes of `rows`, maintained on every publish.
    bytes: usize,
}
fn row_bytes(rows: &Rows) -> usize {
    rows.iter()
        .fold(0usize, |n, (k, v)| n.saturating_add(k.len() + v.len()))
}
impl Mirror {
    pub fn new(ledger: &mut LedgerState) -> io::Result<Self> {
        let rows = entries(ledger)?;
        let mirror = Self {
            epoch: Arc::new(()),
            bytes: row_bytes(&rows),
            rows,
        };
        arm(ledger, &mirror.epoch);
        Ok(mirror)
    }
    /// Decode and arm a ledger directly against already authenticated row bytes.
    pub fn from_rows(rows: Rows) -> io::Result<(LedgerState, Self)> {
        let mut ledger = decode(&rows)?;
        let mirror = Self {
            epoch: Arc::new(()),
            bytes: row_bytes(&rows),
            rows,
        };
        arm(&mut ledger, &mirror.epoch);
        Ok((ledger, mirror))
    }
    pub fn rows(&self) -> &Rows {
        &self.rows
    }
    /// Exact key and value bytes of the byte image, kept current without a
    /// scan. `Rows` is a persistent map: a clone of this mirror shares every
    /// unchanged row with it, so snapshots do not multiply these bytes.
    pub fn row_bytes(&self) -> usize {
        self.bytes
    }
    fn compare_namespace(&self, tag: u8, current: &Rows, out: &mut Changes) {
        for (k, _) in self
            .rows
            .range(vec![tag]..)
            .take_while(|(k, _)| k[0] == tag)
        {
            if !current.contains_key(k) {
                out.insert(k.clone(), None);
            }
        }
    }
    fn compare(&self, k: Vec<u8>, v: Option<Vec<u8>>, out: &mut Changes) {
        if self.rows.get(&k) != v.as_ref() {
            out.insert(k, v);
        }
    }
    fn compare_record(&self, k: Vec<u8>, v: Vec<u8>, out: &mut Changes) -> io::Result<()> {
        if k[0] == certificates::BODY {
            if let Some(existing) = self.rows.get(&k).or_else(|| out.get(&k)?.as_ref()) {
                if *existing != v {
                    return Err(bad("conflicting certificate bodies for digest"));
                }
                return Ok(());
            }
        }
        self.compare(k, Some(v), out);
        Ok(())
    }
    /// Sum the balances on the union of account identities changed by either
    /// child. Every other balance is identical on both sides of conservation.
    pub fn changed_account_totals(
        &self,
        before: &Changes,
        after: &Changes,
    ) -> io::Result<(u128, u128)> {
        let keys: std::collections::BTreeSet<_> = before
            .keys()
            .chain(after.keys())
            .filter(|key| key.first() == Some(&1))
            .collect();
        let balance = |changes: &Changes, key: &Vec<u8>| -> io::Result<u128> {
            let row = match changes.get(key) {
                Some(value) => value.as_ref(),
                None => self.rows.get(key),
            };
            row.map_or(Ok(0), |bytes| {
                read::<crate::Account>(bytes)?
                    .native_atoms()
                    .ok_or_else(|| bad("account supply overflow"))
            })
        };
        let mut totals = (0_u128, 0_u128);
        for key in keys {
            totals.0 = totals
                .0
                .checked_add(balance(before, key)?)
                .ok_or_else(|| bad("account supply overflow"))?;
            totals.1 = totals
                .1
                .checked_add(balance(after, key)?)
                .ok_or_else(|| bad("account supply overflow"))?;
        }
        Ok(totals)
    }

    /// Project a speculative child without advancing the published parent.
    pub fn pending(&self, ledger: &LedgerState) -> io::Result<Changes> {
        changes(ledger, self)
    }
    /// Use this on a durable block path. A cache miss must recover the authenticated
    /// parent and replay pending FastPay certificates, never arm the post-effect state.
    pub fn is_attached(&self, ledger: &LedgerState) -> bool {
        attached(ledger, &self.epoch)
    }

    pub fn pending_attached(&self, ledger: &LedgerState) -> io::Result<Changes> {
        if !attached(ledger, &self.epoch) {
            return Err(bad("detached ledger epoch"));
        }
        self.pending(ledger)
    }
    /// Advance an in-memory projection with no external durability requirement.
    pub fn advance(&mut self, ledger: &mut LedgerState) -> io::Result<Changes> {
        let delta = self.pending(ledger)?;
        Ok(self.publish(ledger, delta))
    }
    /// Publish the new projection only after the caller's durable commit succeeds.
    pub fn advance_after(
        &mut self,
        ledger: &mut LedgerState,
        submit: impl FnOnce(&Changes) -> io::Result<()>,
    ) -> io::Result<Changes> {
        self.advance_after_sized(ledger, |delta, _| submit(delta))
    }
    /// [`Mirror::advance_after`] that also gives the caller the exact
    /// [`Mirror::row_bytes`] this mirror will have once the delta is
    /// published, so that the size can be checked before the durable commit.
    pub fn advance_after_sized(
        &mut self,
        ledger: &mut LedgerState,
        submit: impl FnOnce(&Changes, usize) -> io::Result<()>,
    ) -> io::Result<Changes> {
        let delta = self.pending_attached(ledger)?;
        let mut bytes = self.bytes;
        for (k, v) in &delta {
            if let Some(old) = self.rows.get(k) {
                bytes = bytes.saturating_sub(k.len() + old.len());
            }
            if let Some(new) = v {
                bytes = bytes.saturating_add(k.len() + new.len());
            }
        }
        submit(&delta, bytes)?;
        Ok(self.publish(ledger, delta))
    }
    fn publish(&mut self, ledger: &mut LedgerState, delta: Changes) -> Changes {
        for (k, v) in &delta {
            match v {
                Some(bytes) => {
                    let added = k.len() + bytes.len();
                    let old = self.rows.insert(k.clone(), bytes.clone());
                    let freed = old.map_or(0, |old| k.len() + old.len());
                    self.bytes = self.bytes.saturating_add(added).saturating_sub(freed);
                }
                None => {
                    if let Some(old) = self.rows.remove(k) {
                        self.bytes = self.bytes.saturating_sub(k.len() + old.len());
                    }
                }
            }
        }
        self.epoch = Arc::new(());
        arm(ledger, &self.epoch);
        delta
    }
}

// Arming the journal does not mutate any receipt, keep the projection.
impl crate::PftlReceiptHistory {
    fn arm_field(&mut self, epoch: &Arc<()>, tag: u8) {
        self.rows.arm_field(epoch, tag);
    }
}

macro_rules! schema {
    (
        certificates { $($meta:literal => $owner:ident,)* }
        root_scalar { $($rtag:literal => $rfield:ident,)* }
        $($kind:ident { $($tag:literal => $field:ident,)* })*
    ) => {
        pub const FIELDS: &[(u8, &str, &str)] = &[
            (certificates::BODY, "fastpay_certificate", "certificate"),
            $(($meta, stringify!($owner), "certified vector"),)*
            $(($rtag, stringify!($rfield), "root_scalar"),)*
            $($(($tag, stringify!($field), stringify!($kind)),)*)*
        ];

        pub fn entries(ledger: &LedgerState) -> io::Result<Rows> {
            // No rest pattern: a new LedgerState field breaks this build.
            let LedgerState { $($owner,)* $($rfield,)* $($($field,)*)* } = ledger;
            let mut rows = Rows::new();
            $($($field.all($tag, &mut rows)?;)*)*
            $(root_scalar_all($rfield, $rtag, &mut rows)?;)*
            $($owner.all($meta, &mut rows)?;)*
            order::all(ledger,&mut rows)?;
            Ok(rows)
        }

        pub fn decode(rows: &Rows) -> io::Result<LedgerState> {
            let mut ledger = LedgerState::empty();
            for (k, v) in rows {
                let (tag, suffix) = k.split_first().ok_or_else(|| bad("empty ledger key"))?;
                #[deny(unreachable_patterns)]
                match *tag {
                    $(
                        $meta => certificates::restore(&mut ledger.$owner, suffix, v, rows)?,
                    )*
                    $($rtag => root_scalar_restore(&mut ledger.$rfield, suffix, v)?,)*
                    $($($tag => ledger.$field.restore(suffix, v)?,)*)*
                    certificates::BODY => {}
                    tag if order::is_order_tag(tag) => {}
                    _ => return Err(bad("unknown ledger field")),
                }
            }
            order::restore(&mut ledger,rows)?;
            ledger.restore_pftl_receipts();
            // Each account is one unique tag-1 row. Its decoder has already checked
            // both its canonical bytes and its address against the row key.
            let accounts = std::mem::take(&mut ledger.accounts);
            let other_rows = entries(&ledger)?;
            ledger.accounts = accounts;
            if !other_rows.iter().eq(rows.range(vec![2]..)) {
                return Err(bad("noncanonical or orphan ledger row"));
            }
            Ok(ledger)
        }

        fn changes(ledger: &LedgerState, mirror: &Mirror) -> io::Result<Changes> {
            let mut delta = Changes::new();
            $($(ledger.$field.changes($tag, mirror, &mut delta)?;)*)*
            $(root_scalar_changes(&ledger.$rfield, $rtag, mirror, &mut delta)?;)*
            $(ledger.$owner.changes($meta, mirror, &mut delta)?;)*
            certificates::remove_unreferenced(ledger, mirror, &mut delta)?;
            order::changes(ledger,mirror,&mut delta)?;
            Ok(delta)
        }

        fn attached(ledger:&LedgerState, epoch:&Arc<()>) -> bool {
            $(ledger.$owner.attached(epoch,$meta) ||)*
            $($(ledger.$field.attached(epoch,$tag) ||)*)* false
        }
        fn arm(ledger: &mut LedgerState, epoch: &Arc<()>) {
            $(ledger.$owner.arm(epoch, $meta);)*
            $($(ledger.$field.arm_field(epoch, $tag);)*)*
        }
    };
}
schema! {
    certificates {
        30 => fastpay_recovery_reveals,
        31 => fastpay_version_fences,
    }
    root_scalar {
        57 => everyday_retirement_height,
        58 => account_parameters,
        59 => scheduled_lane_control,
    }
    vector {
        1 => accounts,
        2 => asset_definitions,
        3 => trustlines,
        4 => escrows,
        5 => nfts,
        6 => offers,
        7 => nav_assets,
        8 => nav_reserve_packets,
        9 => nav_redemptions,
        10 => nav_proof_profiles,
        11 => yolo_target_registrations,
        12 => yolo_target_receipts,
        13 => nav_attestors,
        14 => market_ops_policies,
        15 => market_ops_envelopes,
        16 => fx_fix_states,
        17 => fx_fix_reservations,
        18 => vault_bridge_receipts,
        19 => vault_bridge_bucket_states,
        20 => vault_bridge_allocations,
        21 => vault_bridge_redemptions,
        22 => vault_bridge_deposits,
        23 => pftl_uniswap_routes,
        24 => pftl_uniswap_source_custody,
        26 => pftl_uniswap_receipts,
        27 => owned_objects,
        29 => fastpay_recovery_committees,
        32 => fast_lane_reserves,
        33 => fast_lane_deposit_receipts,
        34 => redeemed_fast_lane_exit_claims,
        35 => fast_lane_asset_rules,
        36 => fast_lane_holder_permits,
        37 => fastswap_policy_snapshots,
        38 => fastswap_committees,
        39 => fast_lane_prepare_fences,
        40 => fast_lane_checkpoint_anchors,
        42 => ethereum_arbitrum_finality_states,
        43 => arc_finality_states,
        44 => beacon_finality_states,
        47 => fast_ingress_campaigns,
        48 => external_lanes,
    }
    map {
        25 => collected_private_fees,
        46 => additional_solana_routes,
        49 => nfts_by_id,
        50 => used_nft_serials,
        51 => nft_collection_policies,
        52 => asset_bridge_holds,
        53 => revoked_fast_lane_holder_permits,
        61 => nav_cutoff,
        62 => nav_flow,
        63 => nav_ancestors,
    }
    optional_map {
        56 => everyday_key_owners,
    }
    tracked_option {
        45 => solana_route,
    }
    scalar {
        28 => fastpay_recovery_policy,
        41 => fastswap_activation_height,
        60 => fastpay_mint_version,
    }
}
