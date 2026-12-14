// Synthetic L1 receipt trie and L2 execution header. These exercise the same
// anchored-root path as an offline historical import, without a beacon guest.
use postfiat_bridge::ethereum_keccak256 as k;
use postfiat_types::{BaseFinalityProof, BaseSettlement, EthereumReceiptProofV1};
fn rlp(base: u8, bytes: &[u8]) -> Vec<u8> {
    let n = bytes.len();
    if base == 128 && n == 1 && bytes[0] < 128 {
        return bytes.to_vec();
    }
    let mut v = if n < 56 {
        vec![base + n as u8]
    } else if n <= 255 {
        vec![base + 56, n as u8]
    } else {
        vec![base + 57, (n >> 8) as u8, n as u8]
    };
    v.extend(bytes);
    v
}
fn b(bytes: &[u8]) -> Vec<u8> {
    rlp(128, bytes)
}
fn list(v: &[Vec<u8>]) -> Vec<u8> {
    rlp(192, &v.concat())
}
pub fn config(roots: Vec<[u8; 32]>) -> BaseSettlement {
    BaseSettlement {
        registry: [7; 20],
        finalized_receipts_roots: roots,
        beacon: None,
        export_freeze_height: None,
    }
}
pub fn seal(chain: u64, height: u64, root: [u8; 32], age: u64) -> BaseFinalityProof {
    let mut fields = vec![b(&[]); 16];
    fields[0] = b(&[3; 32]);
    fields[3] = b(&[4; 32]);
    fields[5] = b(&root);
    fields[8] = b(&height.to_be_bytes()[height.leading_zeros() as usize / 8..]);
    let header = list(&fields);
    let output = k(&[[0; 32], [4; 32], [5; 32], k(&header)].concat());
    let data = [chain, height, 1, 2, age + 1]
        .map(|i| [[0; 24].as_slice(), &i.to_be_bytes()].concat())
        .concat();
    let topics = list(&[
        b(&k(
            b"OutputSealed(bytes32,uint64,uint64,uint64,uint64,uint64)",
        )),
        b(&output),
    ]);
    let log = list(&[b(&[7; 20]), topics, b(&data)]);
    let receipt = list(&[b(&[1]), b(&[1]), b(&[0; 256]), list(&[log])]);
    let leaf = list(&[b(&[0x20, 0x80]), b(&receipt)]);
    BaseFinalityProof {
        l1_receipts_root: k(&leaf),
        beacon: None,
        receipt: EthereumReceiptProofV1 {
            transaction_index: 0,
            receipt_rlp: receipt,
            proof_nodes_rlp: vec![leaf],
        },
        log_index: 0,
        output_header: header,
        message_passer_storage_root: [5; 32],
        parents: vec![],
    }
}
