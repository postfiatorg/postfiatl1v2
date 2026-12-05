use postfiat_state_engine::*;
use proptest::prelude::*;
mod support;
use support::*;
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
        std::fs::read(dir.join("wal/0000000000000001")).unwrap(),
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

#[test]
fn published_three_height_checkpoint_bytes() {
    use sha2::{Digest, Sha256};
    use std::fs;
    fn execute(p: &View, e: &[u8]) -> Result<Block> {
        if e == b"X" {
            return tape(p, e);
        }
        let mut b = tape(p, e)?;
        match e {
            b"Y" if p.height() == 1 => {
                b.id = [0x22; 48];
                b.changes = [
                    (b"b", b"v".as_slice()),
                    (b"e", b"x"),
                    (b"d", b""),
                    (b"a", b"v"),
                ]
                .into_iter()
                .map(|(k, v)| Change::Put(k.to_vec(), v.to_vec()))
                .collect();
            }
            b"Z" if p.height() == 2 => {
                b.id = [0x33; 48];
                b.due = true;
                b.changes = vec![Change::Delete(b"e".to_vec())];
                let rows = [
                    (b"a".to_vec(), b"v".to_vec()),
                    (b"b".to_vec(), b"v".to_vec()),
                    (b"d".to_vec(), vec![]),
                ]
                .into_iter()
                .collect();
                b.signed_root = Some(wrap(b"T", &[0; 48], 1, &independent(&rows))?);
            }
            _ => return Err(std::io::Error::other("bad fixture")),
        }
        Ok(b)
    }
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path().join("db");
    let mut db = Engine::create(&d, config(), std::iter::empty(), execute, None).unwrap();
    db.submit(1, [17; 48], b"X").unwrap();
    let first = fs::read(d.join("wal/0000000000000001")).unwrap();
    assert_eq!(first, include_bytes!("fixtures/height-one.wal"));
    assert_eq!(
        hex::encode(Sha256::digest(&first)),
        "53c53a68ae2c1b42f05a2885fc2349c6edfb639707e3dfef83947677c87f5762"
    );
    assert_eq!(hex::encode(&first[first.len()-80..first.len()-32]),"f976bc590f9f977c3429471ccf13225441c9d349036a9c81ba42aa24fb79f252d65d62010bdbaee62e78cabc96a1cfcd");
    let cut = db.begin_checkpoint(0).unwrap().build().unwrap();
    db.finish_checkpoint(cut).unwrap();
    drop(db);
    let mut db = Engine::open(&d, config(), execute, None).unwrap();
    db.submit(1, [17; 48], b"X").unwrap();
    db.submit(2, [34; 48], b"Y").unwrap();
    assert!(db.begin_checkpoint(0).is_err());
    db.submit(3, [51; 48], b"Z").unwrap();
    let records = fs::read(d.join("wal/0000000000000002")).unwrap();
    let second = include_bytes!("fixtures/height-2.wal");
    let third = include_bytes!("fixtures/height-3.wal");
    assert_eq!(&records[..second.len()], second);
    assert_eq!(&records[second.len()..], third);
    assert_eq!(
        hex::encode(Sha256::digest(second)),
        "9adaa141637529cf301c6ee770efe1c4075b747c6d9b4cded4d8d0fe0329a8e0"
    );
    assert_eq!(
        hex::encode(Sha256::digest(third)),
        "c7c5348adbd79485601be2fc7c14ecbd44b4cc1fc44621a94e2277f337e8add1"
    );
    let cut = db.begin_checkpoint(0).unwrap().build().unwrap();
    db.finish_checkpoint(cut).unwrap();
    assert_eq!(
        fs::read(d.join("archive/0000000000000001")).unwrap(),
        b"\0\0\0\x01X"
    );
    assert_eq!(
        fs::read(d.join("archive/0000000000000002")).unwrap(),
        b"\0\0\0\x01Y\0\0\0\x01Z"
    );
    let current = hex::encode(fs::read(d.join("CURRENT")).unwrap());
    assert_eq!(
        current,
        "655f8604ae4e20f5995c4acfe757a562b618b5eb4d45d14b45925a1daeda5ab6"
    );
    let dir = d.join("gen").join(current);
    assert_eq!(
        fs::read(dir.join("rows")).unwrap(),
        include_bytes!("fixtures/cut-3.rows")
    );
    let manifest = fs::read(dir.join("manifest")).unwrap();
    assert_eq!(manifest, include_bytes!("fixtures/cut-3.manifest"));
    assert_eq!(
        hex::encode(&manifest[258..290]),
        "7dfad557c483ded4c1848d7ff2bdb35488fd43e9ef0bba18c51a0e5aabe9ef6d"
    );
    drop(db);
    Engine::open(&d, config(), execute, None)
        .unwrap()
        .submit(3, [51; 48], b"Z")
        .unwrap();
}
