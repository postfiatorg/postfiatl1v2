//! Native legacy RC1/DP1/DP2 deposit verifier for resuming pre-existing 20-byte-recipient
//! governed routes without weakening or altering the v3 RC2/DP3/DP4 SP1 guest ELFs.
use pfusdc_sol_ingress_program::{
    account_lt_hash, bank_hash, certificate, deposit_id, shreds, AccountState, BankHashPreimage,
    LtHash, LT_BYTES, MAX_ACCOUNT_DATA,
};
use sha2::{Digest, Sha256};

const LEGACY_RECEIPT_MAGIC: &[u8; 8] = b"PFSOLRC1";
/// magic (8) | route_binding (32) | pftl_recipient (20) | amount (8) | nonce (32) | depositor (32)
const LEGACY_RECEIPT_LEN: usize = 8 + 32 + 20 + 8 + 32 + 32;
const LEGACY_ROW_LEN: usize = 32 + 32 + 20 + 8 + 32 + 32;
const MAX_ANCESTRY_LINKS: usize = 256;
const MAX_FEC_SETS: usize = 1024;
const NODE_PREFIX: &[u8] = b"\x01SOLANA_MERKLE_SHREDS_NODE";
const NODE_TRUNC: usize = 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyReceipt {
    pub address: [u8; 32],
    pub pftl_recipient: [u8; 20],
    pub amount: u64,
    pub nonce: [u8; 32],
    pub depositor: [u8; 32],
    pub deposit_id: [u8; 32],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyStatePublicValues {
    pub bank_hash: [u8; 32],
    pub parent_bank_hash: [u8; 32],
    pub vault_program: [u8; 32],
    pub route_binding: [u8; 32],
    pub changed_accounts: u32,
    pub receipts: Vec<LegacyReceipt>,
}

impl LegacyStatePublicValues {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(136 + self.receipts.len() * LEGACY_ROW_LEN);
        out.extend_from_slice(&self.bank_hash);
        out.extend_from_slice(&self.parent_bank_hash);
        out.extend_from_slice(&self.vault_program);
        out.extend_from_slice(&self.route_binding);
        out.extend_from_slice(&self.changed_accounts.to_le_bytes());
        out.extend_from_slice(&(self.receipts.len() as u32).to_le_bytes());
        for receipt in &self.receipts {
            out.extend_from_slice(&receipt.deposit_id);
            out.extend_from_slice(&receipt.address);
            out.extend_from_slice(&receipt.pftl_recipient);
            out.extend_from_slice(&receipt.amount.to_le_bytes());
            out.extend_from_slice(&receipt.nonce);
            out.extend_from_slice(&receipt.depositor);
        }
        out
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Result<&'a [u8], String> {
        let end = self.at.checked_add(len).ok_or("Truncated")?;
        let slice = self.bytes.get(self.at..end).ok_or("Truncated")?;
        self.at = end;
        Ok(slice)
    }
    fn array<const N: usize>(&mut self) -> Result<[u8; N], String> {
        Ok(self.take(N)?.try_into().expect("length checked"))
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }
    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.array()?))
    }
    fn u64(&mut self) -> Result<u64, String> {
        Ok(u64::from_le_bytes(self.array()?))
    }
    fn preimage(&mut self) -> Result<BankHashPreimage, String> {
        Ok(BankHashPreimage {
            parent_bank_hash: self.array()?,
            signature_count: self.u64()?,
            last_blockhash: self.array()?,
        })
    }
    fn lt_hash(&mut self) -> Result<LtHash, String> {
        Ok(LtHash::from_bytes(self.take(LT_BYTES)?))
    }
    fn account(&mut self) -> Result<AccountState<'a>, String> {
        let lamports = self.u64()?;
        let executable = match self.u8()? {
            0 => false,
            1 => true,
            _ => return Err("InvalidExecutableFlag".into()),
        };
        let owner = self.array()?;
        let len = self.u32()? as usize;
        if len > MAX_ACCOUNT_DATA {
            return Err("AccountDataTooLarge".into());
        }
        Ok(AccountState {
            lamports,
            executable,
            owner,
            data: self.take(len)?,
        })
    }
    fn validator_set(&mut self) -> Result<certificate::ValidatorSet, String> {
        let total = u128::from_le_bytes(self.array()?);
        let count = self.u32()? as usize;
        if count > certificate::MAX_VALIDATORS {
            return Err("TooManyValidators".into());
        }
        let mut validators = Vec::with_capacity(count);
        for _ in 0..count {
            validators.push(certificate::Validator {
                pubkey: self.array()?,
                stake: self.u64()?,
            });
        }
        certificate::ValidatorSet::new(validators, total).map_err(|e| format!("{e:?}"))
    }
    fn aggregate(&mut self) -> Result<certificate::Aggregate<'a>, String> {
        let signature = self
            .take(certificate::SIGNATURE_LEN)?
            .try_into()
            .expect("fixed length");
        let len = u16::from_le_bytes(self.array()?);
        Ok(certificate::Aggregate {
            signature,
            bitmap: self.take(usize::from(len))?,
        })
    }
    fn finality(&mut self) -> Result<certificate::Finality<'a>, String> {
        match self.u8()? {
            0 => Ok(certificate::Finality::Fast(self.aggregate()?)),
            1 => Ok(certificate::Finality::Slow {
                notarize: self.aggregate()?,
                finalize: self.aggregate()?,
            }),
            _ => Err("UnknownFinalityKind".into()),
        }
    }
    fn ancestry_path(&mut self) -> Result<((u64, [u8; 32]), (u64, [u8; 32])), String> {
        let tip_slot = self.u64()?;
        let length = self.u32()? as usize;
        if !(1..=MAX_ANCESTRY_LINKS).contains(&length) {
            return Err("InvalidAncestry".into());
        }
        let mut tip_id = [0u8; 32];
        let mut slot = tip_slot;
        let mut expected = None;
        for _ in 0..length {
            let parent_slot = self.u64()?;
            let parent_id = self.array()?;
            let sets = self.u32()? as usize;
            if parent_slot >= slot || !(1..=MAX_FEC_SETS).contains(&sets) {
                return Err("InvalidAncestry".into());
            }
            let mut leaves = Vec::with_capacity(sets + 1);
            for _ in 0..sets {
                leaves.push(self.array()?);
            }
            leaves.push(shreds::parent_leaf(parent_slot, &parent_id, sets as u32));
            let root = tree_root(leaves);
            if let Some(child_parent) = expected {
                if root != child_parent {
                    return Err("InvalidAncestry".into());
                }
            } else {
                tip_id = root;
            }
            slot = parent_slot;
            expected = Some(parent_id);
        }
        Ok(((tip_slot, tip_id), (slot, expected.unwrap())))
    }
}

fn tree_root(mut level: Vec<[u8; 32]>) -> [u8; 32] {
    while level.len() > 1 {
        let size = level.len();
        level = (0..size)
            .step_by(2)
            .map(|i| {
                let left = &level[i];
                let right = &level[(i + 1).min(size - 1)];
                Sha256::new()
                    .chain_update(NODE_PREFIX)
                    .chain_update(&left[..NODE_TRUNC])
                    .chain_update(&right[..NODE_TRUNC])
                    .finalize()
                    .into()
            })
            .collect();
    }
    level[0]
}

fn lt_add(running: &mut LtHash, other: &[u8; LT_BYTES]) {
    for (lane, pair) in running.0.iter_mut().zip(other.chunks_exact(2)) {
        *lane = lane.wrapping_add(u16::from_le_bytes([pair[0], pair[1]]));
    }
}

fn lt_sub(running: &mut LtHash, other: &[u8; LT_BYTES]) {
    for (lane, pair) in running.0.iter_mut().zip(other.chunks_exact(2)) {
        *lane = lane.wrapping_sub(u16::from_le_bytes([pair[0], pair[1]]));
    }
}

/// Strictly verifies a legacy RC1 (132-byte, 20-byte recipient) state witness.
pub fn verify_state_witness_legacy_v1(witness: &[u8]) -> Result<LegacyStatePublicValues, String> {
    let mut reader = Reader {
        bytes: witness,
        at: 0,
    };
    let claimed_bank_hash: [u8; 32] = reader.array()?;
    let vault_program: [u8; 32] = reader.array()?;
    let route_binding: [u8; 32] = reader.array()?;

    let preimage = reader.preimage()?;
    let lt_after = reader.lt_hash()?;
    if bank_hash(&preimage, &lt_after) != claimed_bank_hash {
        return Err("BankHashMismatch".into());
    }
    let parent_preimage = reader.preimage()?;
    let lt_before = reader.lt_hash()?;
    if bank_hash(&parent_preimage, &lt_before) != preimage.parent_bank_hash {
        return Err("ParentBankHashMismatch".into());
    }

    let count = reader.u32()?;
    let mut running = lt_before;
    let mut addresses: Vec<[u8; 32]> = Vec::with_capacity(count.min(1 << 16) as usize);
    let mut receipts = Vec::new();
    for _ in 0..count {
        let address: [u8; 32] = reader.array()?;
        let old = reader.account()?;
        let new = reader.account()?;
        if let Some(hash) = account_lt_hash(&address, &old) {
            lt_sub(&mut running, &hash);
        }
        if let Some(hash) = account_lt_hash(&address, &new) {
            lt_add(&mut running, &hash);
        }
        addresses.push(address);
        if old.lamports == 0
            && new.lamports > 0
            && new.owner == vault_program
            && new.data.starts_with(LEGACY_RECEIPT_MAGIC)
        {
            let data = new.data;
            if new.executable || data.len() != LEGACY_RECEIPT_LEN || data[8..40] != route_binding {
                return Err("MalformedVaultAccount".into());
            }
            let amount = u64::from_le_bytes(data[60..68].try_into().expect("length checked"));
            if amount == 0 {
                return Err("MalformedVaultAccount".into());
            }
            receipts.push(LegacyReceipt {
                address,
                pftl_recipient: data[40..60].try_into().expect("length checked"),
                amount,
                nonce: data[68..100].try_into().expect("length checked"),
                depositor: data[100..132].try_into().expect("length checked"),
                deposit_id: deposit_id(&vault_program, &address, data),
            });
        }
    }
    if reader.at != reader.bytes.len() {
        return Err("TrailingBytes".into());
    }
    addresses.sort_unstable();
    if addresses.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err("DuplicateAccount".into());
    }
    if running != lt_after {
        return Err("DeltaMismatch".into());
    }
    if receipts.is_empty() {
        return Err("NoReceipt".into());
    }
    Ok(LegacyStatePublicValues {
        bank_hash: claimed_bank_hash,
        parent_bank_hash: preimage.parent_bank_hash,
        vault_program,
        route_binding,
        changed_accounts: count,
        receipts,
    })
}

/// Strictly verifies a legacy RC1 deposit witness and encodes a `PFSOLDP1` or `PFSOLDP2` journal.
pub fn verify_deposit_witness_legacy_v1(witness: &[u8]) -> Result<Vec<u8>, String> {
    let mut reader = Reader {
        bytes: witness,
        at: 0,
    };
    let set = reader.validator_set()?;
    let has_path = reader.bytes.get(reader.at) == Some(&2);
    if has_path {
        reader.at += 1;
    }
    let finality = reader.finality()?;
    let path = if has_path {
        Some(reader.ancestry_path()?)
    } else {
        None
    };

    let block_bytes = &witness[reader.at..];
    let mut block_reader = Reader {
        bytes: block_bytes,
        at: 0,
    };
    let slot = block_reader.u64()?;
    let parent_slot = block_reader.u64()?;
    let parent_block_id: [u8; 32] = block_reader.array()?;
    let shred_count = block_reader.u32()? as usize;
    let payload_len = shred_count
        .checked_mul(shreds::SHRED_PAYLOAD)
        .ok_or("Truncated")?;
    let payloads = block_reader.take(payload_len)?;
    let views: Vec<&[u8]> = payloads.chunks_exact(shreds::SHRED_PAYLOAD).collect();
    let block = shreds::block_from_shreds(slot, parent_slot, &parent_block_id, &views)
        .map_err(|e| format!("{e:?}"))?;
    let footer = shreds::footer_bank_hash(&block).map_err(|e| format!("{e:?}"))?;
    let state_bytes = &block_bytes[block_reader.at..];
    if state_bytes.get(..32).ok_or("Truncated")? != footer {
        return Err("BankHashNotInFooter".into());
    }

    let state = verify_state_witness_legacy_v1(state_bytes)?;
    let (certificate_slot, certificate_id) = match path {
        Some((tip, ancestor)) if ancestor == (slot, block.block_id) => tip,
        Some(_) => return Err("InvalidAncestry".into()),
        None => (slot, block.block_id),
    };
    certificate::verify_finality(
        &set,
        certificate_slot,
        &certificate_id,
        block.shred_version,
        &finality,
    )
    .map_err(|e| format!("{e:?}"))?;

    let ancestry = certificate_slot != slot;
    let mut out = Vec::new();
    out.extend_from_slice(if ancestry { b"PFSOLDP2" } else { b"PFSOLDP1" });
    out.extend_from_slice(&set.hash());
    out.extend_from_slice(&set.total_stake.to_le_bytes());
    out.push(u8::from(matches!(finality, certificate::Finality::Fast(_))));
    out.extend_from_slice(&slot.to_le_bytes());
    out.extend_from_slice(&block.block_id);
    out.extend_from_slice(&block.shred_version.to_le_bytes());
    out.extend_from_slice(&state.encode());
    if ancestry {
        out.extend_from_slice(&certificate_slot.to_le_bytes());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pfusdc_sol_ingress_program::{verify_state_witness, Error, LT_ELEMENTS, RECEIPT_MAGIC};

    fn synth_state_witness(magic: &[u8; 8], recipient: &[u8]) -> Vec<u8> {
        let vault = [7u8; 32];
        let route = [9u8; 32];
        let address = [3u8; 32];
        let mut data = magic.to_vec();
        data.extend_from_slice(&route);
        data.extend_from_slice(recipient);
        data.extend_from_slice(&5_000_000u64.to_le_bytes());
        data.extend_from_slice(&[1u8; 32]);
        data.extend_from_slice(&[0x44u8; 32]);

        let before = LtHash([0u16; LT_ELEMENTS]);
        let mut after = before.clone();
        let new_state = AccountState {
            lamports: 1_809_600,
            executable: false,
            owner: vault,
            data: &data,
        };
        lt_add(&mut after, &account_lt_hash(&address, &new_state).unwrap());

        let parent_preimage = BankHashPreimage {
            parent_bank_hash: [0x11; 32],
            signature_count: 500,
            last_blockhash: [0x22; 32],
        };
        let parent = bank_hash(&parent_preimage, &before);
        let preimage = BankHashPreimage {
            parent_bank_hash: parent,
            signature_count: 501,
            last_blockhash: [0x23; 32],
        };
        let mut out = Vec::new();
        out.extend_from_slice(&bank_hash(&preimage, &after));
        out.extend_from_slice(&vault);
        out.extend_from_slice(&route);
        out.extend_from_slice(&parent);
        out.extend_from_slice(&501u64.to_le_bytes());
        out.extend_from_slice(&[0x23; 32]);
        out.extend_from_slice(&after.to_bytes());
        out.extend_from_slice(&[0x11; 32]);
        out.extend_from_slice(&500u64.to_le_bytes());
        out.extend_from_slice(&[0x22; 32]);
        out.extend_from_slice(&before.to_bytes());
        out.extend_from_slice(&1u32.to_le_bytes());
        out.extend_from_slice(&address);
        // old (absent)
        out.extend_from_slice(&0u64.to_le_bytes());
        out.push(0);
        out.extend_from_slice(&[0u8; 32]);
        out.extend_from_slice(&0u32.to_le_bytes());
        // new (receipt)
        out.extend_from_slice(&1_809_600u64.to_le_bytes());
        out.push(0);
        out.extend_from_slice(&vault);
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&data);
        out
    }

    #[test]
    fn rc1_and_rc2_verifiers_are_strictly_separated() {
        let rc1 = synth_state_witness(LEGACY_RECEIPT_MAGIC, &[0x33; 20]);
        let legacy_values = verify_state_witness_legacy_v1(&rc1).unwrap();
        assert_eq!(legacy_values.receipts.len(), 1);
        assert_eq!(legacy_values.receipts[0].pftl_recipient, [0x33; 20]);
        assert_eq!(legacy_values.encode().len(), 136 + 156);
        assert_eq!(verify_state_witness(&rc1), Err(Error::NoReceipt));

        let rc2 = synth_state_witness(RECEIPT_MAGIC, &[0xAB; 32]);
        let v3_values = verify_state_witness(&rc2).unwrap();
        assert_eq!(v3_values.receipts.len(), 1);
        assert_eq!(v3_values.receipts[0].pftl_recipient, [0xAB; 32]);
        assert_eq!(v3_values.encode().len(), 136 + 168);
        assert_eq!(verify_state_witness_legacy_v1(&rc2).unwrap_err(), "NoReceipt");

        // Malformed RC1 (wrong length) must fail closed.
        let bad_rc1 = synth_state_witness(LEGACY_RECEIPT_MAGIC, &[0x33; 32]);
        assert_eq!(
            verify_state_witness_legacy_v1(&bad_rc1).unwrap_err(),
            "MalformedVaultAccount"
        );
    }
}
