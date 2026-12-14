//! Native EIP-1186 inclusion proofs. Only the root comes from the header.
//! RPC account fields, storage hashes and values are never trusted separately.
use crate::ethereum_beacon::BeaconHeader;
use crate::ethereum_receipt::{bytes_to_nibbles, decode_hex_prefix_path, parse_rlp_exact, Rlp};
use crate::{ethereum_keccak256, EthereumProofError};

const MAX_NODES: usize = 65; // 64 key nibbles plus a terminal leaf
const MAX_NODE_BYTES: usize = 16_384;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedAccount {
    pub nonce: u64,
    pub balance: [u8; 32],
    pub code_hash: [u8; 32],
    storage_root: [u8; 32],
}

impl VerifiedAccount {
    pub fn storage_root(&self) -> [u8; 32] {
        self.storage_root
    }

    /// Supply the full 32-byte slot before trie hashing. A missing value
    /// cannot authorize a zero balance or a non-consumption claim.
    pub fn verify_storage(
        &self,
        slot: [u8; 32],
        nodes: &[Vec<u8>],
    ) -> Result<[u8; 32], EthereumProofError> {
        let value = inclusion(self.storage_root, &slot, nodes)?;
        let word = integer::<32>(&parse_rlp_exact(value)?)?;
        if word == [0; 32] {
            return Err(invalid("zero storage must be absent"));
        }
        Ok(word)
    }
}

/// Authenticate the account and its governed runtime against the same state.
pub fn verify_contract(
    state_root: [u8; 32],
    address: [u8; 20],
    nodes: &[Vec<u8>],
    expected: [u8; 32],
) -> Result<VerifiedAccount, EthereumProofError> {
    let account = verify_account(state_root, address, nodes)?;
    if expected == [0; 32] || account.code_hash != expected || expected == ethereum_keccak256(&[]) {
        return Err(invalid("contract runtime mismatch"));
    }
    Ok(account)
}

pub fn verify_account(
    state_root: [u8; 32],
    address: [u8; 20],
    nodes: &[Vec<u8>],
) -> Result<VerifiedAccount, EthereumProofError> {
    let bytes = inclusion(state_root, &address, nodes)?;
    let account = parse_rlp_exact(bytes)?;
    let [nonce, balance, storage, code] = account.list("account")? else {
        return Err(invalid("expected four account fields"));
    };
    Ok(VerifiedAccount {
        nonce: u64::from_be_bytes(integer(nonce)?),
        balance: integer(balance)?,
        storage_root: storage
            .bytes("storage root")?
            .try_into()
            .map_err(|_| invalid("invalid storage root"))?,
        code_hash: code
            .bytes("code hash")?
            .try_into()
            .map_err(|_| invalid("invalid code hash"))?,
    })
}

/// Follow the execution hash chain from a finalized payload. Forks append
/// fields to the header, preserving these positions. The parent hash covers
/// the entire RLP including all fork-specific suffix fields.
pub fn verify_parent_header(
    child: &BeaconHeader,
    encoded: &[u8],
) -> Result<BeaconHeader, EthereumProofError> {
    if encoded.len() > 4096 || ethereum_keccak256(encoded) != child.parent_hash {
        return Err(invalid("execution parent hash or size mismatch"));
    }
    let header = parse_rlp_exact(encoded)?;
    let fields = header.list("execution header")?;
    if fields.len() < 16 {
        return Err(invalid("incomplete post-Merge execution header"));
    }
    let block_number = u64::from_be_bytes(integer(&fields[8])?);
    if block_number.checked_add(1) != Some(child.block_number) {
        return Err(invalid("execution heights are not consecutive"));
    }
    let hash = |index: usize| -> Result<[u8; 32], EthereumProofError> {
        fields[index]
            .bytes("execution header hash")?
            .try_into()
            .map_err(|_| invalid("invalid execution header hash"))
    };
    Ok(BeaconHeader {
        finalized: child.finalized,
        block_number,
        parent_hash: hash(0)?,
        state_root: hash(3)?,
        receipts_root: hash(5)?,
    })
}

fn integer<const N: usize>(item: &Rlp<'_>) -> Result<[u8; N], EthereumProofError> {
    let bytes = item.bytes("integer")?;
    if bytes.len() > N || bytes.first() == Some(&0) {
        return Err(invalid("oversized or noncanonical Ethereum integer"));
    }
    let mut out = [0; N];
    out[N - bytes.len()..].copy_from_slice(bytes);
    Ok(out)
}

fn invalid(reason: &'static str) -> EthereumProofError {
    EthereumProofError::new("invalid_ethereum_state_proof", reason)
}

// State and storage always use fixed-length secure keys. Unlike the historical
// receipt format, short child nodes are nested RLP lists in their parent.
fn inclusion<'a>(
    root: [u8; 32],
    key: &[u8],
    nodes: &'a [Vec<u8>],
) -> Result<&'a [u8], EthereumProofError> {
    if nodes.is_empty()
        || nodes.len() > MAX_NODES
        || nodes
            .iter()
            .any(|n| n.is_empty() || n.len() > MAX_NODE_BYTES)
    {
        return Err(invalid("state proof outside size bounds"));
    }
    let path = bytes_to_nibbles(&ethereum_keccak256(key));
    let mut remaining = path.as_slice();
    let mut expected = root;
    for (index, encoded) in nodes.iter().enumerate() {
        if (index != 0 && encoded.len() < 32) || ethereum_keccak256(encoded) != expected {
            return Err(invalid("incorrect node reference"));
        }
        let node = parse_rlp_exact(encoded)?;
        let mut current = &node;
        loop {
            let fields = current.list("state trie node")?;
            let child = match fields {
                [compact, value] => {
                    let (leaf, segment) = decode_hex_prefix_path(compact.bytes("compact key")?)?;
                    remaining = remaining
                        .strip_prefix(segment.as_slice())
                        .ok_or_else(|| invalid("state key mismatch"))?;
                    if leaf {
                        if !remaining.is_empty() || index + 1 != nodes.len() {
                            return Err(invalid("incomplete key or trailing proof nodes"));
                        }
                        return value.bytes("leaf value");
                    }
                    if segment.is_empty() || remaining.is_empty() {
                        return Err(invalid("invalid extension path"));
                    }
                    value
                }
                branch if branch.len() == 17 && branch[16].bytes("branch value")?.is_empty() => {
                    let (nibble, rest) = remaining
                        .split_first()
                        .ok_or_else(|| invalid("branch past key"))?;
                    remaining = rest;
                    &branch[usize::from(*nibble)]
                }
                _ => return Err(invalid("invalid state trie node")),
            };
            match child {
                Rlp::List(_, length) if *length < 32 => current = child,
                Rlp::Bytes(hash) if hash.len() == 32 => {
                    expected.copy_from_slice(hash);
                    break;
                }
                _ => return Err(invalid("missing or malformed state trie child")),
            }
        }
    }
    Err(invalid("incomplete state proof"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use postfiat_crypto_provider::hex_to_bytes;
    use serde_json::Value;

    fn fixture() -> Value {
        serde_json::from_str(include_str!(
            "../../../programs/pfusdc-eth-mainnet-ingress/tests/fixtures/mainnet-deposit.json"
        ))
        .unwrap()
    }

    fn word<const N: usize>(v: &Value) -> [u8; N] {
        let hex = v.as_str().unwrap().strip_prefix("0x").unwrap();
        hex_to_bytes(&format!("{hex:0>width$}", width = N * 2))
            .unwrap()
            .try_into()
            .unwrap()
    }

    fn nodes(v: &Value) -> Vec<Vec<u8>> {
        v["mpt_proof"]
            .as_array()
            .unwrap()
            .iter()
            .map(|node| hex_to_bytes(&node.as_str().unwrap()[2..]).unwrap())
            .collect()
    }

    fn state_root(v: &Value) -> [u8; 32] {
        word(&v["helios"]["finality_update"]["finalized_header"]["execution"]["state_root"])
    }

    #[test]
    fn mainnet_vault_and_token_authenticate_all_six_slots() {
        let v = fixture();
        let mut checked = 0;
        for name in ["vault_storage", "token_storage"] {
            let contract = &v[name];
            let account =
                verify_account(state_root(&v), word(&contract["address"]), &nodes(contract))
                    .unwrap();
            assert_eq!(account.nonce, 1);
            assert_eq!(account.balance, [0; 32]);
            assert_eq!(
                account.storage_root(),
                word(&contract["value"]["storageRoot"])
            );
            assert_eq!(account.code_hash, word(&contract["value"]["codeHash"]));
            let check = |hash| {
                verify_contract(
                    state_root(&v),
                    word(&contract["address"]),
                    &nodes(contract),
                    hash,
                )
            };
            assert_eq!(check(account.code_hash).unwrap(), account);
            assert!(check([7; 32]).is_err());
            for slot in contract["storage_slots"].as_array().unwrap() {
                let proven = account
                    .verify_storage(word(&slot["key"]), &nodes(slot))
                    .unwrap();
                assert_eq!(proven, word(&slot["value"]));
                checked += 1;
            }
        }
        assert_eq!(checked, 6);
    }

    #[test]
    fn rejects_wrong_account_root_key_forged_intermediate_and_truncated_paths() {
        let v = fixture();
        let contract = &v["vault_storage"];
        let address = word(&contract["address"]);
        let root = state_root(&v);
        let mut proof = nodes(contract);
        assert!(verify_account([0; 32], address, &proof).is_err());
        assert!(verify_account(root, [0; 20], &proof).is_err());
        for end in 0..proof.len() {
            assert!(verify_account(root, address, &proof[..end]).is_err());
        }
        proof[1][1] ^= 1;
        assert!(verify_account(root, address, &proof).is_err());
    }

    #[test]
    fn storage_is_bound_to_account_and_key_and_requires_exact_termination() {
        let v = fixture();
        let contract = &v["vault_storage"];
        let account =
            verify_account(state_root(&v), word(&contract["address"]), &nodes(contract)).unwrap();
        let slot = &contract["storage_slots"][0];
        let key = word(&slot["key"]);
        let mut proof = nodes(slot);
        assert!(account.verify_storage([1; 32], &proof).is_err());
        let token = &v["token_storage"]["storage_slots"][0];
        assert!(account
            .verify_storage(word(&token["key"]), &nodes(token))
            .is_err());
        proof.push(proof[0].clone());
        assert!(account.verify_storage(key, &proof).is_err());
        proof.pop();
        proof.last_mut().unwrap()[2] ^= 1;
        assert!(account.verify_storage(key, &proof).is_err());
    }

    #[test]
    fn inline_branch_and_leaf_are_consumed_inside_extension() {
        let key = [0; 32];
        let mut path = ethereum_keccak256(&key);
        // Odd extension of 63 nibbles followed by the final branch nibble.
        let last = usize::from(path[31] & 15);
        for i in (1..32).rev() {
            path[i] = (path[i - 1] << 4) | (path[i] >> 4);
        }
        path[0] = 0x10 | (path[0] >> 4);
        let mut branch = vec![vec![0x80]; 17];
        branch[last] = vec![0xc2, 0x20, 42];
        branch[last ^ 1] = vec![0xc2, 0x20, 43];
        let extension = [vec![0xf7, 0xa0], path.to_vec(), vec![0xd5], branch.concat()].concat();
        let root = ethereum_keccak256(&extension);
        assert_eq!(inclusion(root, &key, &[extension]).unwrap(), &[42]);
    }

    #[test]
    fn rejects_empty_extensions_noncanonical_integers_and_excess_work() {
        let empty_extension = vec![0xc2, 0, 1];
        assert!(inclusion(
            ethereum_keccak256(&empty_extension),
            &[1],
            &[empty_extension]
        )
        .is_err());
        assert!(integer::<32>(&Rlp::Bytes(&[0, 1])).is_err());
        assert!(integer::<8>(&Rlp::Bytes(&[1; 9])).is_err());
        assert!(inclusion([1; 32], &[1], &vec![vec![1]; MAX_NODES + 1]).is_err());
        assert!(inclusion([1; 32], &[1], &[vec![0; MAX_NODE_BYTES + 1]]).is_err());
    }
}
