//! Ordinary batch admission after activation. The original TransactionBatch
//! serializer is unchanged. Only the asset list can also contain withdrawals.
use super::*;
use postfiat_types::root_accounts::{everyday_work, ROOT_VERIFY_FEE};

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Asset {
    Withdrawal(Box<Withdrawal>),
    Existing(Box<SignedAssetTransaction>),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Ordinary {
    batch_id: String,
    transactions: Vec<SignedTransfer>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    payments_v2: Vec<SignedPaymentV2>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    asset_transactions: Vec<Asset>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    atomic_swap_transactions: Vec<SignedAtomicSwapTransaction>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    fastlane_primary_transactions: Vec<FastLanePrimaryTransactionV1>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    escrow_transactions: Vec<SignedEscrowTransaction>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    nft_transactions: Vec<SignedNftTransaction>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    offer_transactions: Vec<SignedOfferTransaction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    heartbeat_height: Option<u64>,
}

/// Decode only the ordinary JSON body. Existing batch-reference verification
/// and heartbeat rules remain with the enclosing block reader.
pub fn ordinary(bytes: &[u8], c: &Chain) -> Result<Vec<Entry>> {
    c.validate()?;
    if bytes.first() != Some(&b'{') {
        return Err("batch prefix");
    }
    unique::check(bytes)?;
    let batch: Ordinary = serde_json::from_slice(bytes).map_err(|_| "ordinary batch")?;
    if json(&batch)? != bytes {
        return Err("noncanonical batch");
    }
    let mut entries = Vec::new();
    macro_rules! add {
        ($field:ident,$wrapper:ident) => {
            entries.extend(
                batch
                    .$field
                    .into_iter()
                    .map(|t| Entry::Wrapped(Box::new(Wrapper::$wrapper(t)))),
            )
        };
    }
    add!(transactions, Transactions);
    add!(payments_v2, PaymentsV2);
    entries.extend(batch.asset_transactions.into_iter().map(|a| match a {
        Asset::Withdrawal(w) => Entry::Withdrawal(w),
        Asset::Existing(t) => Entry::Wrapped(Box::new(Wrapper::AssetTransactions(*t))),
    }));
    add!(atomic_swap_transactions, AtomicSwapTransactions);
    add!(fastlane_primary_transactions, FastlanePrimaryTransactions);
    add!(escrow_transactions, EscrowTransactions);
    add!(nft_transactions, NftTransactions);
    add!(offer_transactions, OfferTransactions);
    check_ids(&entries, c)?;
    Ok(entries)
}

/// B is charged in full. Unchanged families retain their own work calculators.
/// The caller supplies the space and work remaining after non-ordinary entries.
pub fn checked_binary(
    bytes: &[u8],
    c: &Chain,
    reference: (&str, &str, u64),
    remaining_bytes: usize,
    remaining_units: u64,
    other_work: impl Fn(&Wrapper) -> Result<u64>,
) -> Result<Vec<Entry>> {
    if bytes.len() > remaining_bytes {
        return Err("block bytes");
    }
    let (commit, entries) = Commitment::checked(bytes, c)?;
    if (
        commit.batch_id.as_str(),
        commit.payload_hash.as_str(),
        commit.transaction_count,
    ) != reference
    {
        return Err("wrong batch reference");
    }
    let mut left = remaining_units;
    for entry in &entries {
        let units = match entry {
            Entry::Payment(_) => 1,
            Entry::Withdrawal(_) => ROOT_VERIFY_FEE,
            Entry::Wrapped(w) => match &**w {
                Wrapper::AssetTransactions(t) => match &t.unsigned.operation {
                    AssetTransactionOperation::AppointEverydayKey(op)
                    | AssetTransactionOperation::ReplaceEverydayKey(op) => {
                        ROOT_VERIFY_FEE
                            + op.everyday_scheme.as_deref().map_or(1, everyday_work)
                            + op.rotation_work()
                    }
                    AssetTransactionOperation::SetFastPayGuard(_) => ROOT_VERIFY_FEE,
                    _ => other_work(w)?,
                },
                _ => other_work(w)?,
            },
        };
        left = left.checked_sub(units).ok_or("block work")?;
    }
    Ok(entries)
}
