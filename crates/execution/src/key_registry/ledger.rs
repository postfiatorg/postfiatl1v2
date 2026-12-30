//! Atomic execution of ordinary entries, after the earlier block phases.
//! Every constructor sets the switch to false. Only unit tests can enable it.
use super::*;
use crate::TransparentInput;
use crate::{
    fee_schedule_v1::{minimum_fee_v1, SigScheme, TxFamily, TxMetrics},
    AssetExecutionCompatibility as Rules,
};
use postfiat_types::root_accounts::{
    everyday_context, everyday_key_fingerprint, everyday_scheme, KeyAppointment,
};
use Wrapper as W;

impl Chain {
    pub fn from_genesis(g: &Genesis) -> Result<Self> {
        Ok(Self {
            name: g.chain_id.clone(),
            genesis: hex(&crate::genesis_hash(g))?,
            protocol: g.protocol_version,
            hash: g.root_account_hash.ok_or("root profile inactive")?,
        })
    }
}

/// Check the registry part of a recovered snapshot against the authenticated
/// ledger. Intermediate rows may have zero duration and withdrawal leaves gaps.
pub fn verify_snapshot(l: &LedgerState, hash: ChainHash, height: u64) -> Result<()> {
    let owners = l
        .everyday_key_owners
        .as_ref()
        .ok_or("missing owner index")?;
    let expected = bindings(l.accounts.iter(), hash, height)?;
    if expected.len() != owners.len() || expected.iter().any(|(k, v)| owners.get(k) != Some(v)) {
        return Err("owner index mismatch");
    }
    Ok(())
}

fn bindings<'a>(
    accounts: impl Iterator<Item = &'a Account>,
    hash: ChainHash,
    height: u64,
) -> Result<std::collections::BTreeMap<String, KeyAppointment>> {
    let mut expected = std::collections::BTreeMap::new();
    for account in accounts {
        let Some(a) = &account.root_authority else {
            continue;
        };
        if RootAddress::derive(hash, &hex(&a.root_public_key_hex)?).to_string() != account.address {
            return Err("address mismatch");
        }
        // Genesis can bind the root before its first spending appointment.
        if a.epoch == 0 && a.epochs.is_empty() && account.public_key_hex.is_none() {
            continue;
        }
        let last = a.epochs.last().ok_or("missing history")?;
        if last.epoch != a.epoch || last.everyday_scheme != a.everyday_scheme {
            return Err("wrong current authority");
        }
        let mut start = 0;
        for (i, row) in a.epochs.iter().enumerate() {
            let end = row.superseded_at_height.unwrap_or(height);
            if row.epoch != i as u64 + 1
                || row.active_from_height < start
                || row.active_from_height > end
                || end > height
                || (row.epoch != a.epoch && row.superseded_at_height.is_none())
            {
                return Err("invalid history interval");
            }
            start = end;
            if row.public_key_hex.is_empty() {
                if i != 0
                    || !row.everyday_scheme.is_empty()
                    || (a.epoch == 1 && row.superseded_at_height.is_some())
                {
                    return Err("bad recovery row");
                }
                continue;
            }
            let scheme = everyday_scheme(&row.everyday_scheme).ok_or("unknown scheme")?;
            let key = hex_to_bytes(&row.public_key_hex).map_err(|_| "key hex")?;
            if key.len() != scheme.public_key_len() || bytes_to_hex(&key) != row.public_key_hex {
                return Err("key width or spelling");
            }
            let fp = everyday_key_fingerprint(&key);
            let prior = expected.insert(
                fp,
                KeyAppointment {
                    owner: account.address.clone(),
                    epoch: row.epoch,
                },
            );
            if prior.is_some_and(|p| {
                p.owner != account.address
                    || p.epoch.checked_add(1) != Some(row.epoch)
                    || a.epochs[i - 1].superseded_at_height != Some(row.active_from_height)
            }) {
                return Err("reused key");
            }
        }
        let current = (last.superseded_at_height.is_none() && !last.public_key_hex.is_empty())
            .then_some(&last.public_key_hex);
        if account.public_key_hex.as_ref() != current {
            return Err("wrong current key");
        }
    }
    Ok(expected)
}

// Authenticate only edited accounts on the hot path. A join checks all
// accounts, including orphan entries that cannot be detected by point lookup.
fn check_edits(
    l: &LedgerState,
    edited: &BTreeSet<&str>,
    hash: ChainHash,
    height: u64,
) -> Result<()> {
    if edited.is_empty() {
        return Ok(());
    }
    let index = l
        .everyday_key_owners
        .as_ref()
        .ok_or("missing owner index")?;
    for (key, owner) in bindings(edited.iter().filter_map(|id| l.account(id)), hash, height)? {
        if index.get(&key) != Some(&owner) {
            return Err("owner index mismatch");
        }
    }
    Ok(())
}

impl Payment {
    pub(super) fn authenticate(
        &self,
        c: &Chain,
        l: &LedgerState,
        h: u64,
    ) -> Result<(UnsignedTransfer, [u8; 2592])> {
        c.validate()?;
        let u = self.unsigned(c);
        let key = open_key(l, &u.from, self.version, h)?;
        crate::verification::verify(
            EVERYDAY,
            &key,
            &everyday_context(self.version),
            &u.signing_bytes(),
            &*self.signature,
        )
        .map_err(|_| "bad signature")?;
        Ok((u, key))
    }
    fn apply(
        &self,
        g: &Genesis,
        c: &Chain,
        l: &mut LedgerState,
        h: u64,
        r: Rules,
    ) -> Result<Receipt> {
        let (unsigned, key) = self.authenticate(c, l, h)?;
        self.form()?;
        let tx = SignedTransfer {
            unsigned,
            algorithm_id: EVERYDAY.algorithm_id().into(),
            public_key_hex: String::new(),
            signature_hex: String::new(),
        };
        let expansion = crate::transfer_state_expansion_fee(l, &tx);
        let widths = 2 * (key.len() + self.signature.len());
        let minimum = if r.fee_schedule_v1_for_genesis(g, h) {
            let len = json(&tx)?.len() + widths;
            minimum_fee_v1(&TxMetrics {
                sig_scheme: SigScheme::MlDsa87,
                creation_reserve: expansion,
                creates_new_account: expansion > 0,
                ..TxMetrics::new(TxFamily::TransparentTransfer, len as u64)
            })
            .ok_or("fee overflow")?
        } else {
            crate::transparent_fee_floor(
                crate::transfer_weight_bytes(&tx) + widths,
                &tx.algorithm_id,
            )
            .saturating_add(expansion)
        };
        if self.fee < minimum {
            return Err("fee below minimum");
        }
        // The key is bound above. No expanded hex is needed on the accepted path.
        let receipt = crate::apply_verified_transfer(
            g,
            l,
            &tx.unsigned,
            "",
            self.id(c)?,
            Some((h, r)),
            minimum,
            expansion,
        );
        if receipt.accepted {
            return Ok(receipt);
        }
        let refused =
            crate::claim_rejected_transfer_fee(g, l, &self.expand(c, &key)?, receipt, h, r);
        if refused.fee_burned != self.fee
            || !refused.code.starts_with(RECEIPT_CODE_FEE_CLAIMED_PREFIX)
        {
            return Err("unpaid refusal");
        }
        Ok(refused)
    }
}

impl Withdrawal {
    fn apply(
        &self,
        g: &Genesis,
        c: &Chain,
        l: &mut LedgerState,
        h: u64,
        r: Rules,
    ) -> Result<Receipt> {
        let id = self.id(c)?;
        let u = &self.unsigned;
        let reject = |code: &str| Ok(Receipt::rejected(id.clone(), code, "withdrawal refused"));
        if u.chain_id != c.name
            || u.protocol_version != c.protocol
            || u.genesis_hash != bytes_to_hex(&c.genesis)
        {
            return reject("wrong_chain");
        }
        if u.epoch == 0 {
            return reject("bad_key_epoch");
        }
        let Some(account) = l.account(&u.source) else {
            return reject("missing_sender");
        };
        let Some(auth) = account.root_authority.as_ref() else {
            return reject("bad_key_epoch");
        };
        if auth.epoch != u.epoch
            || auth.root_sequence().checked_add(1) != Some(u.sequence)
            || account.public_key_hex.is_none()
            || !auth
                .epochs
                .last()
                .is_some_and(|row| row.contains(h) && row.superseded_at_height.is_none())
        {
            return reject("bad_key_epoch");
        }
        let msg = self.signing_bytes(c)?;
        if crate::verify_account_signature(
            g,
            l,
            &u.source,
            ROOT,
            &hex::<64>(&self.public_key_hex)?,
            &msg,
            &hex_to_bytes(&self.signature_hex).map_err(|_| "signature")?,
            Some(h),
        )
        .is_err()
        {
            return reject("bad_signature");
        }
        let minimum = if r.fee_schedule_v1_for_genesis(g, h) {
            crate::signed_fee_v1(
                serde_json::to_vec(self),
                TxFamily::TransparentTransfer,
                &self.algorithm_id,
                false,
                0,
                false,
            )
            .ok_or("fee overflow")?
        } else {
            let n = msg.len()
                + b"algorithm=\npublic_key=\nsignature=\n".len()
                + self.algorithm_id.len()
                + self.public_key_hex.len()
                + self.signature_hex.len();
            crate::transparent_fee_floor(n, EVERYDAY.algorithm_id())
                + postfiat_types::root_accounts::ROOT_VERIFY_FEE
        };
        let prepaid = auth.free_edit && u.fee == 0;
        if !prepaid && u.fee < minimum {
            return reject("fee_too_low");
        }
        let charge = u.fee.saturating_sub(auth.protection_fees);
        let Some(after) = account.balance.checked_sub(charge) else {
            return reject("insufficient_funds");
        };
        if charge != 0 && crate::account_reserve_violation(&u.source, after).is_some() {
            return reject("below_account_reserve");
        }
        let account = l.account_mut(&u.source).ok_or("missing sender")?;
        let a = account.root_authority.as_mut().ok_or("missing authority")?;
        a.epochs
            .last_mut()
            .ok_or("missing key")?
            .superseded_at_height = Some(h);
        a.root_sequence = Some(u.sequence);
        a.protection_fees = a.protection_fees.saturating_sub(u.fee);
        a.free_edit &= !prepaid;
        account.balance = after;
        account.public_key_hex = None;
        Ok(
            Receipt::accepted(id, "spending key withdrawn").with_fee_policy_and_state_expansion(
                u.fee,
                u.fee,
                if prepaid { 0 } else { minimum },
                crate::ACCOUNT_RESERVE,
                0,
            ),
        )
    }
}

impl<'a> From<&'a Wrapper> for TransparentInput<'a> {
    fn from(w: &'a Wrapper) -> Self {
        match w {
            W::Transactions(t) => Self::Transfer(t),
            W::PaymentsV2(t) => Self::Payment(t),
            W::AssetTransactions(t) => Self::Asset(t),
            W::AtomicSwapTransactions(t) => Self::Swap(t),
            W::EscrowTransactions(t) => Self::Escrow(t),
            W::NftTransactions(t) => Self::Nft(t),
            W::OfferTransactions(t) => Self::Offer(t),
            W::FastlanePrimaryTransactions(t) => Self::Lane(t),
        }
    }
}

fn phase(e: &Entry, l: &LedgerState) -> usize {
    match e {
        Entry::Payment(_) => 2,
        Entry::Withdrawal(_) => 0,
        Entry::Wrapped(w) => usize::from(TransparentInput::from(w.as_ref()).phase(l)),
    }
}

fn wrapped(g: &Genesis, l: &mut LedgerState, w: &Wrapper, h: u64, r: Rules) -> Receipt {
    macro_rules! run {
        ($tx:expr,$apply:ident,$claim:ident) => {{
            let receipt = crate::$apply(g, l, $tx, h, r);
            if receipt.accepted {
                receipt
            } else {
                crate::$claim(g, l, $tx, receipt, h, r)
            }
        }};
    }
    match w {
        W::Transactions(t) => run!(
            t,
            execute_transfer_with_compatibility,
            claim_rejected_transfer_fee
        ),
        W::PaymentsV2(t) => run!(
            t,
            execute_payment_v2_with_compatibility,
            claim_rejected_payment_v2_fee
        ),
        W::AssetTransactions(t) => run!(
            t,
            execute_asset_transaction_with_compatibility,
            claim_rejected_asset_transaction_fee
        ),
        W::AtomicSwapTransactions(t) => run!(
            t,
            execute_atomic_swap_transaction_with_compatibility,
            claim_rejected_atomic_swap_fee
        ),
        W::EscrowTransactions(t) => run!(
            t,
            execute_escrow_transaction_with_compatibility,
            claim_rejected_escrow_transaction_fee
        ),
        W::NftTransactions(t) => run!(
            t,
            execute_nft_transaction_with_compatibility,
            claim_rejected_nft_transaction_fee
        ),
        W::OfferTransactions(t) => run!(
            t,
            execute_offer_transaction_with_compatibility,
            claim_rejected_offer_transaction_fee
        ),
        W::FastlanePrimaryTransactions(t) => {
            crate::fastlane_primary::execute_fastlane_primary_transaction_with_compatibility(
                l, t, h, r,
            )
        }
    }
}

pub fn execute(
    g: &Genesis,
    l: &mut LedgerState,
    entries: &[Entry],
    h: u64,
    r: Rules,
) -> Result<Vec<Receipt>> {
    if !r.key_registry_v1 {
        return Err("key_registry_v1 disabled");
    }
    let c = Chain::from_genesis(g)?;
    check_ids(entries, &c)?;
    let mut phases: [Vec<&Entry>; 3] = Default::default();
    for e in entries {
        phases[phase(e, l)].push(e)
    }
    let edited = entries
        .iter()
        .filter_map(|e| match e {
            Entry::Withdrawal(w) => Some(w.unsigned.source.as_str()),
            Entry::Wrapped(w) => match &**w {
                W::AssetTransactions(t) if t.unsigned.uses_root_authority() => {
                    Some(t.unsigned.source.as_str())
                }
                _ => None,
            },
            _ => None,
        })
        .collect();
    check_edits(l, &edited, c.hash, h)?;
    let mut next = l.clone();
    let mut receipts = Vec::new();
    for e in phases.into_iter().flatten() {
        let receipt = crate::with_transaction_verification(|| match e {
            Entry::Payment(p) => p.apply(g, &c, &mut next, h, r),
            Entry::Withdrawal(w) => w.apply(g, &c, &mut next, h, r),
            Entry::Wrapped(w) => Ok(wrapped(g, &mut next, w, h, r)),
        })?;
        receipts.push(receipt);
    }
    check_edits(&next, &edited, c.hash, h)?;
    *l = next;
    Ok(receipts)
}
