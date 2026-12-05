//! Guard-off account transitions for the new devnet. The caller stages rows, receipts,
//! supply burns and work in the same block overlay.
use postfiat_types::root_accounts::{Account, ChainHash, Domain, Envelope, Result, RootAddress};
use std::collections::BTreeMap;

/// The verification price for the operation's role, applicable expansion price and reserve
/// are supplied by the historical profile. Expansion is zero for an existing transfer payee.
#[derive(Clone, Copy)]
pub struct Prices {
    pub root_verify_fee: u64,
    pub everyday_verify_fee: u64,
    pub bind_expansion: u64,
    pub creation_expansion: u64,
    pub reserve: u64,
    pub max_transaction_bytes: usize,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkBudget {
    pub bytes: usize,
    pub verifications: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub struct AccountReceipt {
    pub intent_id: [u8; 48],
    pub signed_bytes: usize,
    pub verifications: u64,
    pub fee_burned: u64,
    pub minimum_fee: u64,
    pub reserve: u64,
    pub expansion_fee: u64,
}
impl WorkBudget {
    fn decode<'a>(&self, prices: &Prices, wire: &'a [u8]) -> Result<Envelope<'a>> {
        let env = Envelope::decode(wire, prices.max_transaction_bytes.min(self.bytes))?;
        if self.verifications == 0 {
            return Err("verification budget exhausted");
        }
        Ok(env)
    }
    fn consume(&mut self, receipt: &AccountReceipt) {
        self.bytes -= receipt.signed_bytes;
        self.verifications -= receipt.verifications;
    }
}
impl Prices {
    fn receipt(
        &self,
        env: &Envelope<'_>,
        hash: ChainHash,
        len: usize,
        expansion: u64,
    ) -> Result<AccountReceipt> {
        let minimum_fee = (len as u64)
            .div_ceil(512)
            .max(1)
            .checked_add(if env.kind() == 4 {
                self.root_verify_fee
            } else {
                self.everyday_verify_fee
            })
            .and_then(|f| f.checked_add(expansion))
            .ok_or("fee overflow")?;
        let fee = env.intent().fee;
        if fee < minimum_fee {
            return Err("insufficient fee");
        }
        Ok(AccountReceipt {
            intent_id: env.id(hash),
            signed_bytes: len,
            verifications: 1,
            fee_burned: fee,
            minimum_fee,
            reserve: self.reserve,
            expansion_fee: expansion,
        })
    }
}
/// Execute against the caller's historical chain parameters and remaining block capacity.
pub struct AccountBlock<'a> {
    pub domain: &'a Domain,
    pub hash: ChainHash,
    pub prices: Prices,
    pub budget: WorkBudget,
    pub window: BlockWindow,
}
impl AccountBlock<'_> {
    pub fn apply_appointment(
        &mut self,
        row: &mut Account,
        id: RootAddress,
        wire: &[u8],
    ) -> Result<AccountReceipt> {
        let env = self.budget.decode(&self.prices, wire)?;
        if env.kind() != 4 {
            return Err("expected first appointment");
        }
        let receipt =
            self.prices
                .receipt(&env, self.hash, wire.len(), self.prices.bind_expansion)?;
        let balance = row
            .balance
            .checked_sub(receipt.fee_burned)
            .filter(|b| *b >= self.prices.reserve)
            .ok_or("insufficient spendable balance")?;
        let mut next = env.verify_root_control(row, id, self.domain, self.hash)?;
        next.balance = balance;
        self.budget.consume(&receipt);
        *row = next;
        Ok(receipt)
    }
}

/// Historical execution height and the genesis parameter W for gross everyday native debits.
#[derive(Clone, Copy)]
pub struct BlockWindow {
    pub height: u64,
    pub length: u64,
}
impl BlockWindow {
    fn charge(self, row: &Account, debit: u64) -> Result<(u64, u128)> {
        let window = self
            .height
            .checked_sub(1)
            .and_then(|h| h.checked_div(self.length))
            .ok_or("invalid block window")?;
        if window < row.window {
            return Err("account meter is ahead of block");
        }
        let used = if window == row.window { row.used } else { 0 };
        Ok((
            window,
            used.checked_add(u128::from(debit))
                .ok_or("account meter overflow")?,
        ))
    }
}
impl AccountBlock<'_> {
    /// Settle a canonical native payment on staged account rows. Recipient creation grants no signing authority.
    pub fn apply_native_transfer(
        &mut self,
        rows: &mut BTreeMap<RootAddress, Account>,
        wire: &[u8],
    ) -> Result<AccountReceipt> {
        let env = self.budget.decode(&self.prices, wire)?;
        let (to, amount, memo_count) = env.native_payment()?;
        let intent = env.intent();
        let sender = rows.get(&intent.sender).ok_or("missing sender")?;
        let dest = rows.get(&to);
        if dest.is_some_and(|row| row.flags & postfiat_types::ACCOUNT_FLAG_REQUIRE_MEMO != 0)
            && memo_count == 0
        {
            return Err("recipient requires a memo");
        }
        let expansion = if dest.is_none() {
            self.prices.creation_expansion
        } else {
            0
        };
        let receipt = self
            .prices
            .receipt(&env, self.hash, wire.len(), expansion)?;
        let debit = amount.checked_add(intent.fee).ok_or("debit overflow")?;
        let after_debit = sender
            .balance
            .checked_sub(debit)
            .ok_or("insufficient funds")?;
        let self_payment = intent.sender == to;
        let dest_balance = if self_payment {
            after_debit
        } else {
            dest.map_or(0, |row| row.balance)
        };
        let after_credit = dest_balance
            .checked_add(amount)
            .ok_or("recipient balance overflow")?;
        let sender_balance = if self_payment {
            after_credit
        } else {
            after_debit
        };
        if sender_balance < self.prices.reserve || after_credit < self.prices.reserve {
            return Err("below account reserve");
        }
        let (window, used) = self.window.charge(sender, debit)?;
        env.verify_everyday(sender, intent.sender, self.domain)?;
        let sender = rows.get_mut(&intent.sender).expect("checked sender row");
        sender.balance = sender_balance;
        sender.spend_seq = intent.sequence;
        sender.window = window;
        sender.used = used;
        if !self_payment {
            rows.entry(to).or_insert_with(|| Account::funded(0)).balance = after_credit;
        }
        self.budget.consume(&receipt);
        Ok(receipt)
    }
    /// Apply the memo flag under ordinary account authority.
    pub fn apply_account_set(
        &mut self,
        row: &mut Account,
        id: RootAddress,
        wire: &[u8],
    ) -> Result<AccountReceipt> {
        let env = self.budget.decode(&self.prices, wire)?;
        let (set, clear) = env.account_flags()?;
        let receipt = self.prices.receipt(&env, self.hash, wire.len(), 0)?;
        let balance = row
            .balance
            .checked_sub(receipt.fee_burned)
            .filter(|v| *v >= self.prices.reserve)
            .ok_or("insufficient spendable balance")?;
        let (window, used) = self.window.charge(row, receipt.fee_burned)?;
        env.verify_everyday(row, id, self.domain)?;
        row.flags = (row.flags | set) & !clear;
        row.balance = balance;
        row.spend_seq = env.intent().sequence;
        row.window = window;
        row.used = used;
        self.budget.consume(&receipt);
        Ok(receipt)
    }
}
