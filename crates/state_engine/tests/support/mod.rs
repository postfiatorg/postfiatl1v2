use postfiat_state_engine::*;
use sha3::{Digest, Sha3_384};
use std::collections::BTreeMap;
pub type Rows = BTreeMap<Vec<u8>, Vec<u8>>;
pub fn hash(t: u8, pieces: &[&[u8]]) -> Hash {
    let mut h = Sha3_384::new();
    h.update([t]);
    for p in pieces {
        h.update(p);
    }
    h.finalize().into()
}
pub fn independent(rows: &Rows) -> Hash {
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
pub fn config() -> Config {
    Config::new(
        Origin {
            chain_id: b"T".to_vec(),
            genesis_digest: [0; 48],
            version: 1,
            parent_id: [0; 48],
            wrapped_root: wrap(b"T", &[0; 48], 1, &[0; 48]).unwrap(),
        },
        Limits {
            resident: 48usize << 30,
            leases: 16,
            disk_reserve: 16 << 20,
            record: 1 << 20,
            stage: 8 << 20,
        },
        &(0..32).collect::<Vec<_>>(),
    )
    .unwrap()
}
pub fn tape(parent: &View, evidence: &[u8]) -> Result<Block> {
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

pub trait TapeSubmit {
    fn apply(&mut self, e: &[u8]) -> Result<Tip>;
}
impl TapeSubmit for Engine {
    fn apply(&mut self, e: &[u8]) -> Result<Tip> {
        let p = self.view()?;
        let id = if e == b"X" {
            [17; 48]
        } else {
            hash(7, &[&p.id(), e])
        };
        self.submit(p.height() + 1, id, e)
    }
}
