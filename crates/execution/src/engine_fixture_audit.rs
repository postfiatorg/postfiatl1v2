use postfiat_types::LedgerState;
// Compare the same signed fixture on its original and authenticated, reloaded parent.
pub(super) fn reloaded_parent(ledger: &LedgerState) -> LedgerState {
    use postfiat_state_engine::{bare_root, wrap, Config, Engine, Limits, Origin};
    use postfiat_types::keyed_ledger::{decode, entries, Rows};
    let rows = entries(ledger).unwrap();
    let wrapped = wrap(b"fixture", &[0; 48], 1, &bare_root(&rows).unwrap()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let config = Config::new(
        Origin {
            chain_id: b"fixture".to_vec(),
            genesis_digest: [0; 48],
            version: 1,
            parent_id: [0; 48],
            wrapped_root: wrapped,
        },
        Limits {
            record: 64 << 20,
            stage: 128 << 20,
            resident: 8usize << 30,
            leases: 2,
            disk_reserve: 0,
        },
        &[0; 32],
    )
    .unwrap();
    let path = dir.path().join("engine");
    let unexpected_block = |_: &postfiat_state_engine::View, _: &[u8]| {
        Err(std::io::Error::other("unexpected block in fixture parent"))
    };
    drop(
        Engine::create(
            &path,
            config.clone(),
            rows.into_iter(),
            unexpected_block,
            None,
        )
        .unwrap(),
    );
    let db = Engine::open(&path, config, unexpected_block, None).unwrap();
    let view = db.view().unwrap();
    assert_eq!(view.wrapped(), wrapped);
    let mut restored = Rows::new();
    view.visit(|key, value| {
        restored.insert(key.to_vec(), value.to_vec());
        Ok(())
    })
    .unwrap();
    let parent = decode(&restored).unwrap();
    assert_eq!(
        postfiat_state_engine::bare_root(entries(&parent).unwrap()).unwrap(),
        view.root()
    );
    parent
}

pub(super) fn compare<T: Eq + std::fmt::Debug>(
    ledger: &mut LedgerState,
    kind: &str,
    run: impl Fn(&mut LedgerState) -> T,
) -> Option<T> {
    use std::cell::Cell;
    thread_local! { static REENTERED: Cell<bool> = const { Cell::new(false) }; }
    if REENTERED.with(|flag| flag.replace(true)) {
        return None;
    }
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            REENTERED.with(|flag| flag.set(false));
        }
    }
    let _reset = Reset;
    let mut restored = reloaded_parent(ledger);
    let original = run(ledger);
    assert_eq!(original, run(&mut restored), "outcome for {kind}");
    let root = |l: &LedgerState| {
        postfiat_state_engine::bare_root(postfiat_types::keyed_ledger::entries(l).unwrap()).unwrap()
    };
    assert_eq!(root(ledger), root(&restored), "post-state for {kind}");
    eprintln!("ENGINE_FIXTURE_KIND {kind}");
    Some(original)
}
