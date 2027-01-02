//! One ordering rule for live execution, replay and registry wrappers.
use postfiat_types::*;

pub enum TransparentInput<'a> {
    Transfer(&'a SignedTransfer),
    Payment(&'a SignedPaymentV2),
    Asset(&'a SignedAssetTransaction),
    Swap(&'a SignedAtomicSwapTransaction),
    Lane(&'a postfiat_types::FastLanePrimaryTransactionV1),
    Escrow(&'a SignedEscrowTransaction),
    Nft(&'a SignedNftTransaction),
    Offer(&'a SignedOfferTransaction),
}

impl TransparentInput<'_> {
    /// Classify against the same pre-transaction ledger for the entire batch.
    pub fn phase(&self, ledger: &LedgerState) -> u8 {
        use postfiat_types::FastLanePrimaryOperationV1 as Lane;
        let root = match self {
            Self::Transfer(_) | Self::Payment(_) => false,
            Self::Asset(tx) => {
                let op = &tx.unsigned.operation;
                if matches!(op, AssetTransactionOperation::ReplaceEverydayKey(_))
                    || (matches!(op, AssetTransactionOperation::SetFastPayGuard(_))
                        && ledger
                            .account(&tx.unsigned.source)
                            .is_some_and(|account| op.can_use_prepaid_edit(account)))
                {
                    return 0;
                }
                tx.unsigned.uses_root_authority()
            }
            Self::Swap(tx) => tx.unsigned.wholly_root_authorized(),
            Self::Lane(tx) => match &tx.operation {
                Lane::Deposit { signed } => {
                    signed.algorithm_id == postfiat_types::root_accounts::ROOT.algorithm_id()
                }
                Lane::OwnedDeposit { signed } => {
                    signed.algorithm_id == postfiat_types::root_accounts::ROOT.algorithm_id()
                }
                _ => false,
            },
            Self::Escrow(tx) => tx.unsigned.root_business.is_some(),
            Self::Nft(tx) => tx.unsigned.root_business.is_some(),
            Self::Offer(tx) => tx.unsigned.root_business.is_some(),
        };
        if root {
            1
        } else {
            2
        }
    }
}
