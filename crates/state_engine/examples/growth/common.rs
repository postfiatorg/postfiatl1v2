use postfiat_state_engine::*;
use sha3::{Digest, Sha3_384};
pub const SEED: u64 = 0x706f737466696174;
pub fn mix(s: &mut u64) -> u64 {
    *s = s.wrapping_add(0x9e3779b97f4a7c15);
    let mut x = *s;
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
    x ^ (x >> 31)
}
pub fn digest(t: u8, b: &[u8]) -> Hash {
    let mut h = Sha3_384::new();
    h.update([t]);
    h.update(b);
    h.finalize().into()
}
pub fn key(i: u64) -> Vec<u8> {
    let h = digest(3, &i.to_be_bytes());
    if i.is_multiple_of(11) {
        [b"account/".as_slice(), &h[..20]].concat()
    } else {
        [b"fastpay_fence/".as_slice(), &h].concat()
    }
}
pub fn size(i: u64) -> usize {
    if i.is_multiple_of(11) {
        2000
    } else {
        840
    }
}
pub fn value(i: u64, rev: u64, n: usize) -> Vec<u8> {
    let mut s = i ^ rev.rotate_left(32) ^ 0x5bd1e995;
    let mut v = vec![0; n];
    for w in v.chunks_exact_mut(8) {
        w.copy_from_slice(&mix(&mut s).to_le_bytes())
    }
    v
}
pub fn config(n: u64) -> Config {
    let root=match n{
 1000000=>"5d489407a3d1e07e0bc95f58726f10975acf64c3c543938e6883519ff8f82b46358152cf1f154b71c9896316032f9603",
 11000000=>"f00e5cfeb2162b328bdfd65609b840f83ea999cb0fa71a3faf560953e4e4975436d453379631b343d785cedebeaed492",
 21000000=>"751d10a9da9bd39384c214e4eefab22cb7346b92b44991fdd67ae16c0670e6de3b0f2f3ac475d884ed6c8c38fe1ada31",_=>panic!("unsupported fixture")};
    Config::new(
        Origin {
            chain_id: b"T".to_vec(),
            genesis_digest: [0; 48],
            version: 1,
            parent_id: [0; 48],
            wrapped_root: wrap(
                b"T",
                &[0; 48],
                1,
                &hex::decode(root).unwrap().try_into().unwrap(),
            )
            .unwrap(),
        },
        Limits {
            resident: 48usize << 30,
            leases: 16,
            disk_reserve: 16 << 20,
            record: 64 << 20,
            stage: 1 << 30,
        },
        &(0..32).collect::<Vec<_>>(),
    )
    .unwrap()
}
pub fn execute(p: &View, tape: &[u8]) -> Result<Block> {
    let fail = || std::io::Error::other("invalid test tape");
    if tape.len() < 9 {
        return Err(fail());
    }
    let rev = u64::from_be_bytes(tape[..8].try_into().unwrap());
    let mut changes = vec![];
    let mut absent = 0;
    let due = tape[8] == 1;
    let mut data = &tape[9..];
    let signed_root = if due {
        if data.len() != 48 {
            return Err(fail());
        }
        let root = data.try_into().unwrap();
        data = &[];
        Some(root)
    } else {
        None
    };
    if !data.len().is_multiple_of(11) {
        return Err(fail());
    }
    for row in data.chunks_exact(11) {
        let id = u64::from_be_bytes(row[1..9].try_into().unwrap());
        let n = u16::from_be_bytes(row[9..11].try_into().unwrap()) as usize;
        match row[0] {
            1 => changes.push(Change::Put(key(id), value(id, rev, n))),
            2 => changes.push(Change::Delete(key(id))),
            3 => {
                if p.get(&key(id))?.is_some() {
                    return Err(fail());
                }
                absent += 1
            }
            _ => return Err(fail()),
        }
    }
    std::hint::black_box(absent);
    Ok(Block {
        height: p.height() + 1,
        parent: p.id(),
        id: digest(7, &[p.id().as_slice(), tape].concat()),
        version: 1,
        prior: p.checkpoint(),
        due,
        signed_root,
        receipts: vec![],
        changes,
    })
}

pub fn submit(db: &mut Engine, e: &[u8]) -> Result<Tip> {
    let view = db.view()?;
    let id = digest(7, &[view.id().as_slice(), e].concat());
    db.submit(view.height() + 1, id, e)
}
