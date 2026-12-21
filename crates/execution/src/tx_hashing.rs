pub fn transfer_tx_id(transfer: &SignedTransfer) -> String {
    #[cfg(feature = "new-devnet-accounts")]
    if let Some(id) = transfer.unsigned.everyday_intent.unwrap_or_default().id(
        &transfer.unsigned.from,
        &transfer.algorithm_id,
        &transfer.unsigned.signing_bytes(),
    ) {
        return bytes_to_hex(&id);
    }
    let mut bytes = transfer.unsigned.signing_bytes();
    bytes.extend_from_slice(b"algorithm=");
    bytes.extend_from_slice(transfer.algorithm_id.as_bytes());
    bytes.extend_from_slice(b"\npublic_key=");
    bytes.extend_from_slice(transfer.public_key_hex.as_bytes());
    bytes.extend_from_slice(b"\nsignature=");
    bytes.extend_from_slice(transfer.signature_hex.as_bytes());
    bytes.extend_from_slice(b"\n");
    hash_hex("postfiat.tx_id.v1", &bytes)
}

pub fn payment_v2_tx_id(payment: &SignedPaymentV2) -> String {
    #[cfg(feature = "new-devnet-accounts")]
    if let Some(id) = payment.unsigned.everyday_intent.unwrap_or_default().id(
        &payment.unsigned.from,
        &payment.algorithm_id,
        &payment.unsigned.signing_bytes(),
    ) {
        return bytes_to_hex(&id);
    }
    hash_hex(
        "postfiat.payment_v2.tx_id.v1",
        &payment.tx_id_preimage_bytes(),
    )
}

pub fn asset_transaction_tx_id(transaction: &SignedAssetTransaction) -> String {
    if let Some(intent) = transaction.account_intent() {
        return intent.id;
    }
    #[cfg(feature = "new-devnet-accounts")]
    if let Some(id) = transaction.everyday_tx_id() {
        return id;
    }
    hash_hex(
        "postfiat.asset_transaction.tx_id.v1",
        &transaction.tx_id_preimage_bytes(),
    )
}

pub fn atomic_swap_transaction_tx_id(transaction: &SignedAtomicSwapTransaction) -> String {
    if let Some(intent) = transaction.account_intent() {
        return intent.id;
    }
    #[cfg(feature = "new-devnet-accounts")]
    if let Some(id) = transaction.everyday_tx_id() {
        return id;
    }
    hash_hex(
        postfiat_types::ATOMIC_SWAP_TRANSACTION_TX_ID_DOMAIN,
        &transaction.tx_id_preimage_bytes(),
    )
}

pub fn escrow_transaction_tx_id(transaction: &SignedEscrowTransaction) -> String {
    if let Some(intent) = transaction.account_intent() {
        return intent.id;
    }
    #[cfg(feature = "new-devnet-accounts")]
    if let Some(id) = transaction.everyday_tx_id() {
        return id;
    }
    hash_hex(
        "postfiat.escrow_transaction.tx_id.v1",
        &transaction.tx_id_preimage_bytes(),
    )
}

pub fn nft_transaction_tx_id(transaction: &SignedNftTransaction) -> String {
    if let Some(intent) = transaction.account_intent() {
        return intent.id;
    }
    #[cfg(feature = "new-devnet-accounts")]
    if let Some(id) = transaction.everyday_tx_id() {
        return id;
    }
    hash_hex(
        "postfiat.nft_transaction.tx_id.v1",
        &transaction.tx_id_preimage_bytes(),
    )
}

pub fn offer_transaction_tx_id(transaction: &SignedOfferTransaction) -> String {
    if let Some(intent) = transaction.account_intent() {
        return intent.id;
    }
    #[cfg(feature = "new-devnet-accounts")]
    if let Some(id) = transaction.everyday_tx_id() {
        return id;
    }
    hash_hex(
        "postfiat.offer_transaction.tx_id.v1",
        &transaction.tx_id_preimage_bytes(),
    )
}

/// Hash a genesis by serializing it. Every call pays the full JSON encoding
/// and SHA3-384 of the whole document (about 800 KB on the live network).
pub fn genesis_hash_uncached(genesis: &Genesis) -> String {
    GENESIS_HASH_SERIALIZATIONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    THREAD_GENESIS_HASH_SERIALIZATIONS.with(|count| count.set(count.get() + 1));
    let json = genesis
        .to_json()
        .expect("genesis JSON serialization failed");
    hash_hex("postfiat.genesis.v1", json.as_bytes())
}

thread_local! {
    /// The genesis a `with_genesis_hash_memo` scope on this thread holds, and its hash.
    static GENESIS_HASH_SCOPE_MEMO: std::cell::RefCell<Option<(*const Genesis, String)>> =
        const { std::cell::RefCell::new(None) };
}

/// Runs `f` with the hash of `genesis` remembered on this thread, so each
/// `genesis_hash(genesis)` inside it on the same value is a pointer lookup,
/// backed by the process-wide structural memo across scopes.
pub fn with_genesis_hash_memo<R>(genesis: &Genesis, f: impl FnOnce() -> R) -> R {
    struct Restore(Option<(*const Genesis, String)>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let earlier = self.0.take();
            GENESIS_HASH_SCOPE_MEMO.with(|memo| *memo.borrow_mut() = earlier);
        }
    }
    let key = std::ptr::from_ref(genesis);
    let held = GENESIS_HASH_SCOPE_MEMO.with(|memo| memo.borrow().clone());
    let hash = match &held {
        Some((ptr, hash)) if *ptr == key => hash.clone(),
        _ => genesis_hash(genesis),
    };
    let _restore =
        Restore(GENESIS_HASH_SCOPE_MEMO.with(|memo| memo.borrow_mut().replace((key, hash))));
    f()
}

static GENESIS_HASH_SERIALIZATIONS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

/// Process-wide count of full genesis serializations. Telemetry only.
pub fn genesis_hash_serialization_count() -> u64 {
    GENESIS_HASH_SERIALIZATIONS.load(std::sync::atomic::Ordering::Relaxed)
}

/// Full genesis serializations performed by the calling thread. Unlike the
/// process-wide count, no other thread can change this value.
pub fn genesis_hash_thread_serialization_count() -> u64 {
    THREAD_GENESIS_HASH_SERIALIZATIONS.with(std::cell::Cell::get)
}

const GENESIS_HASH_MEMO_ENTRIES: usize = 8;

type GenesisHashEntry = std::sync::Arc<(Genesis, String)>;
type GenesisHashMemo = Vec<GenesisHashEntry>;

static GENESIS_HASH_MEMO: std::sync::RwLock<GenesisHashMemo> = std::sync::RwLock::new(Vec::new());

thread_local! {
    static THREAD_GENESIS_HASH_SERIALIZATIONS: std::cell::Cell<u64> =
        const { std::cell::Cell::new(0) };
    // The genesis this thread hashed last. Other threads can evict an entry
    // from the shared memo but never this one, so a thread that keeps hashing
    // one genesis serializes it once however busy the rest of the process is.
    static THREAD_GENESIS_HASH: std::cell::RefCell<Option<GenesisHashEntry>> =
        const { std::cell::RefCell::new(None) };
}

/// The genesis hash, memoized on the complete value of the genesis.
///
/// A hit requires full structural equality with a genesis this process has
/// already hashed, so a mutated genesis can never observe a stale hash: equal
/// values serialize to equal JSON, and any differing field misses and is
/// serialized again. A block applies this dozens of times with one unchanged
/// genesis; comparing is far cheaper than encoding and hashing the document.
pub fn genesis_hash(genesis: &Genesis) -> String {
    let scoped = GENESIS_HASH_SCOPE_MEMO.with(|memo| {
        let key = std::ptr::from_ref(genesis);
        memo.borrow()
            .as_ref()
            .filter(|(ptr, _)| *ptr == key)
            .map(|(_, hash)| hash.clone())
    });
    if let Some(hash) = scoped {
        return hash;
    }
    let local = THREAD_GENESIS_HASH.with(|last| {
        last.borrow()
            .as_ref()
            .filter(|entry| entry.0 == *genesis)
            .map(|entry| entry.1.clone())
    });
    if let Some(hash) = local {
        return hash;
    }
    let shared = GENESIS_HASH_MEMO
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .find(|entry| entry.0 == *genesis)
        .cloned();
    let entry = shared.unwrap_or_else(|| {
        let entry = std::sync::Arc::new((genesis.clone(), genesis_hash_uncached(genesis)));
        let mut memo = GENESIS_HASH_MEMO
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !memo.iter().any(|known| known.0 == *genesis) {
            if memo.len() >= GENESIS_HASH_MEMO_ENTRIES {
                memo.remove(0);
            }
            memo.push(entry.clone());
        }
        entry
    });
    let hash = entry.1.clone();
    THREAD_GENESIS_HASH.with(|last| *last.borrow_mut() = Some(entry));
    hash
}

#[cfg(test)]
mod genesis_hash_memo_tests {
    use super::*;

    #[test]
    fn memoized_genesis_hash_follows_every_mutation() {
        let mut genesis = Genesis::new("genesis-hash-memo");
        let first = genesis_hash(&genesis);
        assert_eq!(first, genesis_hash_uncached(&genesis));
        assert_eq!(first, genesis_hash(&genesis));

        // Mutating the same binding in place must never return the old hash.
        genesis.protocol_version += 1;
        let second = genesis_hash(&genesis);
        assert_ne!(first, second);
        assert_eq!(second, genesis_hash_uncached(&genesis));

        genesis.chain_id.push('x');
        let third = genesis_hash(&genesis);
        assert_ne!(second, third);
        assert_eq!(third, genesis_hash_uncached(&genesis));

        genesis.native_supply_atoms = Some(genesis.native_supply_atoms.unwrap_or(7) + 1);
        assert_eq!(genesis_hash(&genesis), genesis_hash_uncached(&genesis));

        // Restoring an earlier value returns that value's hash, not the latest.
        let original = Genesis::new("genesis-hash-memo");
        assert_eq!(genesis_hash(&original), first);

        // Eviction keeps answers exact for values that left the table.
        for index in 0..(GENESIS_HASH_MEMO_ENTRIES * 3) {
            let other = Genesis::new(format!("genesis-hash-memo-{index}"));
            assert_eq!(genesis_hash(&other), genesis_hash_uncached(&other));
        }
        assert_eq!(genesis_hash(&original), first);
        assert_eq!(genesis_hash(&genesis), genesis_hash_uncached(&genesis));
    }
}
