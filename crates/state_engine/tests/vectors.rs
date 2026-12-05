use postfiat_state_engine::*;
use proptest::prelude::*;
use sha3::{Digest, Sha3_384};
use std::collections::BTreeMap;
type Rows = BTreeMap<Vec<u8>, Vec<u8>>;
fn hash(t: u8, pieces: &[&[u8]]) -> Hash {
    let mut h = Sha3_384::new();
    h.update([t]);
    for p in pieces {
        h.update(p);
    }
    h.finalize().into()
}
fn independent(rows: &Rows) -> Hash {
    fn fold(entries: &[(Hash, Hash)], depth: usize) -> Hash {
        match entries {
            [] => [0; 48],
            [(_, leaf)] => *leaf,
            _ => {
                let mid =
                    entries.partition_point(|(p, _)| p[depth / 8] & (128 >> (depth % 8)) == 0);
                hash(
                    1,
                    &[
                        &fold(&entries[..mid], depth + 1),
                        &fold(&entries[mid..], depth + 1),
                    ],
                )
            }
        }
    }
    let mut entries: Vec<_> = rows
        .iter()
        .map(|(k, v)| {
            let p = hash(3, &[k]);
            (p, hash(0, &[&p, &hash(2, &[v])]))
        })
        .collect();
    entries.sort();
    fold(&entries, 0)
}
fn config() -> Config {
    Config::new(
        b"T".to_vec(),
        [0; 48],
        1,
        [0; 48],
        wrap(b"T", &[0; 48], 1, &[0; 48]).unwrap(),
        (0..32).collect(),
        1 << 20,
        8 << 20,
    )
    .unwrap()
}
fn tape(parent: &View, evidence: &[u8]) -> Result<Block> {
    let mut ops = Vec::new();
    let due = evidence == b"X";
    if due {
        ops.push(Change::Put(b"a".to_vec(), vec![]));
    } else {
        for c in evidence.chunks_exact(2) {
            let k = vec![c[0]];
            ops.push(if c[1] == 0 {
                Change::Delete(k)
            } else {
                Change::Put(k, vec![c[1]])
            });
        }
    }
    Ok(Block{height:parent.height()+1,parent:parent.id(),id:if due{[17;48]}else{hash(7,&[&parent.id(), evidence])},
       version:1,prior:parent.checkpoint(),due, signed_root:due.then(||hex::decode("342a900ce8fb1054020da7ab9696c4a0bfac00accff1536085e3f699815e4d3936ec93e55ca6ba5912b34b705fde4fbd").unwrap().try_into().unwrap()),receipts:vec![],changes:ops})
}
#[test]
fn journal_vector_and_pinned_delete() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("store");
    let mut db = Engine::create(&dir, config(), std::iter::empty(), tape, None).unwrap();
    db.apply(b"X").unwrap();
    let pinned = db.view().unwrap();
    assert_eq!(pinned.get(b"a").unwrap(), Some(vec![]));
    assert_eq!(hex::encode(pinned.root()),"06015720c721b09e2591388ee58c5729a0780ad8b0f4a837f3a09d682529bf52aa25c7e6656f04638475c7845098b866");
    assert_eq!(
        std::fs::read(dir.join("segment-00000000000000000001")).unwrap(),
        include_bytes!("fixtures/height-one.wal").as_slice()
    );
    db.apply(b"bv").unwrap();
    assert_eq!(hex::encode(db.view().unwrap().root()),"22869d07be2393d3591d5ae6ec0434a12af583e43ebbe61d0575e9cb196830c29b59e7ed790c50272c3596af9a1fd0a2");
    db.apply(b"b\0b\0a\0").unwrap();
    assert_eq!(db.view().unwrap().root(), [0; 48]);
    assert_eq!(pinned.get(b"a").unwrap(), Some(vec![]));
    drop(db);
    assert_eq!(
        Engine::open(&dir, config(), tape, None)
            .unwrap()
            .view()
            .unwrap()
            .root(),
        [0; 48]
    );
}
proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]
    #[test]
    fn random_blocks_match_sorted_fold(blocks in prop::collection::vec(prop::collection::vec((0u8..20,0u8..6),0..20),1..10)){
        let tmp=tempfile::tempdir().unwrap(); let dir=tmp.path().join("s");
        let mut db=Engine::create(&dir,config(),std::iter::empty(),tape,None).unwrap(); let mut rows=Rows::new();
        for ops in blocks {let mut evidence=vec![]; for(k,v)in ops{evidence.extend([k,v]); if v==0{rows.remove(&vec![k]);}else{rows.insert(vec![k],vec![v]);}}
            db.apply(&evidence).unwrap(); prop_assert_eq!(db.view().unwrap().root(),independent(&rows));
        }
        drop(db); let view=Engine::open(&dir,config(),tape,None).unwrap().view().unwrap();
        prop_assert_eq!(view.root(),independent(&rows)); for(k,v) in rows{prop_assert_eq!(view.get(&k).unwrap(),Some(v));}
    }
}
