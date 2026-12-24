use super::*;
use crate::mempool_pending_view::{pending_checkpoint, PendingExecution, PendingStage};
use zeroize::Zeroize;

pub const DEFAULT_FAUCET_BALANCE: u64 = postfiat_types::GENESIS_NATIVE_SUPPLY_ATOMS;
pub const FAUCET_KEY_FILE: &str = "faucet_key.json";
pub const FAUCET_ACCOUNT_FILE: &str = "faucet_account.json";
pub const VALIDATOR_KEYS_FILE: &str = "validator_keys.json";
pub const VALIDATOR_REGISTRY_FILE: &str = "validator_registry.json";
pub const VALIDATOR_REGISTRY_GENESIS_FILE: &str = "validator_registry_genesis.json";
pub const SNAPSHOT_MANIFEST_FILE: &str = "snapshot_manifest.json";
pub const DEFAULT_BRIDGE_WITNESS_SIGNER: &str = "validator-0";
pub const MAX_MEMPOOL_PENDING_TRANSACTIONS: usize = 1024;
pub const MAX_MEMPOOL_PENDING_PER_SENDER: usize = 64;
pub const MAX_READ_QUERY_LIMIT: usize = 512;
pub const MAX_SIGNED_TRANSFER_JSON_BYTES: usize = 128 * 1024;
pub const WALLET_BACKUP_FILE_SCHEMA: &str = postfiat_rpc_sdk::WALLET_BACKUP_FILE_SCHEMA;
pub const WALLET_KEY_REPORT_SCHEMA: &str = "postfiat-wallet-key-report-v1";
pub const WALLET_DERIVATION_DOMAIN: &str = "postfiat.wallet.seed.v1";
pub const WALLET_DERIVATION_KDF: &str = "sha3-384-domain-truncate32";
pub const WALLET_KEY_ROLE_TRANSPARENT_SPEND: &str = "transparent-spend";
pub const ORCHARD_WALLET_FILE_SCHEMA: &str = "postfiat-orchard-wallet-v1";
pub const ORCHARD_VIEW_KEY_FILE_SCHEMA: &str = "postfiat-orchard-view-key-v1";
pub const ORCHARD_WALLET_KEY_REPORT_SCHEMA: &str = "postfiat-orchard-wallet-key-report-v1";
pub const ORCHARD_VIEW_KEY_REPORT_SCHEMA: &str = "postfiat-orchard-view-key-report-v1";
pub const ORCHARD_OUTPUT_ACTION_REPORT_SCHEMA: &str = "postfiat-orchard-output-action-report-v1";
pub const ORCHARD_DEPOSIT_ACTION_FILE_SCHEMA: &str = "postfiat-orchard-deposit-action-file-v1";
pub const ORCHARD_DEPOSIT_ACTION_REPORT_SCHEMA: &str = "postfiat-orchard-deposit-action-report-v1";
pub const ASSET_ORCHARD_INGRESS_FILE_SCHEMA: &str = "postfiat-asset-orchard-ingress-file-v2";
pub const ASSET_ORCHARD_INGRESS_REPORT_SCHEMA: &str = "postfiat-asset-orchard-ingress-report-v1";
pub const ASSET_ORCHARD_EGRESS_FILE_SCHEMA: &str = "postfiat-asset-orchard-egress-file-v1";
pub const ASSET_ORCHARD_EGRESS_REPORT_SCHEMA: &str = "postfiat-asset-orchard-egress-report-v1";
pub const ASSET_ORCHARD_PRIVATE_EGRESS_FILE_SCHEMA: &str =
    "postfiat-asset-orchard-private-egress-file-v1";
pub const ASSET_ORCHARD_PRIVATE_EGRESS_REPORT_SCHEMA: &str =
    "postfiat-asset-orchard-private-egress-report-v1";
pub const ASSET_ORCHARD_PRIVATE_PRIMARY_ISSUE_FILE_SCHEMA: &str =
    "postfiat-asset-orchard-private-primary-issue-file-v1";
pub const ASSET_ORCHARD_PRIVATE_PRIMARY_ISSUE_REPORT_SCHEMA: &str =
    "postfiat-asset-orchard-private-primary-issue-report-v1";
pub const ASSET_ORCHARD_PRIVATE_PRIMARY_REDEEM_FILE_SCHEMA: &str =
    "postfiat-asset-orchard-private-primary-redeem-file-v1";
pub const ASSET_ORCHARD_PRIVATE_PRIMARY_REDEEM_REPORT_SCHEMA: &str =
    "postfiat-asset-orchard-private-primary-redeem-report-v1";
pub const ASSET_ORCHARD_SWAP_CREATE_REPORT_SCHEMA: &str =
    "postfiat-asset-orchard-swap-create-report-v1";
pub const ASSET_ORCHARD_NOTE_STATUS_REPORT_SCHEMA: &str =
    "postfiat-asset-orchard-note-status-report-v1";
pub const ASSET_ORCHARD_SCAN_REPORT_SCHEMA: &str = "postfiat-asset-orchard-scan-report-v1";
pub const ORCHARD_SPEND_ACTION_REPORT_SCHEMA: &str = "postfiat-orchard-spend-action-report-v1";
pub const ORCHARD_WITHDRAW_ACTION_REPORT_SCHEMA: &str =
    "postfiat-orchard-withdraw-action-report-v1";
pub const ORCHARD_DISCLOSURE_PACKET_SCHEMA: &str = "postfiat-orchard-disclosure-packet-v1";
pub const ORCHARD_DISCLOSURE_VERIFY_REPORT_SCHEMA: &str =
    "postfiat-orchard-disclosure-verify-report-v1";
pub const ORCHARD_OPERATOR_POLICY_REPORT_SCHEMA: &str = "postfiat-orchard-operator-policy-v1";
pub const ORCHARD_FEE_RESOURCE_POLICY_REPORT_SCHEMA: &str =
    "postfiat-orchard-fee-resource-policy-v1";
pub const ORCHARD_POOL_REPORT_SCHEMA: &str = "postfiat-orchard-pool-report-v1";
pub const ORCHARD_FRONTIER_CACHE_WARM_REPORT_SCHEMA: &str =
    "postfiat-orchard-frontier-cache-warm-v1";
pub const ORCHARD_WALLET_DERIVATION_DOMAIN: &str = "postfiat.wallet.orchard.seed.v1";
pub const ORCHARD_WALLET_DERIVATION_KDF: &str = "sha3-384-domain-truncate32-retry-canonical";
pub const ORCHARD_DEFAULT_POOL_ID: &str = "orchard-v1";
pub const ORCHARD_DEPOSIT_POLICY_ID: &str = "postfiat.orchard.deposit.v1";
pub const ORCHARD_WITHDRAW_POLICY_ID: &str = "postfiat.orchard.withdraw.v1";
pub const ORCHARD_FEE_BURN_MIN_FEE: u64 = 2;
pub const ORCHARD_FEE_BURN_BYTE_QUANTUM: usize = 1_048_576;
pub const ORCHARD_FEE_BURN_FEE_PER_QUANTUM: u64 = 1;
pub const DEFAULT_ORCHARD_VERIFIER_MAX_CONCURRENCY: usize = 1;
pub const DEFAULT_ORCHARD_VERIFIER_TIMEOUT_MS: u64 = 30_000;
pub const DEFAULT_ORCHARD_ROOT_RETENTION: u64 = 50_000;
pub const OPERATOR_ONBOARDING_KEYGEN_REPORT_SCHEMA: &str = "postfiat-operator-onboarding-keygen-v1";
pub const OPERATOR_MANIFEST_FILE_SCHEMA_V1: &str = "postfiat-operator-manifest-v1";
pub const OPERATOR_MANIFEST_FILE_SCHEMA: &str = "postfiat-operator-manifest-v2";
pub const GOVERNANCE_GENESIS_BUNDLE_SCHEMA: &str = "postfiat-governance-genesis-bundle-v1";
pub const GOVERNANCE_GENESIS_VERIFY_REPORT_SCHEMA: &str = "postfiat-governance-genesis-verify-v1";
pub const OPERATOR_MANIFEST_VERIFY_REPORT_SCHEMA: &str = "postfiat-operator-manifest-verify-v1";
pub const OPERATOR_INDEPENDENCE_VERIFY_REPORT_SCHEMA: &str =
    "postfiat-operator-independence-verify-v2";
pub const DEFAULT_HISTORY_MODE: &str = "partial";
pub const DEFAULT_HISTORY_RETAIN_RECENT_BLOCKS: u64 = 50_000;
pub const DEFAULT_HISTORY_RETAIN_RECENT_RECEIPTS: u64 = 50_000;
pub const DEFAULT_HISTORY_RETAIN_RECENT_BATCHES: u64 = 50_000;
pub const DEFAULT_HISTORY_RETAIN_RECENT_GOVERNANCE: u64 = 100_000;
pub const DEFAULT_HISTORY_MINIMUM_REPLAY_WINDOW_BLOCKS: u64 = 5_000;
pub const HISTORY_CHECKPOINT_FILE: &str = "history_checkpoint.json";
pub const HISTORY_PRUNE_PENDING_FILE: &str = "history_prune_pending.json";
pub const HISTORY_PRUNE_JOURNAL_FILE: &str = "history_prune_journal.json";
pub const HISTORY_ARCHIVE_INDEX_FILE: &str = "history_archive_index.json";
pub const ACCOUNT_TX_INDEX_FILE: &str = "account_tx_index.json";
pub const HISTORY_ARCHIVE_WINDOWS_DIR: &str = "history_archive_windows";
pub(super) const OWNED_LOCKS_FILE: &str = "owned_locks.json";
pub(super) const OWNED_LOCKS_WAL_FILE: &str = "owned_locks.wal";
pub(super) const FASTPAY_SPECULATIVE_JOURNAL_FILE: &str = "fastpay_speculative_effects_v1.json";
pub(super) const FASTPAY_SPECULATIVE_WAL_FILE: &str = "fastpay_speculative_effects_v2.wal";
pub(super) const CHAIN_TIP_GENERATION_SIDECAR_FILE: &str = "chain_tip_generation.v1";
pub(super) const FASTPAY_LEDGER_SNAPSHOT_SIDECAR_FILE: &str = "fastpay_ledger_snapshot.v1.json";
pub(super) const PROOF_LATENCY_METRICS_FILE: &str = "proof_latency_metrics.json";
pub(super) const PROOF_LATENCY_METRICS_SCHEMA: &str = "postfiat.proof_latency_metrics.v1";

pub(super) const MAX_LOCAL_JSON_FILE_BYTES: u64 = 8 * 1024 * 1024;
pub(super) const MAX_OPERATOR_MANIFEST_TEXT_BYTES: usize = 256;
pub(super) const OPERATOR_MANIFEST_SIGNATURE_CONTEXT_V1: &[u8] =
    b"postfiat-l1-v2/operator-manifest/v1";
pub(super) const OPERATOR_MANIFEST_SIGNATURE_CONTEXT: &[u8] =
    b"postfiat-l1-v2/operator-manifest/v2";
pub(super) const DEV_KEY_SELF_CHECK_CONTEXT: &[u8] = b"postfiat-l1-v2/dev-key-self-check/v1";
pub(super) const DEV_KEY_SELF_CHECK_SEED: [u8; 32] = [23u8; 32];
pub(super) const VALIDATOR_KEY_SELF_CHECK_CONTEXT: &[u8] =
    b"postfiat-l1-v2/validator-key-self-check/v1";
pub(super) const VALIDATOR_KEY_SELF_CHECK_SEED: [u8; 32] = [87u8; 32];
pub(super) const BLOCK_PROPOSAL_FILE_SCHEMA: &str = "postfiat.block_proposal.v1";
pub(super) const BLOCK_VOTE_FILE_SCHEMA: &str = "postfiat.block_vote.v1";
pub const BLOCK_CERTIFICATE_FILE_SCHEMA: &str = "postfiat.block_certificate.v1";
pub(super) const BLOCK_TIMEOUT_VOTE_FILE_SCHEMA: &str = "postfiat.block_timeout_vote.v1";
pub(super) const BLOCK_TIMEOUT_CERTIFICATE_FILE_SCHEMA: &str =
    "postfiat.block_timeout_certificate.v1";
pub(super) const BLOCK_EQUIVOCATION_EVIDENCE_FILE_SCHEMA: &str =
    "postfiat.block_equivocation_evidence.v1";
pub(super) const BLOCK_PROPOSAL_SIGNATURE_CONTEXT: &[u8] = b"postfiat-l1-v2/block-proposal/v1";
pub(super) const BLOCK_TIMEOUT_SIGNATURE_CONTEXT: &[u8] = b"postfiat-l1-v2/block-timeout/v1";
pub(super) const BATCH_KIND_TRANSPARENT: &str = "transparent";
pub(super) const BATCH_KIND_GOVERNANCE: &str = "governance";
pub(super) const BATCH_KIND_SHIELDED: &str = "shielded";
pub(super) const BATCH_KIND_BRIDGE: &str = "bridge";

pub(super) const SNAPSHOT_FILES: &[&str] = &[
    GENESIS_FILE,
    NODE_STATE_FILE,
    GOVERNANCE_FILE,
    LEDGER_FILE,
    BLOCKS_FILE,
    HISTORY_CHECKPOINT_FILE,
    BATCH_ARCHIVE_FILE,
    ORDERED_BATCHES_FILE,
    RECEIPTS_FILE,
    MEMPOOL_FILE,
    SHIELDED_FILE,
    BRIDGE_FILE,
    FAUCET_ACCOUNT_FILE,
    VALIDATOR_REGISTRY_GENESIS_FILE,
    VALIDATOR_REGISTRY_FILE,
    CONSENSUS_V2_SAFETY_SNAPSHOT_FILE,
    CONSENSUS_V2_QC_SNAPSHOT_FILE,
    OWNED_LOCKS_FILE,
    OWNED_LOCKS_WAL_FILE,
    FASTPAY_SPECULATIVE_JOURNAL_FILE,
];
pub(super) const PRE_STORAGE_SNAPSHOT_VERSION: u32 = 6;
pub(super) const PRE_STORAGE_SNAPSHOT_FILES: &[&str] = &[
    GENESIS_FILE,
    NODE_STATE_FILE,
    GOVERNANCE_FILE,
    LEDGER_FILE,
    BLOCKS_FILE,
    BATCH_ARCHIVE_FILE,
    ORDERED_BATCHES_FILE,
    RECEIPTS_FILE,
    MEMPOOL_FILE,
    SHIELDED_FILE,
    BRIDGE_FILE,
    FAUCET_ACCOUNT_FILE,
    VALIDATOR_REGISTRY_GENESIS_FILE,
    VALIDATOR_REGISTRY_FILE,
    CONSENSUS_V2_SAFETY_SNAPSHOT_FILE,
    CONSENSUS_V2_QC_SNAPSHOT_FILE,
    OWNED_LOCKS_FILE,
    OWNED_LOCKS_WAL_FILE,
    FASTPAY_SPECULATIVE_JOURNAL_FILE,
];
pub(super) const LEGACY_SNAPSHOT_VERSION: u32 = 5;
pub(super) const LEGACY_SNAPSHOT_FILES: &[&str] = &[
    GENESIS_FILE,
    NODE_STATE_FILE,
    GOVERNANCE_FILE,
    LEDGER_FILE,
    BLOCKS_FILE,
    BATCH_ARCHIVE_FILE,
    ORDERED_BATCHES_FILE,
    RECEIPTS_FILE,
    MEMPOOL_FILE,
    SHIELDED_FILE,
    BRIDGE_FILE,
    FAUCET_ACCOUNT_FILE,
    VALIDATOR_REGISTRY_GENESIS_FILE,
    VALIDATOR_REGISTRY_FILE,
];
pub(super) const CONSENSUS_V2_SAFETY_SNAPSHOT_FILE: &str = "consensus_v2_safety.snapshot.json";
pub(super) const CONSENSUS_V2_QC_SNAPSHOT_FILE: &str = "consensus_v2_qcs.snapshot.json";
pub(super) const SIGNED_SNAPSHOT_MANIFEST_FILE: &str = "snapshot.signed-manifest.json";
pub(super) const SIGNED_SNAPSHOT_MANIFEST_SCHEMA: &str = "postfiat.signed_snapshot_manifest.v1";
pub(super) const SNAPSHOT_PUBLISHER_PUBLIC_KEY_SCHEMA: &str = "postfiat.snapshot_publisher_key.v1";
pub(super) const SNAPSHOT_MANIFEST_SIGNATURE_CONTEXT: &[u8] =
    b"postfiat-l1-v2/snapshot-manifest/v1";
pub(super) const DEPLOYMENT_MANIFEST_SCHEMA: &str = "postfiat.deployment_manifest.v2";
pub(super) const DEPLOYMENT_MANIFEST_VERIFIED_RECORD_SCHEMA: &str =
    "postfiat.deployment_manifest_verified.v1";
const MAX_DEPLOYMENT_MANIFEST_VERIFIED_RECORD_BYTES: u64 = 64 * 1024;
pub(super) const DEPLOYMENT_VALIDATOR_BINDINGS_SCHEMA: &str =
    "postfiat.deployment_validator_bindings.v1";
pub(super) const DEPLOYMENT_VALIDATOR_UNIT_STAGE_SCHEMA: &str =
    "postfiat.deployment_validator_unit_stage.v1";
pub(super) const DEPLOYMENT_PUBLISHER_PRIVATE_KEY_SCHEMA: &str =
    "postfiat.deployment_publisher_private_key.v1";
pub(super) const DEPLOYMENT_PUBLISHER_KEY_PURPOSE: &str = "deployment-manifest-publisher";
pub(super) const DEPLOYMENT_PUBLISHER_PUBLIC_KEY_SCHEMA: &str =
    "postfiat.deployment_publisher_key.v1";
pub(super) const DEPLOYMENT_MANIFEST_SIGNATURE_CONTEXT: &[u8] =
    b"postfiat-l1-v2/deployment-manifest/v1";
pub(super) const DEPLOYMENT_PUBLISHER_KEY_SELF_CHECK_CONTEXT: &[u8] =
    b"postfiat-l1-v2/deployment-publisher-key/v1";

include!("node_types.rs");

thread_local! {
    static ASSET_ORCHARD_PRIVATE_EGRESS_NODE_TIMINGS: RefCell<AssetOrchardPrivateEgressNodeTimingReport> =
        RefCell::new(AssetOrchardPrivateEgressNodeTimingReport {
            schema: "postfiat.asset_orchard_private_egress.node_timings.v1".to_string(),
            state_applications: Vec::new(),
        });
}

pub(super) fn node_timing_elapsed_ms(start: std::time::Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct LocalProofLatencyMetrics {
    schema: String,
    last_verify_micros: u64,
    last_observed_unix_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pq: Option<PqProofLatencyMetrics>,
}

pub(super) fn record_local_proof_verify_latency(
    store: &NodeStore,
    proof_verify_ms: f64,
) -> io::Result<()> {
    if !proof_verify_ms.is_finite() || proof_verify_ms <= 0.0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "proof verification latency must be finite and positive",
        ));
    }
    let micros = proof_verify_ms * 1_000.0;
    if micros > u64::MAX as f64 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "proof verification latency overflow",
        ));
    }
    let last_verify_micros = micros.round() as u64;
    let last_observed_unix_ms = u64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|error| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("system clock before Unix epoch: {error}"),
                )
            })?
            .as_millis(),
    )
    .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "system clock overflow"))?;
    update_proof_metrics(store, |v| {
        v["last_verify_micros"] = last_verify_micros.into();
        v["last_observed_unix_ms"] = last_observed_unix_ms.into();
    })
}

fn read_local_proof_latency_metrics(store: &NodeStore) -> io::Result<ProofMetrics> {
    let path = store.data_dir().join(PROOF_LATENCY_METRICS_FILE);
    let report: LocalProofLatencyMetrics = match read_json_file(&path, "proof latency metrics") {
        Ok(report) => report,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(ProofMetrics::default()),
        Err(error) => return Err(error),
    };
    if report.schema != PROOF_LATENCY_METRICS_SCHEMA {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "unsupported proof latency metrics schema `{}`",
                report.schema
            ),
        ));
    }
    Ok(ProofMetrics {
        last_verify_micros: report.last_verify_micros,
        last_observed_unix_ms: report.last_observed_unix_ms,
    })
}

pub fn reset_asset_orchard_private_egress_node_timings() {
    ASSET_ORCHARD_PRIVATE_EGRESS_NODE_TIMINGS.with(|collector| {
        *collector.borrow_mut() = AssetOrchardPrivateEgressNodeTimingReport {
            schema: "postfiat.asset_orchard_private_egress.node_timings.v1".to_string(),
            state_applications: Vec::new(),
        };
    });
}

pub fn take_asset_orchard_private_egress_node_timings() -> AssetOrchardPrivateEgressNodeTimingReport
{
    ASSET_ORCHARD_PRIVATE_EGRESS_NODE_TIMINGS.with(|collector| {
        let mut collector = collector.borrow_mut();
        AssetOrchardPrivateEgressNodeTimingReport {
            schema: collector.schema.clone(),
            state_applications: std::mem::take(&mut collector.state_applications),
        }
    })
}

pub(super) fn record_asset_orchard_private_egress_state_apply_timing(
    timing: AssetOrchardPrivateEgressStateApplyTimingReport,
) {
    ASSET_ORCHARD_PRIVATE_EGRESS_NODE_TIMINGS.with(|collector| {
        collector.borrow_mut().state_applications.push(timing);
    });
}

pub fn init(options: InitOptions) -> io::Result<StatusReport> {
    init_with_native_supply(options, postfiat_types::GENESIS_NATIVE_SUPPLY_ATOMS)
}

pub fn init_with_native_supply(
    options: InitOptions,
    native_supply_atoms: u64,
) -> io::Result<StatusReport> {
    let genesis = Genesis::for_new_chain(options.chain_id, options.validator_count)
        .with_native_supply_atoms(native_supply_atoms);
    genesis
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    init_with_genesis(options.data_dir, options.node_id, genesis)
}

/// Initialises a data directory from a genesis file, external lanes included.
/// The file is parsed with unknown fields refused and validated (lane rules
/// included) before anything is written.
pub fn init_from_genesis_file(options: InitFromGenesisFileOptions) -> io::Result<StatusReport> {
    let genesis = read_genesis_file_for_init(&options.genesis_file)?;
    init_with_genesis(options.data_dir, options.node_id, genesis)
}

pub fn init_consensus_v2(options: InitConsensusV2Options) -> io::Result<StatusReport> {
    init_consensus_v2_with_native_supply_and_activations(
        options,
        postfiat_types::GENESIS_NATIVE_SUPPLY_ATOMS,
        None,
        None,
    )
}

pub fn init_consensus_v2_with_native_supply(
    options: InitConsensusV2Options,
    native_supply_atoms: u64,
) -> io::Result<StatusReport> {
    init_consensus_v2_with_native_supply_and_activations(options, native_supply_atoms, None, None)
}

/// `init_consensus_v2` with the genesis heartbeat block activation height
/// set (`None` gives the same genesis as `init_consensus_v2`).
pub fn init_consensus_v2_with_heartbeat_activation(
    options: InitConsensusV2Options,
    heartbeat_block_activation_height: Option<u64>,
) -> io::Result<StatusReport> {
    init_consensus_v2_with_native_supply_and_activations(
        options,
        postfiat_types::GENESIS_NATIVE_SUPPLY_ATOMS,
        heartbeat_block_activation_height,
        None,
    )
}

pub fn init_consensus_v2_with_native_supply_and_heartbeat_activation(
    options: InitConsensusV2Options,
    native_supply_atoms: u64,
    heartbeat_block_activation_height: Option<u64>,
) -> io::Result<StatusReport> {
    init_consensus_v2_with_native_supply_and_activations(
        options,
        native_supply_atoms,
        heartbeat_block_activation_height,
        None,
    )
}

/// `init_consensus_v2` for a chain whose blocks carry a time and late votes
/// from `block_clock_activation_height` on (1 for a new chain).
pub fn init_consensus_v2_with_block_clock(
    options: InitConsensusV2Options,
    block_clock_activation_height: Option<u64>,
) -> io::Result<StatusReport> {
    init_consensus_v2_with_native_supply_and_activations(
        options,
        postfiat_types::GENESIS_NATIVE_SUPPLY_ATOMS,
        None,
        block_clock_activation_height,
    )
}

pub fn init_consensus_v2_with_native_supply_and_block_clock(
    options: InitConsensusV2Options,
    native_supply_atoms: u64,
    block_clock_activation_height: Option<u64>,
) -> io::Result<StatusReport> {
    init_consensus_v2_with_native_supply_and_activations(
        options,
        native_supply_atoms,
        None,
        block_clock_activation_height,
    )
}

pub fn init_consensus_v2_with_native_supply_and_activations(
    options: InitConsensusV2Options,
    native_supply_atoms: u64,
    heartbeat_block_activation_height: Option<u64>,
    block_clock_activation_height: Option<u64>,
) -> io::Result<StatusReport> {
    let genesis = build_consensus_v2_genesis_for_init(
        &options,
        native_supply_atoms,
        heartbeat_block_activation_height,
        block_clock_activation_height,
    )?;
    init_with_genesis(options.data_dir, options.node_id, genesis)
}

pub fn init_chain(
    options: InitOptions,
    faucet: GenesisFaucetKeyTarget,
) -> io::Result<StatusReport> {
    init_chain_with_native_supply(options, postfiat_types::GENESIS_NATIVE_SUPPLY_ATOMS, faucet)
}

pub fn init_chain_with_native_supply(
    options: InitOptions,
    native_supply_atoms: u64,
    faucet: GenesisFaucetKeyTarget,
) -> io::Result<StatusReport> {
    let genesis = Genesis::for_new_chain(options.chain_id, options.validator_count)
        .with_native_supply_atoms(native_supply_atoms);
    genesis
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    init_with_genesis_and_faucet(options.data_dir, options.node_id, genesis, faucet)
}

/// Initialises a data directory from a genesis file without writing any
/// spendable faucet key into `data_dir`.
pub fn init_chain_from_genesis_file(
    options: InitFromGenesisFileOptions,
    faucet: GenesisFaucetKeyTarget,
) -> io::Result<StatusReport> {
    let genesis = read_genesis_file_for_init(&options.genesis_file)?;
    init_with_genesis_and_faucet(options.data_dir, options.node_id, genesis, faucet)
}

pub fn init_chain_consensus_v2(
    options: InitConsensusV2Options,
    faucet: GenesisFaucetKeyTarget,
) -> io::Result<StatusReport> {
    init_chain_consensus_v2_with_native_supply_and_activations(
        options,
        postfiat_types::GENESIS_NATIVE_SUPPLY_ATOMS,
        None,
        None,
        faucet,
    )
}

pub fn init_chain_consensus_v2_with_native_supply(
    options: InitConsensusV2Options,
    native_supply_atoms: u64,
    faucet: GenesisFaucetKeyTarget,
) -> io::Result<StatusReport> {
    init_chain_consensus_v2_with_native_supply_and_activations(
        options,
        native_supply_atoms,
        None,
        None,
        faucet,
    )
}

/// `init_chain_consensus_v2` with the genesis heartbeat block activation height
/// set (`None` gives the same genesis as `init_chain_consensus_v2`).
pub fn init_chain_consensus_v2_with_heartbeat_activation(
    options: InitConsensusV2Options,
    heartbeat_block_activation_height: Option<u64>,
    faucet: GenesisFaucetKeyTarget,
) -> io::Result<StatusReport> {
    init_chain_consensus_v2_with_native_supply_and_activations(
        options,
        postfiat_types::GENESIS_NATIVE_SUPPLY_ATOMS,
        heartbeat_block_activation_height,
        None,
        faucet,
    )
}

pub fn init_chain_consensus_v2_with_native_supply_and_heartbeat_activation(
    options: InitConsensusV2Options,
    native_supply_atoms: u64,
    heartbeat_block_activation_height: Option<u64>,
    faucet: GenesisFaucetKeyTarget,
) -> io::Result<StatusReport> {
    init_chain_consensus_v2_with_native_supply_and_activations(
        options,
        native_supply_atoms,
        heartbeat_block_activation_height,
        None,
        faucet,
    )
}

/// `init_chain_consensus_v2` for a chain whose blocks carry a time and late
/// votes from `block_clock_activation_height` on (1 for a new chain).
pub fn init_chain_consensus_v2_with_block_clock(
    options: InitConsensusV2Options,
    block_clock_activation_height: Option<u64>,
    faucet: GenesisFaucetKeyTarget,
) -> io::Result<StatusReport> {
    init_chain_consensus_v2_with_native_supply_and_activations(
        options,
        postfiat_types::GENESIS_NATIVE_SUPPLY_ATOMS,
        None,
        block_clock_activation_height,
        faucet,
    )
}

pub fn init_chain_consensus_v2_with_native_supply_and_block_clock(
    options: InitConsensusV2Options,
    native_supply_atoms: u64,
    block_clock_activation_height: Option<u64>,
    faucet: GenesisFaucetKeyTarget,
) -> io::Result<StatusReport> {
    init_chain_consensus_v2_with_native_supply_and_activations(
        options,
        native_supply_atoms,
        None,
        block_clock_activation_height,
        faucet,
    )
}

pub fn init_chain_consensus_v2_with_native_supply_and_activations(
    options: InitConsensusV2Options,
    native_supply_atoms: u64,
    heartbeat_block_activation_height: Option<u64>,
    block_clock_activation_height: Option<u64>,
    faucet: GenesisFaucetKeyTarget,
) -> io::Result<StatusReport> {
    let genesis = build_consensus_v2_genesis_for_init(
        &options,
        native_supply_atoms,
        heartbeat_block_activation_height,
        block_clock_activation_height,
    )?;
    init_with_genesis_and_faucet(options.data_dir, options.node_id, genesis, faucet)
}

fn read_genesis_file_for_init(genesis_file: &Path) -> io::Result<Genesis> {
    let json = std::fs::read_to_string(genesis_file).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("read genesis file {}: {error}", genesis_file.display()),
        )
    })?;
    Genesis::from_json(&json)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error.to_string()))
}

/// The PQ rehearsal domain is pinned by `PQ_REHEARSAL_GENESIS_HASH`, so it keeps the
/// historical constructor; every other new chain gets the new-chain defaults.
fn consensus_v2_init_base_genesis(chain_id: String, validator_count: u32) -> Genesis {
    if chain_id == postfiat_types::PQ_REHEARSAL_CHAIN_ID {
        Genesis::new_with_validator_count(chain_id, validator_count)
    } else {
        Genesis::for_new_chain(chain_id, validator_count)
    }
}

/// The rehearsal chain id names one genesis. Consensus v2 settings that give it
/// another genesis are refused before anything is written.
fn require_pinned_rehearsal_genesis(genesis: &Genesis) -> io::Result<()> {
    if genesis.chain_id == postfiat_types::PQ_REHEARSAL_CHAIN_ID
        && genesis_hash(genesis) != postfiat_types::PQ_REHEARSAL_GENESIS_HASH
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "pq_fixture_wrong_genesis: these consensus v2 settings do not give {} its pinned genesis",
                genesis.chain_id
            ),
        ));
    }
    Ok(())
}

fn build_consensus_v2_genesis_for_init(
    options: &InitConsensusV2Options,
    native_supply_atoms: u64,
    heartbeat_block_activation_height: Option<u64>,
    block_clock_activation_height: Option<u64>,
) -> io::Result<Genesis> {
    if options.activation_height == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "consensus v2 activation height must be positive",
        ));
    }
    let mut genesis =
        consensus_v2_init_base_genesis(options.chain_id.clone(), options.validator_count)
            .with_native_supply_atoms(native_supply_atoms);
    genesis.consensus_v2_activation_height = Some(options.activation_height);
    genesis.ordered_history_v2_activation_height = options.storage_activation_height;
    genesis.heartbeat_block_activation_height = heartbeat_block_activation_height;
    genesis.block_clock_activation_height = block_clock_activation_height;
    genesis
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    require_pinned_rehearsal_genesis(&genesis)?;
    Ok(genesis)
}

fn validate_genesis_for_init(genesis: &Genesis) -> io::Result<u64> {
    // Refuse an invalid genesis (such as duplicate lane ids) before anything,
    // including the data directory, is created.
    genesis
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    crate::state_commitment::require_validator_ledger_profile(genesis)?;
    // Heartbeat batches are accepted only where consensus v2 is active.
    if let Some(height) = genesis.heartbeat_block_activation_height {
        if !consensus_v2_active_at(&genesis, height) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "genesis activates heartbeat blocks at height {height}, where consensus v2 is not active"
                ),
            ));
        }
    }
    // The export root needs consensus v2 at its activation height; otherwise
    // no block from that height on could be built.
    if let Some(height) = genesis.external_lane_export_root_activation_height {
        if !consensus_v2_active_at(genesis, height) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "genesis activates the external lane export root at height {height}, where consensus v2 is not active"
                ),
            ));
        }
    }
    genesis
        .genesis_faucet_balance_atoms()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))
}

fn resolve_path_without_creating(path: &Path) -> io::Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    let mut ancestor = absolute.as_path();
    let mut missing = Vec::new();
    loop {
        match std::fs::canonicalize(ancestor) {
            Ok(mut resolved) => {
                for component in missing.into_iter().rev() {
                    resolved.push(component);
                }
                return Ok(resolved);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                if std::fs::symlink_metadata(ancestor)
                    .is_ok_and(|metadata| metadata.file_type().is_symlink())
                {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!(
                            "path `{}` traverses dangling symlink `{}`",
                            path.display(),
                            ancestor.display()
                        ),
                    ));
                }
                let name = ancestor.file_name().ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidInput, "unresolvable output path")
                })?;
                missing.push(name.to_os_string());
                ancestor = ancestor.parent().ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidInput, "output path has no parent")
                })?;
            }
            Err(error) => return Err(error),
        }
    }
}

fn ensure_key_path_outside_data_dir(
    data_dir: &Path,
    key_path: &Path,
    label: &str,
) -> io::Result<()> {
    if key_path.as_os_str().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{label} path must not be empty"),
        ));
    }
    let resolved_data_dir = resolve_path_without_creating(data_dir)?;
    let resolved_key = resolve_path_without_creating(key_path)?;
    if resolved_key == resolved_data_dir
        || resolved_key.starts_with(&resolved_data_dir)
        || resolved_data_dir.starts_with(&resolved_key)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "{label} `{}` must be outside validator data directory `{}`",
                key_path.display(),
                data_dir.display()
            ),
        ));
    }
    Ok(())
}

fn ensure_faucet_key_path_outside_data_dir(data_dir: &Path, key_path: &Path) -> io::Result<()> {
    ensure_key_path_outside_data_dir(data_dir, key_path, "faucet key output")
}

/// Refuses any signing key path that resolves inside, equal to, or as an
/// ancestor of `data_dir`.
pub fn validate_transfer_key_file_outside_data_dir(
    data_dir: &Path,
    key_path: &Path,
) -> io::Result<()> {
    ensure_key_path_outside_data_dir(data_dir, key_path, "transfer key file")
}

fn preflight_faucet_key_output_path(data_dir: &Path, key_path: &Path) -> io::Result<()> {
    ensure_faucet_key_path_outside_data_dir(data_dir, key_path)?;
    if std::fs::symlink_metadata(key_path).is_ok() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!(
                "faucet key output `{}` already exists; choose a new path outside the validator data directory",
                key_path.display()
            ),
        ));
    }
    Ok(())
}

#[cfg(feature = "new-devnet-accounts")]
pub(super) fn root_faucet_account(
    hash: postfiat_types::root_accounts::ChainHash,
    public_key: &[u8],
    balance: u64,
) -> io::Result<Account> {
    use postfiat_types::root_accounts::{RootAddress, EVERYDAY};
    let root = public_key.try_into().map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid faucet root public key length",
        )
    })?;
    let mut account = Account::new(RootAddress::derive(hash, root).to_string(), balance, None);
    account.root_authority = Some(postfiat_types::RootAuthority {
        root_sequence: None,
        spending: Default::default(),
        epochs: Vec::new(),
        free_edit: false,
        protection_fees: 0,
        root_public_key_hex: bytes_to_hex(public_key),
        everyday_scheme: EVERYDAY.algorithm_id().into(),
        epoch: 0,
    });
    Ok(account)
}

fn read_public_faucet_account_file(
    path: &Path,
    faucet_balance: u64,
    _genesis: &Genesis,
) -> io::Result<Account> {
    let text = read_bounded_json_text_file(path, "faucet account file")?;
    let value: serde_json::Value = serde_json::from_str(&text).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("invalid faucet account file `{}`: {error}", path.display()),
        )
    })?;
    let object = value.as_object().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "faucet account file `{}` must be a JSON object",
                path.display()
            ),
        )
    })?;
    if object.get("private_key_hex").is_some() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "faucet account file `{}` must not contain private_key_hex",
                path.display()
            ),
        ));
    }
    // A checkpoint receiver can pin the canonical faucet record written by init.
    #[cfg(feature = "new-devnet-accounts")]
    if _genesis.root_account_hash.is_some() && object.contains_key("root_authority") {
        let account: Account = serde_json::from_value(value).map_err(invalid_data)?;
        validate_genesis_faucet_balance(&account, _genesis)?;
        return Ok(account);
    }
    let public_key_hex = object
        .get("public_key_hex")
        .and_then(serde_json::Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "faucet account file `{}` is missing public_key_hex",
                    path.display()
                ),
            )
        })?
        .to_string();
    let public_key = hex_to_bytes(&public_key_hex).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("faucet account file public_key_hex has invalid hex: {error}"),
        )
    })?;
    let legacy = || {
        ml_dsa_65_validate_public_key(&public_key).map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("faucet account file public_key_hex is invalid ML-DSA-65: {error}"),
            )
        })?;
        Ok::<_, io::Error>(Account::new(
            address_from_public_key(&public_key),
            faucet_balance,
            Some(bytes_to_hex(&public_key)),
        ))
    };
    #[cfg(feature = "new-devnet-accounts")]
    let account = match _genesis.root_account_hash {
        Some(hash) => root_faucet_account(hash, &public_key, faucet_balance)?,
        None => legacy()?,
    };
    #[cfg(not(feature = "new-devnet-accounts"))]
    let account = legacy()?;
    let derived_address = &account.address;
    if let Some(address_value) = object.get("address") {
        let address = address_value.as_str().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "faucet account file address must be a string",
            )
        })?;
        if address != derived_address {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "faucet account file address `{address}` does not match derived address `{derived_address}`"
                ),
            ));
        }
    }
    Ok(account)
}

enum FaucetKeyWrite<'a> {
    None,
    #[cfg(feature = "new-devnet-accounts")]
    Root(&'a Path, &'a postfiat_rpc_sdk::root_accounts::RootBackup),
    OutsideDataDir(&'a Path, &'a DevKeyFile),
    LegacyTestFixture(&'a Path, &'a DevKeyFile),
}

fn finish_init_with_genesis(
    data_dir: PathBuf,
    node_id: String,
    genesis: Genesis,
    faucet_account: Account,
    faucet_key_write: FaucetKeyWrite<'_>,
    public_registry: Option<&ValidatorRegistry>,
) -> io::Result<StatusReport> {
    let store = NodeStore::new(&data_dir);
    let state = NodeState::initialized(node_id);
    let shielded = pq_payment_fixture::genesis_shielded_state(&genesis)?;
    store.init(&genesis, &state)?;
    if shielded.pq_fixture.is_some() {
        store.write_shielded(&shielded)?;
    }
    renew_inventory_incarnation(&data_dir)?;
    let genesis_ledger = genesis_ledger_state(&genesis, faucet_account.clone())?;
    if genesis.ledger_engine_activation_height.is_none() {
        store.write_ledger(&genesis_ledger)?;
    }
    write_faucet_account_file(&data_dir.join(FAUCET_ACCOUNT_FILE), &faucet_account)?;
    match faucet_key_write {
        FaucetKeyWrite::None => {}
        #[cfg(feature = "new-devnet-accounts")]
        FaucetKeyWrite::Root(path, backup) => {
            let bytes = zeroize::Zeroizing::new(serde_json::to_vec(backup).map_err(invalid_data)?);
            crate::storage_commit::atomic_write_private_key_bytes(path, &bytes)?;
        }
        FaucetKeyWrite::OutsideDataDir(key_path, faucet_key) => {
            ensure_faucet_key_path_outside_data_dir(&data_dir, key_path)?;
            write_key_file(key_path, faucet_key)?;
        }
        FaucetKeyWrite::LegacyTestFixture(key_path, faucet_key) => {
            write_key_file(key_path, faucet_key)?;
        }
    }
    if let Some(profile) = genesis.validator_profile.as_ref() {
        let registry = ValidatorRegistry {
            validators: profile
                .validators
                .iter()
                .map(|v| ValidatorRegistryRecord {
                    node_id: v.binding.validator_id.clone(),
                    algorithm_id: postfiat_types::validator_profile::ACTIVE
                        .algorithm_id()
                        .into(),
                    public_key_hex: v.binding.vote_key.clone(),
                })
                .collect(),
        };
        if public_registry.is_some_and(|supplied| supplied != &registry) {
            return Err(invalid_data(
                "checkpoint registry differs from the genesis validator profile",
            ));
        }
        write_validator_registry_file(&data_dir.join(VALIDATOR_REGISTRY_FILE), &registry)?;
    } else if let Some(registry) = public_registry {
        validate_validator_registry_for_count(registry, genesis.validator_count)?;
        write_validator_registry_file(&data_dir.join(VALIDATOR_REGISTRY_FILE), registry)?;
    } else {
        ensure_validator_keys(&store, genesis.validator_count)?;
    }
    ensure_validator_registry_genesis(&store)?;
    if genesis.ordered_history_v2_activation_height.is_some() {
        let commitment = postfiat_storage::OrderedHistoryCommitment::genesis(
            &genesis.chain_id,
            &genesis_hash(&genesis),
            genesis.protocol_version,
        )?;
        let governance = store.read_governance()?;
        let shielded = store.read_shielded()?;
        let bridge = store.read_bridge()?;
        let tip = if genesis.ledger_engine_activation_height.is_some() {
            let tip = ChainTipState {
                schema: CHAIN_TIP_SCHEMA.to_owned(),
                chain_id: genesis.chain_id.clone(),
                genesis_hash: genesis_hash(&genesis),
                protocol_version: genesis.protocol_version,
                height: 0,
                block_hash: "genesis".into(),
                state_root: replicated_state_root(
                    &genesis,
                    &governance,
                    &genesis_ledger,
                    &[],
                    &shielded,
                    &bridge,
                )?,
                ordered_batch_count: 0,
                receipt_count: 0,
                history_base_height: 0,
            };
            store.write_chain_tip(&tip)?;
            tip
        } else {
            read_chain_tip_or_reconstruct_for_genesis(&store, &genesis)?
        };
        let node_state = store.read_node_state()?;
        let registry =
            read_validator_registry_file(&store.data_dir().join(VALIDATOR_REGISTRY_FILE))?;
        let registry_bytes = serde_json::to_vec(&registry).map_err(invalid_data)?;
        let additional = [postfiat_storage::transactional::NamedStateValue {
            domain: "validator_registry".to_owned(),
            canonical_bytes: registry_bytes,
        }];
        let transactional = store.transactional_store()?;
        transactional.initialize_with_activation(
            &tip,
            &commitment,
            postfiat_storage::CurrentStateUpdate {
                ledger: genesis
                    .ledger_engine_activation_height
                    .is_none()
                    .then_some(&genesis_ledger),
                governance: Some(&governance),
                shielded: Some(&shielded),
                bridge: Some(&bridge),
                node_state: Some(&node_state),
                additional: &additional,
            },
            genesis.ordered_history_v2_activation_height,
        )?;
        transactional.verify_and_mark_full_integrity()?;
        #[cfg(feature = "keyed-ledger")]
        if genesis.ledger_engine_activation_height.is_some() {
            crate::keyed_ledger::runtime::initialize(&store, &genesis)?;
        }
    }
    status(NodeOptions { data_dir })
}

#[cfg(feature = "keyed-ledger")]
pub(super) fn init_engine_checkpoint_receiver(
    data_dir: &Path,
    node_id: &str,
    genesis_file: &Path,
    faucet_file: &Path,
    registry_file: &Path,
) -> io::Result<Genesis> {
    let genesis = read_genesis_file_for_init(genesis_file)?;
    if genesis.ledger_engine_activation_height != Some(1) {
        return Err(io::Error::other("checkpoint requires engine genesis"));
    }
    let balance = validate_genesis_for_init(&genesis)?;
    let faucet = read_public_faucet_account_file(faucet_file, balance, &genesis)?;
    let registry = read_validator_registry_file(registry_file)?;
    finish_init_with_genesis(
        data_dir.into(),
        node_id.into(),
        genesis.clone(),
        faucet,
        FaucetKeyWrite::None,
        Some(&registry),
    )?;
    Ok(genesis)
}

#[cfg(feature = "new-devnet-accounts")]
fn init_with_generated_root_faucet(
    data_dir: PathBuf,
    node_id: String,
    genesis: Genesis,
    balance: u64,
    hash: postfiat_types::root_accounts::ChainHash,
    path: &Path,
) -> io::Result<StatusReport> {
    use postfiat_rpc_sdk::root_accounts::{Domain, RootBackup};
    let domain = Domain {
        chain_id: genesis.chain_id.clone(),
        chain_hash: hash,
        genesis: hex_to_bytes(&genesis_hash(&genesis))
            .map_err(invalid_data)?
            .try_into()
            .map_err(|_| {
                io::Error::new(io::ErrorKind::InvalidData, "invalid genesis digest length")
            })?,
        protocol_version: genesis.protocol_version,
    };
    let backup =
        RootBackup::generate(&domain).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let public = backup
        .public_key(&domain)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let account = root_faucet_account(hash, &public, balance)?;
    finish_init_with_genesis(
        data_dir,
        node_id,
        genesis,
        account,
        FaucetKeyWrite::Root(path, &backup),
        None,
    )
}

pub(super) fn init_with_genesis_and_faucet(
    data_dir: PathBuf,
    node_id: String,
    genesis: Genesis,
    faucet: GenesisFaucetKeyTarget,
) -> io::Result<StatusReport> {
    let faucet_balance = validate_genesis_for_init(&genesis)?;
    match faucet {
        GenesisFaucetKeyTarget::None => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "genesis faucet key target is required: pass --faucet-key-output PATH or --faucet-account-file PATH so the genesis supply is not locked to an unrecoverable key",
        )),
        GenesisFaucetKeyTarget::WriteOutsideDataDir(key_path) => {
            preflight_faucet_key_output_path(&data_dir, &key_path)?;
            #[cfg(feature = "new-devnet-accounts")]
            if let Some(hash) = genesis.root_account_hash {
                return init_with_generated_root_faucet(data_dir, node_id, genesis, faucet_balance, hash, &key_path);
            }
            let mut faucet_key = create_dev_key_file()?;
            let faucet_account = Account::new(
                faucet_key.address.clone(),
                faucet_balance,
                Some(faucet_key.public_key_hex.clone()),
            );
            let result = finish_init_with_genesis(
                data_dir,
                node_id,
                genesis,
                faucet_account,
                FaucetKeyWrite::OutsideDataDir(&key_path, &faucet_key),
                None,
            );
            faucet_key.private_key_hex.zeroize();
            result
        }
        GenesisFaucetKeyTarget::PublicAccountFile(account_path) => {
            let faucet_account = read_public_faucet_account_file(&account_path, faucet_balance, &genesis)?;
            finish_init_with_genesis(
                data_dir,
                node_id,
                genesis,
                faucet_account,
                FaucetKeyWrite::None,
                None,
            )
        }
    }
}

pub(super) fn init_with_genesis(
    data_dir: PathBuf,
    node_id: String,
    genesis: Genesis,
) -> io::Result<StatusReport> {
    let faucet_balance = validate_genesis_for_init(&genesis)?;
    #[cfg(feature = "new-devnet-accounts")]
    if let Some(hash) = genesis.root_account_hash {
        let path = data_dir.join(FAUCET_KEY_FILE);
        return init_with_generated_root_faucet(
            data_dir,
            node_id,
            genesis,
            faucet_balance,
            hash,
            &path,
        );
    }
    let mut faucet_key = create_dev_key_file()?;
    let faucet_account = Account::new(
        faucet_key.address.clone(),
        faucet_balance,
        Some(faucet_key.public_key_hex.clone()),
    );
    let faucet_key_path = data_dir.join(FAUCET_KEY_FILE);
    let result = finish_init_with_genesis(
        data_dir,
        node_id,
        genesis,
        faucet_account,
        FaucetKeyWrite::LegacyTestFixture(&faucet_key_path, &faucet_key),
        None,
    );
    faucet_key.private_key_hex.zeroize();
    result
}

/// The height-zero ledger: the faucet holds the native supply minus the
/// genesis external lanes, and each lane starts with nothing released.
pub fn genesis_ledger_state(genesis: &Genesis, faucet_account: Account) -> io::Result<LedgerState> {
    validate_genesis_faucet_balance(&faucet_account, genesis)?;
    let mut ledger = LedgerState::new(vec![faucet_account]);
    ledger.everyday_key_owners = genesis.root_account_hash.map(|_| Default::default());
    #[cfg(feature = "engine-growth-fixture")]
    if genesis.ledger_engine_activation_height == Some(1) {
        // A benchmark-only genesis distribution. Each validator reconstructs
        // these unfunded accounts from its pinned genesis, including on reopen.
        let count = match genesis.chain_id.as_str() {
            "ledger-engine-growth-1000000" => 1_000_000,
            "ledger-engine-growth-5000000" => 5_000_000,
            _ => 1,
        };
        for i in 1..count {
            ledger
                .accounts
                .push(Account::new(format!("pf{i:040x}"), 0, None));
        }
    }
    ledger.external_lanes = postfiat_types::ledger_vec(genesis.genesis_external_lane_states());
    Ok(ledger)
}

/// The exact faucet balance a genesis gives: its native supply minus the
/// genesis external lanes.
pub(super) fn validate_genesis_faucet_balance(
    account: &Account,
    genesis: &Genesis,
) -> io::Result<()> {
    #[cfg(feature = "new-devnet-accounts")]
    match (genesis.root_account_hash, &account.root_authority) {
        (None, None) => {}
        (Some(hash), Some(root)) => {
            let key = hex_to_bytes(&root.root_public_key_hex).map_err(invalid_data)?;
            if root_faucet_account(hash, &key, account.balance)? != *account {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "faucet account does not match the genesis root hash",
                ));
            }
        }
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "faucet account does not match the genesis account profile",
            ))
        }
    }
    let expected = genesis
        .genesis_faucet_balance_atoms()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    if account.balance != expected {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "genesis faucet balance {} does not equal genesis native supply {} minus external lanes",
                account.balance,
                genesis.expected_native_supply_atoms()
            ),
        ));
    }
    Ok(())
}

/// Reads the faucet file where the genesis is at hand, so the exact balance
/// is checked rather than only the bound of `validate_faucet_account`.
pub(super) fn read_genesis_faucet_account_file(
    data_dir: &Path,
    genesis: &Genesis,
) -> io::Result<Account> {
    let account = read_faucet_account_file(&data_dir.join(FAUCET_ACCOUNT_FILE))?;
    validate_genesis_faucet_balance(&account, genesis)?;
    Ok(account)
}

pub fn validator_keys(options: ValidatorKeysOptions) -> io::Result<ValidatorKeyFile> {
    let store = NodeStore::new(options.data_dir);
    let _lock = store.lock_ordered_commit()?;
    ensure_validator_keys(&store, options.validators)
}

pub fn stage_validator_key(
    options: ValidatorKeyStageOptions,
) -> io::Result<ValidatorKeyStageReport> {
    let store = NodeStore::new(&options.data_dir);
    let key_path = options.data_dir.join(VALIDATOR_KEYS_FILE);
    let source_validator_id = options
        .source_validator_id
        .clone()
        .unwrap_or_else(|| options.validator_id.clone());
    let source_key_file = read_validator_key_file(&options.source_key_file)?;
    validate_validator_key_file(&source_key_file)?;
    let mut staged_record = validator_key_record(&source_key_file, &source_validator_id)?.clone();
    staged_record.node_id = options.validator_id.clone();
    validate_validator_key_file(&ValidatorKeyFile {
        validators: vec![staged_record.clone()],
    })?;

    let registry = read_validator_registry_file(&store.data_dir().join(VALIDATOR_REGISTRY_FILE))?;
    let registry_record = validator_registry_record(&registry, &options.validator_id)?;
    if registry_record.algorithm_id != staged_record.algorithm_id
        || registry_record.public_key_hex != staged_record.public_key_hex
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "staged validator key `{}` does not match current validator registry",
                options.validator_id
            ),
        ));
    }

    let mut key_file = match read_validator_key_file(&key_path) {
        Ok(key_file) => key_file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => ValidatorKeyFile {
            validators: Vec::new(),
        },
        Err(error) => return Err(error),
    };
    validate_validator_key_file(&key_file)?;
    let action = match key_file
        .validators
        .iter()
        .position(|record| record.node_id == options.validator_id)
    {
        Some(index)
            if key_file.validators[index].algorithm_id == staged_record.algorithm_id
                && key_file.validators[index].public_key_hex == staged_record.public_key_hex
                && key_file.validators[index].private_key_hex == staged_record.private_key_hex =>
        {
            "unchanged"
        }
        Some(index) => {
            if !options.replace {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    format!(
                        "validator key `{}` already exists; pass --replace to update it",
                        options.validator_id
                    ),
                ));
            }
            key_file.validators[index] = staged_record;
            "replaced"
        }
        None => {
            key_file.validators.push(staged_record);
            "added"
        }
    };
    sort_validator_key_records(&mut key_file.validators);
    validate_validator_key_file(&key_file)?;
    write_validator_key_file(&key_path, &key_file)?;
    Ok(ValidatorKeyStageReport {
        schema: "postfiat-validator-key-stage-v1".to_string(),
        validator_id: options.validator_id,
        source_validator_id,
        action: action.to_string(),
        validator_key_count: key_file.validators.len() as u32,
        registry_public_key_matched: true,
        key_file: key_path.display().to_string(),
        source_key_file: options.source_key_file.display().to_string(),
    })
}

pub fn validate_local_keys(options: ValidatorKeysOptions) -> io::Result<LocalKeyValidationReport> {
    let store = NodeStore::new(&options.data_dir);
    let state = store.read_node_state()?;
    let faucet_key_path = options.data_dir.join(FAUCET_KEY_FILE);
    let validator_key_path = options.data_dir.join(VALIDATOR_KEYS_FILE);
    let (faucet_key_present, faucet_key_valid, faucet_key_permissions_valid, faucet_address) =
        if std::fs::symlink_metadata(&faucet_key_path).is_ok() {
            validate_private_file_permissions(&faucet_key_path, "development key")?;
            let faucet_key = read_key_file(&faucet_key_path)?;
            (true, true, true, faucet_key.address)
        } else {
            let faucet_account =
                read_faucet_account_file(&options.data_dir.join(FAUCET_ACCOUNT_FILE))?;
            (false, false, false, faucet_account.address)
        };
    validate_private_file_permissions(&validator_key_path, "validator key file")?;
    let validator_keys = read_validator_key_file(&validator_key_path)?;
    validate_validator_key_file(&validator_keys)?;
    let required_validator_ids = if options.local_only {
        let active_validator_ids = local_validator_ids(options.validators)?;
        if !active_validator_ids.contains(&state.node_id) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "local node id `{}` is not in active validator set",
                    state.node_id
                ),
            ));
        }
        vec![state.node_id.clone()]
    } else {
        local_validator_ids(options.validators)?
    };
    if validator_keys.validators.len() < required_validator_ids.len() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "validator private key file has {} keys, expected at least {}",
                validator_keys.validators.len(),
                required_validator_ids.len()
            ),
        ));
    }
    for node_id in &required_validator_ids {
        validator_key_record(&validator_keys, node_id)?;
    }
    Ok(LocalKeyValidationReport {
        schema: "postfiat-local-key-validation-v1".to_string(),
        node_id: state.node_id,
        faucet_key_present,
        faucet_key_valid,
        faucet_key_permissions_valid,
        faucet_address,
        validator_keys_valid: true,
        validator_key_permissions_valid: true,
        validator_key_count: validator_keys.validators.len() as u32,
        required_validator_count: required_validator_ids.len() as u32,
    })
}

pub fn write_local_topology(options: TopologyOptions) -> io::Result<NetworkTopology> {
    write_local_topology_with_native_supply(options, postfiat_types::GENESIS_NATIVE_SUPPLY_ATOMS)
}

pub fn write_local_topology_with_native_supply(
    options: TopologyOptions,
    native_supply_atoms: u64,
) -> io::Result<NetworkTopology> {
    let genesis = Genesis::for_new_chain(options.chain_id, options.validators)
        .with_native_supply_atoms(native_supply_atoms);
    genesis
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    write_topology_for_genesis(
        genesis,
        options.validators,
        options.base_port,
        options.rpc_base_port,
        options.hosts,
        options.output_file,
    )
}

/// Writes a network topology bound to the domain and validator count of a
/// genesis file, preserving custom native supply and external lanes.
pub fn write_topology_from_genesis_file(
    options: TopologyFromGenesisFileOptions,
) -> io::Result<NetworkTopology> {
    let json = std::fs::read_to_string(&options.genesis_file).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!(
                "read genesis file {}: {error}",
                options.genesis_file.display()
            ),
        )
    })?;
    let genesis = Genesis::from_json(&json)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error.to_string()))?;
    genesis
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    let validators = genesis.validator_count;
    write_topology_for_genesis(
        genesis,
        validators,
        options.base_port,
        options.rpc_base_port,
        options.hosts,
        options.output_file,
    )
}

pub fn write_consensus_v2_topology(
    options: TopologyConsensusV2Options,
) -> io::Result<NetworkTopology> {
    write_consensus_v2_topology_with_native_supply_and_activations(
        options,
        postfiat_types::GENESIS_NATIVE_SUPPLY_ATOMS,
        None,
        None,
    )
}

pub fn write_consensus_v2_topology_with_native_supply(
    options: TopologyConsensusV2Options,
    native_supply_atoms: u64,
) -> io::Result<NetworkTopology> {
    write_consensus_v2_topology_with_native_supply_and_activations(
        options,
        native_supply_atoms,
        None,
        None,
    )
}

/// `write_consensus_v2_topology` for a genesis made by
/// `init_consensus_v2_with_heartbeat_activation` with the same height.
pub fn write_consensus_v2_topology_with_heartbeat_activation(
    options: TopologyConsensusV2Options,
    heartbeat_block_activation_height: Option<u64>,
) -> io::Result<NetworkTopology> {
    write_consensus_v2_topology_with_native_supply_and_activations(
        options,
        postfiat_types::GENESIS_NATIVE_SUPPLY_ATOMS,
        heartbeat_block_activation_height,
        None,
    )
}

pub fn write_consensus_v2_topology_with_native_supply_and_heartbeat_activation(
    options: TopologyConsensusV2Options,
    native_supply_atoms: u64,
    heartbeat_block_activation_height: Option<u64>,
) -> io::Result<NetworkTopology> {
    write_consensus_v2_topology_with_native_supply_and_activations(
        options,
        native_supply_atoms,
        heartbeat_block_activation_height,
        None,
    )
}

/// `write_consensus_v2_topology` for the genesis of
/// `init_consensus_v2_with_block_clock`.
pub fn write_consensus_v2_topology_with_block_clock(
    options: TopologyConsensusV2Options,
    block_clock_activation_height: Option<u64>,
) -> io::Result<NetworkTopology> {
    write_consensus_v2_topology_with_native_supply_and_activations(
        options,
        postfiat_types::GENESIS_NATIVE_SUPPLY_ATOMS,
        None,
        block_clock_activation_height,
    )
}

pub fn write_consensus_v2_topology_with_native_supply_and_block_clock(
    options: TopologyConsensusV2Options,
    native_supply_atoms: u64,
    block_clock_activation_height: Option<u64>,
) -> io::Result<NetworkTopology> {
    write_consensus_v2_topology_with_native_supply_and_activations(
        options,
        native_supply_atoms,
        None,
        block_clock_activation_height,
    )
}

pub fn write_consensus_v2_topology_with_native_supply_and_activations(
    options: TopologyConsensusV2Options,
    native_supply_atoms: u64,
    heartbeat_block_activation_height: Option<u64>,
    block_clock_activation_height: Option<u64>,
) -> io::Result<NetworkTopology> {
    if options.activation_height == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "consensus v2 activation height must be positive",
        ));
    }
    let mut genesis = consensus_v2_init_base_genesis(options.chain_id, options.validators)
        .with_native_supply_atoms(native_supply_atoms);
    genesis.consensus_v2_activation_height = Some(options.activation_height);
    genesis.ordered_history_v2_activation_height = options.storage_activation_height;
    genesis.heartbeat_block_activation_height = heartbeat_block_activation_height;
    genesis.block_clock_activation_height = block_clock_activation_height;
    genesis
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    require_pinned_rehearsal_genesis(&genesis)?;
    write_topology_for_genesis(
        genesis,
        options.validators,
        options.base_port,
        options.rpc_base_port,
        options.hosts,
        options.output_file,
    )
}

fn write_topology_for_genesis(
    genesis: Genesis,
    validators: u32,
    base_port: u16,
    rpc_base_port: Option<u16>,
    hosts: Option<Vec<String>>,
    output_file: PathBuf,
) -> io::Result<NetworkTopology> {
    let domain = NetworkDomain {
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
    };
    let topology = match hosts {
        Some(hosts) => {
            if hosts.len() != validators as usize {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!(
                        "host count {} does not match validator count {}",
                        hosts.len(),
                        validators
                    ),
                ));
            }
            let rpc_base_port = rpc_base_port.ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "--rpc-base-port is required when --hosts is used",
                )
            })?;
            remote_topology(domain, &hosts, base_port, rpc_base_port).map_err(invalid_data)?
        }
        None => local_topology(domain, validators, base_port).map_err(invalid_data)?,
    };
    let json = serde_json::to_string_pretty(&topology).map_err(invalid_data)?;
    atomic_write(&output_file, format!("{json}\n"))?;
    Ok(topology)
}

pub fn run_once(options: NodeOptions) -> io::Result<StatusReport> {
    let store = NodeStore::new(&options.data_dir);
    let mut state = store.read_node_state()?;
    state.mark_running();
    store.write_node_state(&state)?;
    status(options)
}

/// Completes an interrupted ordered commit, exactly as [`status`] does before it
/// reads. For callers that reuse an earlier status and still need the store
/// recovered before they read from it.
pub fn recover_interrupted_ordered_commit(data_dir: &std::path::Path) -> io::Result<()> {
    recover_ordered_commit_journal(&NodeStore::new(data_dir))
}

pub fn status(options: NodeOptions) -> io::Result<StatusReport> {
    status_with_pending_count(options, |s| Ok(s.read_mempool()?.len()))
}

pub(super) fn status_with_pending_count(
    options: NodeOptions,
    pending_count: impl FnOnce(&NodeStore) -> io::Result<usize>,
) -> io::Result<StatusReport> {
    let store = NodeStore::new(options.data_dir);
    let _store_lease = store.transactional_store_lease()?;
    recover_ordered_commit_journal(&store)?;
    let genesis = store.read_genesis()?;
    crate::state_commitment::require_validator_ledger_profile(&genesis)?;
    let state = store.read_node_state()?;
    let governance = store.read_governance()?;
    let mempool_pending = pending_count(&store)? as u64;
    let ledger = store.read_block_ledger()?;
    let chain_tip = read_chain_tip_or_reconstruct_for_genesis(&store, &genesis)?;
    let block_height = chain_tip.height;
    let block_tip_hash = chain_tip.block_hash.clone();
    // Read only on a chain whose tip carries a time, so status costs the
    // same as before everywhere else.
    let block_tip_time_ms = if postfiat_types::block_clock_active_at(&genesis, block_height) {
        store
            .read_blocks_window(Some(block_height), 1)?
            .first()
            .and_then(|block| block.header.block_time_ms)
    } else {
        None
    };
    let deployment_identity = deployment_runtime_identity_for_node(&state.node_id)?;
    let active_nav_profiles = active_nav_profile_statuses(&ledger)?;
    let scheduled_activation_height =
        effective_storage_commitment_activation_height(&genesis, &governance);
    let commitment_version =
        storage_commitment_version(&genesis, scheduled_activation_height, block_height);
    let backend_mode = store.storage_backend_mode()?;
    let storage = if backend_mode.is_transactional() && store.transactional_storage_configured()? {
        let transactional = store.transactional_store()?;
        transactional_storage_status_report(
            transactional.meta()?,
            commitment_version,
            transactional.work_counters(),
        )
    } else {
        let commitment = if scheduled_activation_height
            .is_some_and(|activation_height| block_height >= activation_height)
        {
            store.backend_ordered_history_commitment()?
        } else {
            store.legacy_ordered_history_commitment()?
        };
        let (
            storage_format,
            storage_schema,
            backend,
            backend_version,
            generation,
            integrity_status,
        ) = match backend_mode {
            postfiat_storage::StorageBackendMode::LegacyJsonl => (
                "postfiat-json-jsonl-legacy-comparison",
                "postfiat-authenticated-jsonl-head-v2",
                "filesystem-full-prefix",
                "comparison-v1",
                "legacy-comparison",
                "legacy_authenticated_full_prefix",
            ),
            postfiat_storage::StorageBackendMode::BoundedJsonl => (
                "postfiat-json-jsonl-bounded",
                "postfiat-authenticated-jsonl-head-v2",
                "filesystem-fixed-slot-index",
                "comparison-v1",
                "bounded-comparison",
                "bounded_authenticated",
            ),
            postfiat_storage::StorageBackendMode::Transactional => (
                "postfiat-json-jsonl-legacy",
                "postfiat-authenticated-jsonl-head-v2",
                "filesystem",
                "legacy",
                "legacy",
                "legacy_authenticated",
            ),
        };
        postfiat_types::StorageStatusReportV1 {
            schema: "postfiat-storage-status-v1".to_owned(),
            storage_format: storage_format.to_owned(),
            storage_schema: storage_schema.to_owned(),
            backend: backend.to_owned(),
            backend_version: backend_version.to_owned(),
            generation: generation.to_owned(),
            commitment_version: commitment_version.to_owned(),
            scheduled_activation_height,
            transactional_active: false,
            finalized_height: chain_tip.height,
            finalized_block_hash: chain_tip.block_hash.clone(),
            finalized_state_root: chain_tip.state_root.clone(),
            ordered_batch_count: commitment.count,
            ordered_history_accumulator: commitment.accumulator,
            last_full_verification_height: None,
            last_rebuild_height: None,
            migration_packet_root: None,
            read_transactions: 0,
            write_transactions: 0,
            committed_write_transactions: 0,
            records_read: 0,
            records_written: 0,
            bytes_read: 0,
            bytes_written: 0,
            pages_read: None,
            pages_written: None,
            full_history_scans: 0,
            full_history_records_read: 0,
            full_history_bytes_read: 0,
            fsync_count: 0,
            durable_commit_micros: 0,
            integrity_status: integrity_status.to_owned(),
            reason_code: (backend_mode.is_transactional()
                && scheduled_activation_height
                    .is_some_and(|activation_height| block_height >= activation_height))
            .then(|| "storage_active_generation_missing".to_owned()),
        }
    };
    Ok(status_report_from_parts(StatusReportParts {
        genesis: &genesis,
        governance_orchard_deposit_binding_activation_height:
            postfiat_types::orchard_deposit_binding_v1_activation_height(&genesis, &governance),
        governance_orchard_activation_height:
            postfiat_types::orchard_ingress_binding_v1_activation_height(&genesis, &governance),
        governance_sound_circuits_activation_height:
            postfiat_types::asset_orchard_sound_circuits_v1_activation_height(&genesis, &governance),
        state,
        deployment_identity,
        active_nav_profiles,
        validator_count: governance.active_validator_count,
        block_height,
        block_tip_hash,
        state_root: chain_tip.state_root,
        block_tip_time_ms,
        mempool_pending,
        storage,
        fastpay_committee: fastpay_committee_health_for_status(
            store.data_dir(),
            &ledger,
            &governance,
            block_height,
        ),
    }))
}

/// The deployment identity from the environment, refused when it binds
/// another validator than `node_id`.
pub(super) fn deployment_runtime_identity_for_node(
    node_id: &str,
) -> io::Result<DeploymentRuntimeIdentity> {
    let deployment_identity = deployment_runtime_identity_from_env()?;
    if let Some(validator_id) = &deployment_identity.validator_id {
        if validator_id != node_id {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "deployment validator binding `{validator_id}` does not match local node `{node_id}`"
                ),
            ));
        }
    }
    Ok(deployment_identity)
}

pub(super) fn storage_commitment_version(
    genesis: &Genesis,
    scheduled_activation_height: Option<u64>,
    block_height: u64,
) -> &'static str {
    if genesis
        .ledger_engine_activation_height
        .is_some_and(|height| block_height >= height)
    {
        return crate::state_commitment::LEDGER_ENGINE_STATE_DOMAIN;
    }
    if scheduled_activation_height
        .is_some_and(|activation_height| block_height >= activation_height)
    {
        postfiat_types::STORAGE_COMMITMENT_NEW_VERSION_V1
    } else {
        postfiat_types::STORAGE_COMMITMENT_LEGACY_VERSION_V1
    }
}

/// What a status report is made of, read from the store ([`status`]) or from
/// the commit's read summary ([`crate::read_status`]).
pub(super) struct StatusReportParts<'a> {
    pub(super) genesis: &'a Genesis,
    pub(super) governance_orchard_deposit_binding_activation_height: Option<u64>,
    pub(super) governance_orchard_activation_height: Option<u64>,
    pub(super) governance_sound_circuits_activation_height: Option<u64>,
    pub(super) state: NodeState,
    pub(super) deployment_identity: DeploymentRuntimeIdentity,
    pub(super) active_nav_profiles: Vec<postfiat_types::ActiveNavProfileStatus>,
    pub(super) validator_count: u32,
    pub(super) block_height: u64,
    pub(super) block_tip_hash: String,
    pub(super) state_root: String,
    pub(super) block_tip_time_ms: Option<u64>,
    pub(super) mempool_pending: u64,
    pub(super) storage: postfiat_types::StorageStatusReportV1,
    pub(super) fastpay_committee: Option<postfiat_types::FastPayCommitteeHealthV1>,
}

pub(super) fn status_report_from_parts(parts: StatusReportParts<'_>) -> StatusReport {
    let StatusReportParts {
        genesis,
        governance_orchard_deposit_binding_activation_height,
        governance_orchard_activation_height,
        governance_sound_circuits_activation_height,
        state,
        deployment_identity,
        active_nav_profiles,
        validator_count,
        block_height,
        block_tip_hash,
        state_root,
        block_tip_time_ms,
        mempool_pending,
        storage,
        fastpay_committee,
    } = parts;
    StatusReport {
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(genesis),
        protocol_version: genesis.protocol_version,
        rpc_schema: "postfiat-local-rpc-v1".to_string(),
        build_git_revision: option_env!("POSTFIAT_BUILD_GIT_REV")
            .unwrap_or("unknown")
            .to_string(),
        build_profile: option_env!("POSTFIAT_BUILD_PROFILE")
            .unwrap_or("unknown")
            .to_string(),
        active_nav_profiles,
        deployment_manifest_sha256: deployment_identity.manifest_sha256,
        deployment_manifest_verified: deployment_identity.manifest_verified,
        deployment_validator_id: deployment_identity.validator_id,
        deployment_service_artifacts: deployment_identity.service_artifacts,
        deployment_runtime_artifacts: deployment_identity.runtime_artifacts,
        validator_count,
        node_id: state.node_id,
        status: state.status,
        last_run_unix: state.last_run_unix,
        state_root,
        block_height,
        block_tip_hash,
        block_tip_time_ms,
        clock_warning: crate::block_clock::clock_warning(
            block_tip_time_ms,
            crate::block_clock::unix_now_ms(),
        ),
        compact_vote_activation_height: genesis.compact_vote_activation_height,
        fastpay_compact_recovery_activation_height: genesis
            .root_account_hash
            .and(genesis.fastpay_compact_recovery_activation_height),
        late_vote_window_ms: postfiat_types::block_clock_active_at(genesis, block_height)
            .then(|| postfiat_types::late_vote_window_ms(genesis)),
        mempool_pending,
        storage: Some(storage),
        fastpay_committee,
        orchard_delivery_hash: genesis.root_account_hash,
        orchard_deposit_binding_v1_activation_height:
            governance_orchard_deposit_binding_activation_height,
        orchard_deposit_binding_v1_active: governance_orchard_deposit_binding_activation_height
            .map(|activation_height| activation_height > 0 && block_height >= activation_height),
        orchard_ingress_binding_v1_activation_height: governance_orchard_activation_height,
        orchard_ingress_binding_v1_active: governance_orchard_activation_height
            .map(|activation_height| activation_height > 0 && block_height >= activation_height),
        asset_orchard_sound_circuits_v1_activation_height:
            governance_sound_circuits_activation_height,
        asset_orchard_sound_circuits_v1_active: governance_sound_circuits_activation_height
            .map(|activation_height| activation_height > 0 && block_height >= activation_height),
    }
}

/// The `active_nav_profiles` of a status report, sorted by asset.
pub(super) fn active_nav_profile_statuses(
    ledger: &LedgerState,
) -> io::Result<Vec<postfiat_types::ActiveNavProfileStatus>> {
    let mut active_nav_profiles = ledger
        .nav_assets
        .iter()
        .map(|asset| {
            let profile = ledger
                .nav_proof_profile(&asset.proof_profile)
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!(
                            "NAV asset `{}` references missing proof profile `{}`",
                            asset.asset_id, asset.proof_profile
                        ),
                    )
                })?;
            Ok(postfiat_types::ActiveNavProfileStatus {
                asset_id: asset.asset_id.clone(),
                profile_id: profile.profile_id.clone(),
                verifier_kind: profile.verifier_kind.clone(),
                source_class: profile.source_class.clone(),
                max_snapshot_age_blocks: profile.max_snapshot_age_blocks,
                challenge_window_blocks: profile.challenge_window_blocks,
                max_epoch_gap_blocks: profile.max_epoch_gap_blocks,
                settle_deadline_blocks: profile.settle_deadline_blocks,
                min_attestations: profile.min_attestations,
                tolerance_bp: profile.tolerance_bp,
                bridge_observer_min_confirmations: profile.bridge_observer_min_confirmations,
                valuation_policy_hash: profile.valuation_policy_hash.clone(),
                public_values_schema: profile.public_values_schema.clone(),
                source_manifest_hash: profile.source_manifest_hash.clone(),
                valuation_unit_id: profile.valuation_unit_id.clone(),
                max_observation_span_blocks: profile.max_observation_span_blocks,
                allow_controlled_sources: profile.allow_controlled_sources,
                finalized_epoch: asset.finalized_epoch,
                nav_per_unit: asset.nav_per_unit,
                finalized_reserve_packet_hash: asset.finalized_reserve_packet_hash.clone(),
                halted: asset.halted,
            })
        })
        .collect::<io::Result<Vec<_>>>()?;
    active_nav_profiles.sort_by(|left, right| left.asset_id.cmp(&right.asset_id));
    Ok(active_nav_profiles)
}

/// The `storage` field of a status report on an active transactional store.
/// `counters` are the work counters of the handle the read used; a read that
/// opened no database reports zeros.
pub(super) fn transactional_storage_status_report(
    meta: postfiat_storage::TransactionalStoreMetaV1,
    commitment_version: &str,
    counters: postfiat_storage::transactional::TransactionalWorkCounters,
) -> postfiat_types::StorageStatusReportV1 {
    let transactional_active = meta
        .scheduled_activation_height
        .is_some_and(|activation_height| meta.finalized_height >= activation_height);
    let fully_verified = meta.last_full_verification_height == Some(meta.finalized_height);
    postfiat_types::StorageStatusReportV1 {
        schema: "postfiat-storage-status-v1".to_owned(),
        storage_format: meta.storage_format,
        storage_schema: meta.schema,
        backend: meta.backend,
        backend_version: meta.backend_version,
        generation: meta.generation,
        commitment_version: commitment_version.to_owned(),
        scheduled_activation_height: meta.scheduled_activation_height,
        transactional_active,
        finalized_height: meta.finalized_height,
        finalized_block_hash: meta.finalized_block_hash,
        finalized_state_root: meta.finalized_state_root,
        ordered_batch_count: meta.ordered_batch_count,
        ordered_history_accumulator: meta.ordered_history_accumulator,
        last_full_verification_height: meta.last_full_verification_height,
        last_rebuild_height: meta.last_full_verification_height,
        migration_packet_root: meta.migration_packet_root,
        read_transactions: counters.read_transactions,
        write_transactions: counters.write_transactions,
        committed_write_transactions: counters.committed_write_transactions,
        records_read: counters.records_read,
        records_written: counters.records_written,
        bytes_read: counters.bytes_read,
        bytes_written: counters.bytes_written,
        pages_read: Some(counters.page_reads),
        pages_written: Some(counters.page_writes),
        full_history_scans: counters.full_history_scans,
        full_history_records_read: counters.full_history_records_read,
        full_history_bytes_read: counters.full_history_bytes_read,
        fsync_count: counters.committed_write_transactions,
        durable_commit_micros: counters.durable_commit_micros,
        integrity_status: if fully_verified {
            "full_verification_current"
        } else {
            "verification_stale_or_missing"
        }
        .to_owned(),
        reason_code: (!fully_verified).then(|| "storage_full_verification_stale".to_owned()),
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct DeploymentRuntimeIdentity {
    pub(super) manifest_sha256: Option<String>,
    pub(super) manifest_verified: bool,
    pub(super) validator_id: Option<String>,
    pub(super) service_artifacts: Vec<DeploymentServiceArtifact>,
    pub(super) runtime_artifacts: Option<DeploymentRuntimeArtifactHashes>,
}

const DEPLOYMENT_IDENTITY_CACHE_MAX_ENTRIES: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
struct DeploymentIdentityConfigKey {
    manifest_path: std::ffi::OsString,
    validator_id_value: Option<std::ffi::OsString>,
    bindings_file: Option<std::ffi::OsString>,
    binary_file: Option<std::ffi::OsString>,
    topology_file: Option<std::ffi::OsString>,
    swap_circuit_metadata_file: Option<std::ffi::OsString>,
    private_egress_circuit_metadata_file: Option<std::ffi::OsString>,
    verified_record_file: Option<std::ffi::OsString>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum DeploymentTrackedStamp {
    Present(DeploymentFileStatStamp),
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DeploymentTrackedFile {
    path: PathBuf,
    allow_missing: bool,
    stamp: DeploymentTrackedStamp,
}

#[derive(Debug, Clone)]
struct CachedDeploymentIdentity {
    config: DeploymentIdentityConfigKey,
    tracked_files: Vec<DeploymentTrackedFile>,
    valid_from_unix: u64,
    valid_until_unix: u64,
    was_in_validity_window: bool,
    identity: DeploymentRuntimeIdentity,
}

static DEPLOYMENT_IDENTITY_CACHE: std::sync::OnceLock<
    std::sync::Mutex<Vec<CachedDeploymentIdentity>>,
> = std::sync::OnceLock::new();

#[cfg(test)]
static DEPLOYMENT_IDENTITY_CACHE_HITS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);
#[cfg(test)]
static DEPLOYMENT_IDENTITY_CACHE_MISSES: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

#[cfg(test)]
pub(super) fn deployment_runtime_identity_cache_stats() -> (u64, u64) {
    (
        DEPLOYMENT_IDENTITY_CACHE_HITS.load(std::sync::atomic::Ordering::Relaxed),
        DEPLOYMENT_IDENTITY_CACHE_MISSES.load(std::sync::atomic::Ordering::Relaxed),
    )
}

fn deployment_identity_cache() -> &'static std::sync::Mutex<Vec<CachedDeploymentIdentity>> {
    DEPLOYMENT_IDENTITY_CACHE.get_or_init(|| std::sync::Mutex::new(Vec::new()))
}

fn read_tracked_deployment_stamp(
    path: &Path,
    allow_missing: bool,
) -> Option<DeploymentTrackedStamp> {
    #[cfg(not(unix))]
    {
        let _ = (path, allow_missing);
        return None;
    }
    #[cfg(unix)]
    {
        match std::fs::metadata(path) {
            Ok(_) => read_deployment_file_stamp(path).map(DeploymentTrackedStamp::Present),
            Err(error) if allow_missing && error.kind() == io::ErrorKind::NotFound => {
                Some(DeploymentTrackedStamp::Missing)
            }
            Err(_) => None,
        }
    }
}

fn push_tracked_stamp(
    tracked_files: &mut Vec<DeploymentTrackedFile>,
    cacheable: &mut bool,
    snapshot_conflict: &mut bool,
    path: PathBuf,
    allow_missing: bool,
    stamp: Option<DeploymentTrackedStamp>,
) {
    match stamp {
        Some(stamp) => {
            if let Some(existing) = tracked_files
                .iter()
                .find(|existing| existing.path == path && existing.allow_missing == allow_missing)
            {
                if existing.stamp != stamp {
                    *snapshot_conflict = true;
                    *cacheable = false;
                }
                return;
            }
            tracked_files.push(DeploymentTrackedFile {
                path,
                allow_missing,
                stamp,
            });
        }
        None => *cacheable = false,
    }
}

pub(super) fn deployment_runtime_identity_from_env() -> io::Result<DeploymentRuntimeIdentity> {
    deployment_runtime_identity_from_config(
        std::env::var_os("POSTFIAT_DEPLOYMENT_MANIFEST"),
        std::env::var_os("POSTFIAT_DEPLOYMENT_VALIDATOR_ID"),
        std::env::var_os("POSTFIAT_DEPLOYMENT_VALIDATOR_BINDINGS_FILE"),
        std::env::var_os("POSTFIAT_DEPLOYMENT_BINARY"),
        std::env::var_os("POSTFIAT_DEPLOYMENT_TOPOLOGY"),
        std::env::var_os("POSTFIAT_DEPLOYMENT_SWAP_CIRCUIT_METADATA"),
        std::env::var_os("POSTFIAT_DEPLOYMENT_PRIVATE_EGRESS_CIRCUIT_METADATA"),
        std::env::var_os("POSTFIAT_DEPLOYMENT_VERIFIED_RECORD"),
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn deployment_runtime_identity_from_config(
    manifest_path: Option<std::ffi::OsString>,
    validator_id_value: Option<std::ffi::OsString>,
    bindings_file: Option<std::ffi::OsString>,
    binary_file: Option<std::ffi::OsString>,
    topology_file: Option<std::ffi::OsString>,
    swap_circuit_metadata_file: Option<std::ffi::OsString>,
    private_egress_circuit_metadata_file: Option<std::ffi::OsString>,
    verified_record_file: Option<std::ffi::OsString>,
) -> io::Result<DeploymentRuntimeIdentity> {
    deployment_runtime_identity_from_config_with_clock(
        manifest_path,
        validator_id_value,
        bindings_file,
        binary_file,
        topology_file,
        swap_circuit_metadata_file,
        private_egress_circuit_metadata_file,
        verified_record_file,
        unix_now,
    )
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(super) fn deployment_runtime_identity_from_config_at(
    manifest_path: Option<std::ffi::OsString>,
    validator_id_value: Option<std::ffi::OsString>,
    bindings_file: Option<std::ffi::OsString>,
    binary_file: Option<std::ffi::OsString>,
    topology_file: Option<std::ffi::OsString>,
    swap_circuit_metadata_file: Option<std::ffi::OsString>,
    private_egress_circuit_metadata_file: Option<std::ffi::OsString>,
    verified_record_file: Option<std::ffi::OsString>,
    now_unix: u64,
) -> io::Result<DeploymentRuntimeIdentity> {
    deployment_runtime_identity_from_config_with_clock(
        manifest_path,
        validator_id_value,
        bindings_file,
        binary_file,
        topology_file,
        swap_circuit_metadata_file,
        private_egress_circuit_metadata_file,
        verified_record_file,
        move || now_unix,
    )
}

#[allow(clippy::too_many_arguments)]
fn deployment_runtime_identity_from_config_with_clock(
    manifest_path: Option<std::ffi::OsString>,
    validator_id_value: Option<std::ffi::OsString>,
    bindings_file: Option<std::ffi::OsString>,
    binary_file: Option<std::ffi::OsString>,
    topology_file: Option<std::ffi::OsString>,
    swap_circuit_metadata_file: Option<std::ffi::OsString>,
    private_egress_circuit_metadata_file: Option<std::ffi::OsString>,
    verified_record_file: Option<std::ffi::OsString>,
    now_clock: impl Fn() -> u64,
) -> io::Result<DeploymentRuntimeIdentity> {
    let has_partial_identity = validator_id_value.is_some()
        || bindings_file.is_some()
        || binary_file.is_some()
        || topology_file.is_some()
        || swap_circuit_metadata_file.is_some()
        || private_egress_circuit_metadata_file.is_some();
    let Some(path) = manifest_path else {
        if has_partial_identity {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "deployment runtime identity requires POSTFIAT_DEPLOYMENT_MANIFEST",
            ));
        }
        return Ok(DeploymentRuntimeIdentity::default());
    };
    if path.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "POSTFIAT_DEPLOYMENT_MANIFEST is empty",
        ));
    }

    let config_key = DeploymentIdentityConfigKey {
        manifest_path: path.clone(),
        validator_id_value: validator_id_value.clone(),
        bindings_file: bindings_file.clone(),
        binary_file: binary_file.clone(),
        topology_file: topology_file.clone(),
        swap_circuit_metadata_file: swap_circuit_metadata_file.clone(),
        private_egress_circuit_metadata_file: private_egress_circuit_metadata_file.clone(),
        verified_record_file: verified_record_file.clone(),
    };

    if cfg!(unix) {
        let candidate = deployment_identity_cache().lock().ok().and_then(|cache| {
            cache
                .iter()
                .find(|entry| entry.config == config_key)
                .cloned()
        });
        if let Some(entry) = candidate {
            let files_unchanged = entry.tracked_files.iter().all(|tracked| {
                read_tracked_deployment_stamp(&tracked.path, tracked.allow_missing)
                    .as_ref()
                    .is_some_and(|current| current == &tracked.stamp)
            });
            // Sample the clock immediately before returning a warm hit so an
            // expired validity window is never served as verified.
            let in_window_now =
                (entry.valid_from_unix..=entry.valid_until_unix).contains(&now_clock());
            if files_unchanged && in_window_now == entry.was_in_validity_window {
                #[cfg(test)]
                DEPLOYMENT_IDENTITY_CACHE_HITS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                return Ok(entry.identity);
            }
        }
    }

    #[cfg(test)]
    DEPLOYMENT_IDENTITY_CACHE_MISSES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);

    for attempt in 0..2 {
        let result = compute_deployment_runtime_identity(
            &path,
            validator_id_value.as_ref(),
            bindings_file.as_ref(),
            binary_file.as_ref(),
            topology_file.as_ref(),
            swap_circuit_metadata_file.as_ref(),
            private_egress_circuit_metadata_file.as_ref(),
            verified_record_file.as_ref(),
            &now_clock,
        );

        let (
            mut identity,
            valid_from_unix,
            valid_until_unix,
            mut was_in_validity_window,
            tracked_files,
            cacheable,
            snapshot_conflict,
        ) = match result {
            Ok(computed) => computed,
            Err(error) => {
                if let Ok(mut cache) = deployment_identity_cache().lock() {
                    cache.retain(|entry| entry.config != config_key);
                }
                return Err(error);
            }
        };

        if !cfg!(unix) {
            return Ok(identity);
        }

        // Verify that every handle-stamped file across the entire verification
        // set remained unchanged through the end of computation (so an earlier
        // file like the manifest was not swapped while a later artifact was
        // being hashed). Retry once on concurrent mutation or conflicting
        // repeated-path observations, and fail closed if still mutating.
        let snapshot_consistent = !snapshot_conflict
            && tracked_files.iter().all(|tracked| {
                read_tracked_deployment_stamp(&tracked.path, tracked.allow_missing)
                    .as_ref()
                    .is_some_and(|current| current == &tracked.stamp)
            });
        if !snapshot_consistent {
            if attempt == 0 {
                continue;
            }
            if let Ok(mut cache) = deployment_identity_cache().lock() {
                cache.retain(|entry| entry.config != config_key);
            }
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "configured deployment identity files changed concurrently during verification",
            ));
        }

        // Re-sample the clock after the final snapshot check so a manifest
        // that expired during the cross-file check is never published or
        // returned as verified.
        let final_in_window = (valid_from_unix..=valid_until_unix).contains(&now_clock());
        if !final_in_window {
            identity.manifest_verified = false;
            was_in_validity_window = false;
        } else if !was_in_validity_window
            && verified_record_file.as_ref().is_some_and(|p| !p.is_empty())
        {
            // Window opened between the verified-record check and final check;
            // skip caching so the next call evaluates cleanly inside the window.
            if let Ok(mut cache) = deployment_identity_cache().lock() {
                cache.retain(|entry| entry.config != config_key);
            }
            return Ok(identity);
        } else {
            was_in_validity_window = final_in_window;
        }

        if cacheable {
            if let Ok(mut cache) = deployment_identity_cache().lock() {
                cache.retain(|entry| entry.config != config_key);
                cache.push(CachedDeploymentIdentity {
                    config: config_key,
                    tracked_files,
                    valid_from_unix,
                    valid_until_unix,
                    was_in_validity_window,
                    identity: identity.clone(),
                });
                while cache.len() > DEPLOYMENT_IDENTITY_CACHE_MAX_ENTRIES {
                    cache.remove(0);
                }
            }
        } else if let Ok(mut cache) = deployment_identity_cache().lock() {
            cache.retain(|entry| entry.config != config_key);
        }

        return Ok(identity);
    }
    unreachable!("loop returns on attempt 0 or 1")
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn compute_deployment_runtime_identity(
    path: &std::ffi::OsString,
    validator_id_value: Option<&std::ffi::OsString>,
    bindings_file: Option<&std::ffi::OsString>,
    binary_file: Option<&std::ffi::OsString>,
    topology_file: Option<&std::ffi::OsString>,
    swap_circuit_metadata_file: Option<&std::ffi::OsString>,
    private_egress_circuit_metadata_file: Option<&std::ffi::OsString>,
    verified_record_file: Option<&std::ffi::OsString>,
    now_clock: &impl Fn() -> u64,
) -> io::Result<(
    DeploymentRuntimeIdentity,
    u64,
    u64,
    bool,
    Vec<DeploymentTrackedFile>,
    bool,
    bool,
)> {
    let mut tracked_files = Vec::new();
    let mut cacheable = cfg!(unix);
    let mut snapshot_conflict = false;

    let manifest_path = PathBuf::from(path);
    let (bytes, manifest_stamp) =
        read_file_bytes_with_verified_stamp(&manifest_path, "configured deployment manifest", None)
            .map_err(|error| {
                io::Error::new(
                    error.kind(),
                    format!("configured deployment manifest could not be read: {error}"),
                )
            })?;
    push_tracked_stamp(
        &mut tracked_files,
        &mut cacheable,
        &mut snapshot_conflict,
        manifest_path,
        false,
        manifest_stamp.map(DeploymentTrackedStamp::Present),
    );
    let manifest: DeploymentManifest = serde_json::from_slice(&bytes).map_err(invalid_data)?;
    let mut hasher = Sha256::new();
    Sha2Digest::update(&mut hasher, &bytes);
    let manifest_sha256 = bytes_to_hex(&hasher.finalize());
    let validator_id = validator_id_value
        .map(|value| {
            value.clone().into_string().map_err(|_| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "POSTFIAT_DEPLOYMENT_VALIDATOR_ID is not valid Unicode",
                )
            })
        })
        .transpose()?;
    let (validator_id, service_artifacts) = match (validator_id, bindings_file) {
        (None, None) => (None, Vec::new()),
        (Some(validator_id), Some(bindings_file)) => {
            validate_deployment_identifier(&validator_id, "validator_id")?;
            if bindings_file.is_empty() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "POSTFIAT_DEPLOYMENT_VALIDATOR_BINDINGS_FILE is empty",
                ));
            }
            let bindings_path = PathBuf::from(bindings_file);
            let (bindings, binding_stamps) =
                read_deployment_validator_bindings_file_with_stamps(&bindings_path)?;
            for (file_path, stamp) in binding_stamps {
                push_tracked_stamp(
                    &mut tracked_files,
                    &mut cacheable,
                    &mut snapshot_conflict,
                    file_path,
                    false,
                    stamp.map(DeploymentTrackedStamp::Present),
                );
            }
            let binding = bindings
                .into_iter()
                .find(|binding| binding.validator_id == validator_id)
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        "configured deployment validator is absent from local bindings",
                    )
                })?;
            let signed_binding = manifest
                .validator_bindings
                .iter()
                .find(|binding| binding.validator_id == validator_id)
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        "configured deployment validator is absent from manifest",
                    )
                })?;
            if &binding != signed_binding {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "configured deployment service artifacts do not match manifest",
                ));
            }
            (Some(validator_id), binding.services)
        }
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "deployment validator ID and bindings file must be configured together",
            ))
        }
    };
    let runtime_artifacts = match (
        binary_file,
        topology_file,
        swap_circuit_metadata_file,
        private_egress_circuit_metadata_file,
    ) {
        (None, None, None, None) => None,
        (Some(binary), Some(topology), Some(swap), Some(private_egress)) => {
            if [binary, topology, swap, private_egress]
                .iter()
                .any(|path| path.is_empty())
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "deployment runtime artifact path is empty",
                ));
            }
            let binary_path = PathBuf::from(binary);
            let topology_path = PathBuf::from(topology);
            let swap_path = PathBuf::from(swap);
            let private_egress_path = PathBuf::from(private_egress);
            let (binary_sha256, binary_stamp) =
                sha256_file_hex_with_verified_stamp(&binary_path, "deployment runtime binary")?;
            push_tracked_stamp(
                &mut tracked_files,
                &mut cacheable,
                &mut snapshot_conflict,
                binary_path,
                false,
                binary_stamp.map(DeploymentTrackedStamp::Present),
            );
            let (topology_sha256, topology_stamp) =
                sha256_file_hex_with_verified_stamp(&topology_path, "deployment runtime topology")?;
            push_tracked_stamp(
                &mut tracked_files,
                &mut cacheable,
                &mut snapshot_conflict,
                topology_path,
                false,
                topology_stamp.map(DeploymentTrackedStamp::Present),
            );
            let (swap_circuit_metadata_sha256, swap_stamp) = sha256_file_hex_with_verified_stamp(
                &swap_path,
                "deployment runtime swap circuit metadata",
            )?;
            push_tracked_stamp(
                &mut tracked_files,
                &mut cacheable,
                &mut snapshot_conflict,
                swap_path,
                false,
                swap_stamp.map(DeploymentTrackedStamp::Present),
            );
            let (private_egress_circuit_metadata_sha256, egress_stamp) =
                sha256_file_hex_with_verified_stamp(
                    &private_egress_path,
                    "deployment runtime private-egress circuit metadata",
                )?;
            push_tracked_stamp(
                &mut tracked_files,
                &mut cacheable,
                &mut snapshot_conflict,
                private_egress_path,
                false,
                egress_stamp.map(DeploymentTrackedStamp::Present),
            );
            let actual = DeploymentRuntimeArtifactHashes {
                binary_sha256,
                topology_sha256,
                swap_circuit_metadata_sha256,
                private_egress_circuit_metadata_sha256,
            };
            let signed = DeploymentRuntimeArtifactHashes {
                binary_sha256: manifest.binary_sha256.clone(),
                topology_sha256: manifest.topology_sha256.clone(),
                swap_circuit_metadata_sha256: manifest.swap_circuit_metadata_sha256.clone(),
                private_egress_circuit_metadata_sha256: manifest
                    .private_egress_circuit_metadata_sha256
                    .clone(),
            };
            if actual != signed {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "configured deployment runtime artifacts do not match manifest",
                ));
            }
            Some(actual)
        }
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "deployment runtime artifact paths must be configured together",
            ))
        }
    };
    // Sample the clock at the verification decision point (after potentially
    // slow artifact hashing) so expiry during hashing is always caught.
    let (manifest_verified, was_in_validity_window) =
        match verified_record_file.filter(|path| !path.is_empty()) {
            Some(path) => {
                let record_path = PathBuf::from(path);
                let checked = check_deployment_manifest_verified_record(
                    &record_path,
                    &manifest_sha256,
                    &manifest,
                    now_clock,
                );
                match checked.outcome {
                    VerifiedRecordCheck::Verified => {
                        push_tracked_stamp(
                            &mut tracked_files,
                            &mut cacheable,
                            &mut snapshot_conflict,
                            record_path,
                            true,
                            checked.stamp,
                        );
                        (true, checked.was_in_validity_window)
                    }
                    VerifiedRecordCheck::Unverified => {
                        push_tracked_stamp(
                            &mut tracked_files,
                            &mut cacheable,
                            &mut snapshot_conflict,
                            record_path,
                            true,
                            checked.stamp,
                        );
                        (false, checked.was_in_validity_window)
                    }
                    VerifiedRecordCheck::ReadErrorUncacheable => {
                        cacheable = false;
                        (false, checked.was_in_validity_window)
                    }
                }
            }
            None => {
                let now_unix = now_clock();
                (
                    false,
                    (manifest.valid_from_unix..=manifest.valid_until_unix).contains(&now_unix),
                )
            }
        };
    Ok((
        DeploymentRuntimeIdentity {
            manifest_sha256: Some(manifest_sha256),
            manifest_verified,
            validator_id,
            service_artifacts,
            runtime_artifacts,
        },
        manifest.valid_from_unix,
        manifest.valid_until_unix,
        was_in_validity_window,
        tracked_files,
        cacheable,
        snapshot_conflict,
    ))
}

enum VerifiedRecordCheck {
    Verified,
    Unverified,
    ReadErrorUncacheable,
}

struct VerifiedRecordCheckResult {
    outcome: VerifiedRecordCheck,
    stamp: Option<DeploymentTrackedStamp>,
    was_in_validity_window: bool,
}

/// Verifies `deployment-manifest-verify`'s recorded bytes from a single open
/// file handle and binds the handle's stat identity to the parsed result.
/// Any read or parse failure reports unverified rather than an error, and
/// transient I/O errors (other than `NotFound`) or concurrent changes mark the
/// result uncacheable so a transient read failure never becomes a persistent
/// negative cache hit.
fn check_deployment_manifest_verified_record(
    record_file: &Path,
    manifest_sha256: &str,
    manifest: &DeploymentManifest,
    now_clock: &impl Fn() -> u64,
) -> VerifiedRecordCheckResult {
    use std::io::Read as _;

    let file = match std::fs::File::open(record_file) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let now_unix = now_clock();
            return VerifiedRecordCheckResult {
                outcome: VerifiedRecordCheck::Unverified,
                stamp: cfg!(unix).then_some(DeploymentTrackedStamp::Missing),
                was_in_validity_window: (manifest.valid_from_unix..=manifest.valid_until_unix)
                    .contains(&now_unix),
            };
        }
        Err(_) => {
            let now_unix = now_clock();
            return VerifiedRecordCheckResult {
                outcome: VerifiedRecordCheck::ReadErrorUncacheable,
                stamp: None,
                was_in_validity_window: (manifest.valid_from_unix..=manifest.valid_until_unix)
                    .contains(&now_unix),
            };
        }
    };
    #[cfg(unix)]
    let Ok(meta_before) = file.metadata() else {
        let now_unix = now_clock();
        return VerifiedRecordCheckResult {
            outcome: VerifiedRecordCheck::ReadErrorUncacheable,
            stamp: None,
            was_in_validity_window: (manifest.valid_from_unix..=manifest.valid_until_unix)
                .contains(&now_unix),
        };
    };
    let mut bytes = Vec::new();
    let mut reader = (&file).take(MAX_DEPLOYMENT_MANIFEST_VERIFIED_RECORD_BYTES + 1);
    if reader.read_to_end(&mut bytes).is_err() {
        let now_unix = now_clock();
        return VerifiedRecordCheckResult {
            outcome: VerifiedRecordCheck::ReadErrorUncacheable,
            stamp: None,
            was_in_validity_window: (manifest.valid_from_unix..=manifest.valid_until_unix)
                .contains(&now_unix),
        };
    }
    #[cfg(unix)]
    let stamp = match file
        .metadata()
        .ok()
        .and_then(|meta_after| verify_open_handle_stamp(record_file, &meta_before, &meta_after))
    {
        Some(stamp) => Some(DeploymentTrackedStamp::Present(stamp)),
        None => {
            let now_unix = now_clock();
            return VerifiedRecordCheckResult {
                outcome: VerifiedRecordCheck::ReadErrorUncacheable,
                stamp: None,
                was_in_validity_window: (manifest.valid_from_unix..=manifest.valid_until_unix)
                    .contains(&now_unix),
            };
        }
    };
    #[cfg(not(unix))]
    let stamp = None;

    let now_unix = now_clock();
    let in_window = (manifest.valid_from_unix..=manifest.valid_until_unix).contains(&now_unix);
    if bytes.len() as u64 > MAX_DEPLOYMENT_MANIFEST_VERIFIED_RECORD_BYTES {
        return VerifiedRecordCheckResult {
            outcome: VerifiedRecordCheck::Unverified,
            stamp,
            was_in_validity_window: in_window,
        };
    }
    let Ok(record) = serde_json::from_slice::<DeploymentManifestVerifiedRecord>(&bytes) else {
        return VerifiedRecordCheckResult {
            outcome: VerifiedRecordCheck::Unverified,
            stamp,
            was_in_validity_window: in_window,
        };
    };
    let matches = record.schema == DEPLOYMENT_MANIFEST_VERIFIED_RECORD_SCHEMA
        && record.manifest_sha256 == manifest_sha256
        && record.deployment_id == manifest.deployment_id
        && record.publisher == manifest.publisher
        && record.valid_from_unix == manifest.valid_from_unix
        && record.valid_until_unix == manifest.valid_until_unix
        && in_window;
    VerifiedRecordCheckResult {
        outcome: if matches {
            VerifiedRecordCheck::Verified
        } else {
            VerifiedRecordCheck::Unverified
        },
        stamp,
        was_in_validity_window: in_window,
    }
}

pub(super) fn current_replicated_state_root(
    store: &NodeStore,
    genesis: &Genesis,
) -> io::Result<String> {
    let governance = store.read_governance()?;
    let ledger = store.read_ledger()?;
    let shielded = store.read_shielded()?;
    let bridge = store.read_bridge()?;
    replicated_state_root_of_parts(store, genesis, &governance, &ledger, &shielded, &bridge)
}

/// The replicated state root of already-read state parts, so a caller can
/// prove the exact copies it serves belong to the committed chain tip.
pub(super) fn replicated_state_root_of_parts(
    store: &NodeStore,
    genesis: &Genesis,
    governance: &GovernanceState,
    ledger: &LedgerState,
    shielded: &ShieldedState,
    bridge: &BridgeState,
) -> io::Result<String> {
    let activation_height = effective_storage_commitment_activation_height(genesis, governance);
    let ordered_history_active = match (activation_height, store.read_chain_tip()) {
        (Some(activation_height), Ok(tip)) if tip.height >= activation_height => Some(tip),
        (_, Ok(_)) => None,
        (_, Err(error)) if error.kind() == io::ErrorKind::NotFound => None,
        (_, Err(error)) => return Err(error),
    };
    if let Some(tip) = ordered_history_active {
        let ordered_history = store.backend_ordered_history_commitment()?;
        if ordered_history.count != tip.ordered_batch_count {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "ordered-history commitment count does not match current chain tip",
            ));
        }
        replicated_state_root_v2(
            genesis,
            governance,
            ledger,
            &ordered_history,
            shielded,
            bridge,
        )
    } else {
        let ordered_batches = store.read_ordered_batches()?;
        replicated_state_root(
            genesis,
            governance,
            ledger,
            &ordered_batches,
            shielded,
            bridge,
        )
    }
}

// A store fault the next height read returns in tests.
#[cfg(test)]
std::thread_local! { pub(crate) static NEXT_HEIGHT_READ_FAULT: std::cell::Cell<Option<io::ErrorKind>> = const { std::cell::Cell::new(None) }; }

pub(super) fn next_block_height_from_chain_tip(
    store: &NodeStore,
    genesis: &Genesis,
) -> io::Result<u64> {
    #[cfg(test)]
    if let Some(kind) = NEXT_HEIGHT_READ_FAULT.with(std::cell::Cell::get) {
        return Err(io::Error::new(kind, "injected next height read fault"));
    }
    let chain_tip = read_chain_tip_or_reconstruct_for_genesis(store, genesis)?;
    chain_tip
        .height
        .checked_add(1)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "block height overflow"))
}

pub(super) fn asset_execution_compatibility_from_store<'g>(
    store: &NodeStore,
    governance: &'g GovernanceState,
) -> io::Result<AssetExecutionCompatibility<'g>> {
    let genesis = store.read_genesis()?;
    Ok(asset_execution_compatibility_for_genesis_and_governance(
        &genesis, governance,
    ))
}

pub fn block_proposer(options: BlockProposerOptions) -> io::Result<BlockProposerReport> {
    if options.block_height == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "--height must be positive",
        ));
    }
    let status_report = status(NodeOptions {
        data_dir: options.data_dir.clone(),
    })?;
    block_proposer_for_status(options, status_report)
}

/// `block_proposer` for a node status the caller has already read.
pub fn block_proposer_for_status(
    options: BlockProposerOptions,
    status_report: StatusReport,
) -> io::Result<BlockProposerReport> {
    if options.block_height == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "--height must be positive",
        ));
    }
    let store = NodeStore::new(options.data_dir);
    let governance = store.read_governance()?;
    let (validators, active_validator_count) = if !governance.validator_changes.is_empty() {
        let validators = active_validator_ids_for_block(store.data_dir(), options.block_height)?;
        let count = u32::try_from(validators.len()).map_err(invalid_data)?;
        (validators, count)
    } else if cfg!(feature = "new-devnet-accounts")
        && !governance.validator_registry_updates.is_empty()
        && store.read_genesis()?.root_account_hash.is_some()
    {
        let registry =
            read_validator_registry_file(&store.data_dir().join(VALIDATOR_REGISTRY_FILE))?;
        let validators =
            crate::block_clock::committee_at(&governance, &registry, options.block_height)?
                .validators;
        let count = u32::try_from(validators.len()).map_err(invalid_data)?;
        (validators, count)
    } else {
        (
            active_validator_ids(&governance)?,
            governance.active_validator_count,
        )
    };
    let proposer =
        leader_for_view(&validators, options.block_height, options.view).map_err(invalid_data)?;
    Ok(BlockProposerReport {
        schema: "postfiat-block-proposer-v1".to_string(),
        chain_id: status_report.chain_id,
        genesis_hash: status_report.genesis_hash,
        protocol_version: status_report.protocol_version,
        local_node_id: status_report.node_id.clone(),
        block_height: options.block_height,
        view: options.view,
        active_validator_count,
        local_is_proposer: status_report.node_id == proposer,
        proposer,
    })
}

pub fn metrics(options: NodeOptions) -> io::Result<NodeMetrics> {
    let data_dir = options.data_dir;
    let status_report = status(NodeOptions {
        data_dir: data_dir.clone(),
    })?;
    let store = NodeStore::new(data_dir);
    let governance = store.read_governance()?;
    let ledger = store.read_ledger()?;
    let ordered_batches = store.read_ordered_batches()?;
    let archive = store.read_batch_archive()?;
    let blocks = store.read_blocks()?;
    let receipts = store.read_receipts()?;
    let mempool = store.read_mempool()?;
    let shielded = store.read_shielded()?;
    let bridge = store.read_bridge()?;
    // A history prune deletes the receipts of the pruned blocks; their burns
    // are kept as the cumulative total in the history checkpoint. The JSON
    // store prune writes the checkpoint before it replaces the receipts, so
    // while its pending marker exists (prune running, or stopped until
    // `history-prune-recover`) count the pending checkpoint and leave out the
    // receipts it prunes, as the recovery does.
    let mut checkpoint = read_history_checkpoint_state_optional(&store)?;
    let mut pending_pruned_receipt_ids = HashSet::new();
    if let Some(pending) = read_history_prune_pending_optional(&store)? {
        pending_pruned_receipt_ids = pending.pruned_receipt_ids.into_iter().collect();
        checkpoint = Some(pending.checkpoint);
    }
    let pruned_fee_burn_total = match checkpoint {
        Some(checkpoint) => checkpoint.native_fee_burn_total.ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "history checkpoint is missing cumulative native fee burn",
            )
        })?,
        None => 0,
    };
    let burned_fee_total = receipts
        .iter()
        .filter(|receipt| !pending_pruned_receipt_ids.contains(&receipt.tx_id))
        .try_fold(pruned_fee_burn_total, |total, receipt| {
            total
                .checked_add(u128::from(receipt.fee_burned))
                .ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidData, "burned fee total overflow")
                })
        })?;
    let burned_fee_total = u64::try_from(burned_fee_total)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "burned fee total overflow"))?;
    let block_certificate_vote_count = blocks.blocks.iter().try_fold(0_u64, |total, block| {
        total
            .checked_add(block.header.certificate.votes.len() as u64)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "block certificate vote count overflow",
                )
            })
    })?;
    const RECENT_CERTIFICATE_WINDOW: usize = 128;
    let recent_start = blocks
        .blocks
        .len()
        .saturating_sub(RECENT_CERTIFICATE_WINDOW);
    let recent_blocks = &blocks.blocks[recent_start..];
    let recent_certificate_vote_count = recent_blocks.iter().try_fold(0_u64, |total, block| {
        total
            .checked_add(block.header.certificate.votes.len() as u64)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "recent certificate vote count overflow",
                )
            })
    })?;
    let local_recent_certificate_vote_count = recent_blocks
        .iter()
        .filter(|block| {
            let certificate = &block.header.certificate;
            match &certificate.votes {
                postfiat_types::CertificateVotes::Legacy { votes } => votes
                    .iter()
                    .any(|vote| vote.accept && vote.validator == status_report.node_id),
                votes => votes
                    .voters(&certificate.validators)
                    .any(|name| name == status_report.node_id),
            }
        })
        .count() as u64;
    let local_recent_certificate_participation_ppm = if recent_blocks.is_empty() {
        0
    } else {
        u64::try_from(
            u128::from(local_recent_certificate_vote_count) * 1_000_000_u128
                / recent_blocks.len() as u128,
        )
        .map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "certificate participation ratio overflow",
            )
        })?
    };
    let observed_unix_ms = u64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|error| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("system clock before Unix epoch: {error}"),
                )
            })?
            .as_millis(),
    )
    .map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "system clock milliseconds overflow",
        )
    })?;
    let filesystem_capacity = store.filesystem_capacity()?;
    let proof_metrics = read_local_proof_latency_metrics(&store)?;
    if filesystem_capacity.total_bytes == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "storage filesystem reports zero total capacity",
        ));
    }
    let filesystem_available_ppm = u64::try_from(
        u128::from(filesystem_capacity.available_bytes)
            .checked_mul(1_000_000)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "storage availability ratio overflow",
                )
            })?
            / u128::from(filesystem_capacity.total_bytes),
    )
    .map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "storage availability ratio overflow",
        )
    })?;

    Ok(NodeMetrics {
        schema: "postfiat-node-metrics-v1".to_string(),
        chain_id: status_report.chain_id,
        genesis_hash: status_report.genesis_hash,
        protocol_version: status_report.protocol_version,
        node_id: status_report.node_id.clone(),
        observed_unix_ms,
        consensus: ConsensusMetrics {
            active_validator_count: governance.active_validator_count,
            crypto_policy_version: governance.crypto_policy_version,
            bridge_witness_epoch: governance.bridge_witness_epoch,
            authority_mode: governance.authority_mode,
            amendment_count: governance.amendments.len() as u64,
            validator_registry_update_count: governance.validator_registry_updates.len() as u64,
            block_certificate_count: blocks.blocks.len() as u64,
            block_certificate_vote_count,
            recent_certificate_window_blocks: recent_blocks.len() as u64,
            recent_certificate_vote_count,
            local_recent_certificate_vote_count,
            local_recent_certificate_participation_ppm,
        },
        ordering: OrderingMetrics {
            block_height: status_report.block_height,
            block_tip_hash: status_report.block_tip_hash,
            ordered_batch_count: ordered_batches.len() as u64,
            archived_batch_count: archive.len() as u64,
        },
        execution: ExecutionMetrics {
            account_count: ledger.accounts.len() as u64,
            receipt_count: receipts.len() as u64,
            burned_fee_total,
            account_reserve: ACCOUNT_RESERVE,
            minimum_transfer_fee: MIN_TRANSFER_FEE,
            transfer_account_creation_fee: TRANSFER_ACCOUNT_CREATION_FEE,
            transfer_fee_byte_quantum: TRANSFER_FEE_BYTE_QUANTUM as u64,
            transfer_fee_per_quantum: TRANSFER_FEE_PER_QUANTUM,
            state_root: status_report.state_root,
        },
        assets: asset_metrics(&ledger, &shielded)?,
        mempool: MempoolMetrics {
            pending: mempool.len() as u64,
        },
        storage: StorageMetrics {
            replicated_state_file_count: SNAPSHOT_FILES.len() as u64,
            filesystem_total_bytes: filesystem_capacity.total_bytes,
            filesystem_available_bytes: filesystem_capacity.available_bytes,
            filesystem_available_ppm,
        },
        proofs: proof_metrics,
        shielded: ShieldedMetrics {
            note_count: shielded.notes.len() as u64,
            nullifier_count: shielded.nullifiers.len() as u64,
            turnstile_event_count: shielded.turnstile_events.len() as u64,
        },
        bridge: BridgeMetrics {
            domain_count: bridge.domains.len() as u64,
            transfer_count: bridge.transfers.len() as u64,
            replay_cache_count: bridge.replay_cache.len() as u64,
        },
    })
}

pub(super) fn quoted_account_scheme(
    genesis: &Genesis,
    sender: &postfiat_types::Account,
    root: bool,
) -> postfiat_crypto_provider::signature::SignatureScheme {
    if !root && genesis.root_account_hash.is_some() {
        if let Some(scheme) = sender
            .root_authority
            .as_ref()
            .and_then(|a| postfiat_types::root_accounts::everyday_scheme(&a.everyday_scheme))
        {
            return scheme;
        }
    }
    genesis.account_signature_scheme(root)
}

pub fn transfer_fee_quote(options: TransferFeeQuoteOptions) -> io::Result<TransferFeeQuoteReport> {
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let ledger = admission_base_ledger(&store)?;
    let mempool = admission_snapshot(&store)?;
    let ledger_sender = ledger.account(&options.from).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!("sender account `{}` not found", options.from),
        )
    })?;
    let sequence = match options.sequence {
        Some(sequence) if sequence > 0 => sequence,
        Some(_) => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "sequence must be nonzero",
            ));
        }
        None => mempool.next_sequence(&options.from, ledger_sender.sequence)?,
    };
    let sender_sequence = ledger_sender.sequence;
    let memos = payment_v2_quote_memos(&options)?;
    // Price the transfer on the ledger admission dry-runs it on: the committed
    // ledger plus the pending entries that run before it (plain transfers, and
    // for a memo payment the pending `payment_v2` entries as well).
    let block_height = next_block_height_from_chain_tip(&store, &genesis)?;
    let bridge_governance = store.read_governance()?;
    let asset_execution_compatibility =
        asset_execution_compatibility_from_store(&store, &bridge_governance)?;
    let stage = if memos.is_empty() {
        PendingStage::Transfers
    } else {
        PendingStage::PaymentV2
    };
    let execution = PendingExecution {
        genesis: &genesis,
        block_height,
        compatibility: asset_execution_compatibility,
        orchard_balances: &[],
    };
    let mut mempool_pending_for_sender = mempool.count(&options.from);
    let quote_ledger = mempool
        .checkpoint(&ledger, &execution, stage)
        .or_else(|stale| {
            if stale.code != "bad_sequence" {
                return Err(stale);
            }
            // A block can be visible before its payments leave the mempool.
            // Retry on a private copy, skipping only sequences already used
            // on the base ledger. Gaps and conflicts within the list still fail.
            let mut pending = (*mempool.state).clone();
            let mut keep = |from: &str, sequence: u64| {
                let used = ledger.account(from).is_some_and(|a| sequence <= a.sequence);
                if used && from == options.from {
                    mempool_pending_for_sender -= 1;
                }
                !used
            };
            pending
                .pending
                .retain(|e| keep(&e.transfer.unsigned.from, e.transfer.unsigned.sequence));
            pending
                .pending_payment_v2
                .retain(|e| keep(&e.payment.unsigned.from, e.payment.unsigned.sequence));
            if pending.len() == mempool.len() {
                return Err(stale);
            }
            pending_checkpoint(&ledger, &pending, &execution, stage)
        })
        .map_err(|stale| stale.into_error("mempool dry-run"))?;
    let sender = quote_ledger.account(&options.from).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!(
                "sender account `{}` not found after pending mempool dry-run",
                options.from
            ),
        )
    })?;
    let quote_transaction_kind = if memos.is_empty() {
        TRANSFER_TRANSACTION_KIND
    } else {
        PAYMENT_V2_TRANSACTION_KIND
    };
    let memo_count = u64::try_from(memos.len()).unwrap_or(u64::MAX);
    let memo_bytes = u64::try_from(
        memos
            .iter()
            .map(PaymentMemo::byte_len)
            .fold(0usize, usize::saturating_add),
    )
    .unwrap_or(u64::MAX);

    let v1 = asset_execution_compatibility.fee_schedule_v1_active(block_height);
    let everyday_intent = if v1 {
        genesis
            .root_account_hash
            .zip(sender.root_authority.as_ref())
            .map(
                |(chain_hash, authority)| postfiat_types::root_accounts::EverydayIntent {
                    chain_hash,
                    epoch: authority.epoch,
                },
            )
    } else {
        None
    };
    let mut fee = MIN_TRANSFER_FEE;
    let (quote_from, quote_to, base_transfer_fee, state_expansion_fee, minimum_fee, weight_bytes) = loop {
        let (quote_from, quote_to, base_transfer_fee, state_expansion_fee, weight_bytes) =
            if memos.is_empty() {
                let mut signed = quote_signed_transfer(
                    &genesis,
                    quoted_account_scheme(&genesis, sender, false),
                    options.from.clone(),
                    options.to.clone(),
                    options.amount,
                    fee,
                    sequence,
                )?;
                signed.unsigned.everyday_intent = everyday_intent;
                (
                    signed.unsigned.from.clone(),
                    signed.unsigned.to.clone(),
                    if v1 {
                        postfiat_execution::signed_fee_v1(
                            serde_json::to_vec(&signed),
                            postfiat_execution::fee_schedule_v1::TxFamily::TransparentTransfer,
                            &signed.algorithm_id,
                            false,
                            0,
                            transfer_state_expansion_fee(&quote_ledger, &signed) > 0,
                        )
                        .ok_or_else(|| invalid_data("fee_overflow"))?
                    } else {
                        minimum_transfer_fee(&signed)
                    },
                    transfer_state_expansion_fee(&quote_ledger, &signed),
                    if v1 {
                        serde_json::to_vec(&signed).map_err(invalid_data)?.len()
                    } else {
                        transfer_weight_bytes(&signed)
                    },
                )
            } else {
                let mut signed = quote_signed_payment_v2(
                    &genesis,
                    quoted_account_scheme(&genesis, sender, false),
                    options.from.clone(),
                    options.to.clone(),
                    options.amount,
                    fee,
                    sequence,
                    memos.clone(),
                )?;
                signed.unsigned.everyday_intent = everyday_intent;
                (
                    signed.unsigned.from.clone(),
                    signed.unsigned.to.clone(),
                    if v1 {
                        postfiat_execution::signed_fee_v1(
                            serde_json::to_vec(&signed),
                            postfiat_execution::fee_schedule_v1::TxFamily::TransparentTransfer,
                            &signed.algorithm_id,
                            false,
                            0,
                            payment_v2_state_expansion_fee(&quote_ledger, &signed) > 0,
                        )
                        .ok_or_else(|| invalid_data("fee_overflow"))?
                    } else {
                        minimum_payment_v2_fee(&signed)
                    },
                    payment_v2_state_expansion_fee(&quote_ledger, &signed),
                    if v1 {
                        serde_json::to_vec(&signed).map_err(invalid_data)?.len()
                    } else {
                        payment_v2_weight_bytes(&signed)
                    },
                )
            };
        let minimum_fee = base_transfer_fee.saturating_add(state_expansion_fee);
        if fee >= minimum_fee {
            break (
                quote_from,
                quote_to,
                base_transfer_fee,
                state_expansion_fee,
                minimum_fee,
                weight_bytes,
            );
        }
        fee = minimum_fee;
    };

    let recipient = quote_ledger.account(&options.to);
    let recipient_exists = recipient.is_some();
    let will_create_recipient_account = quote_from != quote_to && !recipient_exists;
    let total_debit = options.amount.checked_add(minimum_fee);
    let sender_balance_after_amount_and_fee =
        total_debit.and_then(|total| sender.balance.checked_sub(total));
    let recipient_balance_after_amount = if quote_from == quote_to {
        sender_balance_after_amount_and_fee
            .and_then(|balance_after_debit| balance_after_debit.checked_add(options.amount))
    } else {
        recipient
            .map(|account| account.balance)
            .unwrap_or_default()
            .checked_add(options.amount)
    };
    let sender_final_balance = if quote_from == quote_to {
        recipient_balance_after_amount
    } else {
        sender_balance_after_amount_and_fee
    };
    let sender_meets_reserve_after_transfer = sender_final_balance.is_some_and(|balance| {
        balance >= postfiat_execution::required_account_reserve(&options.from)
    });
    let recipient_meets_reserve_after_transfer = if quote_from == quote_to {
        sender_meets_reserve_after_transfer
    } else {
        recipient_balance_after_amount.is_some_and(|balance| {
            balance >= postfiat_execution::required_account_reserve(&options.to)
        })
    };
    let sequence_source = if options.sequence.is_some() {
        "explicit".to_string()
    } else {
        "ledger_mempool".to_string()
    };

    Ok(TransferFeeQuoteReport {
        quote_height: block_height,
        fee_schedule_v1_active: v1,
        effective_minimum_fee: minimum_fee,
        schema: "postfiat-transfer-fee-quote-v1".to_string(),
        transaction_kind: Some(quote_transaction_kind.to_string()),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        from: options.from,
        to: options.to,
        amount: options.amount,
        sequence,
        sequence_source,
        sender_balance: sender.balance,
        sender_sequence,
        mempool_pending_for_sender,
        recipient_exists,
        will_create_recipient_account,
        base_transfer_fee,
        state_expansion_fee,
        minimum_fee,
        account_reserve: ACCOUNT_RESERVE,
        transfer_account_creation_fee: TRANSFER_ACCOUNT_CREATION_FEE,
        transfer_fee_byte_quantum: TRANSFER_FEE_BYTE_QUANTUM as u64,
        transfer_fee_per_quantum: TRANSFER_FEE_PER_QUANTUM,
        transfer_weight_bytes: u64::try_from(weight_bytes).unwrap_or(u64::MAX),
        memo_count: Some(memo_count),
        memo_bytes: Some(memo_bytes),
        sender_balance_after_amount_and_fee,
        sender_meets_reserve_after_transfer,
        recipient_balance_after_amount,
        recipient_meets_reserve_after_transfer,
    })
}

pub(super) fn check_asset_json_size(data_dir: &Path, len: usize, label: &str) -> io::Result<()> {
    if len <= MAX_SIGNED_TRANSFER_JSON_BYTES {
        return Ok(());
    }
    let limit = if cfg!(feature = "new-devnet-accounts")
        && NodeStore::try_new_read_only(data_dir)
            .and_then(|store| store.read_genesis())
            .is_ok_and(|genesis| genesis.validator_profile.is_some())
    {
        postfiat_rpc_sdk::MAX_PROFILE_COMMITTEE_FRAME_BYTES
    } else {
        MAX_SIGNED_TRANSFER_JSON_BYTES
    };
    if len > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{label} JSON exceeds {limit} bytes"),
        ));
    }
    Ok(())
}

pub fn asset_fee_quote(options: AssetFeeQuoteOptions) -> io::Result<AssetFeeQuoteReport> {
    check_asset_json_size(
        &options.data_dir,
        options.operation_json.len(),
        "asset operation",
    )?;
    let operation: AssetTransactionOperation =
        serde_json::from_str(&options.operation_json).map_err(invalid_data)?;
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let scheme = genesis.account_signature_scheme(operation.is_root_control());
    operation
        .validate_for_signer(scheme.algorithm_id())
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    let ledger = admission_base_ledger(&store)?;
    let mempool = admission_snapshot(&store)?;
    let source_not_found = || {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!("source account `{}` not found", options.source),
        )
    };
    let is_export = matches!(
        operation,
        AssetTransactionOperation::ExternalLaneExportV1(_)
    );
    // Every other kind needs the source in the base ledger; an export's source
    // is read on the pending prefix below, which may create it.
    let base_sequence = if is_export {
        None
    } else {
        Some(
            ledger
                .account(&options.source)
                .ok_or_else(source_not_found)?
                .sequence,
        )
    };
    let block_height = next_block_height_from_chain_tip(&store, &genesis)?;
    let bridge_governance = store.read_governance()?;
    let asset_execution_compatibility =
        asset_execution_compatibility_from_store(&store, &bridge_governance)?;
    // An export, and every kind once `asset_gate_v1` is active, is quoted on
    // the ledger asset admission executes it on
    // through the asset checkpoint. The later families
    // (atomic swaps, FastLane, escrow, NFT, offers) run after it, so a line
    // one of them creates does not lower the quote. An export's source's
    // existence, balance and sequence are read there too: a pending release
    // or transfer may create the source. Before the gate every other kind
    // keeps the ledger after the executable mempool.
    let admission_view =
        is_export || asset_execution_compatibility.asset_gate_v1_active(block_height);
    let (quote_ledger, committed_for_source) = if operation.is_root_control() {
        if genesis.root_account_hash.is_none() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "root_profile_inactive",
            ));
        }
        let edits;
        let pending: &MempoolState = if operation.is_key_edit() {
            edits = {
                let mut snapshot = (*mempool.state).clone();
                snapshot
                    .pending_asset_transactions
                    .retain(|e| e.transaction.unsigned.operation.is_key_edit());
                snapshot
            };
            &edits
        } else {
            &mempool
        };
        let (overlay, active) = crate::mempool_proposals::protective_control_view(
            &genesis,
            &ledger,
            &pending.pending_asset_transactions,
            block_height,
            asset_execution_compatibility,
        );
        if operation.is_key_edit()
            && pending.pending_asset_transactions.iter().any(|entry| {
                entry.transaction.unsigned.source == options.source && active.contains(&entry.tx_id)
            })
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "account already has a pending root control",
            ));
        }
        (std::sync::Arc::new(overlay), 0)
    } else {
        let orchard_balances = if admission_view {
            store
                .read_shielded()?
                .orchard
                .map_or_else(Vec::new, |pool| pool.asset_orchard_balances)
        } else {
            crate::mempool_proposals::pending_asset_orchard_balances(&store, &mempool)?
        };
        let stage = if admission_view {
            PendingStage::Assets
        } else {
            PendingStage::Offers
        };
        quote_checkpoint(
            &ledger,
            &mempool,
            &PendingExecution {
                genesis: &genesis,
                block_height,
                compatibility: asset_execution_compatibility,
                orchard_balances: &orchard_balances,
            },
            stage,
            &options.source,
        )
        .map_err(|stale| {
            if admission_view {
                stale.into_error("asset fee quote")
            } else {
                stale.into_error_with_code("mempool dry-run")
            }
        })?
    };
    let sender = match quote_ledger.account(&options.source) {
        Some(sender) => sender,
        None if is_export => return Err(source_not_found()),
        None => {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!(
                    "source account `{}` not found after pending mempool dry-run",
                    options.source
                ),
            ))
        }
    };
    // The next sequence above every pending entry of the source, later
    // families included; execution's dry run below refuses a sequence a later
    // family holds (`bad_sequence`).
    let sequence = match options.sequence {
        Some(sequence) if sequence > 0 => sequence,
        Some(_) => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "sequence must be nonzero",
            ));
        }
        None if operation.is_root_control() => sender
            .root_authority
            .as_ref()
            .map_or(0, |a| a.root_sequence())
            .checked_add(1)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "root sequence overflow"))?,
        None => mempool.next_sequence(&options.source, base_sequence.unwrap_or(sender.sequence))?,
    };
    let mempool_pending_for_sender = mempool.count(&options.source) - committed_for_source;

    let v1 = asset_execution_compatibility.fee_schedule_v1_active(block_height);
    let prepaid = operation.has_prepaid_edit(sender);
    let mut fee = if v1 && prepaid { 0 } else { MIN_TRANSFER_FEE };
    let (base_asset_fee, state_expansion_fee, minimum_fee, weight_bytes) = loop {
        let signed = crate::storage_commit::quote_asset_for_scheme(
            &genesis,
            quoted_account_scheme(&genesis, sender, operation.is_root_control()),
            options.source.clone(),
            fee,
            sequence,
            operation.clone(),
        )?;
        if v1 && prepaid {
            break (
                0,
                0,
                0,
                serde_json::to_vec(&signed).map_err(invalid_data)?.len(),
            );
        }
        let base_asset_fee = minimum_asset_transaction_fee(&signed);
        let state_expansion_fee = asset_transaction_state_expansion_fee_with_compatibility(
            &quote_ledger,
            &signed,
            block_height,
            asset_execution_compatibility,
        );
        let minimum_fee =
            postfiat_execution::minimum_asset_transaction_fee_for_ledger_with_compatibility(
                &quote_ledger,
                &signed,
                block_height,
                asset_execution_compatibility,
            );
        if v1 && minimum_fee == u64::MAX {
            return Err(invalid_data("unsupported or overflowing fee family"));
        }
        let base_asset_fee = if v1 {
            minimum_fee - state_expansion_fee
        } else {
            base_asset_fee
        };
        if fee >= minimum_fee {
            break (
                base_asset_fee,
                state_expansion_fee,
                minimum_fee,
                if v1 {
                    serde_json::to_vec(&signed).map_err(invalid_data)?.len()
                } else {
                    asset_transaction_weight_bytes(&signed)
                },
            );
        }
        fee = minimum_fee;
    };

    let root_control = operation.is_root_control();
    let minimum_fee = if prepaid { 0 } else { minimum_fee };
    let spendable_fee = operation.spendable_fee(sender, minimum_fee);
    let sender_balance_after_fee = sender.balance.checked_sub(spendable_fee);
    let sender_meets_reserve_after_fee = (root_control && spendable_fee == 0)
        || sender_balance_after_fee.is_some_and(|balance| {
            balance >= postfiat_execution::required_account_reserve(&options.source)
        });
    let sequence_source = if options.sequence.is_some() {
        "explicit".to_string()
    } else {
        "ledger_mempool".to_string()
    };
    // An export's check, as admission orders it: the mempool limits, then
    // execution's export rules. `Some` exactly when the check ran, so
    // `export_checked` cannot be true without it.
    let export_check = match &operation {
        AssetTransactionOperation::ExternalLaneExportV1(export) => Some(
            mempool
                .limit_refusal(&options.source)
                .map(|(_, code, message)| AssetOperationRefusal {
                    code: code.to_string(),
                    message,
                })
                .or_else(|| {
                    postfiat_execution::dry_run_external_lane_export(
                        &genesis,
                        &quote_ledger,
                        export,
                        &options.source,
                        sequence,
                        minimum_fee,
                        block_height,
                        asset_execution_compatibility.without_bridge_bindings(),
                    )
                    .err()
                    .map(|(code, message)| AssetOperationRefusal {
                        code: code.to_string(),
                        message: export_above_released_message(&quote_ledger, export, code)
                            .unwrap_or(message),
                    })
                }),
        ),
        _ => None,
    };
    let export_checked = export_check.is_some();
    let export_refusal = export_check.flatten();

    Ok(AssetFeeQuoteReport {
        quote_height: block_height,
        fee_schedule_v1_active: v1,
        effective_minimum_fee: minimum_fee,
        schema: "postfiat-asset-fee-quote-v1".to_string(),
        transaction_kind: operation.transaction_kind().to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        source: options.source,
        sequence,
        sequence_source,
        sender_balance: sender.balance,
        sender_sequence: sender.sequence,
        mempool_pending_for_sender,
        base_asset_fee,
        state_expansion_fee,
        minimum_fee,
        account_reserve: ACCOUNT_RESERVE,
        transfer_fee_byte_quantum: TRANSFER_FEE_BYTE_QUANTUM as u64,
        transfer_fee_per_quantum: TRANSFER_FEE_PER_QUANTUM,
        asset_weight_bytes: u64::try_from(weight_bytes).unwrap_or(u64::MAX),
        sender_balance_after_fee,
        sender_meets_reserve_after_fee,
        operation,
        export_refusal,
        export_checked,
    })
}

/// For `external_lane_export_above_released`: the amount against released
/// and exported on the ledger asset admission executes the export on.
fn export_above_released_message(
    quote_ledger: &LedgerState,
    export: &postfiat_types::ExternalLaneExportOperationV1,
    code: &str,
) -> Option<String> {
    if code != postfiat_types::EXTERNAL_LANE_EXPORT_ABOVE_RELEASED || export.amount_atoms == 0 {
        return None;
    }
    let state = quote_ledger
        .external_lanes
        .iter()
        .find(|state| state.lane_id == export.lane_id)?;
    Some(format!(
        "{} atoms is above what external lane `{}` can take back after the pending transfers, payment_v2 entries and asset transactions (pending releases and exports included): released {} minus exported {} is {}",
        export.amount_atoms,
        export.lane_id,
        state.released_atoms,
        state.exported_atoms,
        state.released_atoms.saturating_sub(state.exported_atoms)
    ))
}

/// The ledger after the pending list up to `stage`, for a quote that runs the
/// list. A block can be visible before its entries leave the pending list, so
/// on a stale-entry failure this runs again on a private copy without the
/// entries the base ledger has already used, as `transfer_fee_quote` does
/// (#811): payments and `payment_v2` entries whose sender sequence is used,
/// and root controls whose root sequence is used (a committed root control is
/// refused as `bad_key_epoch`, or as `fee_too_low` once a prepaid key edit has
/// spent its free edit). A committed payment whose sender's key epoch has since
/// moved on is refused as `sender_mismatch` before its sequence is read. Real
/// gaps and conflicts still fail, and when nothing is dropped the first error is
/// returned unchanged. Also returns how many of the dropped entries `source`'s
/// pending count includes (the admission snapshot leaves key edits out of it).
fn quote_checkpoint(
    ledger: &LedgerState,
    mempool: &crate::admission_snapshot::AdmissionSnapshot,
    execution: &PendingExecution<'_>,
    stage: PendingStage,
    source: &str,
) -> Result<(std::sync::Arc<LedgerState>, u64), crate::mempool_pending_view::StalePending> {
    let stale = match mempool.checkpoint(ledger, execution, stage) {
        Ok(quote_ledger) => return Ok((quote_ledger, 0)),
        Err(stale) => stale,
    };
    if !matches!(
        stale.code.as_str(),
        "bad_sequence" | "bad_key_epoch" | "fee_too_low" | "sender_mismatch"
    ) {
        return Err(stale);
    }
    let sequence_used =
        |from: &str, sequence: u64| ledger.account(from).is_some_and(|a| sequence <= a.sequence);
    let mut dropped_for_source = 0;
    let mut keep = |from: &str, used: bool, counted: bool| {
        if used && counted && from == source {
            dropped_for_source += 1;
        }
        !used
    };
    let mut pending = (*mempool.state).clone();
    pending.pending.retain(|e| {
        let tx = &e.transfer.unsigned;
        keep(&tx.from, sequence_used(&tx.from, tx.sequence), true)
    });
    pending.pending_payment_v2.retain(|e| {
        let tx = &e.payment.unsigned;
        keep(&tx.from, sequence_used(&tx.from, tx.sequence), true)
    });
    pending.pending_asset_transactions.retain(|e| {
        let tx = &e.transaction.unsigned;
        let used = tx.uses_root_authority()
            && ledger
                .account(&tx.source)
                .and_then(|a| a.root_authority.as_ref())
                .is_some_and(|auth| tx.sequence <= auth.root_sequence());
        keep(&tx.source, used, !tx.operation.is_key_edit())
    });
    if pending.len() == mempool.len() {
        return Err(stale);
    }
    pending_checkpoint(ledger, &pending, execution, stage).map(|l| (l, dropped_for_source))
}

pub fn escrow_fee_quote(options: EscrowFeeQuoteOptions) -> io::Result<EscrowFeeQuoteReport> {
    if options.operation_json.len() > MAX_SIGNED_TRANSFER_JSON_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("escrow operation JSON exceeds {MAX_SIGNED_TRANSFER_JSON_BYTES} bytes"),
        ));
    }
    let operation: EscrowTransactionOperation =
        serde_json::from_str(&options.operation_json).map_err(invalid_data)?;
    operation
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;

    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let ledger = admission_base_ledger(&store)?;
    let mempool = admission_snapshot(&store)?;
    let ledger_sender = ledger.account(&options.source).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!("source account `{}` not found", options.source),
        )
    })?;
    let sequence = match options.sequence {
        Some(sequence) if sequence > 0 => sequence,
        Some(_) => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "sequence must be nonzero",
            ));
        }
        None => mempool.next_sequence(&options.source, ledger_sender.sequence)?,
    };
    let block_height = next_block_height_from_chain_tip(&store, &genesis)?;
    let bridge_governance = store.read_governance()?;
    let asset_execution_compatibility =
        asset_execution_compatibility_from_store(&store, &bridge_governance)?;
    let (quote_ledger, committed_for_source) = quote_checkpoint(
        &ledger,
        &mempool,
        &PendingExecution {
            genesis: &genesis,
            block_height,
            compatibility: asset_execution_compatibility,
            orchard_balances: &crate::mempool_proposals::pending_asset_orchard_balances(
                &store, &mempool,
            )?,
        },
        PendingStage::Offers,
        &options.source,
    )
    .map_err(|stale| stale.into_error_with_code("mempool dry-run"))?;
    let sender = quote_ledger.account(&options.source).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!(
                "source account `{}` not found after pending mempool dry-run",
                options.source
            ),
        )
    })?;
    let mempool_pending_for_sender = mempool.count(&options.source) - committed_for_source;

    let v1 = asset_execution_compatibility.fee_schedule_v1_active(block_height);
    let mut fee = MIN_TRANSFER_FEE;
    let (base_escrow_fee, state_expansion_fee, minimum_fee, weight_bytes) = loop {
        let signed = quote_signed_escrow_transaction(
            &genesis,
            options.source.clone(),
            fee,
            sequence,
            operation.clone(),
        )?;
        let base_escrow_fee = if v1 {
            postfiat_execution::signed_fee_v1(
                serde_json::to_vec(&signed),
                postfiat_execution::fee_schedule_v1::TxFamily::TransparentTransfer,
                &signed.algorithm_id,
                false,
                0,
                false,
            )
            .ok_or_else(|| invalid_data("fee_overflow"))?
        } else {
            minimum_escrow_transaction_fee(&signed)
        };
        let state_expansion_fee = escrow_transaction_state_expansion_fee(&quote_ledger, &signed);
        let minimum_fee = base_escrow_fee.saturating_add(state_expansion_fee);
        if fee >= minimum_fee {
            break (
                base_escrow_fee,
                state_expansion_fee,
                minimum_fee,
                if v1 {
                    serde_json::to_vec(&signed).map_err(invalid_data)?.len()
                } else {
                    escrow_transaction_weight_bytes(&signed)
                },
            );
        }
        fee = minimum_fee;
    };

    let sender_balance_after_fee = sender.balance.checked_sub(minimum_fee);
    // Execution takes the fee, then locks a native escrow amount from the
    // owner and checks the reserve after the lock.
    let native_locked_amount = match &operation {
        EscrowTransactionOperation::EscrowCreate(create)
            if create.asset_id == postfiat_execution::NATIVE_PFT_ESCROW_ASSET_ID =>
        {
            create.amount
        }
        _ => 0,
    };
    let sender_balance_after_amount_and_fee =
        sender_balance_after_fee.and_then(|balance| balance.checked_sub(native_locked_amount));
    let sender_meets_reserve_after_fee =
        sender_balance_after_amount_and_fee.is_some_and(|balance| {
            balance >= postfiat_execution::required_account_reserve(&options.source)
        });
    let sequence_source = if options.sequence.is_some() {
        "explicit".to_string()
    } else {
        "ledger_mempool".to_string()
    };

    Ok(EscrowFeeQuoteReport {
        quote_height: block_height,
        fee_schedule_v1_active: v1,
        effective_minimum_fee: minimum_fee,
        schema: "postfiat-escrow-fee-quote-v1".to_string(),
        transaction_kind: operation.transaction_kind().to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        source: options.source,
        sequence,
        sequence_source,
        sender_balance: sender.balance,
        sender_sequence: sender.sequence,
        mempool_pending_for_sender,
        base_escrow_fee,
        state_expansion_fee,
        minimum_fee,
        account_reserve: ACCOUNT_RESERVE,
        transfer_fee_byte_quantum: TRANSFER_FEE_BYTE_QUANTUM as u64,
        transfer_fee_per_quantum: TRANSFER_FEE_PER_QUANTUM,
        escrow_weight_bytes: u64::try_from(weight_bytes).unwrap_or(u64::MAX),
        sender_balance_after_fee,
        sender_balance_after_amount_and_fee,
        sender_meets_reserve_after_fee,
        operation,
    })
}

pub fn nft_fee_quote(options: NftFeeQuoteOptions) -> io::Result<NftFeeQuoteReport> {
    if options.operation_json.len() > MAX_SIGNED_TRANSFER_JSON_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("nft operation JSON exceeds {MAX_SIGNED_TRANSFER_JSON_BYTES} bytes"),
        ));
    }
    let operation: NftTransactionOperation =
        serde_json::from_str(&options.operation_json).map_err(invalid_data)?;
    operation
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;

    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let ledger = admission_base_ledger(&store)?;
    let mempool = admission_snapshot(&store)?;
    let ledger_sender = ledger.account(&options.source).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!("source account `{}` not found", options.source),
        )
    })?;
    let sequence = match options.sequence {
        Some(sequence) if sequence > 0 => sequence,
        Some(_) => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "sequence must be nonzero",
            ));
        }
        None => mempool.next_sequence(&options.source, ledger_sender.sequence)?,
    };
    let block_height = next_block_height_from_chain_tip(&store, &genesis)?;
    let bridge_governance = store.read_governance()?;
    let asset_execution_compatibility =
        asset_execution_compatibility_from_store(&store, &bridge_governance)?;
    let (quote_ledger, committed_for_source) = quote_checkpoint(
        &ledger,
        &mempool,
        &PendingExecution {
            genesis: &genesis,
            block_height,
            compatibility: asset_execution_compatibility,
            orchard_balances: &crate::mempool_proposals::pending_asset_orchard_balances(
                &store, &mempool,
            )?,
        },
        PendingStage::Offers,
        &options.source,
    )
    .map_err(|stale| stale.into_error_with_code("mempool dry-run"))?;
    let (operation, issuer_transfer_fee, issuer_transfer_fee_recipient) =
        normalize_nft_fee_quote_operation(&quote_ledger, operation)?;
    let sender = quote_ledger.account(&options.source).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!(
                "source account `{}` not found after pending mempool dry-run",
                options.source
            ),
        )
    })?;
    let mempool_pending_for_sender = mempool.count(&options.source) - committed_for_source;

    let v1 = asset_execution_compatibility.fee_schedule_v1_active(block_height);
    let mut fee = MIN_TRANSFER_FEE;
    let (base_nft_fee, state_expansion_fee, minimum_fee, weight_bytes) = loop {
        let signed = quote_signed_nft_transaction(
            &genesis,
            options.source.clone(),
            fee,
            sequence,
            operation.clone(),
        )?;
        let base_nft_fee = if v1 {
            postfiat_execution::signed_fee_v1(
                serde_json::to_vec(&signed),
                postfiat_execution::nft_fee_family_v1(&signed.unsigned.operation),
                &signed.algorithm_id,
                false,
                0,
                false,
            )
            .ok_or_else(|| invalid_data("fee_overflow"))?
        } else {
            minimum_nft_transaction_fee(&signed)
        };
        let state_expansion_fee = nft_transaction_state_expansion_fee(&quote_ledger, &signed);
        let minimum_fee = base_nft_fee.saturating_add(state_expansion_fee);
        if fee >= minimum_fee {
            break (
                base_nft_fee,
                state_expansion_fee,
                minimum_fee,
                if v1 {
                    serde_json::to_vec(&signed).map_err(invalid_data)?.len()
                } else {
                    nft_transaction_weight_bytes(&signed)
                },
            );
        }
        fee = minimum_fee;
    };

    let sender_balance_after_fee = sender.balance.checked_sub(minimum_fee);
    let sender_meets_reserve_after_fee = sender_balance_after_fee.is_some_and(|balance| {
        balance >= postfiat_execution::required_account_reserve(&options.source)
    });
    let sender_balance_after_fee_and_issuer_transfer_fee =
        sender_balance_after_fee.and_then(|balance| balance.checked_sub(issuer_transfer_fee));
    let sender_meets_reserve_after_fee_and_issuer_transfer_fee =
        sender_balance_after_fee_and_issuer_transfer_fee.is_some_and(|balance| {
            balance >= postfiat_execution::required_account_reserve(&options.source)
        });
    let sequence_source = if options.sequence.is_some() {
        "explicit".to_string()
    } else {
        "ledger_mempool".to_string()
    };

    Ok(NftFeeQuoteReport {
        quote_height: block_height,
        fee_schedule_v1_active: v1,
        effective_minimum_fee: minimum_fee,
        schema: "postfiat-nft-fee-quote-v1".to_string(),
        transaction_kind: operation.transaction_kind().to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        source: options.source,
        sequence,
        sequence_source,
        sender_balance: sender.balance,
        sender_sequence: sender.sequence,
        mempool_pending_for_sender,
        base_nft_fee,
        state_expansion_fee,
        minimum_fee,
        account_reserve: ACCOUNT_RESERVE,
        transfer_fee_byte_quantum: TRANSFER_FEE_BYTE_QUANTUM as u64,
        transfer_fee_per_quantum: TRANSFER_FEE_PER_QUANTUM,
        nft_weight_bytes: u64::try_from(weight_bytes).unwrap_or(u64::MAX),
        sender_balance_after_fee,
        sender_meets_reserve_after_fee,
        issuer_transfer_fee,
        issuer_transfer_fee_recipient,
        sender_balance_after_fee_and_issuer_transfer_fee,
        sender_meets_reserve_after_fee_and_issuer_transfer_fee,
        operation,
    })
}

pub(super) fn normalize_nft_fee_quote_operation(
    ledger: &LedgerState,
    operation: NftTransactionOperation,
) -> io::Result<(NftTransactionOperation, u64, Option<String>)> {
    match operation {
        NftTransactionOperation::NftTransfer(mut transfer) => {
            let (issuer, issuer_transfer_fee) = nft_transfer_issuer_fee_terms(ledger, &transfer)
                .map_err(|(code, message)| {
                    io::Error::new(io::ErrorKind::InvalidInput, format!("{code}: {message}"))
                })?;
            transfer.issuer_transfer_fee = issuer_transfer_fee;
            transfer.issuer = if issuer_transfer_fee == 0 {
                String::new()
            } else {
                issuer.clone()
            };
            let recipient = (issuer_transfer_fee != 0).then_some(issuer);
            Ok((
                NftTransactionOperation::NftTransfer(transfer),
                issuer_transfer_fee,
                recipient,
            ))
        }
        operation => Ok((operation, 0, None)),
    }
}

pub fn offer_fee_quote(options: OfferFeeQuoteOptions) -> io::Result<OfferFeeQuoteReport> {
    if options.operation_json.len() > MAX_SIGNED_TRANSFER_JSON_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("offer operation JSON exceeds {MAX_SIGNED_TRANSFER_JSON_BYTES} bytes"),
        ));
    }
    let operation: OfferTransactionOperation =
        serde_json::from_str(&options.operation_json).map_err(invalid_data)?;
    operation
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;

    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let ledger = admission_base_ledger(&store)?;
    let mempool = admission_snapshot(&store)?;
    let ledger_sender = ledger.account(&options.source).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!("source account `{}` not found", options.source),
        )
    })?;
    let sequence = match options.sequence {
        Some(sequence) if sequence > 0 => sequence,
        Some(_) => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "sequence must be nonzero",
            ));
        }
        None => mempool.next_sequence(&options.source, ledger_sender.sequence)?,
    };
    let block_height = next_block_height_from_chain_tip(&store, &genesis)?;
    let bridge_governance = store.read_governance()?;
    let asset_execution_compatibility =
        asset_execution_compatibility_from_store(&store, &bridge_governance)?;
    asset_execution_compatibility
        .validate_offer_grid(&operation, block_height)
        .map_err(|(code, message)| {
            io::Error::new(io::ErrorKind::InvalidInput, format!("{code}: {message}"))
        })?;
    let (quote_ledger, committed_for_source) = quote_checkpoint(
        &ledger,
        &mempool,
        &PendingExecution {
            genesis: &genesis,
            block_height,
            compatibility: asset_execution_compatibility,
            orchard_balances: &crate::mempool_proposals::pending_asset_orchard_balances(
                &store, &mempool,
            )?,
        },
        PendingStage::Offers,
        &options.source,
    )
    .map_err(|stale| stale.into_error_with_code("mempool dry-run"))?;
    let sender = quote_ledger.account(&options.source).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!(
                "source account `{}` not found after pending mempool dry-run",
                options.source
            ),
        )
    })?;
    let mempool_pending_for_sender = mempool.count(&options.source) - committed_for_source;

    let v1 = asset_execution_compatibility.fee_schedule_v1_active(block_height);
    let mut fee = MIN_TRANSFER_FEE;
    let (
        base_offer_fee,
        match_fee,
        state_expansion_fee,
        estimated_cross_count,
        will_create_residual_offer,
        minimum_fee,
        weight_bytes,
    ) = loop {
        let signed = quote_signed_offer_transaction(
            &genesis,
            options.source.clone(),
            fee,
            sequence,
            operation.clone(),
        )?;
        let base_offer_fee = minimum_offer_transaction_fee(&signed);
        let postfiat_execution::OfferFeeEstimate {
            match_fee,
            state_expansion_fee,
            estimated_cross_count,
            will_create_residual_offer,
            minimum_fee,
        } = postfiat_execution::offer_fee_estimate_with_compatibility(
            &genesis,
            &quote_ledger,
            &signed,
            block_height,
            asset_execution_compatibility,
        );
        if fee >= minimum_fee {
            break (
                if v1 {
                    minimum_fee - state_expansion_fee
                } else {
                    base_offer_fee
                },
                if v1 { 0 } else { match_fee },
                state_expansion_fee,
                estimated_cross_count,
                will_create_residual_offer,
                minimum_fee,
                if v1 {
                    serde_json::to_vec(&signed).map_err(invalid_data)?.len()
                } else {
                    offer_transaction_weight_bytes(&signed)
                },
            );
        }
        fee = minimum_fee;
    };

    let sender_balance_after_fee = sender.balance.checked_sub(minimum_fee);
    let offer_object_reserve = if will_create_residual_offer {
        OFFER_OBJECT_RESERVE
    } else {
        0
    };
    let sender_balance_after_fee_and_reserve =
        sender_balance_after_fee.and_then(|balance| balance.checked_sub(offer_object_reserve));
    // Execution takes the fee, locks a native sell side and checks the
    // reserve, then takes the offer object reserve and checks it again.
    let native_locked_amount = match &operation {
        OfferTransactionOperation::OfferCreate(create)
            if create.taker_gets_asset_id == postfiat_execution::NATIVE_PFT_ESCROW_ASSET_ID =>
        {
            create.taker_gets_amount
        }
        _ => 0,
    };
    let sender_balance_after_amount_fee_and_reserve = sender_balance_after_fee
        .and_then(|balance| balance.checked_sub(native_locked_amount))
        .and_then(|balance| balance.checked_sub(offer_object_reserve));
    let sender_meets_reserve_after_fee = sender_balance_after_fee.is_some_and(|balance| {
        balance >= postfiat_execution::required_account_reserve(&options.source)
    });
    let sender_meets_reserve_after_fee_and_reserve = sender_balance_after_amount_fee_and_reserve
        .is_some_and(|balance| {
            balance >= postfiat_execution::required_account_reserve(&options.source)
        });
    let sequence_source = if options.sequence.is_some() {
        "explicit".to_string()
    } else {
        "ledger_mempool".to_string()
    };

    Ok(OfferFeeQuoteReport {
        quote_height: block_height,
        fee_schedule_v1_active: v1,
        effective_minimum_fee: minimum_fee,
        schema: "postfiat-offer-fee-quote-v1".to_string(),
        transaction_kind: operation.transaction_kind().to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        source: options.source,
        sequence,
        sequence_source,
        sender_balance: sender.balance,
        sender_sequence: sender.sequence,
        mempool_pending_for_sender,
        base_offer_fee,
        match_fee,
        state_expansion_fee,
        estimated_cross_count: estimated_cross_count as u64,
        max_dex_crosses_per_transaction: postfiat_types::MAX_DEX_CROSSES_PER_TRANSACTION as u64,
        will_create_residual_offer,
        offer_object_reserve,
        minimum_fee,
        account_reserve: ACCOUNT_RESERVE,
        transfer_fee_byte_quantum: TRANSFER_FEE_BYTE_QUANTUM as u64,
        transfer_fee_per_quantum: TRANSFER_FEE_PER_QUANTUM,
        offer_weight_bytes: u64::try_from(weight_bytes).unwrap_or(u64::MAX),
        sender_balance_after_fee,
        sender_balance_after_fee_and_reserve,
        sender_balance_after_amount_fee_and_reserve,
        sender_meets_reserve_after_fee,
        sender_meets_reserve_after_fee_and_reserve,
        operation,
    })
}

pub fn atomic_settlement_template(
    options: AtomicSettlementTemplateOptions,
) -> io::Result<AtomicSettlementTemplateReport> {
    let data_dir = options.data_dir.clone();
    let left_operation =
        EscrowTransactionOperation::EscrowCreate(postfiat_types::EscrowCreateOperation {
            owner: options.left_owner.clone(),
            recipient: options.left_recipient.clone(),
            asset_id: options.left_asset_id.clone(),
            amount: options.left_amount,
            condition: options.condition.clone(),
            finish_after: options.finish_after,
            cancel_after: options.cancel_after,
        });
    let right_operation =
        EscrowTransactionOperation::EscrowCreate(postfiat_types::EscrowCreateOperation {
            owner: options.right_owner.clone(),
            recipient: options.right_recipient.clone(),
            asset_id: options.right_asset_id.clone(),
            amount: options.right_amount,
            condition: options.condition.clone(),
            finish_after: options.finish_after,
            cancel_after: options.cancel_after,
        });

    let left_quote = escrow_fee_quote(EscrowFeeQuoteOptions {
        data_dir: data_dir.clone(),
        source: options.left_owner.clone(),
        operation_json: serde_json::to_string(&left_operation).map_err(invalid_data)?,
        sequence: options.left_sequence,
    })?;
    let right_quote = escrow_fee_quote(EscrowFeeQuoteOptions {
        data_dir: data_dir.clone(),
        source: options.right_owner.clone(),
        operation_json: serde_json::to_string(&right_operation).map_err(invalid_data)?,
        sequence: options.right_sequence,
    })?;

    if left_quote.chain_id != right_quote.chain_id
        || left_quote.genesis_hash != right_quote.genesis_hash
        || left_quote.protocol_version != right_quote.protocol_version
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "atomic settlement quotes resolved different chain domains",
        ));
    }

    let template = AtomicSettlementTemplate {
        left: AtomicSettlementTemplateLeg {
            owner: options.left_owner,
            recipient: options.left_recipient,
            asset_id: options.left_asset_id,
            amount: options.left_amount,
            owner_sequence: left_quote.sequence,
        },
        right: AtomicSettlementTemplateLeg {
            owner: options.right_owner,
            recipient: options.right_recipient,
            asset_id: options.right_asset_id,
            amount: options.right_amount,
            owner_sequence: right_quote.sequence,
        },
        condition: options.condition,
        finish_after: options.finish_after,
        cancel_after: options.cancel_after,
    };
    template
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;

    let store = NodeStore::new(&data_dir);
    let ledger = store.read_ledger()?;
    validate_atomic_settlement_assets_exist(&ledger, &template)?;

    let settlement_id =
        postfiat_types::atomic_settlement_template_id(&left_quote.chain_id, &template)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let condition_hash = postfiat_types::escrow_condition_hash(&template.condition)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let left_escrow_id = postfiat_types::escrow_id(
        &left_quote.chain_id,
        &template.left.owner,
        template.left.owner_sequence,
    )
    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let right_escrow_id = postfiat_types::escrow_id(
        &left_quote.chain_id,
        &template.right.owner,
        template.right.owner_sequence,
    )
    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;

    Ok(AtomicSettlementTemplateReport {
        schema: "postfiat-atomic-settlement-template-v1".to_string(),
        chain_id: left_quote.chain_id.clone(),
        genesis_hash: left_quote.genesis_hash.clone(),
        protocol_version: left_quote.protocol_version,
        settlement_id,
        condition_hash,
        condition: template.condition.clone(),
        finish_after: template.finish_after,
        cancel_after: template.cancel_after,
        left: atomic_settlement_template_leg_report(left_quote, &template.left, left_escrow_id),
        right: atomic_settlement_template_leg_report(right_quote, &template.right, right_escrow_id),
    })
}

pub fn asset_info(options: AssetInfoOptions) -> io::Result<AssetInfoReport> {
    validate_issued_asset_query_id("asset_id", &options.asset_id)?;
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let ledger = store.read_ledger()?;
    let asset = ledger
        .asset_definition(&options.asset_id)
        .map(|asset| issued_asset_report(&ledger, asset))
        .transpose()?;
    Ok(AssetInfoReport {
        schema: "postfiat-asset-info-v1".to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        asset_id: options.asset_id,
        found: asset.is_some(),
        asset,
    })
}

pub fn nav_reserve_proof_status(
    options: NavReserveProofStatusOptions,
) -> io::Result<NavReserveProofStatusReport> {
    validate_issued_asset_query_id("asset_id", &options.asset_id)?;
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let ledger = store.read_ledger()?;
    let current_height = read_chain_tip_or_reconstruct_for_genesis(&store, &genesis)?.height;
    let nav_asset = ledger.nav_asset(&options.asset_id);
    let active_profile = nav_asset
        .and_then(|asset| ledger.nav_proof_profile(&asset.proof_profile))
        .cloned();
    let mut packets = ledger
        .nav_reserve_packets
        .iter()
        .filter(|packet| packet.asset_id == options.asset_id)
        .collect::<Vec<_>>();
    packets.sort_by(|left, right| {
        right
            .epoch
            .cmp(&left.epoch)
            .then(right.submitted_at_height.cmp(&left.submitted_at_height))
            .then(right.packet_id.cmp(&left.packet_id))
    });
    packets.truncate(16);
    let packets = packets
        .into_iter()
        .map(|packet| NavReservePacketProofStatus {
            packet_id: packet.packet_id.clone(),
            epoch: packet.epoch,
            state: packet.state.clone(),
            reserve_packet_hash: packet.reserve_packet_hash.clone(),
            nav_per_unit: packet.nav_per_unit,
            circulating_supply: packet.circulating_supply,
            verified_net_assets: packet.verified_net_assets,
            submitted_at_height: packet.submitted_at_height,
            public_values_schema: packet.public_values_schema.clone(),
            source_manifest_hash: packet.source_manifest_hash.clone(),
            valuation_unit_id: packet.valuation_unit_id.clone(),
            observation_not_before: packet.observation_not_before,
            observation_not_after: packet.observation_not_after,
            proof_verified_net_assets: packet.proof_verified_net_assets,
            consensus_overlay_value: packet.consensus_overlay_value,
            gross_assets: packet.gross_assets,
            total_liabilities: packet.total_liabilities,
            cryptographically_verified_value: packet.cryptographically_verified_value,
            attested_value: packet.attested_value,
            controlled_value: packet.controlled_value,
            source_count: packet.source_count,
            quantity_trust_counts: packet.quantity_trust_counts,
            valuation_trust_counts: packet.valuation_trust_counts,
            quantity_trust_root: packet.quantity_trust_root.clone(),
            valuation_trust_root: packet.valuation_trust_root.clone(),
            source_disclosure_root: packet.source_disclosure_root.clone(),
        })
        .collect();
    Ok(NavReserveProofStatusReport {
        schema: "postfiat.nav_reserve_proof_status.v1".to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        current_height,
        asset_id: options.asset_id,
        found: nav_asset.is_some(),
        active_profile,
        packets,
    })
}

fn fx_fix_status(
    state: &FxFixStateV1,
    active_reservation_count: u32,
    remaining_base_atoms: u64,
    remaining_quote_atoms: u64,
    current_height: u64,
) -> &'static str {
    if state.paused {
        "paused"
    } else if current_height < state.packet.valid_from_height {
        "pending"
    } else if current_height > state.packet.expires_at_height {
        "expired"
    } else if state.fill_count >= state.packet.max_fills {
        "filled"
    } else if state.packet.fee_bps != 0 {
        "unsupported_fee"
    } else if remaining_base_atoms < state.packet.minimum_base_atoms
        || remaining_quote_atoms == 0
        || state
            .fill_count
            .checked_add(active_reservation_count)
            .is_none_or(|committed| committed >= state.packet.max_fills)
    {
        "fully_reserved"
    } else {
        "active"
    }
}

fn fx_fix_asset_report(asset: &AssetDefinition) -> io::Result<FxFixAssetReport> {
    let tag = AssetTag::derive(&asset.asset_id).map_err(invalid_data)?;
    Ok(FxFixAssetReport {
        asset_id: asset.asset_id.clone(),
        issuer: asset.issuer.clone(),
        code: asset.code.clone(),
        precision: asset.precision,
        display_name: asset.display_name.clone(),
        asset_tag_lo: format!("{:032x}", tag.lo),
        asset_tag_hi: format!("{:032x}", tag.hi),
    })
}

fn fx_fix_pricing_claim(state: &FxFixStateV1) -> io::Result<AssetOrchardPricingClaim> {
    let base_tag = AssetTag::derive(&state.packet.base_asset_id).map_err(invalid_data)?;
    let quote_tag = AssetTag::derive(&state.packet.quote_asset_id).map_err(invalid_data)?;
    let claim = AssetOrchardPricingClaim {
        nav_epoch: state.packet.epoch,
        reserve_packet_hash: state.packet.packet_hash.clone(),
        ratio_numerator: state.packet.ratio_numerator,
        ratio_denominator: state.packet.ratio_denominator,
        mode: "negotiated".to_string(),
        band_bps: state.packet.band_bps,
        base_asset_tag_lo: base_tag.lo,
        base_asset_tag_hi: base_tag.hi,
        quote_asset_tag_lo: quote_tag.lo,
        quote_asset_tag_hi: quote_tag.hi,
    };
    claim.validate().map_err(invalid_data)?;
    Ok(claim)
}

fn fx_fix_report_row(
    ledger: &LedgerState,
    state: &FxFixStateV1,
    current_height: u64,
) -> io::Result<FxFixReportRow> {
    state
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let base_asset = ledger
        .asset_definition(&state.packet.base_asset_id)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "fx fix base asset is missing from the issued asset registry",
            )
        })?;
    let quote_asset = ledger
        .asset_definition(&state.packet.quote_asset_id)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "fx fix quote asset is missing from the issued asset registry",
            )
        })?;
    let active_reservation_count = u32::try_from(
        ledger
            .fx_fix_reservations
            .iter()
            .filter(|reservation| {
                reservation.fix_packet_hash == state.packet.packet_hash
                    && reservation.active_at(current_height)
            })
            .count(),
    )
    .map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "fx fix reservation count overflow",
        )
    })?;
    let (committed_base_atoms_u128, committed_quote_atoms_u128) = ledger
        .fx_fix_reservations
        .iter()
        .filter(|reservation| {
            reservation.fix_packet_hash == state.packet.packet_hash
                && (reservation.active_at(current_height)
                    || reservation.state == postfiat_types::FX_FIX_RESERVATION_STATE_FILLED)
        })
        .try_fold((0u128, 0u128), |(base, quote), reservation| {
            Some((
                base.checked_add(u128::from(reservation.base_atoms))?,
                quote.checked_add(u128::from(reservation.quote_atoms))?,
            ))
        })
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "fx fix atom commitment overflow",
            )
        })?;
    let committed_base_atoms = u64::try_from(committed_base_atoms_u128).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "committed base atoms exceed u64",
        )
    })?;
    let committed_quote_atoms = u64::try_from(committed_quote_atoms_u128).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "committed quote atoms exceed u64",
        )
    })?;
    let remaining_base_atoms = state
        .packet
        .capacity_base_atoms
        .checked_sub(committed_base_atoms)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "committed base atoms exceed fix capacity",
            )
        })?;
    let remaining_quote_atoms = state
        .packet
        .capacity_quote_atoms
        .checked_sub(committed_quote_atoms)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "committed quote atoms exceed fix capacity",
            )
        })?;
    let committed_fill_slots = state
        .fill_count
        .checked_add(active_reservation_count)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "fx fix fill count overflow"))?;
    Ok(FxFixReportRow {
        status: fx_fix_status(
            state,
            active_reservation_count,
            remaining_base_atoms,
            remaining_quote_atoms,
            current_height,
        )
        .to_string(),
        state: state.clone(),
        base_asset: fx_fix_asset_report(base_asset)?,
        quote_asset: fx_fix_asset_report(quote_asset)?,
        pricing_claim: fx_fix_pricing_claim(state)?,
        remaining_fill_slots: state.packet.max_fills.saturating_sub(committed_fill_slots),
        active_reservation_count,
        committed_base_atoms,
        committed_quote_atoms,
        remaining_base_atoms,
        remaining_quote_atoms,
    })
}

pub fn fx_fix_list(options: FxFixListOptions) -> io::Result<FxFixListReport> {
    if let Some(asset_id) = options.base_asset_id.as_deref() {
        validate_issued_asset_query_id("base_asset_id", asset_id)?;
    }
    if let Some(asset_id) = options.quote_asset_id.as_deref() {
        validate_issued_asset_query_id("quote_asset_id", asset_id)?;
    }
    let limit = bounded_read_query_limit(options.limit, "fx_fix_list")?;
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let ledger = store.read_ledger()?;
    let current_height = read_chain_tip_or_reconstruct_for_genesis(&store, &genesis)?.height;
    let mut states = ledger
        .fx_fix_states
        .iter()
        .filter(|state| {
            options
                .base_asset_id
                .as_ref()
                .is_none_or(|asset_id| state.packet.base_asset_id == *asset_id)
                && options
                    .quote_asset_id
                    .as_ref()
                    .is_none_or(|asset_id| state.packet.quote_asset_id == *asset_id)
        })
        .collect::<Vec<_>>();
    states.sort_by(|left, right| {
        left.packet
            .base_asset_id
            .cmp(&right.packet.base_asset_id)
            .then_with(|| left.packet.quote_asset_id.cmp(&right.packet.quote_asset_id))
            .then_with(|| left.packet.operator.cmp(&right.packet.operator))
            .then_with(|| right.packet.epoch.cmp(&left.packet.epoch))
            .then_with(|| left.packet.packet_hash.cmp(&right.packet.packet_hash))
    });
    let mut fixes = states
        .into_iter()
        .map(|state| fx_fix_report_row(&ledger, state, current_height))
        .collect::<io::Result<Vec<_>>>()?;
    if options.active_only {
        fixes.retain(|fix| fix.status == "active");
    }
    let truncated = truncate_reports(&mut fixes, limit);
    Ok(FxFixListReport {
        schema: "postfiat-fx-fix-list-v1".to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        current_height,
        base_asset_id: options.base_asset_id,
        quote_asset_id: options.quote_asset_id,
        active_only: options.active_only,
        limit: limit as u64,
        truncated,
        fix_count: fixes.len() as u64,
        fixes,
    })
}

pub fn external_lane_info(options: ExternalLaneInfoOptions) -> io::Result<ExternalLaneInfoReport> {
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let ledger = store.read_ledger()?;
    let governance = store.read_governance()?;
    let current_height = read_chain_tip_or_reconstruct_for_genesis(&store, &genesis)?.height;
    let invalid = |error: String| io::Error::new(io::ErrorKind::InvalidData, error);
    let limit = options
        .release_limit
        .unwrap_or(EXTERNAL_LANE_RELEASE_PAGE_SIZE);
    if !(1..=EXTERNAL_LANE_RELEASE_PAGE_SIZE).contains(&limit) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("external lane release limit must be between 1 and {EXTERNAL_LANE_RELEASE_PAGE_SIZE}"),
        ));
    }
    let export_limit = options
        .export_limit
        .unwrap_or(EXTERNAL_LANE_RELEASE_PAGE_SIZE);
    if !(1..=EXTERNAL_LANE_RELEASE_PAGE_SIZE).contains(&export_limit) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("external lane export limit must be between 1 and {EXTERNAL_LANE_RELEASE_PAGE_SIZE}"),
        ));
    }
    let mut lanes = Vec::new();
    for config in genesis.external_lanes() {
        if options.lane_id.as_ref().is_some_and(|id| id != &config.id) {
            continue;
        }
        let mut state = ledger
            .external_lanes
            .iter()
            .find(|state| state.lane_id == config.id)
            .cloned()
            .ok_or_else(|| {
                invalid(format!(
                    "ledger has no record for external lane `{}`",
                    config.id
                ))
            })?;
        let remainder_atoms = state.remainder_atoms().map_err(invalid)?;
        let next_height = current_height.saturating_add(1);
        let release_cap = config.release_cap_schedule_at(
            &governance.external_lane_release_cap_amendments(&config.id),
            next_height,
        );
        let window_cap_atoms = config.window_cap_atoms_for_bps(release_cap.active_cap_bps);
        let committee_schedule = config.committee_schedule_at(
            &governance.external_lane_committee_amendments(&config.id),
            next_height,
        );
        let selector = config
            .committee_rule(&governance.external_lane_committee_amendments(&config.id))
            .after;
        let committee_root = match (&committee_schedule.active, selector) {
            (None, _) => config.policy.committee_root.clone(),
            (Some(_), selector) => ledger
                .fastswap_committees
                .iter()
                .find(|committee| selector.matches(config, committee))
                .map(|committee| format!("0x{}", bytes_to_hex(&committee.domain.committee_root.0)))
                .ok_or_else(|| {
                    invalid(format!(
                        "external lane `{}` names committee epoch {} that no registered committee matches",
                        config.id, committee_schedule.committee_epoch
                    ))
                })?,
        };
        let committee = ExternalLaneCommitteeInfo {
            committee_epoch: committee_schedule.committee_epoch,
            committee_root,
            active: committee_schedule.active,
        };
        let next_window_index = config.window_index_at(next_height);
        let next_window_released = if next_window_index == state.window_index {
            state.window_released_atoms
        } else {
            0
        };
        // Sequences count every release; the stored records follow the
        // pruned ones, so a cursor at or below the pruned count is empty.
        let pruned = state.pruned_release_count;
        let release_count = state.release_count().ok_or_else(|| {
            invalid(format!(
                "external lane `{}` release count overflows u64",
                state.lane_id
            ))
        })?;
        let records = std::mem::take(&mut state.releases);
        let end = options.release_cursor.map_or(records.len(), |cursor| {
            usize::try_from(cursor.saturating_sub(pruned))
                .unwrap_or(usize::MAX)
                .min(records.len())
        });
        let start = end.saturating_sub(limit);
        let releases = records[start..end]
            .iter()
            .enumerate()
            .rev()
            .map(|(offset, record)| ExternalLaneReleaseEntry {
                sequence: pruned + (start + offset) as u64,
                record: record.clone(),
            })
            .collect();
        let pruned_exports = state.pruned_export_count;
        let packets = std::mem::take(&mut state.exports);
        let export_end = options.export_cursor.map_or(packets.len(), |cursor| {
            usize::try_from(cursor.saturating_sub(pruned_exports))
                .unwrap_or(usize::MAX)
                .min(packets.len())
        });
        let export_start = export_end.saturating_sub(export_limit);
        let hex = |digest: [u8; 48]| format!("0x{}", bytes_to_hex(&digest));
        let mut exports = Vec::new();
        for packet in packets[export_start..export_end].iter().rev() {
            exports.push(ExternalLaneExportEntry {
                packet_digest: hex(packet.digest().map_err(invalid)?),
                withdrawal_id_commitment: hex(packet
                    .withdrawal_id_commitment(&genesis.chain_id)
                    .map_err(invalid)?),
                burn_tx_commitment: hex(packet.burn_tx_commitment(&genesis.chain_id)),
                packet: packet.clone(),
            });
        }
        lanes.push(ExternalLaneInfoRow {
            export_count: state.next_export_nonce,
            pruned_export_count: pruned_exports,
            export_history_root: state.export_history_root.clone(),
            exports,
            next_export_cursor: (export_start > 0).then_some(pruned_exports + export_start as u64),
            lane_id: config.id.clone(),
            config: config.clone(),
            remainder_atoms,
            window_cap_atoms,
            release_cap,
            committee,
            next_window_index,
            next_window_available_atoms: window_cap_atoms
                .saturating_sub(next_window_released)
                .min(remainder_atoms),
            release_history_root: state.release_history_root.clone(),
            state,
            release_count,
            pruned_release_count: pruned,
            releases,
            next_release_cursor: (start > 0).then_some(pruned + start as u64),
        });
    }
    Ok(ExternalLaneInfoReport {
        schema: "postfiat-external-lane-info-v1".to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        current_height,
        lane_count: lanes.len() as u64,
        lanes,
    })
}

pub fn fx_fix_info(options: FxFixInfoOptions) -> io::Result<FxFixInfoReport> {
    validate_lower_hex_len(
        "fix_packet_hash",
        &options.fix_packet_hash,
        FX_FIX_PACKET_HASH_HEX_LEN,
    )
    .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let ledger = store.read_ledger()?;
    let current_height = read_chain_tip_or_reconstruct_for_genesis(&store, &genesis)?.height;
    let fix = ledger
        .fx_fix_states
        .iter()
        .find(|state| state.packet.packet_hash == options.fix_packet_hash)
        .map(|state| fx_fix_report_row(&ledger, state, current_height))
        .transpose()?;
    Ok(FxFixInfoReport {
        schema: "postfiat-fx-fix-info-v1".to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        current_height,
        fix_packet_hash: options.fix_packet_hash,
        found: fix.is_some(),
        fix,
    })
}

pub fn fx_fix_reservation_info(
    options: FxFixReservationInfoOptions,
) -> io::Result<FxFixReservationInfoReport> {
    validate_lower_hex_len(
        "reservation_id",
        &options.reservation_id,
        FX_FIX_RESERVATION_ID_HEX_LEN,
    )
    .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let ledger = store.read_ledger()?;
    let current_height = read_chain_tip_or_reconstruct_for_genesis(&store, &genesis)?.height;
    let reservation = ledger
        .fx_fix_reservations
        .iter()
        .find(|reservation| reservation.reservation_id == options.reservation_id)
        .cloned();
    let active = reservation
        .as_ref()
        .is_some_and(|reservation| reservation.active_at(current_height));
    let fix_status = reservation
        .as_ref()
        .and_then(|reservation| {
            ledger
                .fx_fix_states
                .iter()
                .find(|state| state.packet.packet_hash == reservation.fix_packet_hash)
        })
        .map(|state| fx_fix_report_row(&ledger, state, current_height).map(|row| row.status))
        .transpose()?;
    Ok(FxFixReservationInfoReport {
        schema: "postfiat-fx-fix-reservation-info-v1".to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        current_height,
        reservation_id: options.reservation_id,
        found: reservation.is_some(),
        active,
        reservation,
        fix_status,
    })
}

pub fn asset_orchard_action_status(
    options: AssetOrchardActionStatusOptions,
) -> io::Result<AssetOrchardActionStatusReport> {
    for (index, value) in options.nullifiers.iter().enumerate() {
        validate_lower_hex_len(&format!("nullifier_{}", index + 1), value, 64)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    }
    for (index, value) in options.output_commitments.iter().enumerate() {
        validate_lower_hex_len(&format!("output_commitment_{}", index + 1), value, 64)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    }
    if options.nullifiers[0] == options.nullifiers[1]
        || options.output_commitments[0] == options.output_commitments[1]
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Asset-Orchard action elements must be pairwise distinct by kind",
        ));
    }

    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let current_height = read_chain_tip_or_reconstruct_for_genesis(&store, &genesis)?.height;
    let shielded = store.read_shielded()?;
    let pool = shielded.orchard.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "Asset-Orchard pool is not initialized",
        )
    })?;
    let element_status =
        |value: &String, haystack: &[String]| -> io::Result<AssetOrchardElementStatus> {
            let count = haystack
                .iter()
                .filter(|candidate| *candidate == value)
                .count();
            let occurrence_count = u64::try_from(count).map_err(|_| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Asset-Orchard element count overflow",
                )
            })?;
            Ok(AssetOrchardElementStatus {
                value: value.clone(),
                occurrence_count,
                present_exactly_once: occurrence_count == 1,
            })
        };
    let nullifiers = [
        element_status(&options.nullifiers[0], &pool.nullifiers)?,
        element_status(&options.nullifiers[1], &pool.nullifiers)?,
    ];
    let output_commitments = [
        element_status(&options.output_commitments[0], &pool.output_commitments)?,
        element_status(&options.output_commitments[1], &pool.output_commitments)?,
    ];
    let finalized_exactly_once = nullifiers
        .iter()
        .chain(output_commitments.iter())
        .all(|status| status.present_exactly_once);
    Ok(AssetOrchardActionStatusReport {
        schema: "postfiat-asset-orchard-action-status-v1".to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        current_height,
        pool_id: pool.pool_id,
        nullifiers,
        output_commitments,
        finalized_exactly_once,
    })
}

pub fn fx_fix_quote(options: FxFixQuoteOptions) -> io::Result<FxFixQuoteReport> {
    validate_lower_hex_len(
        "fix_packet_hash",
        &options.fix_packet_hash,
        FX_FIX_PACKET_HASH_HEX_LEN,
    )
    .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let ledger = store.read_ledger()?;
    let current_height = read_chain_tip_or_reconstruct_for_genesis(&store, &genesis)?.height;
    let state = ledger
        .fx_fix_states
        .iter()
        .find(|state| state.packet.packet_hash == options.fix_packet_hash)
        .ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotFound, "fx fix packet is not registered")
        })?;
    let row = fx_fix_report_row(&ledger, state, current_height)?;
    if row.status != "active" {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("fx fix is not executable: {}", row.status),
        ));
    }
    if options.base_atoms < state.packet.minimum_base_atoms
        || options.base_atoms > state.packet.capacity_base_atoms
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "base_atoms must be in {}..={} for this fix",
                state.packet.minimum_base_atoms, state.packet.capacity_base_atoms
            ),
        ));
    }
    let (quote_atoms, exact_division) = state
        .packet
        .quote_atoms_for_base(options.base_atoms)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    if options.base_atoms > row.remaining_base_atoms || quote_atoms > row.remaining_quote_atoms {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "computed quote exceeds uncommitted fix capacity",
        ));
    }
    Ok(FxFixQuoteReport {
        schema: "postfiat-fx-fix-quote-v1".to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        current_height,
        fix_packet_hash: state.packet.packet_hash.clone(),
        source_label: state.packet.source_label.clone(),
        base_asset: row.base_asset,
        quote_asset: row.quote_asset,
        base_atoms: options.base_atoms,
        quote_atoms,
        exact_division,
        fee_atoms: 0,
        price_impact_bps: 0,
        remaining_fill_slots: row.remaining_fill_slots,
        pricing_claim: row.pricing_claim,
    })
}

pub fn account_lines(options: AccountLinesOptions) -> io::Result<AccountLinesReport> {
    validate_query_text_field("account", &options.account)?;
    if let Some(issuer) = options.issuer.as_ref() {
        validate_query_text_field("issuer", issuer)?;
    }
    if let Some(asset_id) = options.asset_id.as_ref() {
        validate_issued_asset_query_id("asset_id", asset_id)?;
    }
    let limit = bounded_read_query_limit(options.limit, "account_lines")?;
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let ledger = store.read_ledger()?;
    let mut lines = issued_asset_line_reports(&ledger, |line| {
        line.account == options.account
            && options
                .issuer
                .as_ref()
                .is_none_or(|issuer| line.issuer == *issuer)
            && options
                .asset_id
                .as_ref()
                .is_none_or(|asset_id| line.asset_id == *asset_id)
    })?;
    let truncated = truncate_reports(&mut lines, limit);
    Ok(AccountLinesReport {
        schema: "postfiat-account-lines-v1".to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        account: options.account,
        issuer: options.issuer,
        asset_id: options.asset_id,
        limit: limit as u64,
        truncated,
        line_count: lines.len() as u64,
        lines,
    })
}

pub fn account_assets(options: AccountAssetsOptions) -> io::Result<AccountAssetsReport> {
    validate_query_text_field("account", &options.account)?;
    if let Some(asset_id) = options.asset_id.as_ref() {
        validate_issued_asset_query_id("asset_id", asset_id)?;
    }
    let limit = bounded_read_query_limit(options.limit, "account_assets")?;
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let ledger = read_fastpay_ledger(&store)?;
    let mut assets = issued_asset_line_reports(&ledger, |line| {
        line.account == options.account
            && line.balance > 0
            && options
                .asset_id
                .as_ref()
                .is_none_or(|asset_id| line.asset_id == *asset_id)
    })?;
    let truncated = truncate_reports(&mut assets, limit);
    Ok(AccountAssetsReport {
        schema: "postfiat-account-assets-v1".to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        account: options.account,
        asset_id: options.asset_id,
        limit: limit as u64,
        truncated,
        asset_count: assets.len() as u64,
        assets,
    })
}

/// Upper bound on the compact JSON of one `owned_objects` result: 960 KiB,
/// under half the wallet's 2 MiB WebSocket message limit and with room for
/// the RPC envelope (about 4 KB with the owner key in its event) and
/// pretty-printing inside the Python CLI's default 1 MiB response cap. At
/// about 4 KB per object with the owner key a page holds about 235 objects;
/// without the key (about 160 bytes each), every `limit` up to 2048.
pub const OWNED_OBJECTS_PAGE_MAX_BYTES: usize = 960 * 1024;
const OWNED_OBJECTS_CURSOR_PREFIX: &str = "ooc2";
/// The cursor format before the view digest; such a cursor is answered
/// with `owned_objects_view_changed` so the caller restarts.
const OWNED_OBJECTS_CURSOR_PREFIX_V1: &str = "ooc1";
const OWNED_OBJECTS_CURSOR_OWNER_DOMAIN: &[u8] = b"postfiat-owned-objects-cursor-owner-v1\0";
const OWNED_OBJECTS_VIEW_DOMAIN: &[u8] = b"postfiat-owned-objects-view-v1\0";
/// Typed error codes for an `owned_objects` request the node refuses.
pub const OWNED_OBJECTS_CURSOR_MALFORMED: &str = "owned_objects_cursor_malformed";
pub const OWNED_OBJECTS_CURSOR_OWNER_MISMATCH: &str = "owned_objects_cursor_owner_mismatch";
pub const OWNED_OBJECTS_CURSOR_ASSET_MISMATCH: &str = "owned_objects_cursor_asset_mismatch";
pub const OWNED_OBJECTS_CURSOR_INVALID_OBJECT_ID: &str = "owned_objects_cursor_invalid_object_id";
pub const OWNED_OBJECTS_FOREIGN_OWNER_KEY: &str = "owned_objects_foreign_owner_key";
pub const OWNED_OBJECTS_VIEW_CHANGED: &str = "owned_objects_view_changed";
const OWNED_OBJECTS_ERROR_CODES: [&str; 6] = [
    OWNED_OBJECTS_CURSOR_MALFORMED,
    OWNED_OBJECTS_CURSOR_OWNER_MISMATCH,
    OWNED_OBJECTS_CURSOR_ASSET_MISMATCH,
    OWNED_OBJECTS_CURSOR_INVALID_OBJECT_ID,
    OWNED_OBJECTS_FOREIGN_OWNER_KEY,
    OWNED_OBJECTS_VIEW_CHANGED,
];

/// The typed RPC error code carried by an `owned_objects` refusal.
pub fn owned_objects_error_code(message: &str) -> Option<&'static str> {
    OWNED_OBJECTS_ERROR_CODES
        .into_iter()
        .find(|code| message.contains(&format!("{code}: ")))
}

fn owned_objects_refusal(code: &str, detail: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, format!("{code}: {detail}"))
}

pub(crate) fn owned_objects_owner_tag(owner_public_key_hex: &str) -> String {
    let mut hasher = Sha256::new();
    Sha2Digest::update(&mut hasher, OWNED_OBJECTS_CURSOR_OWNER_DOMAIN);
    Sha2Digest::update(&mut hasher, owner_public_key_hex.as_bytes());
    postfiat_crypto_provider::bytes_to_hex(&hasher.finalize()[..16])
}

fn owned_objects_asset_field(asset: Option<&str>) -> String {
    asset.map_or_else(
        || "-".to_string(),
        |asset| postfiat_crypto_provider::bytes_to_hex(asset.as_bytes()),
    )
}

/// Digest of the object view a page is read from: every object matching
/// the owner and asset filter, in (asset, id, version) order, by asset, id,
/// version and value. Any spend, creation or value change alters it, with
/// or without a new block.
fn owned_objects_view_digest(owner: &str, filter: &str, objects: &[OwnedObject]) -> String {
    let mut hasher = Sha256::new();
    let mut field = |bytes: &[u8]| {
        Sha2Digest::update(&mut hasher, (bytes.len() as u64).to_be_bytes());
        Sha2Digest::update(&mut hasher, bytes);
    };
    field(OWNED_OBJECTS_VIEW_DOMAIN);
    field(owner.as_bytes());
    field(filter.as_bytes());
    field(&(objects.len() as u64).to_be_bytes());
    for object in objects {
        field(object.asset.as_bytes());
        field(object.id.as_bytes());
        field(&object.version.to_be_bytes());
        field(&object.value.to_be_bytes());
    }
    postfiat_crypto_provider::bytes_to_hex(&hasher.finalize())
}

/// The opaque cursor after `last`: owner tag, asset filter, view digest,
/// then the order key (asset, id, version) of the last object returned.
fn owned_objects_cursor(owner_tag: &str, filter: &str, view: &str, last: &OwnedObject) -> String {
    format!(
        "{OWNED_OBJECTS_CURSOR_PREFIX}.{owner_tag}.{filter}.{view}.{}.{}.{}",
        postfiat_crypto_provider::bytes_to_hex(last.asset.as_bytes()),
        last.id,
        last.version
    )
}

/// A parsed cursor: the view digest it was issued from and the order key
/// (asset, id, version) it resumes after.
struct OwnedObjectsCursor {
    view: String,
    after: (String, String, u64),
}

/// Parses a cursor issued for this owner and asset filter. Anything else is
/// refused, never ignored.
fn parse_owned_objects_cursor(
    cursor: &str,
    owner_tag: &str,
    filter: &str,
) -> io::Result<OwnedObjectsCursor> {
    let malformed =
        || owned_objects_refusal(OWNED_OBJECTS_CURSOR_MALFORMED, "cursor does not parse");
    let parts = cursor.split('.').collect::<Vec<_>>();
    if parts.len() == 6 && parts[0] == OWNED_OBJECTS_CURSOR_PREFIX_V1 {
        return Err(owned_objects_refusal(
            OWNED_OBJECTS_VIEW_CHANGED,
            "cursor predates the view digest; restart from the first page",
        ));
    }
    let [prefix, tag, cursor_filter, view, asset_hex, id, version] = parts.as_slice() else {
        return Err(malformed());
    };
    if *prefix != OWNED_OBJECTS_CURSOR_PREFIX
        || tag.len() != 32
        || view.len() != 64
        || !view
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    {
        return Err(malformed());
    }
    if *tag != owner_tag {
        return Err(owned_objects_refusal(
            OWNED_OBJECTS_CURSOR_OWNER_MISMATCH,
            "cursor was issued for another owner",
        ));
    }
    if *cursor_filter != filter {
        return Err(owned_objects_refusal(
            OWNED_OBJECTS_CURSOR_ASSET_MISMATCH,
            "cursor was issued for another asset filter",
        ));
    }
    let asset = hex_to_bytes(asset_hex)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .filter(|asset| !asset.is_empty())
        .ok_or_else(malformed)?;
    if id.len() != 64 || !id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(owned_objects_refusal(
            OWNED_OBJECTS_CURSOR_INVALID_OBJECT_ID,
            "cursor names an object id that is not 64 hex characters",
        ));
    }
    let version = version
        .parse::<u64>()
        .ok()
        .filter(|parsed| parsed.to_string() == *version)
        .ok_or_else(malformed)?;
    Ok(OwnedObjectsCursor {
        view: view.to_string(),
        after: (asset, id.to_string(), version),
    })
}

fn owned_objects_json_len<T: serde::Serialize>(value: &T) -> io::Result<usize> {
    serde_json::to_vec(value)
        .map(|bytes| bytes.len())
        .map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("owned objects serialization failed: {error}"),
            )
        })
}

/// Node-local file beside the node state; never replicated, exported in a
/// snapshot or committed in a state root.
pub(super) const INVENTORY_INCARNATION_FILE: &str = "inventory-incarnation";

/// Gives the data directory a new random inventory incarnation: on creation
/// and on every snapshot import, so a restored directory never answers
/// revisions comparable with the history it replaced.
pub(super) fn renew_inventory_incarnation(data_dir: &Path) -> io::Result<String> {
    use std::io::Read;
    let mut bytes = [0u8; 16];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    let incarnation = bytes_to_hex(&bytes);
    atomic_write(
        data_dir.join(INVENTORY_INCARNATION_FILE),
        incarnation.as_bytes(),
    )?;
    Ok(incarnation)
}

/// The data directory's incarnation, kept across restarts. A directory
/// created before incarnations existed gets one on its first read. Called
/// under the ordered-commit lock.
fn inventory_incarnation(data_dir: &Path) -> io::Result<String> {
    match std::fs::read_to_string(data_dir.join(INVENTORY_INCARNATION_FILE)) {
        Ok(value) if value.len() == 32 && value.bytes().all(|byte| byte.is_ascii_hexdigit()) => {
            Ok(value)
        }
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "inventory incarnation file is malformed",
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            renew_inventory_incarnation(data_dir)
        }
        Err(error) => Err(error),
    }
}

/// One page of the owner's objects in (asset, id, version) order, read under
/// the ordered-commit lock so the page, `view_digest`, `height` and
/// `state_root` are from one moment, after any interrupted ordered commit
/// is recovered as `status` does. `view_digest` identifies the object
/// view (FastPay effects change it without a new block); a continuation
/// whose cursor carries another view digest is refused with
/// `owned_objects_view_changed` instead of mixing two views. The page ends at `limit` objects or before the compact JSON
/// result would exceed `OWNED_OBJECTS_PAGE_MAX_BYTES`; `next_cursor` is set
/// when objects remain. `total_value` sums every matching object.
pub fn owned_objects(options: OwnedObjectsOptions) -> io::Result<OwnedObjectsReport> {
    validate_owner_public_key_hex(&options.owner_public_key_hex)?;
    let owner_public_key = hex_to_bytes(&options.owner_public_key_hex).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("owner_public_key_hex must be valid hex: {error}"),
        )
    })?;
    let legacy_key = || {
        ml_dsa_65_validate_public_key(&owner_public_key).map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("owner_public_key_hex is not a valid ML-DSA-65 public key: {error}"),
            )
        })
    };
    #[cfg(feature = "new-devnet-accounts")]
    {
        use postfiat_types::root_accounts::{everyday_scheme_for_key_width, object_key::ObjectKey};
        let descriptor = ObjectKey::decode(&owner_public_key);
        let key = descriptor
            .as_ref()
            .map(|object| (object.scheme, object.public_key))
            .or_else(|| {
                everyday_scheme_for_key_width(owner_public_key.len())
                    .map(|s| (s, owner_public_key.as_slice()))
            });
        if let Some((scheme, public)) = key {
            let genesis = NodeStore::try_new(&options.data_dir)?.read_genesis()?;
            if genesis.root_account_hash.is_none() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "profile object key requires root accounts",
                ));
            }
            postfiat_crypto_provider::signature::validate_public_key(scheme, public)
                .map_err(invalid_data)?;
        } else {
            legacy_key()?;
        }
    }
    #[cfg(not(feature = "new-devnet-accounts"))]
    legacy_key()?;
    if let Some(asset) = options.asset.as_ref() {
        validate_query_text_field("asset", asset)?;
    }
    let limit = bounded_read_query_limit_with_max(
        options.limit,
        "owned_objects",
        postfiat_types::MAX_OWNED_INPUTS_PER_TRANSFER,
    )?;
    let owner_tag = owned_objects_owner_tag(&options.owner_public_key_hex);
    let filter = owned_objects_asset_field(options.asset.as_deref());
    let cursor = options
        .cursor
        .as_deref()
        .map(|cursor| parse_owned_objects_cursor(cursor, &owner_tag, &filter))
        .transpose()?;
    let max_bytes = options
        .max_page_bytes
        .map_or(OWNED_OBJECTS_PAGE_MAX_BYTES, |bytes| {
            bytes.min(OWNED_OBJECTS_PAGE_MAX_BYTES)
        });
    let store = NodeStore::new(&options.data_dir);
    let _store_lease = store.transactional_store_lease()?;
    let commit_lock = store.lock_ordered_commit()?;
    // As `status` does: finish an interrupted ordered commit first, so the
    // ledger and the tip read below belong to one commit.
    recover_ordered_commit_journal_locked(&store, &commit_lock)?;
    let genesis = store.read_genesis()?;
    if genesis.root_account_hash.is_some()
        && postfiat_types::root_accounts::everyday_scheme_for_key_width(owner_public_key.len())
            .is_none()
        && postfiat_types::root_accounts::object_key::ObjectKey::decode(&owner_public_key).is_none()
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected the root account's everyday public key",
        ));
    }

    let ledger = read_fastpay_ledger(&store)?;
    let tip = read_chain_tip_or_reconstruct_for_genesis_read_only(&store, &genesis)?;
    // Only on request: a gateway that groups answers by everything but
    // `height` and `state_root` must never see the per-node fields.
    let (node_id, inventory_revision) = if options.include_inventory_revision {
        let node_id = match store.read_node_state() {
            Ok(state) => Some(state.node_id),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        let revision = OwnedObjectsInventoryRevision {
            finalized_height: tip.height,
            fastpay_sequence: u64::try_from(ledger.fastpay_version_fences.len())
                .map_err(invalid_data)?,
            incarnation: inventory_incarnation(&options.data_dir)?,
        };
        (node_id, Some(revision))
    } else {
        (None, None)
    };
    drop(commit_lock);
    let mut objects = {
        let matches_owner =
            postfiat_execution::owned_object_filter(&ledger, &options.owner_public_key_hex);
        ledger
            .owned_objects
            .iter()
            .filter(|object| {
                matches_owner(object)
                    && options
                        .asset
                        .as_ref()
                        .is_none_or(|asset| object.asset == *asset)
            })
            .cloned()
            .map(|mut object| {
                object
                    .owner_pubkey_hex
                    .clone_from(&options.owner_public_key_hex);
                object
            })
            .collect::<Vec<_>>()
    };
    objects.sort_by(|left, right| {
        left.asset
            .cmp(&right.asset)
            .then_with(|| left.id.cmp(&right.id))
            .then_with(|| left.version.cmp(&right.version))
    });
    let view_digest = owned_objects_view_digest(&options.owner_public_key_hex, &filter, &objects);
    if cursor
        .as_ref()
        .is_some_and(|cursor| cursor.view != view_digest)
    {
        return Err(owned_objects_refusal(
            OWNED_OBJECTS_VIEW_CHANGED,
            "the owner's objects changed since the cursor was issued; restart from the first page",
        ));
    }
    let total_value = objects.iter().try_fold(0u64, |sum, object| {
        sum.checked_add(object.value).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "owned object balance overflow while summing values",
            )
        })
    })?;
    let start = cursor.map_or(
        0,
        |OwnedObjectsCursor {
             after: (asset, id, version),
             ..
         }| {
            objects.partition_point(|object| {
                (object.asset.as_str(), object.id.as_str(), object.version)
                    <= (asset.as_str(), id.as_str(), version)
            })
        },
    );
    let mut report = OwnedObjectsReport {
        schema: "postfiat-owned-objects-v1".to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        owner_public_key_hex: options.owner_public_key_hex,
        asset: options.asset,
        limit: limit as u64,
        truncated: false,
        object_count: 0,
        total_value,
        objects: Vec::new(),
        cursor: options.cursor,
        next_cursor: None,
        height: tip.height,
        state_root: tip.state_root,
        view_digest,
        owner_keys_omitted: options.omit_owner_keys,
        inventory_revision,
        inventory_revision_unavailable: None,
        node_id,
    };
    // `null` (4 bytes) becomes the quoted cursor when a next page exists.
    let mut used = owned_objects_json_len(&report)?.saturating_sub(4);
    let remaining = objects.len() - start;
    for object in objects.into_iter().skip(start).take(limit) {
        if report.owner_keys_omitted && object.owner_pubkey_hex != report.owner_public_key_hex {
            return Err(owned_objects_refusal(
                OWNED_OBJECTS_FOREIGN_OWNER_KEY,
                "an object on this page belongs to another key",
            ));
        }
        let row = OwnedObjectsRow::from_object(object, report.owner_keys_omitted);
        let cursor_len = owned_objects_cursor(
            &owner_tag,
            &filter,
            &report.view_digest,
            &row.as_object(&report),
        )
        .len()
            + 2;
        let row_len = owned_objects_json_len(&row)? + 1;
        if !report.objects.is_empty() && used + row_len + cursor_len > max_bytes {
            break;
        }
        used += row_len;
        report.objects.push(row);
    }
    report.object_count = report.objects.len() as u64;
    report.truncated = report.objects.len() < remaining;
    report.next_cursor = report
        .truncated
        .then(|| report.objects.last().map(|row| row.as_object(&report)))
        .flatten()
        .map(|last| owned_objects_cursor(&owner_tag, &filter, &report.view_digest, &last));
    Ok(report)
}

pub fn issuer_assets(options: IssuerAssetsOptions) -> io::Result<IssuerAssetsReport> {
    validate_query_text_field("issuer", &options.issuer)?;
    let limit = bounded_read_query_limit(options.limit, "issuer_assets")?;
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let ledger = store.read_ledger()?;
    let mut assets = ledger
        .asset_definitions
        .iter()
        .filter(|asset| asset.issuer == options.issuer)
        .map(|asset| issued_asset_report(&ledger, asset))
        .collect::<io::Result<Vec<_>>>()?;
    assets.sort_by(|left, right| {
        (
            left.code.as_str(),
            left.version,
            left.asset_id.as_str(),
            left.issuer.as_str(),
        )
            .cmp(&(
                right.code.as_str(),
                right.version,
                right.asset_id.as_str(),
                right.issuer.as_str(),
            ))
    });
    let truncated = truncate_reports(&mut assets, limit);
    Ok(IssuerAssetsReport {
        schema: "postfiat-issuer-assets-v1".to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        issuer: options.issuer,
        limit: limit as u64,
        truncated,
        asset_count: assets.len() as u64,
        assets,
    })
}

pub fn escrow_info(options: EscrowInfoOptions) -> io::Result<EscrowInfoReport> {
    validate_escrow_query_id("escrow_id", &options.escrow_id)?;
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let ledger = store.read_ledger()?;
    let escrow = ledger
        .escrow(&options.escrow_id)
        .map(escrow_report)
        .transpose()?;
    Ok(EscrowInfoReport {
        schema: "postfiat-escrow-info-v1".to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        escrow_id: options.escrow_id,
        found: escrow.is_some(),
        escrow,
    })
}

pub fn account_escrows(options: AccountEscrowsOptions) -> io::Result<AccountEscrowsReport> {
    validate_query_text_field("account", &options.account)?;
    validate_escrow_role_filter(options.role.as_deref())?;
    validate_escrow_state_filter(options.state.as_deref())?;
    let limit = bounded_read_query_limit(options.limit, "account_escrows")?;
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let ledger = store.read_ledger()?;
    let mut escrows = ledger
        .escrows
        .iter()
        .filter(|escrow| {
            let role_matches = match options.role.as_deref() {
                Some("owner") => escrow.owner == options.account,
                Some("recipient") => escrow.recipient == options.account,
                None => escrow.owner == options.account || escrow.recipient == options.account,
                Some(_) => false,
            };
            role_matches
                && options
                    .state
                    .as_ref()
                    .is_none_or(|state| escrow.state == *state)
        })
        .map(escrow_report)
        .collect::<io::Result<Vec<_>>>()?;
    escrows.sort_by(|left, right| {
        (
            left.created_height,
            left.owner_sequence,
            left.escrow_id.as_str(),
            left.owner.as_str(),
            left.recipient.as_str(),
        )
            .cmp(&(
                right.created_height,
                right.owner_sequence,
                right.escrow_id.as_str(),
                right.owner.as_str(),
                right.recipient.as_str(),
            ))
    });
    let truncated = truncate_reports(&mut escrows, limit);
    Ok(AccountEscrowsReport {
        schema: "postfiat-account-escrows-v1".to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        account: options.account,
        role: options.role,
        state: options.state,
        limit: limit as u64,
        truncated,
        escrow_count: escrows.len() as u64,
        escrows,
    })
}

pub fn nft_info(options: NftInfoOptions) -> io::Result<NftInfoReport> {
    validate_nft_query_id("nft_id", &options.nft_id)?;
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let ledger = store.read_ledger()?;
    let nft = ledger.nft(&options.nft_id).map(nft_report);
    Ok(NftInfoReport {
        schema: "postfiat-nft-info-v1".to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        nft_id: options.nft_id,
        found: nft.is_some(),
        nft,
    })
}

fn validate_nft_cursor_hex(cursor: &str) -> io::Result<()> {
    if cursor.len() != 96
        || !cursor
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid_nft_cursor: cursor must be a 96-character lowercase hex NFT id",
        ));
    }
    Ok(())
}

fn bounded_nft_page_limit(limit: Option<usize>) -> io::Result<usize> {
    let effective = limit.unwrap_or(postfiat_types::DEFAULT_NFT_RPC_PAGE_LIMIT);
    if effective == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "limit must be greater than zero",
        ));
    }
    Ok(effective.min(postfiat_types::MAX_NFT_RPC_PAGE_LIMIT))
}

pub fn account_nfts(options: AccountNftsOptions) -> io::Result<AccountNftsReport> {
    validate_query_text_field("account", &options.account)?;
    if let Some(cursor) = options.cursor.as_deref() {
        validate_nft_cursor_hex(cursor)?;
    }
    let limit = bounded_nft_page_limit(options.limit)?;
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let ledger = store.read_ledger()?;
    let mut matching = ledger
        .all_nfts()
        .filter(|nft| nft.owner == options.account && (options.include_burned || !nft.burned))
        .map(nft_report)
        .collect::<Vec<_>>();
    matching.sort_by(|left, right| left.nft_id.cmp(&right.nft_id));
    let total_count = Some(matching.len() as u64);
    if let Some(cursor) = options.cursor.as_deref() {
        matching.retain(|nft| nft.nft_id.as_str() > cursor);
    }
    let truncated = truncate_reports(&mut matching, limit);
    let next_cursor = if truncated {
        matching.last().map(|nft| nft.nft_id.clone())
    } else {
        None
    };
    Ok(AccountNftsReport {
        schema: "postfiat-account-nfts-v1".to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        account: options.account,
        include_burned: options.include_burned,
        limit: limit as u64,
        truncated,
        next_cursor,
        total_count,
        nft_count: matching.len() as u64,
        nfts: matching,
    })
}

pub fn issuer_nfts(options: IssuerNftsOptions) -> io::Result<IssuerNftsReport> {
    validate_query_text_field("issuer", &options.issuer)?;
    if let Some(collection_id) = options.collection_id.as_ref() {
        validate_nft_collection_query_id(collection_id)?;
    }
    if let Some(cursor) = options.cursor.as_deref() {
        validate_nft_cursor_hex(cursor)?;
    }
    let limit = bounded_nft_page_limit(options.limit)?;
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let ledger = store.read_ledger()?;
    let mut matching = ledger
        .all_nfts()
        .filter(|nft| {
            nft.issuer == options.issuer
                && options
                    .collection_id
                    .as_ref()
                    .is_none_or(|collection_id| nft.collection_id == *collection_id)
                && (options.include_burned || !nft.burned)
        })
        .map(nft_report)
        .collect::<Vec<_>>();
    matching.sort_by(|left, right| left.nft_id.cmp(&right.nft_id));
    let total_count = Some(matching.len() as u64);
    if let Some(cursor) = options.cursor.as_deref() {
        matching.retain(|nft| nft.nft_id.as_str() > cursor);
    }
    let truncated = truncate_reports(&mut matching, limit);
    let next_cursor = if truncated {
        matching.last().map(|nft| nft.nft_id.clone())
    } else {
        None
    };
    Ok(IssuerNftsReport {
        schema: "postfiat-issuer-nfts-v1".to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        issuer: options.issuer,
        collection_id: options.collection_id,
        include_burned: options.include_burned,
        limit: limit as u64,
        truncated,
        next_cursor,
        total_count,
        nft_count: matching.len() as u64,
        nfts: matching,
    })
}

pub fn fastpay_fee_quote(options: FastPayFeeQuoteOptions) -> io::Result<FastPayFeeQuoteReport> {
    let operation = options.operation.trim().to_ascii_lowercase();
    if operation != "transfer" && operation != "unwrap" {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "operation must be `transfer` or `unwrap`",
        ));
    }
    if options.inputs_count == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "inputs_count must be greater than zero",
        ));
    }
    let effective_outputs = if operation == "unwrap" {
        0
    } else {
        options.outputs_count
    };
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let governance = store.read_governance()?;
    let ledger = store.read_ledger()?;
    let tip_height = read_chain_tip_or_reconstruct_for_genesis(&store, &genesis)?.height;
    let quote_height = tip_height
        .checked_add(1)
        .ok_or_else(|| invalid_data("height overflow"))?;
    let v1 = fee_schedule_v1::active(&genesis, &governance, quote_height);
    let quorum_votes = if v1 {
        ledger
            .fastpay_recovery_committees
            .iter()
            .filter(|c| {
                c.valid_from_height <= quote_height && quote_height <= c.new_orders_through_height
            })
            .max_by_key(|c| c.committee_epoch)
            .map(|c| c.quorum)
            .or_else(|| {
                postfiat_types::FastPayRecoveryCommitteeV1::expected_quorum(
                    governance.active_validator_count as usize,
                )
            })
            .ok_or_else(|| invalid_data("missing committee size"))? as u64
    } else {
        0
    };
    let fee_v1_active = v1
        || governance
            .fastpay_fee_v1_activation_height()
            .is_some_and(|activation| activation > 0 && tip_height >= activation);

    let weight_bytes = match options.estimated_weight_bytes {
        Some(bytes) => bytes,
        None if v1 => {
            // Include the owner, full recipient keys and two hex digits per
            // signature byte. A JSON control character can occupy six bytes.
            use postfiat_types::{root_accounts, validator_profile};
            const ORDER_FIELDS: usize = 2_048;
            const INPUT_BYTES: usize = 160;
            const OUTPUT_FIELDS: usize = 192;
            const VOTE_FIELDS: usize = 48;
            const ESCAPED_ID_BYTES: usize = 6 * validator_profile::MAX_VALIDATOR_ID_BYTES;
            let (key_bytes, signature_bytes) = if genesis.root_account_hash.is_some() {
                (
                    root_accounts::object_key::max_descriptor_bytes() * 2,
                    root_accounts::EVERYDAY.signature_len() * 2,
                )
            } else {
                (
                    postfiat_types::MAX_TRANSFER_PUBLIC_KEY_HEX_LEN,
                    postfiat_types::MAX_TRANSFER_SIGNATURE_HEX_LEN,
                )
            };
            let vote_bytes =
                VOTE_FIELDS + ESCAPED_ID_BYTES + 2 * validator_profile::ACTIVE.signature_len();
            let chain_bytes = serde_json::to_string(&genesis.chain_id)
                .map_err(invalid_data)?
                .len();
            [
                Some(ORDER_FIELDS + chain_bytes + key_bytes + signature_bytes),
                options.inputs_count.checked_mul(INPUT_BYTES),
                effective_outputs.checked_mul(OUTPUT_FIELDS + key_bytes),
                options.memo_bytes.checked_mul(2),
                (quorum_votes as usize).checked_mul(vote_bytes),
            ]
            .into_iter()
            .try_fold(0usize, |total, bytes| total.checked_add(bytes?))
            .ok_or_else(|| invalid_data("certificate size overflow"))?
        }
        None => 256_usize
            .saturating_add(options.inputs_count.saturating_mul(128))
            .saturating_add(effective_outputs.saturating_mul(160))
            .saturating_add(options.memo_bytes.saturating_mul(2)),
    };
    let (base_fee, byte_fee, new_object_fee, input_fee, vote_fee, state_fee, minimum_fee) = if v1 {
        use postfiat_execution::fee_schedule_v1::{minimum_fee_v1, TxFamily, TxMetrics};
        let family = if operation == "unwrap" {
            TxFamily::FastPayUnwrap
        } else {
            TxFamily::FastPayCert
        };
        let mut metrics = TxMetrics::new(family, weight_bytes as u64);
        metrics.input_count = options.inputs_count as u64;
        metrics.output_count = effective_outputs as u64;
        metrics.quorum_votes = quorum_votes;
        metrics.fastpay_pruning_active =
            postfiat_types::fastpay_pruning_v1_activation_height(&genesis, &governance)
                .is_some_and(|h| quote_height >= h);
        let total = minimum_fee_v1(&metrics).ok_or_else(|| invalid_data("fee_overflow"))?;
        // A successful checked total bounds every non-negative component.
        let state_fee = if metrics.fastpay_pruning_active {
            postfiat_types::FEE_V1_FASTPAY_PRUNABLE_STATE_FEE_ATOMS
        } else {
            postfiat_execution::fee_schedule_v1::canonical_state_bytes(&metrics)
                .ok_or_else(|| invalid_data("fee_overflow"))?
                .div_ceil(postfiat_types::FEE_V1_STATE_BYTE_QUANTUM)
        };
        (
            postfiat_types::FEE_V1_FASTPAY_BASE_FEE_ATOMS,
            metrics
                .payload_bytes
                .div_ceil(postfiat_types::FEE_V1_PAYLOAD_BYTE_QUANTUM),
            metrics.output_count.saturating_sub(metrics.input_count)
                * postfiat_types::FEE_V1_FASTPAY_NEW_OBJECT_FEE_ATOMS,
            metrics.input_count * postfiat_types::FEE_V1_FASTPAY_INPUT_FEE_ATOMS,
            quorum_votes * postfiat_types::FEE_V1_FASTPAY_VOTE_VERIFY_FEE_ATOMS,
            state_fee,
            total,
        )
    } else if fee_v1_active {
        let base = postfiat_types::FASTPAY_MIN_BASE_FEE_ATOMS;
        let quanta =
            (weight_bytes as u64).div_ceil(postfiat_types::FASTPAY_FEE_BYTE_QUANTUM as u64);
        let byte_f = quanta.saturating_mul(postfiat_types::FASTPAY_FEE_PER_BYTE_QUANTUM_ATOMS);
        let net_new = effective_outputs.saturating_sub(options.inputs_count) as u64;
        let new_obj_f = net_new.saturating_mul(postfiat_types::FASTPAY_FEE_PER_NEW_OBJECT_ATOMS);
        let input_f = (options.inputs_count as u64)
            .saturating_mul(postfiat_types::FASTPAY_FEE_PER_INPUT_ATOMS);
        let total =
            fastpay_minimum_fee_atoms(weight_bytes, options.inputs_count, effective_outputs)
                .map_err(|error| {
                    io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!("fastpay fee calculation overflow: {error:?}"),
                    )
                })?;
        (base, byte_f, new_obj_f, input_f, 0, 0, total)
    } else {
        (0, 0, 0, 0, 0, 0, 0)
    };
    let owner_current_object_count = options.owner_pubkey_hex.as_deref().map_or(0, |key| {
        postfiat_execution::owned_object_count_for_quota(&ledger, key) as u64
    });
    let global_current_object_count = ledger.owned_objects.len() as u64;
    Ok(FastPayFeeQuoteReport {
        fee_schedule_v1_active: v1,
        quote_height,
        effective_minimum_fee: minimum_fee,
        quorum_votes,
        vote_fee,
        state_fee,
        estimated: options.estimated_weight_bytes.is_none(),
        schema: "postfiat-fastpay-fee-quote-v1".to_string(),
        chain_id: genesis.chain_id,
        block_height: tip_height,
        fee_v1_active,
        operation,
        weight_bytes,
        inputs_count: options.inputs_count,
        outputs_count: effective_outputs,
        base_fee,
        byte_fee,
        new_object_fee,
        input_fee,
        minimum_fee,
        owner_current_object_count,
        owner_soft_cap: postfiat_types::MAX_OWNED_OBJECTS_PER_ACCOUNT_SOFT_CAP as u64,
        global_current_object_count,
        global_hard_cap: postfiat_types::MAX_OWNED_OBJECTS_GLOBAL_V2 as u64,
    })
}

pub fn account_bridge_holds(
    options: AccountBridgeHoldsOptions,
) -> io::Result<AccountBridgeHoldsReport> {
    validate_query_text_field("recipient", &options.recipient)?;
    if let Some(asset_id) = options.asset_id.as_deref() {
        validate_query_text_field("asset_id", asset_id)?;
    }
    let limit = bounded_read_query_limit(options.limit, "account_bridge_holds")?;
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let ledger = store.read_ledger()?;
    let mut holds = ledger
        .asset_bridge_holds
        .iter()
        .filter(|(_, hold)| {
            hold.recipient == options.recipient
                && options
                    .asset_id
                    .as_ref()
                    .is_none_or(|asset_id| &hold.asset_id == asset_id)
        })
        .map(|(hold_key, hold)| BridgeHoldReport {
            hold_key: hold_key.clone(),
            asset_id: hold.asset_id.clone(),
            issuer: hold.issuer.clone(),
            recipient: hold.recipient.clone(),
            amount: hold.amount,
            credit_count: hold.credit_count,
            created_at_height: hold.created_at_height,
            last_updated_height: hold.last_updated_height,
            last_reason_code: hold.last_reason_code.clone(),
        })
        .collect::<Vec<_>>();
    holds.sort_by(|left, right| left.hold_key.cmp(&right.hold_key));
    let truncated = truncate_reports(&mut holds, limit);
    Ok(AccountBridgeHoldsReport {
        schema: "postfiat-account-bridge-holds-v1".to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        recipient: options.recipient,
        hold_count: holds.len() as u64,
        truncated,
        holds,
    })
}

pub fn asset_bridge_holds(options: AssetBridgeHoldsOptions) -> io::Result<AssetBridgeHoldsReport> {
    validate_query_text_field("asset_id", &options.asset_id)?;
    if let Some(cursor) = options.cursor.as_deref() {
        validate_query_text_field("cursor", cursor)?;
    }
    let limit = bounded_read_query_limit(options.limit, "asset_bridge_holds")?;
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let ledger = store.read_ledger()?;
    let mut total_held_atoms = 0_u64;
    let mut matching = Vec::new();
    for (hold_key, hold) in &ledger.asset_bridge_holds {
        if hold.asset_id == options.asset_id {
            total_held_atoms = total_held_atoms.saturating_add(hold.amount);
            if options
                .cursor
                .as_deref()
                .is_none_or(|cursor| hold_key.as_str() > cursor)
            {
                matching.push((hold_key.clone(), hold.clone()));
            }
        }
    }
    let truncated = matching.len() > limit;
    matching.truncate(limit);
    let next_cursor = if truncated {
        matching.last().map(|(key, _)| key.clone())
    } else {
        None
    };
    let holds = matching
        .into_iter()
        .map(|(_, hold)| hold)
        .collect::<Vec<_>>();
    Ok(AssetBridgeHoldsReport {
        schema: "postfiat-asset-bridge-holds-v1".to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        asset_id: options.asset_id,
        total_held_atoms,
        hold_count: holds.len() as u64,
        truncated,
        next_cursor,
        holds,
    })
}

pub fn offer_info(options: OfferInfoOptions) -> io::Result<OfferInfoReport> {
    validate_offer_query_id("offer_id", &options.offer_id)?;
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let ledger = store.read_ledger()?;
    let offer = ledger.offer(&options.offer_id).map(offer_report);
    Ok(OfferInfoReport {
        schema: "postfiat-offer-info-v1".to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        offer_id: options.offer_id,
        found: offer.is_some(),
        offer,
    })
}

pub fn account_offers(options: AccountOffersOptions) -> io::Result<AccountOffersReport> {
    validate_query_text_field("account", &options.account)?;
    validate_offer_state_filter(options.state.as_deref())?;
    let limit = bounded_read_query_limit(options.limit, "account_offers")?;
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let ledger = store.read_ledger()?;
    let mut offers = ledger
        .offers
        .iter()
        .filter(|offer| {
            offer.owner == options.account
                && options
                    .state
                    .as_ref()
                    .is_none_or(|state| offer.state == *state)
        })
        .map(offer_report)
        .collect::<Vec<_>>();
    offers.sort_by(|left, right| {
        (
            left.created_height,
            left.owner_sequence,
            left.offer_id.as_str(),
        )
            .cmp(&(
                right.created_height,
                right.owner_sequence,
                right.offer_id.as_str(),
            ))
    });
    let truncated = truncate_reports(&mut offers, limit);
    Ok(AccountOffersReport {
        schema: "postfiat-account-offers-v1".to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        account: options.account,
        state: options.state,
        limit: limit as u64,
        truncated,
        offer_count: offers.len() as u64,
        offers,
    })
}

pub fn book_offers(options: BookOffersOptions) -> io::Result<BookOffersReport> {
    validate_dex_asset_query_id("taker_gets_asset_id", &options.taker_gets_asset_id)?;
    validate_dex_asset_query_id("taker_pays_asset_id", &options.taker_pays_asset_id)?;
    postfiat_types::offer_book_key(&options.taker_gets_asset_id, &options.taker_pays_asset_id)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    let limit = bounded_read_query_limit(options.limit, "book_offers")?;
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let ledger = store.read_ledger()?;
    let mut offers = ledger
        .offers
        .book(
            &options.taker_gets_asset_id,
            &options.taker_pays_asset_id,
            0,
        )
        .take(limit + 1)
        .map(|slot| offer_report(&ledger.offers[slot]))
        .collect::<Vec<_>>();
    let truncated = truncate_reports(&mut offers, limit);
    Ok(BookOffersReport {
        schema: "postfiat-book-offers-v1".to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        taker_gets_asset_id: options.taker_gets_asset_id,
        taker_pays_asset_id: options.taker_pays_asset_id,
        limit: limit as u64,
        truncated,
        offer_count: offers.len() as u64,
        offers,
    })
}

pub(super) fn issued_asset_report(
    ledger: &LedgerState,
    asset: &AssetDefinition,
) -> io::Result<IssuedAssetReport> {
    let (outstanding_supply, trustline_count, holder_count) =
        issued_asset_stats(ledger, &asset.asset_id)?;
    Ok(IssuedAssetReport {
        asset_id: asset.asset_id.clone(),
        asset_family_id: asset.asset_family_id.clone(),
        source_series_id: asset.source_series_id.clone(),
        source_bucket_id: asset.source_bucket_id.clone(),
        issuer: asset.issuer.clone(),
        code: asset.code.clone(),
        version: asset.version,
        precision: asset.precision,
        display_name: asset.display_name.clone(),
        max_supply: asset.max_supply,
        requires_authorization: asset.requires_authorization,
        freeze_enabled: asset.freeze_enabled,
        clawback_enabled: asset.clawback_enabled,
        collected_private_fees: ledger.collected_private_fees.get(&asset.asset_id).copied(),
        outstanding_supply,
        trustline_count,
        holder_count,
    })
}

pub(super) fn issued_asset_line_reports(
    ledger: &LedgerState,
    mut include_line: impl FnMut(&TrustLine) -> bool,
) -> io::Result<Vec<AssetLineReport>> {
    let mut lines = ledger
        .trustlines
        .iter()
        .filter(|line| include_line(line))
        .map(|line| {
            let asset = ledger.asset_definition(&line.asset_id).ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "trustline `{}` references missing asset `{}`",
                        line.trustline_id, line.asset_id
                    ),
                )
            })?;
            Ok(asset_line_report(line, asset))
        })
        .collect::<io::Result<Vec<_>>>()?;
    lines.sort_by(|left, right| {
        (
            left.asset_id.as_str(),
            left.issuer.as_str(),
            left.account.as_str(),
            left.trustline_id.as_str(),
        )
            .cmp(&(
                right.asset_id.as_str(),
                right.issuer.as_str(),
                right.account.as_str(),
                right.trustline_id.as_str(),
            ))
    });
    Ok(lines)
}

pub(super) fn asset_line_report(line: &TrustLine, asset: &AssetDefinition) -> AssetLineReport {
    AssetLineReport {
        trustline_id: line.trustline_id.clone(),
        account: line.account.clone(),
        issuer: line.issuer.clone(),
        asset_id: line.asset_id.clone(),
        asset_family_id: asset.asset_family_id.clone(),
        source_series_id: asset.source_series_id.clone(),
        source_bucket_id: asset.source_bucket_id.clone(),
        code: asset.code.clone(),
        version: asset.version,
        precision: asset.precision,
        balance: line.balance,
        limit: line.limit,
        authorized: line.authorized,
        frozen: line.frozen,
        reserve_paid: line.reserve_paid,
    }
}

pub(super) fn metric_add(total: &mut u64, amount: u64, label: &str) -> io::Result<()> {
    *total = total.checked_add(amount).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("asset metrics {label} overflowed"),
        )
    })?;
    Ok(())
}

pub(super) fn metric_increment(total: &mut u64, label: &str) -> io::Result<()> {
    metric_add(total, 1, label)
}

pub(super) fn asset_metrics(
    ledger: &LedgerState,
    shielded: &ShieldedState,
) -> io::Result<AssetMetrics> {
    let mut metrics = AssetMetrics {
        asset_count: ledger.asset_definitions.len() as u64,
        ..AssetMetrics::default()
    };

    for amount in ledger.collected_private_fees.values() {
        metric_add(
            &mut metrics.total_outstanding_supply,
            *amount,
            "collected private fees",
        )?;
    }
    for asset in &ledger.asset_definitions {
        if asset.requires_authorization {
            metric_increment(
                &mut metrics.authorization_required_asset_count,
                "authorization required asset count",
            )?;
        }
        if asset.freeze_enabled {
            metric_increment(
                &mut metrics.freeze_enabled_asset_count,
                "freeze enabled asset count",
            )?;
        }
        if asset.clawback_enabled {
            metric_increment(
                &mut metrics.clawback_enabled_asset_count,
                "clawback enabled asset count",
            )?;
        }
    }

    for line in &ledger.trustlines {
        metric_increment(&mut metrics.trustline_count, "trustline count")?;
        if line.balance > 0 {
            metric_increment(&mut metrics.holder_count, "holder count")?;
        }
        metric_add(
            &mut metrics.total_outstanding_supply,
            line.balance,
            "total outstanding supply",
        )?;
        if ledger
            .asset_definition(&line.asset_id)
            .map(|asset| asset.requires_authorization)
            .unwrap_or(false)
            && !line.authorized
        {
            metric_increment(
                &mut metrics.unauthorized_trustline_count,
                "unauthorized trustline count",
            )?;
        }
        if line.frozen {
            metric_increment(
                &mut metrics.frozen_trustline_count,
                "frozen trustline count",
            )?;
        }
    }

    for escrow in ledger.escrows.iter().filter(|escrow| {
        escrow.state == ESCROW_STATE_OPEN && ledger.asset_definition(&escrow.asset_id).is_some()
    }) {
        metric_increment(
            &mut metrics.open_issued_escrow_count,
            "open issued escrow count",
        )?;
        metric_add(
            &mut metrics.open_issued_escrow_amount,
            escrow.amount,
            "open issued escrow amount",
        )?;
        metric_add(
            &mut metrics.total_outstanding_supply,
            escrow.amount,
            "total outstanding supply",
        )?;
    }

    for offer in ledger.offers.iter().filter(|offer| {
        offer.state == OFFER_STATE_OPEN
            && ledger
                .asset_definition(&offer.taker_gets_asset_id)
                .is_some()
    }) {
        metric_increment(
            &mut metrics.open_issued_offer_count,
            "open issued offer count",
        )?;
        metric_add(
            &mut metrics.open_issued_offer_amount,
            offer.taker_gets_amount_remaining,
            "open issued offer amount",
        )?;
        metric_add(
            &mut metrics.total_outstanding_supply,
            offer.taker_gets_amount_remaining,
            "total outstanding supply",
        )?;
    }

    if let Some(pool) = &shielded.pq_pool_v1 {
        for (_, state) in pool.issued_assets() {
            metric_add(
                &mut metrics.total_outstanding_supply,
                state.reserve,
                "PQ issued custody",
            )?;
        }
    }
    Ok(metrics)
}

pub(super) fn issued_asset_open_offer_stats(
    ledger: &LedgerState,
    asset_id: &str,
) -> io::Result<(u64, u64)> {
    let mut open_offer_count = 0_u64;
    let mut open_offer_amount = 0_u64;
    for offer in ledger
        .offers
        .iter()
        .filter(|offer| offer.taker_gets_asset_id == asset_id && offer.state == OFFER_STATE_OPEN)
    {
        metric_increment(&mut open_offer_count, "open issued offer count")?;
        metric_add(
            &mut open_offer_amount,
            offer.taker_gets_amount_remaining,
            "open issued offer amount",
        )?;
    }
    Ok((open_offer_count, open_offer_amount))
}

pub(super) fn issued_asset_stats(
    ledger: &LedgerState,
    asset_id: &str,
) -> io::Result<(u64, u64, u64)> {
    let mut outstanding_supply = ledger
        .collected_private_fees
        .get(asset_id)
        .copied()
        .unwrap_or(0);
    let mut trustline_count = 0_u64;
    let mut holder_count = 0_u64;
    for line in ledger
        .trustlines
        .iter()
        .filter(|line| line.asset_id == asset_id)
    {
        trustline_count = trustline_count.checked_add(1).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "trustline count overflowed")
        })?;
        if line.balance > 0 {
            holder_count = holder_count.checked_add(1).ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "holder count overflowed")
            })?;
        }
        outstanding_supply = outstanding_supply
            .checked_add(line.balance)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "issued asset outstanding supply overflowed",
                )
            })?;
    }
    for escrow in ledger.escrows.iter().filter(|escrow| {
        escrow.asset_id == asset_id && escrow.state == postfiat_types::ESCROW_STATE_OPEN
    }) {
        outstanding_supply = outstanding_supply
            .checked_add(escrow.amount)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "issued asset outstanding supply overflowed",
                )
            })?;
    }
    let (_, open_offer_amount) = issued_asset_open_offer_stats(ledger, asset_id)?;
    outstanding_supply = outstanding_supply
        .checked_add(open_offer_amount)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "issued asset outstanding supply overflowed",
            )
        })?;
    for route in ledger
        .pftl_uniswap_routes
        .iter()
        .filter(|r| r.native_only() && r.native_nav_asset_id == asset_id)
    {
        let locked = route
            .v2
            .as_ref()
            .and_then(|v| v.locked_owner_atoms)
            .unwrap_or_default();
        outstanding_supply = outstanding_supply.checked_add(locked).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "locked supply overflowed")
        })?;
    }
    Ok((outstanding_supply, trustline_count, holder_count))
}

pub(super) fn offer_report(offer: &Offer) -> OfferReport {
    OfferReport {
        offer_id: offer.offer_id.clone(),
        owner: offer.owner.clone(),
        owner_sequence: offer.owner_sequence,
        taker_gets_asset_id: offer.taker_gets_asset_id.clone(),
        taker_gets_amount_remaining: offer.taker_gets_amount_remaining,
        taker_pays_asset_id: offer.taker_pays_asset_id.clone(),
        taker_pays_amount_remaining: offer.taker_pays_amount_remaining,
        original_taker_gets_amount: offer.original_taker_gets_amount,
        original_taker_pays_amount: offer.original_taker_pays_amount,
        created_height: offer.created_height,
        expiration_height: offer.expiration_height,
        reserve_paid: offer.reserve_paid,
        state: offer.state.clone(),
    }
}

pub(super) fn escrow_report(escrow: &Escrow) -> io::Result<EscrowReport> {
    let condition_hash = if escrow.condition.is_empty() {
        None
    } else {
        Some(
            postfiat_types::escrow_condition_hash(&escrow.condition)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?,
        )
    };
    Ok(EscrowReport {
        escrow_id: escrow.escrow_id.clone(),
        owner: escrow.owner.clone(),
        owner_sequence: escrow.owner_sequence,
        recipient: escrow.recipient.clone(),
        asset_id: escrow.asset_id.clone(),
        amount: escrow.amount,
        fee: escrow.fee,
        condition_hash,
        finish_after: escrow.finish_after,
        cancel_after: escrow.cancel_after,
        state: escrow.state.clone(),
        created_height: escrow.created_height,
    })
}

pub(super) fn nft_report(nft: &NftDefinition) -> NftReport {
    NftReport {
        nft_id: nft.nft_id.clone(),
        issuer: nft.issuer.clone(),
        collection_id: nft.collection_id.clone(),
        serial: nft.serial,
        owner: nft.owner.clone(),
        metadata_hash: nft.metadata_hash.clone(),
        metadata_uri: nft.metadata_uri.clone(),
        flags: nft.flags,
        collection_flags: nft.collection_flags,
        issuer_transfer_fee: nft.issuer_transfer_fee,
        transferable: nft.flags & NFT_FLAG_TRANSFERABLE != 0,
        issuer_burnable: nft.flags & NFT_FLAG_ISSUER_BURNABLE != 0,
        collection_transfer_locked: nft.collection_flags & NFT_COLLECTION_FLAG_TRANSFER_LOCKED != 0,
        collection_burn_locked: nft.collection_flags & NFT_COLLECTION_FLAG_BURN_LOCKED != 0,
        burned: nft.burned,
    }
}

pub(super) fn atomic_settlement_template_leg_report(
    quote: EscrowFeeQuoteReport,
    leg: &AtomicSettlementTemplateLeg,
    escrow_id: String,
) -> AtomicSettlementTemplateLegReport {
    AtomicSettlementTemplateLegReport {
        owner: leg.owner.clone(),
        recipient: leg.recipient.clone(),
        asset_id: leg.asset_id.clone(),
        amount: leg.amount,
        sequence: leg.owner_sequence,
        sequence_source: quote.sequence_source,
        escrow_id,
        transaction_kind: quote.transaction_kind,
        base_escrow_fee: quote.base_escrow_fee,
        state_expansion_fee: quote.state_expansion_fee,
        minimum_fee: quote.minimum_fee,
        escrow_weight_bytes: quote.escrow_weight_bytes,
        sender_balance: quote.sender_balance,
        sender_sequence: quote.sender_sequence,
        mempool_pending_for_sender: quote.mempool_pending_for_sender,
        sender_balance_after_fee: quote.sender_balance_after_fee,
        sender_meets_reserve_after_fee: quote.sender_meets_reserve_after_fee,
        operation: quote.operation,
    }
}

pub(super) fn validate_atomic_settlement_assets_exist(
    ledger: &LedgerState,
    template: &AtomicSettlementTemplate,
) -> io::Result<()> {
    for leg in [&template.left, &template.right] {
        if leg.asset_id != postfiat_execution::NATIVE_PFT_ESCROW_ASSET_ID
            && ledger.asset_definition(&leg.asset_id).is_none()
        {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("issued asset `{}` does not exist", leg.asset_id),
            ));
        }
    }
    Ok(())
}
pub(super) fn truncate_reports<T>(items: &mut Vec<T>, limit: usize) -> bool {
    if items.len() > limit {
        items.truncate(limit);
        true
    } else {
        false
    }
}

pub(super) fn validate_escrow_query_id(label: &str, value: &str) -> io::Result<()> {
    if value.len() != ESCROW_ID_HEX_LEN
        || !value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{label} must be {ESCROW_ID_HEX_LEN} lowercase hex characters"),
        ));
    }
    Ok(())
}

pub(super) fn validate_issued_asset_query_id(label: &str, value: &str) -> io::Result<()> {
    if value.len() != ISSUED_ASSET_ID_HEX_LEN
        || !value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{label} must be {ISSUED_ASSET_ID_HEX_LEN} lowercase hex characters"),
        ));
    }
    Ok(())
}

pub(super) fn validate_nft_query_id(label: &str, value: &str) -> io::Result<()> {
    if value.len() != NFT_ID_HEX_LEN
        || !value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{label} must be {NFT_ID_HEX_LEN} lowercase hex characters"),
        ));
    }
    Ok(())
}

pub(super) fn validate_offer_query_id(label: &str, value: &str) -> io::Result<()> {
    if value.len() != OFFER_ID_HEX_LEN
        || !value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{label} must be {OFFER_ID_HEX_LEN} lowercase hex characters"),
        ));
    }
    Ok(())
}

pub(super) fn validate_dex_asset_query_id(label: &str, value: &str) -> io::Result<()> {
    validate_query_text_field(label, value)?;
    if value == "PFT" {
        return Ok(());
    }
    validate_issued_asset_query_id(label, value)
}

pub(super) fn validate_nft_collection_query_id(value: &str) -> io::Result<()> {
    validate_query_text_field("collection_id", value)?;
    if value.len() > MAX_NFT_COLLECTION_ID_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("collection_id must not exceed {MAX_NFT_COLLECTION_ID_BYTES} bytes"),
        ));
    }
    Ok(())
}

pub(super) fn validate_escrow_role_filter(role: Option<&str>) -> io::Result<()> {
    match role {
        None | Some("owner") | Some("recipient") => Ok(()),
        Some(role) => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("account_escrows role must be owner or recipient, got `{role}`"),
        )),
    }
}

pub(super) fn validate_escrow_state_filter(state: Option<&str>) -> io::Result<()> {
    match state {
        None
        | Some(ESCROW_STATE_OPEN)
        | Some(ESCROW_STATE_FINISHED)
        | Some(ESCROW_STATE_CANCELED) => Ok(()),
        Some(state) => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "account_escrows state must be {ESCROW_STATE_OPEN}, {ESCROW_STATE_FINISHED}, or {ESCROW_STATE_CANCELED}, got `{state}`"
            ),
        )),
    }
}

pub(super) fn validate_offer_state_filter(state: Option<&str>) -> io::Result<()> {
    match state {
        None
        | Some(OFFER_STATE_OPEN)
        | Some(OFFER_STATE_FILLED)
        | Some(OFFER_STATE_CANCELED)
        | Some(OFFER_STATE_UNFUNDED) => Ok(()),
        Some(state) => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "account_offers state must be {OFFER_STATE_OPEN}, {OFFER_STATE_FILLED}, {OFFER_STATE_CANCELED}, or {OFFER_STATE_UNFUNDED}, got `{state}`"
            ),
        )),
    }
}

pub(super) fn validate_query_text_field(label: &str, value: &str) -> io::Result<()> {
    if value.trim().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{label} must be nonempty"),
        ));
    }
    if value != value.trim() || value.chars().any(char::is_control) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{label} must not contain leading, trailing, or control whitespace"),
        ));
    }
    if value.len() > MAX_TEXT_FIELD_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{label} exceeds {MAX_TEXT_FIELD_BYTES} bytes"),
        ));
    }
    Ok(())
}

pub(super) fn validate_owner_public_key_hex(value: &str) -> io::Result<()> {
    if value.trim().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "owner_public_key_hex must be nonempty",
        ));
    }
    if value != value.trim() || value.chars().any(char::is_control) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "owner_public_key_hex must not contain leading, trailing, or control whitespace",
        ));
    }
    let expected_len = ML_DSA_65_PUBLIC_KEY_BYTES * 2;
    if value.len() != expected_len
        && !(value.len().is_multiple_of(2)
            && (postfiat_types::root_accounts::everyday_scheme_for_key_width(value.len() / 2)
                .is_some()
                || postfiat_types::root_accounts::object_key::ObjectKey::encoded_width(
                    value.len() / 2,
                )))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "owner_public_key_hex must be a hex-encoded ML-DSA-65 public key ({expected_len} characters)"
            ),
        ));
    }
    Ok(())
}

pub const FASTPAY_RECOVERY_COMMITTEE_REPORT_SCHEMA: &str = "postfiat-fastpay-recovery-committee-v1";
/// Typed error code for a `fastpay_recovery_committee` epoch the ledger does not hold.
pub const FASTPAY_RECOVERY_COMMITTEE_UNKNOWN_EPOCH: &str =
    "fastpay_recovery_committee_unknown_epoch";

/// `fastpay_recovery_committee`: one committed FastPay recovery committee
/// (public keys only) and the committed recovery policy, read from the
/// finalized ledger at `height`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FastPayRecoveryCommitteeReport {
    pub schema: String,
    pub chain_id: String,
    pub genesis_hash: String,
    pub protocol_version: u32,
    pub height: u64,
    /// True when this committee is the one admitting new orders at `height`.
    pub active: bool,
    pub committee: postfiat_types::FastPayRecoveryCommitteeV1,
    pub policy: postfiat_types::FastPayRecoveryPolicyV1,
}

/// The typed RPC error code carried by a `fastpay_recovery_committee` error.
pub fn fastpay_recovery_committee_error_code(message: &str) -> Option<&'static str> {
    message
        .contains(&format!("{FASTPAY_RECOVERY_COMMITTEE_UNKNOWN_EPOCH}: "))
        .then_some(FASTPAY_RECOVERY_COMMITTEE_UNKNOWN_EPOCH)
}

/// Answers from the commit's read summary when it names the current tip (no
/// database open, no writer lease, no ledger decode). Otherwise reads under
/// the ordered-commit lock, as `owned_recovery_capabilities_v3` does, so the
/// ledger, the tip and the committee come from one commit.
pub fn fastpay_recovery_committee(
    data_dir: &Path,
    epoch: Option<u64>,
) -> io::Result<FastPayRecoveryCommitteeReport> {
    let store = NodeStore::new(data_dir);
    if let Some(summary) = crate::rpc_read_summary::current_rpc_read_summary(&store) {
        return fastpay_recovery_committee_report(
            &store.read_genesis()?,
            summary.tip_height(),
            summary.fastpay_recovery_policy.clone(),
            &summary.fastpay_recovery_committees,
            epoch,
        );
    }
    let _store_lease = store.transactional_store_lease()?;
    let commit_lock = store.lock_ordered_commit()?;
    fastpay_recovery_committee_locked(&store, epoch, &commit_lock)
}

fn fastpay_recovery_committee_locked(
    store: &NodeStore,
    epoch: Option<u64>,
    _commit_lock: &StorageMutationLock,
) -> io::Result<FastPayRecoveryCommitteeReport> {
    let genesis = store.read_genesis()?;
    let ledger = store.read_ledger()?;
    let height = read_chain_tip_or_reconstruct_for_genesis_read_only(store, &genesis)?.height;
    fastpay_recovery_committee_report(
        &genesis,
        height,
        ledger.fastpay_recovery_policy,
        &ledger.fastpay_recovery_committees,
        epoch,
    )
}

fn fastpay_recovery_committee_report(
    genesis: &Genesis,
    height: u64,
    policy: Option<postfiat_types::FastPayRecoveryPolicyV1>,
    committees: &[postfiat_types::FastPayRecoveryCommitteeV1],
    epoch: Option<u64>,
) -> io::Result<FastPayRecoveryCommitteeReport> {
    let invalid = |error: String| io::Error::new(io::ErrorKind::InvalidData, error);
    let policy = policy.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::Unsupported,
            "FastPay v3 recovery policy is not active",
        )
    })?;
    policy.validate().map_err(invalid)?;
    // Same selection as owned_recovery_capabilities: the highest epoch whose
    // order range contains the current height.
    let active_epoch = committees
        .iter()
        .filter(|c| c.valid_from_height <= height && height <= c.new_orders_through_height)
        .map(|c| c.committee_epoch)
        .max();
    let wanted = match (epoch, active_epoch) {
        (Some(epoch), _) => epoch,
        (None, Some(active)) => active,
        (None, None) => {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "no FastPay v3 committee admits new orders at the current height",
            ))
        }
    };
    let committee = committees
        .iter()
        .find(|c| c.committee_epoch == wanted)
        .cloned()
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!(
                    "{FASTPAY_RECOVERY_COMMITTEE_UNKNOWN_EPOCH}: the ledger holds no FastPay recovery committee for epoch {wanted}"
                ),
            )
        })?;
    committee.validate().map_err(invalid)?;
    let genesis_hash = genesis_hash(genesis);
    if committee.chain_id != genesis.chain_id
        || committee.genesis_hash != genesis_hash
        || committee.protocol_version != genesis.protocol_version
    {
        return Err(invalid(
            "committed FastPay committee does not match local genesis".to_string(),
        ));
    }
    Ok(FastPayRecoveryCommitteeReport {
        schema: FASTPAY_RECOVERY_COMMITTEE_REPORT_SCHEMA.to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash,
        protocol_version: genesis.protocol_version,
        height,
        active: active_epoch == Some(wanted),
        committee,
        policy,
    })
}

/// The wallet's FastPay admission file: exactly `{"committee", "policy"}`, the
/// shape the Mac wallet's `FastPayAdmission.load` reads and its core parses
/// with `deny_unknown_fields`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FastPayAdmissionFile {
    pub committee: postfiat_types::FastPayRecoveryCommitteeV1,
    pub policy: postfiat_types::FastPayRecoveryPolicyV1,
}

/// The fields where a committee and policy differ from the served
/// capabilities (domain, epoch, validator count, quorum, policy).
pub fn fastpay_admission_differences(
    caps: &postfiat_types::FastPayRecoveryCapabilitiesV1,
    committee: &postfiat_types::FastPayRecoveryCommitteeV1,
    policy: &postfiat_types::FastPayRecoveryPolicyV1,
) -> Vec<&'static str> {
    [
        ("domain", caps.domain != committee.certificate_domain()),
        (
            "committee_epoch",
            caps.committee_epoch != committee.committee_epoch,
        ),
        (
            "validator_count",
            caps.validator_count != committee.validators.len(),
        ),
        ("quorum", caps.quorum != committee.quorum),
        ("policy", &caps.policy != policy),
    ]
    .into_iter()
    .filter_map(|(field, differs)| differs.then_some(field))
    .collect()
}

/// Builds the admission file from the active committee and refuses unless it
/// equals what `owned_recovery_capabilities` serves (domain, epoch, validator
/// count, quorum, policy). Both reads share one ordered-commit lock.
pub fn fastpay_admission_export(data_dir: &Path) -> io::Result<FastPayAdmissionFile> {
    let store = NodeStore::new(data_dir);
    let _store_lease = store.transactional_store_lease()?;
    let commit_lock = store.lock_ordered_commit()?;
    let report = fastpay_recovery_committee_locked(&store, None, &commit_lock)?;
    let caps = owned_recovery_capabilities_v3_locked(&store, &commit_lock)?;
    let committee = report.committee;
    let differences = fastpay_admission_differences(&caps, &committee, &report.policy);
    if !differences.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "committed FastPay committee differs from owned_recovery_capabilities in: {}",
                differences.join(", ")
            ),
        ));
    }
    Ok(FastPayAdmissionFile {
        committee,
        policy: report.policy,
    })
}

// Keep the included history test module after every production item in this
// module so strict Clippy can enforce the same module layout as ordinary files.
include!("history.rs");

use postfiat_types::pq_proof_quota::{PqBlockQuota, PqFeeQuote, PqQuotaError};
pub const PQ_OPERATOR_POLICY_REPORT_SCHEMA: &str = "postfiat-pq-operator-policy-v1";
pub const PQ_FEE_RESOURCE_POLICY_REPORT_SCHEMA: &str = "postfiat-pq-fee-resource-policy-v1";
pub const DEFAULT_PQ_ADMISSION_VERIFIER_TIMEOUT_MS: u64 = 5000;
pub const MIN_PQ_ADMISSION_VERIFIER_TIMEOUT_MS: u64 = 500;
pub const MAX_PQ_ADMISSION_VERIFIER_TIMEOUT_MS: u64 = 30000;
pub const DEFAULT_PQ_CONSENSUS_WATCHDOG_WARN_MS: u64 = 1500;
pub const MIN_PQ_CONSENSUS_WATCHDOG_WARN_MS: u64 = 1;
pub const MAX_PQ_CONSENSUS_WATCHDOG_WARN_MS: u64 = 15000;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PqOperatorPolicyOverrides {
    pub consensus_max_verifiers: Option<u64>,
    pub admission_max_verifiers: Option<u64>,
    pub admission_verifier_timeout_ms: Option<u64>,
    pub consensus_watchdog_warn_ms: Option<u64>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct EffectivePqOperatorPolicy {
    pub available_parallelism: u64,
    pub consensus_max_verifiers: u64,
    pub admission_max_verifiers: u64,
    pub admission_verifier_timeout_ms: u64,
    pub consensus_watchdog_warn_ms: u64,
    pub cache_entries_limit: u64,
    pub admission_enabled: bool,
    #[serde(skip)]
    overrides: PqOperatorPolicyOverrides,
}
impl EffectivePqOperatorPolicy {
    /// Keep the original validated settings across a decrease and later increase.
    pub fn for_quota(self, quota: PqBlockQuota) -> Result<Self, PqQuotaError> {
        let mut o = self.overrides;
        let p = quota.max_pq_proofs_per_block;
        o.consensus_max_verifiers = o.consensus_max_verifiers.map(|n| n.min(p));
        o.admission_max_verifiers = o.admission_max_verifiers.map(|n| n.min((p / 2).max(1)));
        let mut policy = resolve_pq_operator_policy(self.available_parallelism, quota, o)?;
        policy.overrides = self.overrides;
        Ok(policy)
    }
}
pub fn resolve_pq_operator_policy(
    available_parallelism: u64,
    quota: PqBlockQuota,
    overrides: PqOperatorPolicyOverrides,
) -> Result<EffectivePqOperatorPolicy, PqQuotaError> {
    let cpu = available_parallelism.max(1);
    let p = quota.max_pq_proofs_per_block;
    let a = (p / 2).max(1);
    let consensus = overrides
        .consensus_max_verifiers
        .unwrap_or((cpu / 2).max(1).min(p));
    let admission = overrides
        .admission_max_verifiers
        .unwrap_or((cpu / 4).clamp(1, 2).min(a));
    let timeout = overrides
        .admission_verifier_timeout_ms
        .unwrap_or(DEFAULT_PQ_ADMISSION_VERIFIER_TIMEOUT_MS);
    let watchdog = overrides
        .consensus_watchdog_warn_ms
        .unwrap_or(DEFAULT_PQ_CONSENSUS_WATCHDOG_WARN_MS);
    if !(1..=16).contains(&p)
        || !(1..=p).contains(&consensus)
        || !(1..=a).contains(&admission)
        || !(MIN_PQ_ADMISSION_VERIFIER_TIMEOUT_MS..=MAX_PQ_ADMISSION_VERIFIER_TIMEOUT_MS)
            .contains(&timeout)
        || !(MIN_PQ_CONSENSUS_WATCHDOG_WARN_MS..=MAX_PQ_CONSENSUS_WATCHDOG_WARN_MS)
            .contains(&watchdog)
    {
        return Err(PqQuotaError::PolicyInvalid);
    }
    Ok(EffectivePqOperatorPolicy {
        available_parallelism: cpu,
        consensus_max_verifiers: consensus,
        admission_max_verifiers: admission,
        admission_verifier_timeout_ms: timeout,
        consensus_watchdog_warn_ms: watchdog,
        cache_entries_limit: 4 * p,
        admission_enabled: cpu > 1,
        overrides,
    })
}

static PQ_POLICY: std::sync::OnceLock<EffectivePqOperatorPolicy> = std::sync::OnceLock::new();
pub(super) fn pq_runtime_policy(
    q: PqBlockQuota,
    quota_active: bool,
) -> Result<EffectivePqOperatorPolicy, PqQuotaError> {
    if let Some(policy) = PQ_POLICY.get() {
        return policy.for_quota(q);
    }
    let mut policy = resolve_pq_operator_policy(pq_cpus(), q, Default::default())?;
    // Local legacy simulation has no validator worker to reserve a CPU for.
    policy.admission_enabled |= !quota_active;
    Ok(policy)
}
fn pq_cpus() -> u64 {
    std::thread::available_parallelism().map_or(1, |n| n.get() as u64)
}

#[derive(Debug, Clone, Serialize)]
pub struct PqPolicySnapshot {
    pub chain_id: String,
    pub genesis_hash: String,
    pub protocol: u32,
    pub finalized_height: u64,
    pub candidate_height: u64,
    #[serde(flatten)]
    pub quota: PqBlockQuota,
    pub quota_active: bool,
    pub pricing_active: bool,
}
#[derive(Debug, Clone, Serialize)]
pub struct PqOperatorPolicyReport {
    pub schema: &'static str,
    #[serde(flatten)]
    pub snapshot: PqPolicySnapshot,
    #[serde(flatten)]
    pub policy: EffectivePqOperatorPolicy,
    pub max_pending_bytes: u64,
    pub max_pending_bytes_per_peer: u64,
    pub queue_lifetime_blocks: u64,
}
#[derive(Debug, Clone, Serialize)]
pub struct PqFeeResourcePolicyReport {
    pub schema: &'static str,
    #[serde(flatten)]
    pub snapshot: PqPolicySnapshot,
    pub internal_units: u64,
    pub shield_units: u64,
    pub exit_units: u64,
    pub account_limit: u64,
    pub frame_limit_bytes: u64,
    pub batch_limit_bytes: u64,
    pub epoch_blocks: u64,
    pub grace_blocks: u64,
    pub reserved_exit_proofs: u64,
    #[serde(flatten)]
    pub quote: PqFeeQuote,
}
fn pq_policy_snapshot(
    s: &crate::asset_orchard_pricing_reads::FinalizedPairSnapshot,
) -> io::Result<PqPolicySnapshot> {
    let chain_id = s.genesis.chain_id.clone();
    let genesis_hash = genesis_hash(&s.genesis);
    let protocol = s.genesis.protocol_version;
    let candidate_height = s
        .tip
        .height
        .checked_add(1)
        .ok_or_else(|| invalid_data(PqQuotaError::MeterOverflow))?;
    let quota_active =
        s.governance
            .pq_quota_active_at(&chain_id, &genesis_hash, protocol, candidate_height);
    let pricing_active =
        s.governance
            .pq_pricing_active_at(&chain_id, &genesis_hash, protocol, candidate_height);
    let quota = s
        .governance
        .pq_block_quota_at(&chain_id, &genesis_hash, protocol, candidate_height)
        .map_err(invalid_data)?;
    Ok(PqPolicySnapshot {
        chain_id,
        genesis_hash,
        protocol,
        finalized_height: s.tip.height,
        candidate_height,
        quota,
        quota_active,
        pricing_active,
    })
}
pub fn build_pq_operator_policy_report(
    path: &Path,
    overrides: PqOperatorPolicyOverrides,
) -> io::Result<PqOperatorPolicyReport> {
    let snapshot = pq_policy_snapshot(
        &crate::asset_orchard_pricing_reads::read_finalized_pair_snapshot(path)?,
    )?;
    let mut policy =
        resolve_pq_operator_policy(pq_cpus(), snapshot.quota, overrides).map_err(invalid_data)?;
    policy.admission_enabled |= !snapshot.quota_active && PQ_POLICY.get().is_none();
    Ok(PqOperatorPolicyReport {
        schema: PQ_OPERATOR_POLICY_REPORT_SCHEMA,
        snapshot,
        policy,
        max_pending_bytes: crate::private_action_admission::MAX_PENDING_BYTES as u64,
        max_pending_bytes_per_peer: crate::private_action_admission::MAX_PENDING_BYTES_PER_PEER
            as u64,
        queue_lifetime_blocks: 64,
    })
}
pub(super) fn pq_snapshot_quote(
    s: &crate::asset_orchard_pricing_reads::FinalizedPairSnapshot,
) -> io::Result<PqFeeQuote> {
    use postfiat_execution::pq_proof_quota::*;
    let snapshot = pq_policy_snapshot(s)?;
    let h = snapshot.candidate_height;
    let pricing = recover_pq_pricing(
        &s.genesis,
        &snapshot.genesis_hash,
        &s.governance,
        &s.shielded,
        h,
    )
    .map_err(invalid_data)?;
    effective_pq_fee_requirements_v1(
        &s.governance,
        h,
        pricing.as_ref(),
        s.governance.pq_congestion_pricing_v1_activation_height(
            &snapshot.chain_id,
            &snapshot.genesis_hash,
            snapshot.protocol,
        ),
    )
    .map_err(invalid_data)
}
pub fn build_pq_fee_resource_policy_report(path: &Path) -> io::Result<PqFeeResourcePolicyReport> {
    use postfiat_types::pq_proof_quota::*;
    let s = crate::asset_orchard_pricing_reads::read_finalized_pair_snapshot(path)?;
    let snapshot = pq_policy_snapshot(&s)?;
    Ok(PqFeeResourcePolicyReport {
        schema: PQ_FEE_RESOURCE_POLICY_REPORT_SCHEMA,
        reserved_exit_proofs: u64::from(snapshot.quota.max_pq_proofs_per_block >= 2),
        snapshot,
        internal_units: PQ_VERIFY_UNITS_INTERNAL,
        shield_units: PQ_VERIFY_UNITS_SHIELD,
        exit_units: PQ_VERIFY_UNITS_EXIT,
        account_limit: consensus_artifacts::pq_account_limit(&s.genesis),
        frame_limit_bytes: PQ_FRAME_LIMIT_BYTES,
        batch_limit_bytes: PQ_BATCH_LIMIT_BYTES,
        epoch_blocks: PQ_FEE_EPOCH_BLOCKS,
        grace_blocks: PQ_FEE_GRACE_BLOCKS,
        quote: pq_snapshot_quote(&s)?,
    })
}
pub fn configure_pq_policy(
    path: &Path,
    flags: &[String],
    install: bool,
) -> Result<PqOperatorPolicyReport, String> {
    let mut o = PqOperatorPolicyOverrides::default();
    for (i, flag) in flags.iter().enumerate() {
        let slot = match flag.as_str() {
            "--pq-consensus-max-verifiers" => &mut o.consensus_max_verifiers,
            "--pq-admission-max-verifiers" => &mut o.admission_max_verifiers,
            "--pq-admission-verifier-timeout-ms" => &mut o.admission_verifier_timeout_ms,
            "--pq-consensus-watchdog-warn-ms" => &mut o.consensus_watchdog_warn_ms,
            _ => continue,
        };
        let value = flags
            .get(i + 1)
            .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|v| *v > 0)
            .ok_or("pq_policy_invalid")?;
        if slot.replace(value).is_some() {
            return Err("pq_policy_invalid".into());
        }
    }
    let report = build_pq_operator_policy_report(path, o).map_err(|e| e.to_string())?;
    if install {
        PQ_POLICY
            .set(
                report
                    .policy
                    .for_quota(report.snapshot.quota)
                    .map_err(|e| e.to_string())?,
            )
            .map_err(|_| "pq_policy_invalid")?;
    }
    Ok(report)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PqProofLatencyMetrics {
    pub height: u64,
    pub view: u64,
    pub proofs: u64,
    pub units: u64,
    pub elapsed_ms: u64,
    pub workers: u64,
    pub cache_hits: u64,
}
pub fn pq_consensus_watchdog_alert(
    policy: &EffectivePqOperatorPolicy,
    metrics: PqProofLatencyMetrics,
) -> Option<PqProofLatencyMetrics> {
    (metrics.elapsed_ms >= policy.consensus_watchdog_warn_ms).then_some(metrics)
}
pub(super) fn record_local_pq_proof_verify_latency(
    store: &NodeStore,
    pq: PqProofLatencyMetrics,
) -> io::Result<()> {
    update_proof_metrics(store, |v| v["pq"] = serde_json::json!(pq))
}
fn update_proof_metrics(
    store: &NodeStore,
    update: impl FnOnce(&mut serde_json::Value),
) -> io::Result<()> {
    static WRITER: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = WRITER
        .lock()
        .map_err(|_| invalid_data(PqQuotaError::LocalUnavailable))?;
    let path = store.data_dir().join(PROOF_LATENCY_METRICS_FILE);
    let mut value: serde_json::Value = match read_json_file(&path, "proof latency metrics") {
        Ok(v) => v,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            serde_json::json!({"schema":PROOF_LATENCY_METRICS_SCHEMA,"last_verify_micros":0,"last_observed_unix_ms":0})
        }
        Err(e) => return Err(e),
    };
    if value["schema"] != PROOF_LATENCY_METRICS_SCHEMA {
        return Err(invalid_data("unsupported proof latency metrics schema"));
    }
    update(&mut value);
    atomic_write(
        path,
        format!(
            "{}\n",
            serde_json::to_string_pretty(&value).map_err(invalid_data)?
        ),
    )
}
