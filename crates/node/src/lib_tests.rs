#[cfg(test)]
mod tests {
    #[path = "../../tests/common/ports.rs"]
    mod ports;
    #[path = "../../../../benchmarks/fee-sizing/measure.rs"]
    pub(crate) mod fee_measure;
    mod empirical_fee;
    include!("tests/helpers_orchard_transfer_escrow.rs");
    include!("tests/asset_orchard_issued_tests.rs");
    include!("tests/asset_nft_offer_tests.rs");
    include!("tests/fx_fix_query_tests.rs");
    include!("tests/asset_orchard_pricing_read_tests.rs");
    include!("tests/asset_orchard_pricing_enforcement_tests.rs");
    include!("tests/private_pool_read_tests.rs");
    include!("tests/private_readiness_read_tests.rs");
    include!("tests/asset_orchard_egress_policy_tests.rs");
    include!("tests/asset_orchard_ingress_binding_tests.rs");
    include!("tests/orchard_deposit_binding_tests.rs");
    mod asset_orchard_sound_circuits_cutover_tests;
    include!("tests/private_pool_receipt_market_tests.rs");
    include!("tests/yolo_target_receipt_tests.rs");
    include!("tests/nav_reserve_proof_status_tests.rs");
    include!("tests/private_action_admission_tests.rs");
    include!("tests/private_action_resolve_tests.rs");
    mod a666_recovery_regression_tests;
    mod account_tx_chunked_index;
    mod account_tx_commit_index;
    mod account_tx_escrow_finish_row;
    mod account_tx_exchange_history;
    mod account_tx_truncation;
    mod archive_bridge_supply;
    mod atomic_swap_consensus;
    mod block_ledger_work;
    mod cobalt_fault_tolerance;
    mod consensus_history;
    mod escrow_offer_quote_native_lock;
    mod external_lane_amendment_tests;
    #[cfg(feature = "new-devnet-accounts")]
    pub(crate) mod fastpay_account_epoch;
    #[cfg(feature = "new-devnet-accounts")]
    mod fits_block;
    #[cfg(feature = "new-devnet-accounts")]
    pub(crate) mod full_blocks;
    mod fastpay_commitment_versions;
    mod fastpay_committee_any_size;
    mod fastpay_committee_rules_v1;
    #[cfg(feature = "new-devnet-accounts")]
    mod fastpay_compact_fences;
    mod fastpay_non_signer_anchor;
    mod fastpay_payment_safety;
    mod fastpay_recovery_committee_read_tests;
    mod fastpay_vote_order;
    mod fee_quote_pending_committed_payment;
    #[cfg(feature = "new-devnet-accounts")]
    mod fee_quote_pending_committed_root_control;
    mod genesis_external_lane_tests;
    mod genesis_native_supply_100b_tests;
    mod governance_amendment_replay_tests;
    mod governance_bft_quorum;
    mod init_faucet_key_target_tests;
    mod lifecycle_checkpoint_tests;
    mod live_committee_derivation;
    mod mempool_admission_pending_view;
    mod orchard_transfer_escrow;
    mod owned_lock_wal_format;
    mod owned_objects_cursor_tests;
    mod owned_objects_inventory_revision_tests;
    mod pq_payment_accounting;
    mod pq_payment_activation;
    mod pq_pool_state;
    mod pq_quota_v1;
    mod private_primary_replay_gate_tests;
    mod recipient_format_activation;
    mod rejected_fee_require_memo;
    #[cfg(feature = "new-devnet-accounts")]
    mod root_fee_schedule;
    mod replicated_state_activation;
    #[cfg(feature = "new-devnet-accounts")]
    mod validator_loop_tests {
        use crate as node;
        include!("validator_loop_tests/engine.rs");

        #[test]
        fn mempool_transfers_update_the_engine_tip_and_replay() -> std::io::Result<()> {
            let temp = tempfile::tempdir()?;
            let dir = temp.path();
            let mut genesis = postfiat_types::Genesis::new("validator-loop-engine");
            super::fastpay_account_epoch::init_engine_profile(dir, &mut genesis)?;
            let store = postfiat_storage::NodeStore::new(dir);
            commit_engine_mempool_transfers(
                dir, &genesis,
                |dir, batch| super::fastpay_account_epoch::certify(dir, batch, "transparent"),
                |height| assert_eq!(store.read_chain_tip().unwrap().height, height),
            );
            let replay = node::verify_blocks(node::NodeOptions { data_dir: dir.into() })?;
            assert!(replay.verified);
            assert_eq!(replay.block_count, 3);
            assert_eq!(replay.state_root, store.read_chain_tip()?.state_root);
            Ok(())
        }
    }
    mod rpc_read_summary_commit_tests;
    mod signer_committee_rotation_dry_run;
    mod signer_two_user_units;
    mod snapshot_deployment;
    mod solana_exit;
    mod train_a_integration_tests;
    mod train_a_review_tests;
    mod transfer_fee_quote_pending_recipient;
    mod validator_registry_continuation_tests;
    mod vault_bridge_governed_route;
    use consensus_history::{dummy_block_record, write_split_validator_key_files};
    include!("tests/governance_history_manifest_tests.rs");
    include!("tests/pftl_uniswap_bridge_rpc_tests.rs");

    #[test]
    fn private_primary_receipt_messages_preserve_a666_archive_replay() {
        assert_eq!(
            super::private_primary_receipt_message(
                "pftl-a666-ethereum-wA666-usdc-v1",
                false,
            ),
            "private pfUSDC was atomically consumed by the governed primary route and encrypted A666 was issued"
        );
        assert_eq!(
            super::private_primary_receipt_message(
                "pftl-a666-ethereum-wA666-usdc-v1",
                true,
            ),
            "private A666 was atomically retired by the governed primary route and encrypted pfUSDC was issued"
        );
        assert_eq!(
            super::private_primary_receipt_message("pftl-navcoin-generic-v1", false),
            "private settlement asset was atomically consumed by the governed primary route and an encrypted NAVCoin was issued"
        );
    }
}
