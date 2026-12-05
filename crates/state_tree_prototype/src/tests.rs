use super::*;
use std::collections::BTreeMap;
use std::path::PathBuf;

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "state-tree-prototype-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("scratch dir");
        Self(dir)
    }

    fn file(&self) -> PathBuf {
        self.0.join("state.redb")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn split_mix(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

fn key(index: u64) -> Vec<u8> {
    format!("entry/{index:08}").into_bytes()
}

fn value(index: u64, revision: u64) -> Vec<u8> {
    format!("value {index} revision {revision}").into_bytes()
}

fn model_root(model: &BTreeMap<Vec<u8>, Vec<u8>>) -> Digest {
    let mut items: Vec<(Digest, Digest)> = model
        .iter()
        .map(|(key, value)| (key_hash(key), value_hash(value)))
        .collect();
    items.sort_unstable();
    reference_root(&items)
}

/// Random inserts, updates and deletes; after every block the incremental
/// root equals the root computed from the whole set, and so does the root
/// recomputed from the stored entries.
#[test]
fn incremental_root_equals_the_root_of_the_whole_set_after_every_block() {
    let scratch = Scratch::new("incremental");
    let store = Store::open(&scratch.file(), 16 << 20).expect("open");
    let mut model: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();
    let mut seed = 7u64;
    assert_eq!(store.root().expect("root"), (0, EMPTY));
    for version in 1..=120u64 {
        let mut writes = Vec::new();
        let touched = 1 + split_mix(&mut seed) % 40;
        for _ in 0..touched {
            let index = split_mix(&mut seed) % 300;
            if split_mix(&mut seed).is_multiple_of(4) {
                writes.push((key(index), None));
            } else {
                writes.push((key(index), Some(value(index, version))));
            }
        }
        for (key, value) in &writes {
            match value {
                Some(value) => model.insert(key.clone(), value.clone()),
                None => model.remove(key),
            };
        }
        let outcome = store
            .apply_block(version, &writes, false, 0)
            .expect("apply");
        assert_eq!(outcome.root, model_root(&model), "version {version}");
        assert_eq!(store.root().expect("root"), (version, outcome.root));
    }
    assert_eq!(
        store.recompute_root_from_entries().expect("recompute"),
        store.root().expect("root").1
    );
    // With `keep_versions` 0 nothing but the live tree remains: a tree over n
    // leaves has fewer than 2n nodes and no stale entry is left behind.
    let (entries, nodes, stale) = store.counts().expect("counts");
    assert_eq!(entries, model.len() as u64);
    assert_eq!(stale, 0);
    assert!(
        nodes >= entries && nodes < 2 * entries.max(1),
        "{nodes} nodes for {entries} entries"
    );
}

/// The root depends on the set of entries only: one block, many blocks, and a
/// different order with detours through deleted keys all give the same root.
#[test]
fn root_does_not_depend_on_order_batching_or_history() {
    let entries: Vec<(Vec<u8>, Vec<u8>)> = (0..500).map(|i| (key(i), value(i, 0))).collect();

    let one = Scratch::new("order-one");
    let store_one = Store::open(&one.file(), 16 << 20).expect("open");
    let writes: Vec<_> = entries
        .iter()
        .map(|(k, v)| (k.clone(), Some(v.clone())))
        .collect();
    let root_one = store_one
        .apply_block(1, &writes, false, 0)
        .expect("apply")
        .root;

    let many = Scratch::new("order-many");
    let store_many = Store::open(&many.file(), 16 << 20).expect("open");
    let mut version = 0;
    // Reverse order, 7 at a time, with extra keys that are written and then
    // deleted, and values that are first wrong and then corrected.
    for chunk in entries.rchunks(7) {
        version += 1;
        let mut writes: Vec<_> = chunk
            .iter()
            .map(|(k, _)| (k.clone(), Some(b"wrong".to_vec())))
            .collect();
        writes.push((key(10_000 + version), Some(b"detour".to_vec())));
        store_many
            .apply_block(version, &writes, false, 0)
            .expect("apply");
        version += 1;
        let mut writes: Vec<_> = chunk
            .iter()
            .map(|(k, v)| (k.clone(), Some(v.clone())))
            .collect();
        writes.push((key(10_000 + version - 1), None));
        store_many
            .apply_block(version, &writes, false, 0)
            .expect("apply");
    }
    assert_eq!(store_many.root().expect("root").1, root_one);
    let model: BTreeMap<_, _> = entries.into_iter().collect();
    assert_eq!(root_one, model_root(&model));
}

/// A store that keeps its tree in place gives the same root after every
/// block as one that stores a version per block, makes proofs that check,
/// and never has a stale node.
#[test]
fn a_tree_kept_in_place_has_the_same_roots() {
    let versioned = Scratch::new("in-place-versioned");
    let in_place = Scratch::new("in-place");
    let store_versioned = Store::open(&versioned.file(), 16 << 20).expect("open");
    let store_in_place = Store::open_with(&in_place.file(), 16 << 20, true).expect("open");
    let mut seed = 21u64;
    let mut live = std::collections::BTreeSet::new();
    for version in 1..=80u64 {
        let mut writes = Vec::new();
        for _ in 0..(1 + split_mix(&mut seed) % 30) {
            let index = split_mix(&mut seed) % 200;
            if split_mix(&mut seed).is_multiple_of(3) {
                writes.push((key(index), None));
            } else {
                writes.push((key(index), Some(value(index, version))));
            }
        }
        for (key, value) in &writes {
            match value {
                Some(_) => live.insert(key.clone()),
                None => live.remove(key),
            };
        }
        let a = store_versioned
            .apply_block(version, &writes, false, 0)
            .expect("apply");
        let b = store_in_place
            .apply_block(version, &writes, false, 0)
            .expect("apply");
        assert_eq!(a.root, b.root, "version {version}");
        assert_eq!(b.work.nodes_pruned, 0);
        let (entries, nodes, stale) = store_in_place.counts().expect("counts");
        assert_eq!(stale, 0);
        assert_eq!((entries, nodes), {
            let (entries, nodes, _) = store_versioned.counts().expect("counts");
            (entries, nodes)
        });
    }
    let root = store_in_place.root().expect("root").1;
    for index in 0..200 {
        let key = key(index);
        let proof = store_in_place.prove(&key).expect("prove");
        let proven = verify_proof(&root, &key_hash(&key), &proof).expect("proof holds");
        assert_eq!(proven.is_some(), live.contains(&key), "entry {index}");
    }
}

/// Deleting a key that is not in the store changes no root, writes no tree
/// node and makes nothing stale, whether or not another leaf sits on its path.
#[test]
fn deleting_an_absent_key_touches_nothing() {
    let scratch = Scratch::new("absent-delete");
    let store = Store::open(&scratch.file(), 16 << 20).expect("open");
    let writes: Vec<_> = (0..300).map(|i| (key(i), Some(value(i, 0)))).collect();
    let root = store
        .apply_block(1, &writes, false, 100)
        .expect("apply")
        .root;
    let counts = store.counts().expect("counts");
    let deletes: Vec<_> = (1_000..1_200).map(|i| (key(i), None)).collect();
    let outcome = store.apply_block(2, &deletes, false, 100).expect("apply");
    assert_eq!(outcome.root, root);
    assert_eq!(outcome.work.nodes_written, 0);
    assert!(outcome.work.nodes_read > 0, "absence is authenticated");
    assert_eq!(store.counts().expect("counts"), counts);
    // Written and deleted inside one block: also nothing.
    let both = vec![(key(5_000), Some(value(5_000, 2))), (key(5_000), None)];
    let outcome = store.apply_block(3, &both, false, 100).expect("apply");
    assert_eq!(outcome.root, root);
    assert_eq!(store.get(&key(5_000)).expect("get"), None);
}

/// A stored row whose bytes were changed outside the store is refused on
/// read by the value tag or the authenticated tree path.
#[test]
fn corrupted_value_or_tree_path_is_rejected() {
    let scratch = Scratch::new("tag");
    {
        let store = Store::open(&scratch.file(), 16 << 20).expect("open");
        let writes: Vec<_> = (0..50).map(|i| (key(i), Some(value(i, 0)))).collect();
        store.apply_block(1, &writes, true, 0).expect("apply");
        assert_eq!(store.get(&key(7)).expect("get"), Some(value(7, 0)));
    }
    {
        let database = redb::Database::create(scratch.file()).expect("raw open");
        let transaction = database.begin_write().expect("write");
        {
            let mut state = transaction.open_table(STATE).expect("state");
            let mut row = state
                .get(key(7).as_slice())
                .expect("get")
                .expect("row")
                .value()
                .to_vec();
            *row.last_mut().expect("payload") ^= 1;
            state
                .insert(key(7).as_slice(), row.as_slice())
                .expect("insert");
            // Move a valid row under another key: the tag binds the key.
            let row8 = state
                .get(key(8).as_slice())
                .expect("get")
                .expect("row")
                .value()
                .to_vec();
            state
                .insert(key(9).as_slice(), row8.as_slice())
                .expect("insert");
            let mut nodes = transaction.open_table(NODES).expect("nodes");
            let (node_key, mut node_row) = {
                let first = nodes.first().expect("first").expect("a node");
                (first.0.value().to_vec(), first.1.value().to_vec())
            };
            *node_row.last_mut().expect("payload") ^= 1;
            nodes
                .insert(node_key.as_slice(), node_row.as_slice())
                .expect("insert");
        }
        transaction.commit().expect("commit");
    }
    let store = Store::open(&scratch.file(), 16 << 20).expect("reopen");
    assert!(store.get(&key(7)).is_err());
    assert!(store.get(&key(9)).is_err());
    assert!(store.get(&key(8)).is_err(), "damaged root row");
    assert!(store.recompute_root_from_entries().is_err());
    // The changed node is the root node (version 1, empty path): every proof passes through it.
    assert!(store.prove(&key(3)).is_err());
}

fn chunks_of(items: &[(Digest, Digest)], prefix_bits: usize) -> Vec<Vec<(Digest, Digest)>> {
    let mut chunks = vec![Vec::new(); 1 << prefix_bits];
    for item in items {
        chunks[prefix_of(&item.0, prefix_bits)].push(*item);
    }
    chunks
}

/// A snapshot manifest folds to the tree root, each chunk checks alone, and
/// the forgeries a count-based manifest would accept are refused.
#[test]
fn snapshot_manifest_folds_to_the_root_and_forgeries_fail() {
    for (entries, prefix_bits) in [(1u64, 4usize), (2, 4), (40, 4), (40, 8), (3_000, 12)] {
        let mut items: Vec<(Digest, Digest)> = (0..entries)
            .map(|i| (key_hash(&key(i)), value_hash(&value(i, 0))))
            .collect();
        items.sort_unstable();
        let root = reference_root(&items);
        let chunks = chunks_of(&items, prefix_bits);
        let manifest: Vec<ChunkSummary> = chunks
            .iter()
            .map(|chunk| chunk_summary(chunk, prefix_bits))
            .collect();
        assert_eq!(
            fold_manifest(&manifest, prefix_bits),
            Some(root),
            "{entries} entries"
        );
        for (index, chunk) in chunks.iter().enumerate() {
            assert!(verify_chunk(&manifest[index], index, prefix_bits, chunk));
        }

        // The forgery of the review: the whole tree passed off as one chunk.
        let mut forged = vec![ChunkSummary::Empty; 1 << prefix_bits];
        forged[0] = ChunkSummary::Subtree { hash: root };
        if entries > 1 {
            assert_ne!(fold_manifest(&forged, prefix_bits), Some(root));
        }
        // An inner hash offered as a lone leaf cannot be: the verifier hashes
        // the leaf itself, with the leaf tag.
        forged[0] = ChunkSummary::SingleLeaf {
            key_hash: EMPTY,
            value_hash: root,
        };
        assert_ne!(fold_manifest(&forged, prefix_bits), Some(root));
    }

    let mut items: Vec<(Digest, Digest)> = (0..200)
        .map(|i| (key_hash(&key(i)), value_hash(&value(i, 0))))
        .collect();
    items.sort_unstable();
    let prefix_bits = 4;
    let chunks = chunks_of(&items, prefix_bits);
    let manifest: Vec<ChunkSummary> = chunks
        .iter()
        .map(|chunk| chunk_summary(chunk, prefix_bits))
        .collect();
    let (index, chunk) = chunks
        .iter()
        .enumerate()
        .find(|(_, c)| c.len() > 3)
        .expect("a chunk");

    let mut missing = chunk.clone();
    missing.pop();
    assert!(!verify_chunk(
        &manifest[index],
        index,
        prefix_bits,
        &missing
    ));
    let mut changed = chunk.clone();
    changed[1].1[0] ^= 1;
    assert!(!verify_chunk(
        &manifest[index],
        index,
        prefix_bits,
        &changed
    ));
    let mut unsorted = chunk.clone();
    unsorted.swap(0, 1);
    assert!(!verify_chunk(
        &manifest[index],
        index,
        prefix_bits,
        &unsorted
    ));
    let mut duplicated = chunk.clone();
    duplicated.insert(1, chunk[0]);
    assert!(!verify_chunk(
        &manifest[index],
        index,
        prefix_bits,
        &duplicated
    ));
    // The right entries offered for the wrong chunk.
    let other = (index + 1) % (1 << prefix_bits);
    assert!(!verify_chunk(&manifest[index], other, prefix_bits, chunk));
    // A lone leaf listed under a chunk it does not belong to.
    let mut misplaced = vec![ChunkSummary::Empty; 1 << prefix_bits];
    misplaced[other] = ChunkSummary::SingleLeaf {
        key_hash: chunk[0].0,
        value_hash: chunk[0].1,
    };
    assert_eq!(fold_manifest(&misplaced, prefix_bits), None);
    assert_eq!(fold_manifest(&manifest[1..], prefix_bits), None);
    assert_eq!(
        fold_manifest(
            &[ChunkSummary::Subtree { hash: EMPTY }, ChunkSummary::Empty],
            1
        ),
        None
    );
}

/// Deleting every entry returns the empty root and leaves no node behind.
#[test]
fn deleting_everything_returns_the_empty_root() {
    let scratch = Scratch::new("delete-all");
    let store = Store::open(&scratch.file(), 16 << 20).expect("open");
    let writes: Vec<_> = (0..200).map(|i| (key(i), Some(value(i, 0)))).collect();
    store.apply_block(1, &writes, false, 0).expect("apply");
    let deletes: Vec<_> = (0..200).map(|i| (key(i), None)).collect();
    let outcome = store.apply_block(2, &deletes, false, 0).expect("apply");
    assert_eq!(outcome.root, EMPTY);
    assert_eq!(store.counts().expect("counts"), (0, 0, 0));
}

/// A proof of presence and a proof of absence check against the root; a
/// changed value, a changed sibling, a proof for another key and a proof
/// against another root do not.
#[test]
fn proofs_hold_and_tampered_proofs_fail() {
    let scratch = Scratch::new("proofs");
    let store = Store::open(&scratch.file(), 16 << 20).expect("open");
    let writes: Vec<_> = (0..1_000).map(|i| (key(i), Some(value(i, 0)))).collect();
    let root = store.apply_block(1, &writes, false, 0).expect("apply").root;

    let mut absent_by_empty = 0;
    let mut absent_by_other_leaf = 0;
    for index in 0..2_000u64 {
        let key = key(index);
        let proof = store.prove(&key).expect("prove");
        let proven = verify_proof(&root, &key_hash(&key), &proof);
        if index < 1_000 {
            assert_eq!(
                proven,
                Some(Some(value_hash(&value(index, 0)))),
                "present {index}"
            );
        } else {
            assert_eq!(proven, Some(None), "absent {index}");
            match proof.terminal {
                Terminal::Empty => absent_by_empty += 1,
                Terminal::Leaf { .. } => absent_by_other_leaf += 1,
            }
        }
    }
    assert!(absent_by_empty > 0 && absent_by_other_leaf > 0);

    let present = key(3);
    let proof = store.prove(&present).expect("prove");
    assert!(!proof.siblings.is_empty());

    let mut wrong_value = proof.clone();
    if let Terminal::Leaf { value_hash, .. } = &mut wrong_value.terminal {
        value_hash[0] ^= 1;
    }
    assert_eq!(verify_proof(&root, &key_hash(&present), &wrong_value), None);

    let mut wrong_sibling = proof.clone();
    wrong_sibling.siblings[0][0] ^= 1;
    assert_eq!(
        verify_proof(&root, &key_hash(&present), &wrong_sibling),
        None
    );

    let mut claims_absent = proof.clone();
    claims_absent.terminal = Terminal::Empty;
    assert_eq!(
        verify_proof(&root, &key_hash(&present), &claims_absent),
        None
    );

    // The proof of one key says nothing about another key.
    assert_eq!(verify_proof(&root, &key_hash(&key(4)), &proof), None);

    let mut other_root = root;
    other_root[47] ^= 1;
    assert_eq!(verify_proof(&other_root, &key_hash(&present), &proof), None);

    let mut too_long = proof;
    too_long.siblings = vec![EMPTY; MAX_PROOF_SIBLINGS + 1];
    assert_eq!(verify_proof(&root, &key_hash(&present), &too_long), None);
}

/// After a block the store can be closed and opened again: same version, same
/// root, same entries, and the next block continues from them.
#[test]
fn root_and_entries_survive_a_reopen() {
    let scratch = Scratch::new("reopen");
    let (root, next_root_expected) = {
        let store = Store::open(&scratch.file(), 16 << 20).expect("open");
        let writes: Vec<_> = (0..300).map(|i| (key(i), Some(value(i, 0)))).collect();
        let root = store.apply_block(1, &writes, true, 0).expect("apply").root;
        let mut model: BTreeMap<_, _> = (0..300).map(|i| (key(i), value(i, 0))).collect();
        model.insert(key(5), value(5, 2));
        (root, model_root(&model))
    };
    let store = Store::open(&scratch.file(), 16 << 20).expect("reopen");
    assert_eq!(store.root().expect("root"), (1, root));
    assert_eq!(store.get(&key(5)).expect("get"), Some(value(5, 0)));
    assert_eq!(
        store.recompute_root_from_entries().expect("recompute"),
        root
    );
    let outcome = store
        .apply_block(2, &[(key(5), Some(value(5, 2)))], true, 0)
        .expect("apply");
    assert_eq!(outcome.root, next_root_expected);
}

/// A block whose version does not follow the store's version is refused and
/// changes nothing; so is a block that is dropped before its commit.
#[test]
fn a_block_out_of_sequence_changes_nothing() {
    let scratch = Scratch::new("sequence");
    let store = Store::open(&scratch.file(), 16 << 20).expect("open");
    let root = store
        .apply_block(1, &[(key(1), Some(value(1, 0)))], false, 0)
        .expect("apply")
        .root;
    for wrong in [0, 1, 3] {
        assert!(store
            .apply_block(wrong, &[(key(2), Some(value(2, 0)))], false, 0)
            .is_err());
    }
    assert_eq!(store.root().expect("root"), (1, root));
    assert_eq!(store.get(&key(2)).expect("get"), None);
}

/// With `keep_versions` > 0 the replaced nodes stay until the pruner reaches
/// them; pruning later leaves exactly the live tree.
#[test]
fn pruning_removes_exactly_the_replaced_nodes() {
    let kept = Scratch::new("prune-kept");
    let store = Store::open(&kept.file(), 16 << 20).expect("open");
    let writes: Vec<_> = (0..400).map(|i| (key(i), Some(value(i, 0)))).collect();
    store.apply_block(1, &writes, false, 0).expect("apply");
    let (_, live_nodes, _) = store.counts().expect("counts");
    for version in 2..=10u64 {
        store
            .apply_block(
                version,
                &[(key(version), Some(value(version, version)))],
                false,
                100,
            )
            .expect("apply");
    }
    let (_, nodes, stale) = store.counts().expect("counts");
    assert!(stale > 0);
    assert_eq!(nodes, live_nodes + stale, "old versions are still stored");
    // Half in a transaction of its own, the rest with the next block.
    let (pruned_alone, _) = store.prune_through(5, false).expect("prune");
    assert!(pruned_alone > 0 && pruned_alone < stale);
    assert_eq!(
        store.recompute_root_from_entries().expect("recompute"),
        store.root().expect("root").1
    );
    let outcome = store.apply_block(11, &[], false, 0).expect("apply");
    assert_eq!(outcome.work.nodes_pruned + pruned_alone, stale);
    assert_eq!(store.counts().expect("counts"), (400, live_nodes, 0));
    assert_eq!(
        store.recompute_root_from_entries().expect("recompute"),
        store.root().expect("root").1
    );
}

/// The work of a block that touches a fixed number of entries grows with the
/// logarithm of the store, not with its size: with 64 times more entries a
/// whole-state method does 64 times the work; this does at most 3 times the
/// hashes and node writes. (The tree is 6 binary levels deeper, and the
/// prototype hashes all 15 inner positions of every 16-way node it touches.)
#[test]
fn work_per_block_grows_with_the_logarithm_of_the_store_not_its_size() {
    let scratch = Scratch::new("flat-work");
    let store = Store::open(&scratch.file(), 64 << 20).expect("open");
    let mut version = 0u64;
    let mut size = 0u64;
    let mut seed = 99u64;
    let mut measure = |target: u64, version: &mut u64, size: &mut u64| -> (u64, u64) {
        while *size < target {
            let end = (*size + 2_000).min(target);
            let writes: Vec<_> = (*size..end).map(|i| (key(i), Some(value(i, 0)))).collect();
            *version += 1;
            store
                .apply_block(*version, &writes, false, 0)
                .expect("load");
            *size = end;
        }
        let (mut hashes, mut nodes) = (0, 0);
        for _ in 0..20 {
            let writes: Vec<_> = (0..16)
                .map(|_| {
                    let index = split_mix(&mut seed) % target;
                    (key(index), Some(value(index, *version)))
                })
                .collect();
            *version += 1;
            let work = store
                .apply_block(*version, &writes, false, 0)
                .expect("apply")
                .work;
            hashes += work.hashes;
            nodes += work.nodes_written;
        }
        (hashes, nodes)
    };
    let (small_hashes, small_nodes) = measure(1_000, &mut version, &mut size);
    let (large_hashes, large_nodes) = measure(64_000, &mut version, &mut size);
    assert!(
        large_hashes <= 3 * small_hashes,
        "{small_hashes} -> {large_hashes} hashes"
    );
    assert!(
        large_nodes <= 3 * small_nodes,
        "{small_nodes} -> {large_nodes} node writes"
    );
}

#[test]
fn membership_checks_catch_missing_and_replayed_tagged_values() {
    let scratch = Scratch::new("stale-value");
    let store = Store::open(&scratch.file(), 16 << 20).unwrap();
    store
        .apply_block(
            1,
            &[(key(1), Some(value(1, 1))), (key(2), Some(value(2, 1)))],
            true,
            8,
        )
        .unwrap();
    let snapshot = store.database.begin_read().unwrap();
    let table = snapshot.open_table(STATE).unwrap();
    let old = table
        .get(key(1).as_slice())
        .unwrap()
        .unwrap()
        .value()
        .to_vec();
    store
        .apply_block(2, &[(key(1), Some(value(1, 2)))], true, 8)
        .unwrap();
    let transaction = store.database.begin_write().unwrap();
    {
        let mut table = transaction.open_table(STATE).unwrap();
        table.insert(key(1).as_slice(), old.as_slice()).unwrap();
        table.remove(key(2).as_slice()).unwrap();
    }
    transaction.commit().unwrap();
    drop(table);
    drop(snapshot);
    drop(store);
    let store = Store::open(&scratch.file(), 16 << 20).unwrap();
    assert!(store.get(&key(1)).is_err());
    assert!(store.read_many(&[key(2)]).is_err());
    assert!(store.apply_block(3, &[(key(2), None)], true, 0).is_err());
    assert_eq!(store.root().unwrap().0, 2);
}

#[test]
fn shifted_singleton_and_missing_child_refuse_an_update() {
    let scratch = Scratch::new("child-location");
    let store = Store::open(&scratch.file(), 16 << 20).unwrap();
    // Two keys in opposite binary halves, each alone in its half. Moving a
    // lifted leaf within that half leaves the binary fold unchanged.
    let left = (0..).find(|&i| nibble(&key_hash(&key(i)), 0) == 0).unwrap();
    let right = (0..).find(|&i| nibble(&key_hash(&key(i)), 0) == 8).unwrap();
    let root = store
        .apply_block(
            1,
            &[
                (key(left), Some(value(left, 1))),
                (key(right), Some(value(right, 1))),
            ],
            true,
            0,
        )
        .unwrap()
        .root;
    for missing in [false, true] {
        let txn = store.database.begin_write().unwrap();
        {
            let mut nodes = txn.open_table(NODES).unwrap();
            let root_key = node_key(1, &[]);
            let row = nodes
                .get(root_key.as_slice())
                .unwrap()
                .unwrap()
                .value()
                .to_vec();
            let Node::Internal { mut children } = decode_node(&row).unwrap() else {
                panic!("expected branch");
            };
            if missing {
                children[0] = children[1].take();
                nodes.remove(node_key(1, &[0]).as_slice()).unwrap();
            } else {
                children[1] = children[0].take();
            }
            nodes
                .insert(
                    root_key.as_slice(),
                    encode_node(&Node::Internal { children }).as_slice(),
                )
                .unwrap();
        }
        txn.commit().unwrap();
        assert!(store.read_many(&[key(left)]).is_err());
        assert!(store
            .apply_block(2, &[(key(left), Some(value(left, 2)))], true, 0)
            .is_err());
        assert_eq!(store.root().unwrap(), (1, root));
    }
}

#[test]
fn prune_rejects_a_missing_retired_row_after_reopen() {
    let scratch = Scratch::new("missing-retired");
    {
        let store = Store::open(&scratch.file(), 16 << 20).unwrap();
        for height in 1..=2 {
            store
                .apply_block(height, &[(key(1), Some(value(1, height)))], true, 8)
                .unwrap();
        }
        let txn = store.database.begin_write().unwrap();
        txn.open_table(NODES)
            .unwrap()
            .remove(node_key(1, &[]).as_slice())
            .unwrap();
        txn.commit().unwrap();
    }
    let store = Store::open(&scratch.file(), 16 << 20).unwrap();
    let before = store.counts().unwrap();
    assert!(store.prune_through(2, true).is_err());
    assert_eq!(
        store.counts().unwrap(),
        before,
        "failed prune must keep its intent"
    );
    assert_eq!(store.get(&key(1)).unwrap(), Some(value(1, 2)));
}
