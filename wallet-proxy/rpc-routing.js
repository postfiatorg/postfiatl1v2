'use strict';

const { boundedRead, takeUpstreamPermit } = require('./admission');
const { observe } = require('./fastpay-traffic');
const { verifyTransfer, verifyUnwrap } = require('./fastpay-verification');
const { createRecovery, validateWindow, redemptionActive } = require('./fastpay-recovery');
const { blockHeight } = require('./fastpay-certificate-outbox');
const { isIP } = require('net');
const { rpcTransportError } = require('./rpc-transport-errors');
const {
    parseJsonPreservingUnsafeIntegers,
    parseJsonWithBigInts,
    stringifyJsonWithBigInts,
} = require('./json-exact');

const REPLICA_ID_PATTERN = /^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$/;
const REPLICA_HOSTNAME_PATTERN = /^[A-Za-z0-9](?:[A-Za-z0-9-]{0,61}[A-Za-z0-9])?(?:\.[A-Za-z0-9](?:[A-Za-z0-9-]{0,61}[A-Za-z0-9])?)*$/;

function parseReadReplicas(value) {
    if (value === undefined || value === null) return [];
    if (typeof value !== 'string') {
        throw new Error('invalid RPC_READ_REPLICAS: expected a string');
    }
    return value.split(',')
        .map((part) => part.trim())
        .filter(Boolean)
        .map((part) => {
            const eq = part.indexOf('=');
            if (eq <= 0) {
                throw new Error(`invalid RPC_READ_REPLICAS entry: ${part}`);
            }
            const validatorId = part.slice(0, eq);
            const endpoint = part.slice(eq + 1);
            if (!REPLICA_ID_PATTERN.test(validatorId) || !endpoint || /\s/.test(endpoint)) {
                throw new Error(`invalid RPC_READ_REPLICAS entry: ${part}`);
            }
            let host;
            let portStr;
            if (endpoint.startsWith('[')) {
                const closeBracket = endpoint.indexOf(']');
                if (closeBracket <= 1 || endpoint[closeBracket + 1] !== ':') {
                    throw new Error(`invalid RPC_READ_REPLICAS entry: ${part}`);
                }
                host = endpoint.slice(1, closeBracket);
                if (isIP(host) !== 6) {
                    throw new Error(`invalid RPC_READ_REPLICAS entry: ${part}`);
                }
                portStr = endpoint.slice(closeBracket + 2);
            } else {
                if (endpoint.includes('[') || endpoint.includes(']')) {
                    throw new Error(`invalid RPC_READ_REPLICAS entry: ${part}`);
                }
                const colon = endpoint.lastIndexOf(':');
                if (colon <= 0) {
                    throw new Error(`invalid RPC_READ_REPLICAS entry: ${part}`);
                }
                host = endpoint.slice(0, colon);
                if (
                    !host
                    || host.length > 253
                    || host.includes(':')
                    || (isIP(host) !== 4 && !REPLICA_HOSTNAME_PATTERN.test(host))
                ) {
                    throw new Error(`invalid RPC_READ_REPLICAS entry: ${part}`);
                }
                portStr = endpoint.slice(colon + 1);
            }
            if (!/^[0-9]+$/.test(portStr)) {
                throw new Error(`invalid RPC_READ_REPLICAS entry: ${part}`);
            }
            const port = Number.parseInt(portStr, 10);
            if (!Number.isInteger(port) || port < 1 || port > 65535) {
                throw new Error(`invalid RPC_READ_REPLICAS entry: ${part}`);
            }
            return { validatorId, host, port };
        });
}

function create(runtime) {
    const { A651_ASSET_ID,
A652_ASSET_ID,
ALLOWED_ORIGINS,
ASSET_ORCHARD_ACTION_CLEAR_KEYS,
ASSET_ORCHARD_INGRESS_FILE_SCHEMA,
ASSET_ORCHARD_POOL_ID,
ASSET_ORCHARD_PRIVATE_EGRESS_ACTION_SCHEMA,
ASSET_ORCHARD_PRIVATE_EGRESS_FILE_SCHEMA,
ASSET_ORCHARD_SWAP_ACTION_SCHEMA,
DEFAULT_ASSET_ORCHARD_LOCAL_SERVICE_READINESS_TIMEOUT_MS,
DEFAULT_ASSET_ORCHARD_LOCAL_SERVICE_URL,
DEFAULT_RPC_FLEET,
ENABLE_UPSTREAM_KEEPALIVE,
ETHEREUM_USDC_TOKEN,
FASTPAY_BROADCAST_METHODS,
FASTPAY_CERTIFICATE_FINALITY_ENABLED,
FASTPAY_CERTIFICATE_RETRY_MS,
FASTPAY_FLEET_STATUS_CACHE_MS,
FASTPAY_OWNED_OBJECT_LOOKUP_LIMIT,
FASTPAY_REQUIRE_PRIMARY_SUCCESS,
FASTPAY_ROUTE_RETRY_MS,
FASTPAY_ROUTE_TIMEOUT_MS,
FINALITY_METHODS,
INJECT_RPC_CAPS,
LEGACY_A651_ETH_TOKEN,
LEGACY_A651_UNISWAP_POOL_ID,
LISTEN_PORT,
MAX_TCP_PER_WS,
MAX_WS_MESSAGE_BYTES,
NAVSWAP_CAPABILITIES_SCHEMA,
NAVSWAP_DEVNET_FUNDING_SCHEMA,
NAVSWAP_IDEMPOTENCY_STORE_DEFAULT_PATH,
NAVSWAP_IDEMPOTENCY_STORE_SCHEMA,
NAVSWAP_IDEMPOTENCY_TTL_MS,
NAVSWAP_MAX_LIVE_USD,
NAVSWAP_PRIMARY_MINT_ROUTE_FAMILY,
NAVSWAP_QUOTE_FRESHNESS_TTL_MS,
NAVSWAP_QUOTE_SCHEMA,
NAVSWAP_READINESS_SCHEMA,
NAVSWAP_ROUTE_TRUST_CLASSES,
NAVSWAP_RUN_EVENTS_SCHEMA,
NAVSWAP_RUN_LIST_SCHEMA,
NAVSWAP_RUN_RECEIPTS_SCHEMA,
NAVSWAP_RUN_SCHEMA,
NAVSWAP_RUN_STATUS_SCHEMA,
NAVSWAP_RUN_STORE_DEFAULT_PATH,
NAVSWAP_RUN_STORE_SCHEMA,
NAVSWAP_RUN_STREAM_EVENT_SCHEMA,
NAVSWAP_RUN_STREAM_SCHEMA,
NAVSWAP_SETTLEMENT_RECEIPT_MAX_SNAPSHOT_AGE_BLOCKS,
NAVSWAP_SETTLEMENT_RECEIPT_SAFETY_BLOCKS,
NAVSWAP_TRANSPARENT_PLANNER_INPUTS_SCHEMA,
NAVSWAP_WALLET_ACTION_BATCH_PREPARE_SCHEMA,
NAVSWAP_WALLET_ACTION_PREPARE_SCHEMA,
NAVSWAP_WALLET_ACTION_SCHEMA,
PFUSDC_ASSET_ID,
RPC_CAPS,
RPC_FLEET,
RPC_FLEET_CONFIGURED,
RPC_HOST,
RPC_PORT,
SHIELDED_NAVSWAP_EGRESS_POLICY_ID,
SHIELDED_NAVSWAP_EGRESS_SCHEMA,
SHIELDED_NAVSWAP_INGRESS_SCHEMA,
SHIELDED_NAVSWAP_LIQUIDITY_MODES,
SHIELDED_NAVSWAP_PREFLIGHT_SCHEMA,
SHIELDED_NAVSWAP_QUOTE_SCHEMA,
SHIELDED_NAVSWAP_STATUS_SCHEMA,
SHIELDED_NAVSWAP_SWAP_SCHEMA,
SHIELDED_PRIVATE_KEY_PATTERNS,
SHIELDED_ROUND_TIMEOUT_DEFAULT_MS,
TCP_TIMEOUT_MS,
VAULT_BRIDGE_ALLOCATION_PURPOSE_NAV_SUBSCRIPTION,
VAULT_BRIDGE_ALLOCATION_PURPOSE_SUPPLY,
VAULT_BRIDGE_BUCKET_STATUS_ACTIVE,
VAULT_BRIDGE_RECEIPT_STATUS_COUNTED,
VAULT_BRIDGE_RECIPIENT_SPONSOR_AMOUNT,
VAULT_BRIDGE_RECIPIENT_SPONSOR_MIN_AMOUNT_ATOMS,
VAULT_BRIDGE_RELAY_DEFAULT_ACCOUNT,
VAULT_BRIDGE_RELAY_EXPIRES_AT_HEIGHT,
VAULT_BRIDGE_RELAY_POLICY_HASH,
VAULT_BRIDGE_RELAY_SCHEMA,
VAULT_BRIDGE_RELAY_SOURCE_CHAIN_ID,
VAULT_BRIDGE_RELAY_SOURCE_RPC_URL,
VAULT_BRIDGE_RELAY_TOKEN_ADDRESS,
VAULT_BRIDGE_RELAY_VAULT_ADDRESS,
WALLET_SUBSCRIPTION_INTERVAL_MS,
WALLET_SUBSCRIPTION_MIN_INTERVAL_MS,
WALLET_SUBSCRIPTION_READ_TIMEOUT_MS,
crypto,
execFileAsync,
fastpayCertificateOutbox,
fs,
http,
navswapDevnetFundingUsage,
navswapIdempotencyRecords,
navswapRunStreams,
navswapRuns,
net,
os,
path,
server,
wss } = runtime;
    let { shieldedCertifierLoopState } = runtime;
    const annotateNavswapIdempotency = (...args) => runtime.annotateNavswapIdempotency(...args);
    const assertNoShieldedPrivateMaterial = (...args) => runtime.assertNoShieldedPrivateMaterial(...args);
    const assertVaultBridgeEvidenceMatches = (...args) => runtime.assertVaultBridgeEvidenceMatches(...args);
    const assetIdForNavswapSymbol = (...args) => runtime.assetIdForNavswapSymbol(...args);
    const assetOrchardLocalServiceConfig = (...args) => runtime.assetOrchardLocalServiceConfig(...args);
    const buildNavswapQuoteResponse = (...args) => runtime.buildNavswapQuoteResponse(...args);
    const buildNavswapRunResponse = (...args) => runtime.buildNavswapRunResponse(...args);
    const buildPftlUniswapReceiptVerification = (...args) => runtime.buildPftlUniswapReceiptVerification(...args);
    const buildShieldedCertifiedRoundArgs = (...args) => runtime.buildShieldedCertifiedRoundArgs(...args);
    const buildTransparentNavswapReceiptVerification = (...args) => runtime.buildTransparentNavswapReceiptVerification(...args);
    const buildTransparentNavswapRedeemReceiptVerification = (...args) => runtime.buildTransparentNavswapRedeemReceiptVerification(...args);
    const buildUniswapHandoffQuoteBinding = (...args) => runtime.buildUniswapHandoffQuoteBinding(...args);
    const buildUrl = (...args) => runtime.buildUrl(...args);
    const buildVaultBridgeRelayBundle = (...args) => runtime.buildVaultBridgeRelayBundle(...args);
    const certifiedRoundFailure = (...args) => runtime.certifiedRoundFailure(...args);
    const certifiedRoundHasQuorumCertificate = (...args) => runtime.certifiedRoundHasQuorumCertificate(...args);
    const certifiedRoundHeight = (...args) => runtime.certifiedRoundHeight(...args);
    const certifiedRoundReceipts = (...args) => runtime.certifiedRoundReceipts(...args);
    const certifyShieldedBatchViaWarmLoop = (...args) => runtime.certifyShieldedBatchViaWarmLoop(...args);
    const chooseShieldedCatchUpSource = (...args) => runtime.chooseShieldedCatchUpSource(...args);
    const clearNavswapDevnetFundingUsageForTest = (...args) => runtime.clearNavswapDevnetFundingUsageForTest(...args);
    const clearNavswapIdempotencyForTest = (...args) => runtime.clearNavswapIdempotencyForTest(...args);
    const clearNavswapRunsForTest = (...args) => runtime.clearNavswapRunsForTest(...args);
    const cloneJson = (...args) => runtime.cloneJson(...args);
    const collectShieldedTopologyStatuses = (...args) => runtime.collectShieldedTopologyStatuses(...args);
    const compareNavswapRunsNewestFirst = (...args) => runtime.compareNavswapRunsNewestFirst(...args);
    const completePftlUniswapHandoffRun = (...args) => runtime.completePftlUniswapHandoffRun(...args);
    const completeTransparentNavswapRun = (...args) => runtime.completeTransparentNavswapRun(...args);
    const createNavswapRun = (...args) => runtime.createNavswapRun(...args);
    const createShieldedSwapBatchViaLocalService = (...args) => runtime.createShieldedSwapBatchViaLocalService(...args);
    const currentA652AssetId = (...args) => runtime.currentA652AssetId(...args);
    const ensureVaultBridgeRecipientAccount = (...args) => runtime.ensureVaultBridgeRecipientAccount(...args);
    const executeNavswapAtomicTemplate = (...args) => runtime.executeNavswapAtomicTemplate(...args);
    const executeNavswapCapabilities = (...args) => runtime.executeNavswapCapabilities(...args);
    const executeNavswapDevnetPfusdcFunding = (...args) => runtime.executeNavswapDevnetPfusdcFunding(...args);
    const executeNavswapIdempotentRequest = (...args) => runtime.executeNavswapIdempotentRequest(...args);
    const executeNavswapQuote = (...args) => runtime.executeNavswapQuote(...args);
    const executeNavswapRun = (...args) => runtime.executeNavswapRun(...args);
    const executePftlUniswapHandoffRun = (...args) => runtime.executePftlUniswapHandoffRun(...args);
    const executePftlUniswapWalletQuote = (...args) => runtime.executePftlUniswapWalletQuote(...args);
    const executeShieldedNavswapBalances = (...args) => runtime.executeShieldedNavswapBalances(...args);
    const executeShieldedNavswapEgress = (...args) => runtime.executeShieldedNavswapEgress(...args);
    const executeShieldedNavswapIngress = (...args) => runtime.executeShieldedNavswapIngress(...args);
    const executeShieldedNavswapIngressPreflight = (...args) => runtime.executeShieldedNavswapIngressPreflight(...args);
    const executeShieldedNavswapNoteCapability = (...args) => runtime.executeShieldedNavswapNoteCapability(...args);
    const executeShieldedNavswapProverReadiness = (...args) => runtime.executeShieldedNavswapProverReadiness(...args);
    const executeShieldedNavswapQuote = (...args) => runtime.executeShieldedNavswapQuote(...args);
    const executeShieldedNavswapStatus = (...args) => runtime.executeShieldedNavswapStatus(...args);
    const executeShieldedNavswapSwap = (...args) => runtime.executeShieldedNavswapSwap(...args);
    const executeTransparentNavswapQuote = (...args) => runtime.executeTransparentNavswapQuote(...args);
    const executeTransparentNavswapReadiness = (...args) => runtime.executeTransparentNavswapReadiness(...args);
    const executeTransparentNavswapRun = (...args) => runtime.executeTransparentNavswapRun(...args);
    const executeVaultBridgeRelay = (...args) => runtime.executeVaultBridgeRelay(...args);
    const fetchJsonWithTimeout = (...args) => runtime.fetchJsonWithTimeout(...args);
    const fileMtimeUnixMs = (...args) => runtime.fileMtimeUnixMs(...args);
    const findAssetOrchardActionCleartext = (...args) => runtime.findAssetOrchardActionCleartext(...args);
    const findShieldedPrivateMaterialPaths = (...args) => runtime.findShieldedPrivateMaterialPaths(...args);
    const finishNavswapRun = (...args) => runtime.finishNavswapRun(...args);
    const handleNavswapHttp = (...args) => runtime.handleNavswapHttp(...args);
    const isBadSequenceSubmitResponse = (...args) => runtime.isBadSequenceSubmitResponse(...args);
    const isIssuedAsset = (...args) => runtime.isIssuedAsset(...args);
    const isPftAsset = (...args) => runtime.isPftAsset(...args);
    const isReplayableVaultBridgeRelayDuplicate = (...args) => runtime.isReplayableVaultBridgeRelayDuplicate(...args);
    const jsonHeaders = (...args) => runtime.jsonHeaders(...args);
    const loadNavswapIdempotencyStore = (...args) => runtime.loadNavswapIdempotencyStore(...args);
    const loadNavswapRunStore = (...args) => runtime.loadNavswapRunStore(...args);
    const loadPftlUniswapWalletActionContext = (...args) => runtime.loadPftlUniswapWalletActionContext(...args);
    const loadShieldedTopologyPeers = (...args) => runtime.loadShieldedTopologyPeers(...args);
    const lower = (...args) => runtime.lower(...args);
    const majorityRootAtHeight = (...args) => runtime.majorityRootAtHeight(...args);
    const markStoredNavswapRunInterrupted = (...args) => runtime.markStoredNavswapRunInterrupted(...args);
    const maxMtimeUnixMs = (...args) => runtime.maxMtimeUnixMs(...args);
    const msSpan = (...args) => runtime.msSpan(...args);
    const navswapAccountAssetItems = (...args) => runtime.navswapAccountAssetItems(...args);
    const navswapAccountBalanceAtoms = (...args) => runtime.navswapAccountBalanceAtoms(...args);
    const navswapActionAutoPlanRequested = (...args) => runtime.navswapActionAutoPlanRequested(...args);
    const navswapActionPrepareError = (...args) => runtime.navswapActionPrepareError(...args);
    const navswapAllocationRemainingAtoms = (...args) => runtime.navswapAllocationRemainingAtoms(...args);
    const navswapAssetInfoAsset = (...args) => runtime.navswapAssetInfoAsset(...args);
    const navswapAssetInfoIssuer = (...args) => runtime.navswapAssetInfoIssuer(...args);
    const navswapAssetIssuer = (...args) => runtime.navswapAssetIssuer(...args);
    const navswapAssetPrecision = (...args) => runtime.navswapAssetPrecision(...args);
    const navswapAsyncRunRequested = (...args) => runtime.navswapAsyncRunRequested(...args);
    const navswapBridgeConfig = (...args) => runtime.navswapBridgeConfig(...args);
    const navswapCapabilities = (...args) => runtime.navswapCapabilities(...args);
    const navswapCompletionConsumerIds = (...args) => runtime.navswapCompletionConsumerIds(...args);
    const navswapCompletionOperationTemplate = (...args) => runtime.navswapCompletionOperationTemplate(...args);
    const navswapCompletionSubmittedChainId = (...args) => runtime.navswapCompletionSubmittedChainId(...args);
    const navswapCompletionSubmittedSequence = (...args) => runtime.navswapCompletionSubmittedSequence(...args);
    const navswapConsumerMatchesRecipient = (...args) => runtime.navswapConsumerMatchesRecipient(...args);
    const navswapDecimalAmountToAtoms = (...args) => runtime.navswapDecimalAmountToAtoms(...args);
    const navswapDevnetFundingUsageSnapshot = (...args) => runtime.navswapDevnetFundingUsageSnapshot(...args);
    const navswapDevnetFundingWindowUsage = (...args) => runtime.navswapDevnetFundingWindowUsage(...args);
    const navswapDevnetPfusdcFundingConfig = (...args) => runtime.navswapDevnetPfusdcFundingConfig(...args);
    const navswapFreshnessFromBody = (...args) => runtime.navswapFreshnessFromBody(...args);
    const navswapFreshnessPayload = (...args) => runtime.navswapFreshnessPayload(...args);
    const navswapHashHexDomain = (...args) => runtime.navswapHashHexDomain(...args);
    const navswapIdempotencyHashBody = (...args) => runtime.navswapIdempotencyHashBody(...args);
    const navswapIdempotencyKeyFromRequest = (...args) => runtime.navswapIdempotencyKeyFromRequest(...args);
    const navswapIdempotencyStorePath = (...args) => runtime.navswapIdempotencyStorePath(...args);
    const navswapIdempotencyStoreSnapshot = (...args) => runtime.navswapIdempotencyStoreSnapshot(...args);
    const navswapInferTrustClass = (...args) => runtime.navswapInferTrustClass(...args);
    const navswapListLimit = (...args) => runtime.navswapListLimit(...args);
    const navswapNativeAccountBalanceAtoms = (...args) => runtime.navswapNativeAccountBalanceAtoms(...args);
    const navswapNavRedemptionId = (...args) => runtime.navswapNavRedemptionId(...args);
    const navswapNormalizeTrustClass = (...args) => runtime.navswapNormalizeTrustClass(...args);
    const navswapPftlUniswapControlledAttestationTxHash = (...args) => runtime.navswapPftlUniswapControlledAttestationTxHash(...args);
    const navswapPftlUniswapDefaultDeadlineSeconds = (...args) => runtime.navswapPftlUniswapDefaultDeadlineSeconds(...args);
    const navswapPftlUniswapDefaultEthereumRecipient = (...args) => runtime.navswapPftlUniswapDefaultEthereumRecipient(...args);
    const navswapPftlUniswapDefaultRefundDelayBlocks = (...args) => runtime.navswapPftlUniswapDefaultRefundDelayBlocks(...args);
    const navswapPftlUniswapDestinationHeights = (...args) => runtime.navswapPftlUniswapDestinationHeights(...args);
    const navswapPftlUniswapPacketHash = (...args) => runtime.navswapPftlUniswapPacketHash(...args);
    const navswapPftlUniswapRouteRow = (...args) => runtime.navswapPftlUniswapRouteRow(...args);
    const navswapPlannerCurrentHeight = (...args) => runtime.navswapPlannerCurrentHeight(...args);
    const navswapPlannerError = (...args) => runtime.navswapPlannerError(...args);
    const navswapPlannerNumber = (...args) => runtime.navswapPlannerNumber(...args);
    const navswapPlannerPositiveNumber = (...args) => runtime.navswapPlannerPositiveNumber(...args);
    const navswapPlannerRemainingAtoms = (...args) => runtime.navswapPlannerRemainingAtoms(...args);
    const navswapPrimaryMintIntentFields = (...args) => runtime.navswapPrimaryMintIntentFields(...args);
    const navswapProofIsFresh = (...args) => runtime.navswapProofIsFresh(...args);
    const navswapRandomHex = (...args) => runtime.navswapRandomHex(...args);
    const navswapReceiptFreshness = (...args) => runtime.navswapReceiptFreshness(...args);
    const navswapRedeemCompletionOperationTemplate = (...args) => runtime.navswapRedeemCompletionOperationTemplate(...args);
    const navswapRequiredVaultBridgeSettlementAtoms = (...args) => runtime.navswapRequiredVaultBridgeSettlementAtoms(...args);
    const navswapRouteFromBody = (...args) => runtime.navswapRouteFromBody(...args);
    const navswapRoutePrivacy = (...args) => runtime.navswapRoutePrivacy(...args);
    const navswapRpcRead = (...args) => runtime.navswapRpcRead(...args);
    const navswapRunEvents = (...args) => runtime.navswapRunEvents(...args);
    const navswapRunIsTerminal = (...args) => runtime.navswapRunIsTerminal(...args);
    const navswapRunList = (...args) => runtime.navswapRunList(...args);
    const navswapRunPublic = (...args) => runtime.navswapRunPublic(...args);
    const navswapRunReceipts = (...args) => runtime.navswapRunReceipts(...args);
    const navswapRunSortTime = (...args) => runtime.navswapRunSortTime(...args);
    const navswapRunStorePath = (...args) => runtime.navswapRunStorePath(...args);
    const navswapRunStoreSnapshot = (...args) => runtime.navswapRunStoreSnapshot(...args);
    const navswapRunStreamSnapshot = (...args) => runtime.navswapRunStreamSnapshot(...args);
    const navswapSafeU64Number = (...args) => runtime.navswapSafeU64Number(...args);
    const navswapSettlementReceiptFreshnessConfig = (...args) => runtime.navswapSettlementReceiptFreshnessConfig(...args);
    const navswapSettlementReceiptHash = (...args) => runtime.navswapSettlementReceiptHash(...args);
    const navswapStableJson = (...args) => runtime.navswapStableJson(...args);
    const navswapSubscriptionId = (...args) => runtime.navswapSubscriptionId(...args);
    const navswapTransparentOperatorConfig = (...args) => runtime.navswapTransparentOperatorConfig(...args);
    const navswapTrustlessFinalityAgreement = (...args) => runtime.navswapTrustlessFinalityAgreement(...args);
    const navswapTruthyParam = (...args) => runtime.navswapTruthyParam(...args);
    const navswapUniswapBetaRouteState = (...args) => runtime.navswapUniswapBetaRouteState(...args);
    const navswapValidateIdempotencyKey = (...args) => runtime.navswapValidateIdempotencyKey(...args);
    const navswapValuationUnitScale = (...args) => runtime.navswapValuationUnitScale(...args);
    const navswapWalletActionBatchItems = (...args) => runtime.navswapWalletActionBatchItems(...args);
    const navswapWalletActionId = (...args) => runtime.navswapWalletActionId(...args);
    const newNavswapRunId = (...args) => runtime.newNavswapRunId(...args);
    const normalizeAtomicTemplateParams = (...args) => runtime.normalizeAtomicTemplateParams(...args);
    const normalizePftlUniswapPacketStatus = (...args) => runtime.normalizePftlUniswapPacketStatus(...args);
    const normalizeShieldedKey = (...args) => runtime.normalizeShieldedKey(...args);
    const normalizeShieldedLiquidityMode = (...args) => runtime.normalizeShieldedLiquidityMode(...args);
    const normalizeStoredNavswapIdempotencyRecord = (...args) => runtime.normalizeStoredNavswapIdempotencyRecord(...args);
    const normalizeStoredNavswapRun = (...args) => runtime.normalizeStoredNavswapRun(...args);
    const normalizeVaultBridgeAddress = (...args) => runtime.normalizeVaultBridgeAddress(...args);
    const normalizeVaultBridgeBytes32 = (...args) => runtime.normalizeVaultBridgeBytes32(...args);
    const normalizeVaultBridgeTxHash = (...args) => runtime.normalizeVaultBridgeTxHash(...args);
    const originAllowed = (...args) => runtime.originAllowed(...args);
    const parseAtomicInteger = (...args) => runtime.parseAtomicInteger(...args);
    const parseNavswapActionInteger = (...args) => runtime.parseNavswapActionInteger(...args);
    const parseNavswapDisplayOrAtomAmount = (...args) => runtime.parseNavswapDisplayOrAtomAmount(...args);
    const parseNavswapEvmAddress = (...args) => runtime.parseNavswapEvmAddress(...args);
    const parseNavswapHexId = (...args) => runtime.parseNavswapHexId(...args);
    const parseNavswapWalletAddress = (...args) => runtime.parseNavswapWalletAddress(...args);
    const parseRpcFleet = (...args) => runtime.parseRpcFleet(...args);
    const parseShieldedPrivateEgressJson = (...args) => runtime.parseShieldedPrivateEgressJson(...args);
    const parseShieldedSwapActionJson = (...args) => runtime.parseShieldedSwapActionJson(...args);
    const parseUniswapHandoffBytes32 = (...args) => runtime.parseUniswapHandoffBytes32(...args);
    const parseUniswapHandoffPositiveInteger = (...args) => runtime.parseUniswapHandoffPositiveInteger(...args);
    const persistNavswapIdempotencyRecord = (...args) => runtime.persistNavswapIdempotencyRecord(...args);
    const persistNavswapRun = (...args) => runtime.persistNavswapRun(...args);
    const pftlUniswapCompletionError = (...args) => runtime.pftlUniswapCompletionError(...args);
    const pftlUniswapCompletionQuote = (...args) => runtime.pftlUniswapCompletionQuote(...args);
    const pftlUniswapPreparedAction = (...args) => runtime.pftlUniswapPreparedAction(...args);
    const planTransparentNavswapWalletActions = (...args) => runtime.planTransparentNavswapWalletActions(...args);
    const preflightNavswapPreparedActionFees = (...args) => runtime.preflightNavswapPreparedActionFees(...args);
    const prepareNavswapWalletAction = (...args) => runtime.prepareNavswapWalletAction(...args);
    const prepareNavswapWalletActionBatch = (...args) => runtime.prepareNavswapWalletActionBatch(...args);
    const prepareNavswapWalletNavRedeemAtNavAction = (...args) => runtime.prepareNavswapWalletNavRedeemAtNavAction(...args);
    const prepareNavswapWalletNavSubscriptionAllocateAction = (...args) => runtime.prepareNavswapWalletNavSubscriptionAllocateAction(...args);
    const preparePftlUniswapWalletActionBatch = (...args) => runtime.preparePftlUniswapWalletActionBatch(...args);
    const presentEnv = (...args) => runtime.presentEnv(...args);
    const presentPositiveSafeIntegerEnv = (...args) => runtime.presentPositiveSafeIntegerEnv(...args);
    const pruneNavswapIdempotencyRecords = (...args) => runtime.pruneNavswapIdempotencyRecords(...args);
    const publishNavswapRunUpdate = (...args) => runtime.publishNavswapRunUpdate(...args);
    const readJsonBody = (...args) => runtime.readJsonBody(...args);
    const readNavswapKeyFileAddress = (...args) => runtime.readNavswapKeyFileAddress(...args);
    const recordNavswapRunEvent = (...args) => runtime.recordNavswapRunEvent(...args);
    const releaseNavswapDevnetFundingUsage = (...args) => runtime.releaseNavswapDevnetFundingUsage(...args);
    const removeNavswapRunStreamSubscriber = (...args) => runtime.removeNavswapRunStreamSubscriber(...args);
    const reserveNavswapDevnetFundingUsage = (...args) => runtime.reserveNavswapDevnetFundingUsage(...args);
    const routedRpcRead = (...args) => runtime.routedRpcRead(...args);
    const runShieldedLaggardCatchUp = (...args) => runtime.runShieldedLaggardCatchUp(...args);
    const runShieldedRpcCatchUp = (...args) => runtime.runShieldedRpcCatchUp(...args);
    const sanitizeNavswapRunRequest = (...args) => runtime.sanitizeNavswapRunRequest(...args);
    const selectNavswapIssuedSettlementSource = (...args) => runtime.selectNavswapIssuedSettlementSource(...args);
    const selectTransparentRedeemSettlementAllocation = (...args) => runtime.selectTransparentRedeemSettlementAllocation(...args);
    const sendJson = (...args) => runtime.sendJson(...args);
    const sendNavswapRunStream = (...args) => runtime.sendNavswapRunStream(...args);
    const shellQuote = (...args) => runtime.shellQuote(...args);
    const shieldedBatchExplicitActionIds = (...args) => runtime.shieldedBatchExplicitActionIds(...args);
    const shieldedCatchUpLaggards = (...args) => runtime.shieldedCatchUpLaggards(...args);
    const shieldedCatchUpSourceCandidates = (...args) => runtime.shieldedCatchUpSourceCandidates(...args);
    const shieldedCertifiedRoundEnv = (...args) => runtime.shieldedCertifiedRoundEnv(...args);
    const shieldedCertifierLoopBatchFile = (...args) => runtime.shieldedCertifierLoopBatchFile(...args);
    const shieldedCertifierLoopStartHeight = (...args) => runtime.shieldedCertifierLoopStartHeight(...args);
    const shieldedConvergenceSummary = (...args) => runtime.shieldedConvergenceSummary(...args);
    const shieldedEarlyQuorumEnabled = (...args) => runtime.shieldedEarlyQuorumEnabled(...args);
    const shieldedIngressSupportedAsset = (...args) => runtime.shieldedIngressSupportedAsset(...args);
    const shieldedLaggardCatchUpConfig = (...args) => runtime.shieldedLaggardCatchUpConfig(...args);
    const shieldedLiquidityModeLabel = (...args) => runtime.shieldedLiquidityModeLabel(...args);
    const shieldedNavswapEgressConfig = (...args) => runtime.shieldedNavswapEgressConfig(...args);
    const shieldedNavswapIngressConfig = (...args) => runtime.shieldedNavswapIngressConfig(...args);
    const shieldedNavswapQuoteConfig = (...args) => runtime.shieldedNavswapQuoteConfig(...args);
    const shieldedNavswapSwapConfig = (...args) => runtime.shieldedNavswapSwapConfig(...args);
    const shieldedPrivateEgressDisclosureFields = (...args) => runtime.shieldedPrivateEgressDisclosureFields(...args);
    const shieldedPrivateEgressDisclosureHash = (...args) => runtime.shieldedPrivateEgressDisclosureHash(...args);
    const shieldedQuoteAssetByInput = (...args) => runtime.shieldedQuoteAssetByInput(...args);
    const shieldedQuoteFromSubmitBody = (...args) => runtime.shieldedQuoteFromSubmitBody(...args);
    const shieldedQuotePairEnabled = (...args) => runtime.shieldedQuotePairEnabled(...args);
    const shieldedQuotePolicyHash = (...args) => runtime.shieldedQuotePolicyHash(...args);
    const shieldedRemoteDataDir = (...args) => runtime.shieldedRemoteDataDir(...args);
    const shieldedRemoteWorkDir = (...args) => runtime.shieldedRemoteWorkDir(...args);
    const shieldedRoundBatchIds = (...args) => runtime.shieldedRoundBatchIds(...args);
    const shieldedRoundPhaseTimings = (...args) => runtime.shieldedRoundPhaseTimings(...args);
    const shieldedRoundReceiptIds = (...args) => runtime.shieldedRoundReceiptIds(...args);
    const shieldedSwapProxyTimingReport = (...args) => runtime.shieldedSwapProxyTimingReport(...args);
    const signAndSubmitNavswapOperatorAssetTransaction = (...args) => runtime.signAndSubmitNavswapOperatorAssetTransaction(...args);
    const signAndSubmitVaultBridgeRecipientSponsor = (...args) => runtime.signAndSubmitVaultBridgeRecipientSponsor(...args);
    const signAndSubmitVaultBridgeRelayOperation = (...args) => runtime.signAndSubmitVaultBridgeRelayOperation(...args);
    const sseHeaders = (...args) => runtime.sseHeaders(...args);
    const startShieldedCertifierLoop = (...args) => runtime.startShieldedCertifierLoop(...args);
    const swapAtomicTemplateParams = (...args) => runtime.swapAtomicTemplateParams(...args);
    const transparentCompletionError = (...args) => runtime.transparentCompletionError(...args);
    const transparentCompletionPreparedAction = (...args) => runtime.transparentCompletionPreparedAction(...args);
    const transparentCompletionQuote = (...args) => runtime.transparentCompletionQuote(...args);
    const transparentCompletionStage = (...args) => runtime.transparentCompletionStage(...args);
    const transparentCompletionSubmission = (...args) => runtime.transparentCompletionSubmission(...args);
    const transparentCompletionWalletResult = (...args) => runtime.transparentCompletionWalletResult(...args);
    const validateNavswapPlannerMarketStatus = (...args) => runtime.validateNavswapPlannerMarketStatus(...args);
    const validateShieldedCertifierLoopReportForBatch = (...args) => runtime.validateShieldedCertifierLoopReportForBatch(...args);
    const validateShieldedEgressSubmit = (...args) => runtime.validateShieldedEgressSubmit(...args);
    const validateShieldedIngressPayload = (...args) => runtime.validateShieldedIngressPayload(...args);
    const validateShieldedPrivateEgressFile = (...args) => runtime.validateShieldedPrivateEgressFile(...args);
    const validateShieldedSwapAction = (...args) => runtime.validateShieldedSwapAction(...args);
    const validateShieldedSwapSubmit = (...args) => runtime.validateShieldedSwapSubmit(...args);
    const vaultBridgeAccountAssets = (...args) => runtime.vaultBridgeAccountAssets(...args);
    const vaultBridgeBodyTxHash = (...args) => runtime.vaultBridgeBodyTxHash(...args);
    const vaultBridgeEvidenceFromPlan = (...args) => runtime.vaultBridgeEvidenceFromPlan(...args);
    const vaultBridgeExpectedField = (...args) => runtime.vaultBridgeExpectedField(...args);
    const vaultBridgePftlAccountExists = (...args) => runtime.vaultBridgePftlAccountExists(...args);
    const vaultBridgeRelayConfig = (...args) => runtime.vaultBridgeRelayConfig(...args);
    const verifyAtomicTemplateResult = (...args) => runtime.verifyAtomicTemplateResult(...args);
    const verifyAtomicTemplateSymmetry = (...args) => runtime.verifyAtomicTemplateSymmetry(...args);
    const verifyPftlUniswapExportPacket = (...args) => runtime.verifyPftlUniswapExportPacket(...args);
    const verifyPftlUniswapWalletCompletionInput = (...args) => runtime.verifyPftlUniswapWalletCompletionInput(...args);
    const verifyTransparentNavRedeemSettlement = (...args) => runtime.verifyTransparentNavRedeemSettlement(...args);
    const verifyTransparentNavSubscriptionAllocation = (...args) => runtime.verifyTransparentNavSubscriptionAllocation(...args);
    const verifyTransparentWalletCompletionInput = (...args) => runtime.verifyTransparentWalletCompletionInput(...args);
    const writeSseEvent = (...args) => runtime.writeSseEvent(...args);

    function isFinalityMethod(method) {
        return FINALITY_METHODS.has(method);
    }

    function isFastpayBroadcastMethod(method) {
        return FASTPAY_BROADCAST_METHODS.has(method);
    }

    function bftQuorumThreshold(validatorCount) {
        return Math.floor((validatorCount * 2) / 3) + 1;
    }

    function sleep(ms) {
        return new Promise((resolve) => setTimeout(resolve, ms));
    }

    function createBeforeWriteError(error) {
        if (error && typeof error === 'object' && error.beforeWrite === true) {
            return error;
        }
        const copy = new Error(error?.message || String(error));
        if (error?.code !== undefined) copy.code = error.code;
        if (error?.transportClass !== undefined) copy.transportClass = error.transportClass;
        copy.beforeWrite = true;
        return copy;
    }

    function rpcTcpRequestOneShotLine(host, port, request, timeoutMs = TCP_TIMEOUT_MS) {
        return new Promise((resolve, reject) => {
            const tcp = net.connect(port, host);
            let buffer = '';
            let settled = false;
            let tcpClosed = false;
            let wrote = false;
            let traffic;
            const timer = setTimeout(() => {
                if (!settled && !tcpClosed) {
                    settled = true;
                    tcp.destroy();
                    const timeoutError = rpcTransportError('rpc_timeout', `RPC timeout from ${host}:${port}`);
                    reject(wrote ? timeoutError : createBeforeWriteError(timeoutError));
                }
            }, timeoutMs);

            tcp.on('connect', () => {
                wrote = true;
                const frame = stringifyJsonWithBigInts(request) + '\n';
                tcp.write(frame);
                traffic = observe(request, frame);
            });
            tcp.on('data', (chunk) => {
                traffic?.read(chunk);
                buffer += chunk.toString('utf8');
                const idx = buffer.indexOf('\n');
                if (idx < 0) return;
                const line = buffer.slice(0, idx).trim();
                if (!line || settled) return;
                settled = true;
                clearTimeout(timer);
                tcp.end();
                if (responseIdMismatch(request, line)) {
                    reject(rpcTransportError('rpc_response_id_mismatch', `RPC response id mismatch from ${host}:${port}`));
                    return;
                }
                traffic?.finish(true);
                traffic = null;
                resolve(underRequestId(request, line));
            });
            tcp.on('error', (e) => {
                if (!settled) {
                    settled = true;
                    clearTimeout(timer);
                    reject(wrote ? e : createBeforeWriteError(e));
                }
            });
            tcp.on('close', () => {
                traffic?.finish(false);
                tcpClosed = true;
                if (!settled) {
                    settled = true;
                    clearTimeout(timer);
                    const closedError = rpcTransportError('rpc_connection_closed', `RPC connection closed by ${host}:${port}`);
                    reject(wrote ? closedError : createBeforeWriteError(closedError));
                }
            });
        });
    }

    function upstreamEndpointKey(host, port, channel = 'default') {
        return `${channel}|${host}:${port}`;
    }

    // rpc-serve closes a keep-alive connection after this many requests
    // (RPC_SERVE_MAX_REQUESTS_PER_CONNECTION, crates/node/src/rpc_cli.rs:213).
    // Keep the two equal: the proxy retires its socket on the last response
    // so a queued request never races the node's FIN.
    const UPSTREAM_MAX_REQUESTS_PER_CONNECTION = 64;
    // rpc-serve drops a connection idle for min(--timeout-ms, 30 s)
    // (RPC_SERVE_CONNECTION_READ_TIMEOUT_MS, crates/node/src/rpc_cli.rs:211).
    // A socket idle this long is retired before reuse instead of racing that close.
    const UPSTREAM_IDLE_RETIRE_MS = Number.isFinite(runtime.UPSTREAM_IDLE_RETIRE_MS)
        ? runtime.UPSTREAM_IDLE_RETIRE_MS : 25_000;
    const upstreamClockMs = typeof runtime.upstreamClockMs === 'function' ? runtime.upstreamClockMs : Date.now;
    // A wallet's finality submit holds its connection until the block is final.
    // These run side by side on up to this many connections per validator: the
    // validator loop takes them in turn under its mempool lock and serves each
    // in its own thread, without a worker process. Worker-served reads keep one
    // connection per channel, because rpc-serve refuses, rather than queues, a
    // caller's fifth worker-served read at once (DEFAULT_RPC_CHILD_DISPATCH_PER_PEER,
    // crates/node/src/rpc_cli.rs). Allow one extra apply lane and one per
    // channel of rpc-serve's 64 connections for all its clients
    // (MAX_RPC_SERVE_ACTIVE_CONNECTIONS, crates/node/src/main_parts/cli_dispatch.rs).
    const FINALITY_UPSTREAM_CHANNEL = 'finality';
    const FINALITY_CONNECTIONS_PER_VALIDATOR = Number.isInteger(runtime.FINALITY_CONNECTIONS_PER_VALIDATOR)
        && runtime.FINALITY_CONNECTIONS_PER_VALIDATOR >= 1 ? runtime.FINALITY_CONNECTIONS_PER_VALIDATOR : 4;
    // A request waits at most this long for a free connection or for the
    // mempool submit gate before it moves to the next validator unwritten;
    // the web wallet gives up on a submit after 30 s.
    const UPSTREAM_WAIT_MS = Number.isFinite(runtime.UPSTREAM_WAIT_MS) && runtime.UPSTREAM_WAIT_MS > 0
        ? runtime.UPSTREAM_WAIT_MS : 10_000;
    // At most this many requests wait for one validator's finality connections.
    // Each holds one of the proxy's mutation slots, so the bound is not reached
    // while WALLET_PROXY_MUTATION_CONCURRENCY stays below it.
    const UPSTREAM_WAIT_LIMIT = 64;
    // An extra finality connection idle this long is closed; one stays open.
    const UPSTREAM_SPARE_IDLE_MS = Number.isFinite(runtime.UPSTREAM_SPARE_IDLE_MS)
        ? runtime.UPSTREAM_SPARE_IDLE_MS : 5_000;
    // rpc-serve admits a plain mempool submit only while no other mempool change
    // holds its lock (try_lock, `rpc_mempool_mutation_busy`,
    // crates/node/src/atomic_swap_rpc_server.rs), while a finality submit on the
    // validator loop waits for that lock. So a plain submit never runs beside
    // another submit from this proxy to the same validator, as when one
    // connection carried them all; finality submits may run side by side. The
    // two lists together are rpc-serve's is_mempool_submit_signed_method.
    const FINALITY_MEMPOOL_SUBMIT_METHODS = new Set([
        'mempool_submit_signed_transfer_finality',
        'mempool_submit_signed_payment_v2_finality',
        'mempool_submit_signed_asset_transaction_finality',
        'mempool_submit_signed_atomic_swap_transaction_finality',
        'mempool_submit_fastlane_primary_finality',
        'mempool_submit_signed_escrow_transaction_finality',
        'mempool_submit_signed_offer_transaction_finality',
        'mempool_submit_signed_nft_transaction_finality',
    ]);
    const PLAIN_MEMPOOL_SUBMIT_METHODS = new Set([
        'consensus_v2_timeout_vote',
        'mempool_submit_signed_transfer',
        'mempool_submit_signed_payment_v2',
        'mempool_submit_signed_asset_transaction',
        'mempool_submit_signed_atomic_swap_transaction',
        'mempool_submit_fastlane_primary',
        'mempool_submit_signed_escrow_transaction',
        'mempool_submit_signed_nft_transaction',
        'mempool_submit_signed_offer_transaction',
        'shield_batch_finality',
    ]);

    // A response must answer the request it is matched to. rpc-serve echoes
    // every request id, so a response naming another id means the stream no
    // longer pairs requests with responses. Requests without a string id and
    // responses without an id are not checked; an unparsable line is left to
    // the caller.
    function responseIdMismatch(request, line) {
        if (typeof request?.id !== 'string') return false;
        try {
            const response = JSON.parse(line);
            return response !== null && typeof response === 'object'
                && Object.prototype.hasOwnProperty.call(response, 'id') && response.id !== request.id
                && !nodePlaceholderError(response);
        } catch (_) {
            return false;
        }
    }

    // rpc-serve answers a request it could not read whole (an id over its
    // bound, a parse error) under its placeholder id `remote-N`, in order on
    // the same connection: that is the node's error for this request.
    function nodePlaceholderError(response) {
        return response.ok === false && response.error !== null && typeof response.error === 'object'
            && typeof response.id === 'string' && /^remote-[0-9]+$/.test(response.id);
    }

    // The node's error line, under the id of the request it answers.
    function underRequestId(request, line) {
        if (typeof request?.id !== 'string') return line;
        try {
            const response = parseJsonWithBigInts(line);
            if (response === null || typeof response !== 'object' || !nodePlaceholderError(response)) return line;
            return stringifyJsonWithBigInts({ ...response, id: request.id });
        } catch (_) {
            return line;
        }
    }

    class UpstreamRpcConnection {
        constructor(host, port) {
            this.host = host;
            this.port = port;
            this.socket = null;
            this.buffer = '';
            this.queue = [];
            this.current = null;
            this.connecting = false;
            this.connectTimer = null;
            this.completedRequests = 0;
            this.lastActivityMs = 0;
        }

        requestLine(request, timeoutMs = TCP_TIMEOUT_MS) {
            return new Promise((resolve, reject) => {
                this.queue.push({ request, timeoutMs, resolve, reject, timer: null });
                this._processQueue();
            });
        }

        // Connect without sending a probe on a mutation channel. Never
        // retire a socket carrying a request, or replay a written mutation.
        preconnect() {
            if (!this.isIdle()) return;
            if (this._socketReady() && upstreamClockMs() - this.lastActivityMs < UPSTREAM_IDLE_RETIRE_MS) return;
            this._connect();
        }

        close() {
            this._rejectCurrentAndQueue(rpcTransportError('rpc_connection_closed', `RPC connection closed for ${this.host}:${this.port}`), false);
            this._clearConnectTimer();
            if (this.socket) {
                this.socket.destroy();
            }
            this.socket = null;
            this.buffer = '';
            this.connecting = false;
        }

        isIdle() {
            return !this.current && this.queue.length === 0 && !this.connecting;
        }

        _socketReady() {
            return this.socket && !this.socket.destroyed && this.socket.readyState === 'open';
        }

        _clearConnectTimer() {
            if (this.connectTimer) clearTimeout(this.connectTimer);
            this.connectTimer = null;
        }

        // Drop a socket that carries no request. Its later events are ignored,
        // and nothing written on it is ever resent.
        _retire(socket) {
            if (this.socket === socket) {
                this._clearConnectTimer();
                this.socket = null;
                this.buffer = '';
                this.connecting = false;
            }
            socket.destroy();
        }

        _processQueue() {
            if (this.current || this.queue.length === 0) return;
            if (this._socketReady() && upstreamClockMs() - this.lastActivityMs >= UPSTREAM_IDLE_RETIRE_MS) {
                this._retire(this.socket);
            }
            if (!this._socketReady()) {
                this._connect();
                return;
            }
            const item = this.queue.shift();
            this.current = item;
            item.timer = setTimeout(() => {
                if (this.current === item) {
                    item.traffic?.finish(false);
                    item.reject(rpcTransportError('rpc_timeout', `RPC timeout from ${this.host}:${this.port}`));
                    this.current = null;
                    this.close();
                }
            }, item.timeoutMs);
            try {
                const frame = stringifyJsonWithBigInts(item.request) + '\n';
                this.socket.write(frame);
                item.traffic = observe(item.request, frame);
            } catch (error) {
                clearTimeout(item.timer);
                this.current = null;
                item.reject(error);
                this.close();
            }
        }

        _connect() {
            if (this.connecting) return;
            // A half-closed socket being replaced is destroyed, not left to linger.
            if (this.socket) this._retire(this.socket);
            this.connecting = true;
            this.buffer = '';
            const socket = net.connect(this.port, this.host);
            this.socket = socket;
            this.completedRequests = 0;
            // The request timer starts only once a request is written, so the
            // connect itself is bounded by the same timeout.
            const connectTimeoutMs = this.queue[0]?.timeoutMs ?? TCP_TIMEOUT_MS;
            this.connectTimer = setTimeout(() => {
                this.connectTimer = null;
                if (this.socket === socket && this.connecting) {
                    this._handleDisconnect(rpcTransportError('rpc_timeout', `RPC connect timeout to ${this.host}:${this.port}`), socket);
                }
            }, connectTimeoutMs);
            socket.setKeepAlive(true);
            socket.on('connect', () => {
                if (this.socket !== socket) return;
                this._clearConnectTimer();
                this.connecting = false;
                this.lastActivityMs = upstreamClockMs();
                this._processQueue();
            });
            socket.on('data', (chunk) => {
                if (this.socket !== socket) return;
                this.current?.traffic?.read(chunk);
                this.buffer += chunk.toString('utf8');
                let idx;
                while (this.socket === socket && (idx = this.buffer.indexOf('\n')) >= 0) {
                    const line = this.buffer.slice(0, idx).trim();
                    this.buffer = this.buffer.slice(idx + 1);
                    if (!line) continue;
                    const item = this.current;
                    if (!item) {
                        this.close();
                        return;
                    }
                    clearTimeout(item.timer);
                    this.current = null;
                    this.lastActivityMs = upstreamClockMs();
                    const mismatch = responseIdMismatch(item.request, line);
                    item.traffic?.finish(!mismatch);
                    if (mismatch) {
                        // The stream no longer pairs requests with responses:
                        // refuse this one and continue the queue on a new socket.
                        item.reject(rpcTransportError('rpc_response_id_mismatch', `RPC response id mismatch from ${this.host}:${this.port}`));
                        this._retire(socket);
                        this._processQueue();
                        return;
                    }
                    const answered = underRequestId(item.request, line);
                    item.resolve(answered);
                    // The node may send more than one placeholder reply for a line
                    // it could not read whole: retire the socket after one, so no
                    // later reply is paired one request behind.
                    if (answered !== line) {
                        this._retire(socket);
                        this._processQueue();
                        return;
                    }
                    // Retire this socket on the node's last response before a
                    // queued request can race its FIN. No submitted request is
                    // replayed, including mutations.
                    this.completedRequests += 1;
                    if (this.completedRequests >= UPSTREAM_MAX_REQUESTS_PER_CONNECTION) {
                        this._retire(socket);
                    }
                    this._processQueue();
                }
            });
            socket.on('error', (error) => {
                this._handleDisconnect(error, socket);
            });
            socket.on('close', () => {
                this._handleDisconnect(rpcTransportError('rpc_connection_closed', `RPC connection closed by ${this.host}:${this.port}`), socket);
            });
        }

        _handleDisconnect(error, socket) {
            // An error/timeout can be followed by a delayed close after a new
            // connection has started. Old events cannot evict the new socket.
            if (this.socket !== socket) return;
            const failedBeforeConnect = this.connecting;
            this._clearConnectTimer();
            this.connecting = false;
            this.socket = null;
            this.buffer = '';
            socket.destroy();
            this._rejectCurrentAndQueue(error, failedBeforeConnect);
        }

        _rejectCurrentAndQueue(error, markQueuedBeforeWrite = false) {
            if (this.current) {
                clearTimeout(this.current.timer);
                this.current.traffic?.finish(false);
                this.current.reject(error);
                this.current = null;
            }
            const queued = this.queue.splice(0);
            for (const item of queued) {
                if (item.timer) clearTimeout(item.timer);
                item.reject(markQueuedBeforeWrite ? createBeforeWriteError(error) : error);
            }
        }
    }

    function upstreamBusyError(message) {
        return createBeforeWriteError(rpcTransportError('rpc_upstream_busy', message));
    }

    // Up to `laneLimit` connections to one validator, each carrying one request
    // at a time, so every response still pairs with its request and nothing
    // written is resent. A request that finds every connection busy waits in
    // order, at most UPSTREAM_WAIT_MS; one that is still waiting then, or finds
    // UPSTREAM_WAIT_LIMIT waiting, moves to the next validator unwritten. Once
    // written, a request has what is left of its timeout. A connect that fails
    // while no connection is open moves every waiting request on at once, as a
    // single connection's queue does. A spare connection idle for
    // UPSTREAM_SPARE_IDLE_MS is closed; one stays open.
    class UpstreamRpcLanePool {
        constructor(host, port, laneLimit = FINALITY_CONNECTIONS_PER_VALIDATOR) {
            this.host = host;
            this.port = port;
            this.laneLimit = Math.max(1, laneLimit);
            this.lanes = [];
            this.waiting = [];
            this.trimTimer = null;
        }

        requestLine(request, timeoutMs = TCP_TIMEOUT_MS) {
            const lane = this._freeLane();
            if (lane) return this._send(lane, request, timeoutMs);
            if (this.waiting.length >= UPSTREAM_WAIT_LIMIT) {
                return Promise.reject(upstreamBusyError(`RPC queue full for ${this.host}:${this.port}`));
            }
            return new Promise((resolve, reject) => {
                const waiter = { request, timeoutMs, resolve, reject, timer: null, queuedAtMs: upstreamClockMs() };
                waiter.timer = setTimeout(() => {
                    const index = this.waiting.indexOf(waiter);
                    if (index < 0) return;
                    this.waiting.splice(index, 1);
                    reject(upstreamBusyError(`no free RPC connection to ${this.host}:${this.port}`));
                }, Math.min(timeoutMs, UPSTREAM_WAIT_MS));
                this.waiting.push(waiter);
            });
        }

        preconnect() {
            if (this.lanes.every(lane => lane.isIdle())) this._freeLane().preconnect();
        }

        // Like a single connection's close: nothing waiting moves to another
        // validator once the proxy shuts its upstream connections.
        close() {
            clearTimeout(this.trimTimer);
            this.trimTimer = null;
            this._rejectWaiting(rpcTransportError('rpc_connection_closed', `RPC connection closed for ${this.host}:${this.port}`));
            for (const lane of this.lanes.splice(0)) lane.close();
        }

        _rejectWaiting(error) {
            for (const waiter of this.waiting.splice(0)) {
                clearTimeout(waiter.timer);
                waiter.reject(error);
            }
        }

        _freeLane() {
            const idle = this.lanes.filter((lane) => lane.isIdle());
            if (idle.length > 0) return idle.find((lane) => lane._socketReady()) || idle[0];
            if (this.lanes.length >= this.laneLimit) return null;
            const lane = new UpstreamRpcConnection(this.host, this.port);
            this.lanes.push(lane);
            return lane;
        }

        _send(lane, request, timeoutMs) {
            const line = lane.requestLine(request, timeoutMs);
            line.then(() => this._afterSettle(), (error) => {
                if (error?.beforeWrite === true && !this.lanes.some((other) => other._socketReady())) {
                    this._rejectWaiting(createBeforeWriteError(error));
                }
                this._afterSettle();
            });
            return line;
        }

        _afterSettle() {
            while (this.waiting.length > 0) {
                const lane = this._freeLane();
                if (!lane) break;
                const waiter = this.waiting.shift();
                clearTimeout(waiter.timer);
                const remainingMs = Math.max(1, waiter.timeoutMs - (upstreamClockMs() - waiter.queuedAtMs));
                this._send(lane, waiter.request, remainingMs).then(waiter.resolve, waiter.reject);
            }
            this._scheduleTrim();
        }

        _scheduleTrim() {
            if (this.trimTimer || this.lanes.filter((lane) => lane.isIdle()).length < 2) return;
            this.trimTimer = setTimeout(() => {
                this.trimTimer = null;
                this._trim();
            }, UPSTREAM_SPARE_IDLE_MS);
            this.trimTimer.unref?.();
        }

        _trim() {
            const idle = this.lanes.filter((lane) => lane.isIdle());
            const kept = idle.find((lane) => lane._socketReady()) || idle[0];
            const now = upstreamClockMs();
            for (const lane of idle) {
                if (lane === kept || now - lane.lastActivityMs < UPSTREAM_SPARE_IDLE_MS) continue;
                lane.close();
                this.lanes.splice(this.lanes.indexOf(lane), 1);
            }
            this._scheduleTrim();
        }
    }

    // Holds back a mempool submit to one validator until it may run there:
    // finality submits beside each other, a plain submit alone. Requests are
    // let through in arrival order, so a waiting plain submit is not passed by
    // later finality submits.
    class MempoolSubmitGate {
        constructor(host, port) {
            this.host = host;
            this.port = port;
            this.finalityRunning = 0;
            this.plainRunning = false;
            this.waiting = [];
        }

        // `send` gets what is left of the request's timeout after its wait.
        run(kind, timeoutMs, send) {
            return new Promise((resolve, reject) => {
                const entry = { kind, send, timeoutMs, resolve, reject, timer: null, queuedAtMs: upstreamClockMs() };
                if (this.waiting.length === 0 && this._fits(kind)) {
                    this._start(entry);
                    return;
                }
                entry.timer = setTimeout(() => {
                    const index = this.waiting.indexOf(entry);
                    if (index < 0) return;
                    this.waiting.splice(index, 1);
                    reject(upstreamBusyError(`mempool submits to ${this.host}:${this.port} still running`));
                    this._admit();
                }, Math.min(timeoutMs, UPSTREAM_WAIT_MS));
                this.waiting.push(entry);
            });
        }

        close() {
            for (const entry of this.waiting.splice(0)) {
                clearTimeout(entry.timer);
                entry.reject(rpcTransportError('rpc_connection_closed', `RPC connection closed for ${this.host}:${this.port}`));
            }
        }

        // With one finality connection per validator, which a node without a
        // validator loop needs, every submit runs alone, as on one connection.
        _fits(kind) {
            if (this.plainRunning) return false;
            return kind === 'finality' && FINALITY_CONNECTIONS_PER_VALIDATOR > 1 ? true : this.finalityRunning === 0;
        }

        _start(entry) {
            if (entry.kind === 'finality') this.finalityRunning += 1;
            else this.plainRunning = true;
            let line;
            try {
                line = entry.send(Math.max(1, entry.timeoutMs - (upstreamClockMs() - entry.queuedAtMs)));
            } catch (error) {
                line = Promise.reject(error);
            }
            const done = () => {
                if (entry.kind === 'finality') this.finalityRunning -= 1;
                else this.plainRunning = false;
                this._admit();
            };
            line.then(done, done);
            line.then(entry.resolve, entry.reject);
        }

        _admit() {
            while (this.waiting.length > 0 && this._fits(this.waiting[0].kind)) {
                const entry = this.waiting.shift();
                clearTimeout(entry.timer);
                this._start(entry);
            }
        }
    }

    function mempoolSubmitKind(method) {
        if (FINALITY_MEMPOOL_SUBMIT_METHODS.has(method)) return 'finality';
        if (PLAIN_MEMPOOL_SUBMIT_METHODS.has(method)) return 'plain';
        return null;
    }

    const upstreamRpcConnections = new Map();
    const mempoolSubmitGates = new Map();

    function upstreamRpcConnection(host, port, channel = 'default') {
        const key = upstreamEndpointKey(host, port, channel);
        let connection = upstreamRpcConnections.get(key);
        if (!connection) {
            if (channel === FINALITY_UPSTREAM_CHANNEL) {
                connection = new UpstreamRpcLanePool(host, port);
            } else if (channel === 'fastpay-apply') {
                // A previous certificate can still be replicating to the
                // validator needed for the next quorum. Keep one bounded spare.
                connection = new UpstreamRpcLanePool(host, port, 2);
            } else {
                connection = new UpstreamRpcConnection(host, port);
            }
            upstreamRpcConnections.set(key, connection);
        }
        return connection;
    }

    function mempoolSubmitGate(host, port) {
        const key = `${host}:${port}`;
        let gate = mempoolSubmitGates.get(key);
        if (!gate) {
            gate = new MempoolSubmitGate(host, port);
            mempoolSubmitGates.set(key, gate);
        }
        return gate;
    }

    function closeUpstreamRpcConnections() {
        runtime.fastpayV2?.close();
        for (const gate of mempoolSubmitGates.values()) gate.close();
        mempoolSubmitGates.clear();
        for (const connection of upstreamRpcConnections.values()) {
            connection.close();
        }
        upstreamRpcConnections.clear();
    }

    // Set at shutdown: nothing new is written after the upstream connections
    // were closed, also for a request that was waiting behind them.
    let upstreamStopped = false;

    function stopUpstreamRpc() {
        upstreamStopped = true;
        transferVerifier?.close();
        clearInterval(proposerTimer);
        clearInterval(fastpayCertificateRecoveryTimer);
        clearInterval(fastpayRouteWarmupTimer);
        closeUpstreamRpcConnections();
    }

    async function rpcTcpRequestLine(host, port, request, timeoutMs = TCP_TIMEOUT_MS, channel = 'default', isConnected) {
        if (!takeUpstreamPermit()) {
            throw rpcTransportError('rpc_upstream_busy', 'read fan-out budget exceeded');
        }
        if (upstreamStopped) {
            throw rpcTransportError('rpc_connection_closed', 'the proxy is shutting down');
        }
        if (((request.method === 'owned_sign_v3' && request.params?.order_json)
                || request.method === 'owned_apply_v3')
            && runtime.fastpayV2?.has(request.params?.validator_id)) {
            const deadline = performance.now() + timeoutMs;
            try {
                return JSON.stringify(await runtime.fastpayV2.request(request, timeoutMs, {
                    isConnected: () => !upstreamStopped && isConnected?.() === true,
                    async currentHeight(committeeEpoch) {
                        const { majority } = await waitForFastpayConvergedGroup(RPC_FLEET, {
                            // A queued vote must be checked after its lane opens.
                            committeeEpoch, freshHeight: true, forceHeightRefresh: true,
                        });
                        return blockHeight(majority[0].status.block_height);
                    },
                }));
            } catch (error) {
                if (error.code !== 'FASTPAY_V2_BUSY' && error.message !== 'FastPay v2 busy') throw error;
                // Queue admission failed before any write. Reuse this attempt's permit and budget.
                timeoutMs = Math.floor(deadline - performance.now());
                if (timeoutMs <= 0) throw rpcTransportError('rpc_timeout', 'FastPay deadline');
                if (upstreamStopped) throw rpcTransportError('rpc_connection_closed', 'the proxy is shutting down');
            }
        }
        let pending;
        if (!ENABLE_UPSTREAM_KEEPALIVE) {
            pending = rpcTcpRequestOneShotLine(host, port, request, timeoutMs);
        } else {
            const kind = mempoolSubmitKind(request?.method);
            if (!kind) {
                pending = upstreamRpcConnection(host, port, channel).requestLine(request, timeoutMs);
            } else {
                pending = mempoolSubmitGate(host, port).run(
                    kind,
                    timeoutMs,
                    (remainingMs) => upstreamRpcConnection(host, port, channel).requestLine(request, remainingMs),
                );
            }
        }
        if (!isTipHeightSourceMethod(request?.method)) {
            return pending;
        }
        return pending.then((line) => {
            observeTipHeightFromResponseLine(request, line, host, port);
            return line;
        });
    }

    async function rpcTcpRequest(host, port, request, timeoutMs = TCP_TIMEOUT_MS, channel = 'default') {
        const line = await rpcTcpRequestLine(host, port, request, timeoutMs, channel);
        try {
            return parseJsonPreservingUnsafeIntegers(line);
        } catch (e) {
            throw rpcTransportError('rpc_invalid_json', `invalid JSON from ${host}:${port}`);
        }
    }

    // Include the other responses already ready on this I/O turn, but never
    // wait for a silent tail. Every outstanding RPC retains its own deadline.
    function throughAgreement(requests, required, agreementKey) {
        return new Promise(resolve => {
            const groups = new Map(), replies = [];
            let winner;
            const finish = () => resolve({ winner, replies: replies.filter(Boolean) });
            Promise.allSettled(requests.map(async (request, index) => {
                const value = await request;
                const key = agreementKey(value);
                replies[index] = value;
                if (key === null || winner) return;
                const count = (groups.get(key) || 0) + 1;
                groups.set(key, count);
                if (count === required) {
                    winner = value;
                    setImmediate(finish);
                }
            })).then(finish);
        });
    }

    function tipKey(status) {
        return JSON.stringify([status.block_height, status.block_tip_hash, status.state_root]);
    }

    function requestFleetStatuses(fleet, options) {
        const timeoutMs = Number.isInteger(options.timeoutMs) && options.timeoutMs > 0
            ? options.timeoutMs
            : 8000;
        return fleet.map(async (endpoint) => {
            const response = await rpcTcpRequest(endpoint.host, endpoint.port, {
                version: 'postfiat-local-rpc-v1',
                id: `proxy-status-${endpoint.validatorId}`,
                method: 'status',
                params: {},
            }, timeoutMs, options.channel || 'status');
            if (!response.ok || !response.result) {
                throw new Error(response.error?.message || `status failed for ${endpoint.validatorId}`);
            }
            return { endpoint, status: response.result };
        });
    }

    async function collectFleetStatuses(fleet, options = {}, requests = requestFleetStatuses(fleet, options)) {
        if (options.heightQuorum) {
            const seen = new Set();
            const valid = requests.map(async request => {
                const { endpoint, status } = await request;
                const id = endpoint.validatorId;
                if (seen.has(id) || (status.validator_id !== undefined && status.validator_id !== id)
                    || blockHeight(status.block_height) === null) return null;
                seen.add(id);
                return { ok: true, endpoint, status };
            });
            // Non-signers can still receive a replica once the committee agrees.
            const { replies } = await throughAgreement(valid, options.heightQuorum, entry =>
                entry && isFastpayCommitteeMember(options.committee, entry.endpoint.validatorId)
                    ? tipKey(entry.status) : null);
            // Keep the outstanding reads for delivery. A slow validator may
            // still match this tip and supply a needed apply acknowledgement.
            return { statuses: replies, candidates: valid };
        }
        const settled = await Promise.allSettled(requests);
        return settled.map((result, index) => (
            result.status === 'fulfilled'
                ? { ok: true, ...result.value }
                : { ok: false, endpoint: fleet[index], error: result.reason?.message || String(result.reason) }
        ));
    }

    // Each cache belongs to one fleet. Replacing the maps on invalidation
    // detaches pending reads too: a late reply cannot refill a cleared cache
    // or delete the next generation's in-flight query.
    let fleetStatuses = new WeakMap();
    let freshHeights = new WeakMap();
    const heightCacheMs = Math.min(1000, Math.max(0, runtime.FASTPAY_FRESH_HEIGHT_CACHE_MS ?? 1000));

    function collectFreshHeight(fleet, committee, required, options) {
        const key = JSON.stringify([committee.committee_epoch, committee.members && [...committee.members].sort(), required]);
        const now = performance.now();
        let state = freshHeights.get(fleet);
        if (state?.key === key) {
            if (state.pending) return state.pending;
            if (!options.forceRefresh && state.result && now - state.started < heightCacheMs) return state.result;
        }
        state = { key, started: now };
        freshHeights.set(fleet, state);
        state.pending = collectFleetStatuses(fleet, { ...options, committee, heightQuorum: required })
            .then(result => {
                const { statuses } = result;
                const group = statuses.length ? convergedFleetGroup(statuses, committee.members) : [];
                if (group.filter(s => isFastpayCommitteeMember(committee, s.endpoint.validatorId)).length >= required) {
                    state.result = result;
                }
                return result;
            }).finally(() => { state.pending = null; });
        return state.pending;
    }

    let fleetCommittees = new WeakMap();
    let convergingRoutes = new WeakMap();

    async function collectFastpayFleetStatuses(fleet, options = {}) {
        let state = fleetStatuses.get(fleet);
        if (!state) {
            state = {};
            fleetStatuses.set(fleet, state);
        }
        if (!options.forceRefresh && state.statuses && FASTPAY_FLEET_STATUS_CACHE_MS > 0
            && Date.now() - state.cachedAt <= FASTPAY_FLEET_STATUS_CACHE_MS) {
            return options.quorumCommittee ? { statuses: state.statuses } : state.statuses;
        }
        if (!state.pending) {
            // Share the reads, but only cache the full round, including late replies.
            state.requests = requestFleetStatuses(fleet, options);
            state.pending = collectFleetStatuses(fleet, {}, state.requests)
                .then(statuses => {
                    state.cachedAt = Date.now();
                    state.statuses = statuses;
                    return statuses;
                })
                .finally(() => { state.pending = null; state.requests = null; });
        }
        if (options.quorumCommittee) {
            const requests = state.requests;
            const committee = await options.quorumCommittee;
            return collectFleetStatuses(fleet, { committee, heightQuorum: committee.quorum }, requests);
        }
        return state.pending;
    }

    function clearFastpayFleetStatusCache() {
        fleetStatuses = new WeakMap();
        freshHeights = new WeakMap();
        convergingRoutes = new WeakMap();
    }

    const FASTPAY_COMMITTEE_CACHE_MS = Number.isFinite(runtime.FASTPAY_COMMITTEE_CACHE_MS)
        ? runtime.FASTPAY_COMMITTEE_CACHE_MS
        : FASTPAY_FLEET_STATUS_CACHE_MS;

    function clearFastpayCommitteeCache() {
        fleetCommittees = new WeakMap();
        freshHeights = new WeakMap();
        convergingRoutes = new WeakMap();
    }

    function parseFastpayCommitteeReport(result, expectedEpoch = null) {
        if (!result || typeof result !== 'object' || Array.isArray(result)) return null;
        if (result.schema !== 'postfiat-fastpay-recovery-committee-v1') return null;
        const committee = result.committee;
        if (!committee || typeof committee !== 'object' || Array.isArray(committee)) return null;
        const epoch = committee.committee_epoch;
        if (!Number.isSafeInteger(epoch) || epoch <= 0) return null;
        if (expectedEpoch != null && epoch !== expectedEpoch) return null;
        if (expectedEpoch == null && result.active !== true) {
            return null;
        }
        if (!Array.isArray(committee.validators) || committee.validators.length === 0) return null;
        const members = new Set();
        for (const validator of committee.validators) {
            const validatorId = validator?.validator_id;
            if (typeof validatorId !== 'string'
                || validatorId.length === 0
                || validatorId !== validatorId.trim()
                || members.has(validatorId)) {
                return null;
            }
            members.add(validatorId);
        }
        const quorum = committee.quorum;
        if (!Number.isSafeInteger(quorum)
            || quorum <= 0
            || quorum !== bftQuorumThreshold(committee.validators.length)) {
            return null;
        }
        if (committee.registry_root !== undefined && typeof committee.registry_root !== 'string') {
            return null;
        }
        const registryRoot = typeof committee.registry_root === 'string' ? committee.registry_root : '';
        const sortedMembers = [...members].sort();
        // Agreement must cover the public keys used for local verification.
        const byId = new Map(committee.validators.map(v => [v.validator_id, v]));
        const fingerprint = JSON.stringify([epoch, registryRoot, quorum,
            result.policy?.max_validity_blocks, result.policy?.max_recovery_blocks, committee.chain_id,
            committee.genesis_hash, committee.protocol_version, committee.valid_from_height,
            committee.new_orders_through_height, sortedMembers.map(id =>
                [id, byId.get(id).public_key_hex, byId.get(id).algorithm_id])]);
        return {
            source: 'fastpay_recovery_committee',
            active: result.active,
            roster: committee,
            policy: result.policy,
            committee_epoch: epoch,
            validator_count: committee.validators.length,
            quorum,
            members,
            fingerprint,
        };
    }

    function parseFastpayCapabilitiesReport(result, expectedEpoch = null) {
        if (!result || typeof result !== 'object' || Array.isArray(result)) return null;
        if (result.schema !== 'postfiat-fastpay-recovery-capabilities-v1') return null;
        const epoch = result.committee_epoch;
        const validatorCount = result.validator_count;
        const quorum = result.quorum;
        if (!Number.isSafeInteger(epoch) || epoch <= 0) return null;
        if (!Number.isSafeInteger(validatorCount) || validatorCount <= 0) return null;
        if (!Number.isSafeInteger(quorum)
            || quorum <= 0
            || quorum !== bftQuorumThreshold(validatorCount)) {
            return null;
        }
        if (expectedEpoch != null && epoch !== expectedEpoch) return null;
        const fingerprint = JSON.stringify([epoch, validatorCount, quorum,
            result.policy?.max_validity_blocks, result.policy?.max_recovery_blocks]);
        return {
            source: 'owned_recovery_capabilities',
            policy: result.policy,
            committee_epoch: epoch,
            validator_count: validatorCount,
            quorum,
            members: null,
            fingerprint,
        };
    }

    function fleetFallbackCommittee(fleet) {
        const entries = Array.isArray(fleet) ? fleet : [];
        return {
            source: 'fleet_fallback',
            committee_epoch: null,
            validator_count: entries.length,
            quorum: bftQuorumThreshold(entries.length),
            members: new Set(entries.map((entry) => entry.validatorId)),
        };
    }

    function extractFastpayCommitteeEpoch(parsed) {
        const recovery = parsed?.order?.recovery;
        if (!recovery || typeof recovery !== 'object' || Array.isArray(recovery)) {
            return null;
        }
        if (!Object.prototype.hasOwnProperty.call(recovery, 'committee_epoch')
            || recovery.committee_epoch === undefined) {
            return null;
        }
        const epoch = recovery.committee_epoch;
        if (!Number.isSafeInteger(epoch) || epoch <= 0) {
            throw new Error('FastPay committee_epoch must be a positive integer');
        }
        return epoch;
    }

    function fastpayRequestCommitteeEpoch(request) {
        const rawJson = typeof request?.params?.cert_json === 'string'
            ? request.params.cert_json
            : (typeof request?.params?.order_json === 'string' ? request.params.order_json : null);
        if (!rawJson) return null;
        let parsed;
        try {
            parsed = JSON.parse(rawJson);
        } catch (_) {
            return null;
        }
        return extractFastpayCommitteeEpoch(parsed);
    }

    function isFastpayCommitteeMember(committee, validatorId) {
        if (typeof validatorId !== 'string' || validatorId.length === 0) return false;
        if (!committee || committee.members === null || committee.members === undefined) return true;
        if (committee.members instanceof Set) return committee.members.has(validatorId);
        if (Array.isArray(committee.members)) return committee.members.includes(validatorId);
        return false;
    }

    function isUnsupportedFastpayRpcError(error) {
        if (!error || typeof error !== 'object') return false;
        const code = String(error.code || '').trim().toLowerCase();
        const message = String(error.message || '').trim().toLowerCase();
        if (code === 'unknown_method'
            || code === 'method_not_found'
            || code === 'unsupported_method'
            || code === 'rpc_unknown_method'
            || code === 'rpc_method_not_allowed'
            || code === 'method_not_served_by_profile') {
            return true;
        }
        if ((code === 'rpc_error' || code === 'rpc_protocol_error' || code === 'rpc_invalid_request')
            && (message.includes('unknown rpc method') || message.includes('unknown method'))) {
            return true;
        }
        return false;
    }

    async function resolveFastpayCommittee(fleet, options = {}) {
        if (!Array.isArray(fleet) || fleet.length === 0) {
            throw new Error('no RPC endpoints configured');
        }
        const epoch = options.epoch === undefined || options.epoch === null ? null : options.epoch;
        if (epoch !== null && (!Number.isSafeInteger(epoch) || epoch <= 0)) {
            throw new Error(`FastPay committee epoch ${epoch} is invalid`);
        }
        let state = fleetCommittees.get(fleet);
        if (!state) {
            state = { cached: new Map(), pending: new Map() };
            fleetCommittees.set(fleet, state);
        }
        const cacheKey = epoch ?? 'active';
        const now = Date.now();
        const cached = state.cached.get(cacheKey);
        if (
            options.forceRefresh !== true
            && cached
            && Number.isFinite(FASTPAY_COMMITTEE_CACHE_MS)
            && FASTPAY_COMMITTEE_CACHE_MS > 0
            && now - cached.cached_at_ms <= FASTPAY_COMMITTEE_CACHE_MS
        ) {
            return cached.committee;
        }
        const existingInFlight = state.pending.get(cacheKey);
        if (existingInFlight) {
            return existingInFlight;
        }

        const committeeAgreementThreshold = Math.floor(fleet.length / 2) + 1;
        const timeoutMs = Number.isInteger(options.timeoutMs) && options.timeoutMs > 0
            ? options.timeoutMs
            : 8000;
        const channel = options.channel || 'fastpay-committee';
        const cacheCommittee = (committee) => {
            if (
                Number.isFinite(FASTPAY_COMMITTEE_CACHE_MS)
                && FASTPAY_COMMITTEE_CACHE_MS > 0
            ) {
                state.cached.set(cacheKey, {
                    cached_at_ms: Date.now(),
                    committee,
                });
            }
            return committee;
        };

        const query = (async () => {
            const { winner } = await throughAgreement(fleet.map(async endpoint => {
                const response = await rpcTcpRequest(endpoint.host, endpoint.port, {
                    version: 'postfiat-local-rpc-v1',
                    id: `proxy-fastpay-committee-${endpoint.validatorId}`,
                    method: 'fastpay_recovery_committee',
                    params: epoch !== null ? { epoch } : {},
                }, timeoutMs, channel);
                if (response?.ok === true) {
                    const committee = parseFastpayCommitteeReport(response.result, epoch);
                    return committee && { key: committee.fingerprint, committee };
                }
                if (epoch !== null && response?.error?.code === 'fastpay_recovery_committee_unknown_epoch') {
                    return { key: 'unknown' };
                }
                if (response?.ok === false && isUnsupportedFastpayRpcError(response.error)) return { key: 'unsupported' };
                return null;
            }), committeeAgreementThreshold, report => report?.key ?? null);
            if (winner?.committee) return cacheCommittee(winner.committee);
            if (winner?.key === 'unknown') {
                state.cached.delete(cacheKey);
                const error = new Error(`FastPay committee epoch ${epoch} is unknown`);
                error.code = 'fastpay_recovery_committee_unknown_epoch';
                throw error;
            }
            if (winner?.key !== 'unsupported') {
                throw new Error('FastPay committee resolution failed without majority agreement');
            }

            const capabilitiesSettled = await Promise.allSettled(
                fleet.map((endpoint) => rpcTcpRequest(endpoint.host, endpoint.port, {
                    version: 'postfiat-local-rpc-v1',
                    id: `proxy-fastpay-capabilities-${endpoint.validatorId}`,
                    method: 'owned_recovery_capabilities',
                    params: {},
                }, timeoutMs, channel)),
            );
            const capabilityGroups = new Map();
            let capabilityEpochMismatchCount = 0;
            let unsupportedCapabilitiesCount = 0;
            for (const settled of capabilitiesSettled) {
                if (settled.status !== 'fulfilled') continue;
                const response = settled.value;
                if (response?.ok === true) {
                    const parsedAnyEpoch = parseFastpayCapabilitiesReport(response.result, null);
                    if (!parsedAnyEpoch) continue;
                    if (epoch !== null && parsedAnyEpoch.committee_epoch !== epoch) {
                        capabilityEpochMismatchCount += 1;
                        continue;
                    }
                    const group = capabilityGroups.get(parsedAnyEpoch.fingerprint)
                        || { count: 0, committee: parsedAnyEpoch };
                    group.count += 1;
                    capabilityGroups.set(parsedAnyEpoch.fingerprint, group);
                } else if (response?.ok === false && isUnsupportedFastpayRpcError(response.error)) {
                    unsupportedCapabilitiesCount += 1;
                }
            }
            const capabilityWinner = [...capabilityGroups.values()].find(
                (group) => group.count >= committeeAgreementThreshold,
            );
            if (capabilityWinner) {
                return cacheCommittee(capabilityWinner.committee);
            }
            if (epoch !== null && capabilityEpochMismatchCount > 0) {
                throw new Error(`FastPay committee epoch ${epoch} does not match active capabilities`);
            }
            if (
                epoch === null
                && unsupportedCapabilitiesCount >= committeeAgreementThreshold
            ) {
                return fleetFallbackCommittee(fleet);
            }

            throw new Error('FastPay committee resolution failed without majority agreement');
        })().finally(() => {
            if (state.pending.get(cacheKey) === query) {
                state.pending.delete(cacheKey);
            }
        });
        state.pending.set(cacheKey, query);
        return query;
    }

    const ENDPOINT_UNHEALTHY_COOLDOWN_MS = Number.isFinite(runtime.ENDPOINT_UNHEALTHY_COOLDOWN_MS)
        ? runtime.ENDPOINT_UNHEALTHY_COOLDOWN_MS
        : 5_000;
    const PROPOSER_TIP_TTL_MS = Number.isFinite(runtime.PROPOSER_TIP_TTL_MS) && runtime.PROPOSER_TIP_TTL_MS > 0
        ? runtime.PROPOSER_TIP_TTL_MS
        : 15_000;
    const PROPOSER_TIP_MAX_LEAD_BLOCKS = 1n;
    const tipClockMs = typeof runtime.upstreamClockMs === 'function'
        ? runtime.upstreamClockMs
        : () => Number(process.hrtime.bigint() / 1_000_000n);
    const unhealthyEndpoints = new Map();
    let forwardRoundRobinIndex = 0;
    let lastRoundRobinEndpointKey = null;
    // Last tip height each fleet validator reported, keyed by host:port.
    const validatorTipHeights = new Map();

    function isProposerPreferredSubmitMethod(method) {
        if (typeof method !== 'string' || method.length === 0) return false;
        if (method === 'consensus_v2_timeout_vote') return false;
        return FINALITY_MEMPOOL_SUBMIT_METHODS.has(method)
            || PLAIN_MEMPOOL_SUBMIT_METHODS.has(method)
            || method.startsWith('mempool_submit_');
    }

    function isTipHeightSourceMethod(method) {
        return method === 'status'
            || method === 'server_info'
            || method === 'ledger'
            || method === 'blocks'
            || method === 'account'
            || isProposerPreferredSubmitMethod(method);
    }

    function parseTipHeight(value) {
        if (typeof value === 'bigint') return value >= 0n ? value : null;
        if (typeof value === 'number') {
            return Number.isSafeInteger(value) && value >= 0 ? BigInt(value) : null;
        }
        if (typeof value === 'string' && /^(?:0|[1-9][0-9]*)$/.test(value)) {
            return BigInt(value);
        }
        return null;
    }

    function extractBlocksTipHeight(blocks) {
        if (!Array.isArray(blocks) || blocks.length === 0) return null;
        let maxHeight = null;
        for (const block of blocks) {
            const height = parseTipHeight(
                block?.header?.height ?? block?.block_height ?? block?.height,
            );
            if (height !== null && (maxHeight === null || height > maxHeight)) {
                maxHeight = height;
            }
        }
        return maxHeight;
    }

    function extractTipHeightFromResponse(request, response) {
        const method = request?.method;
        if (!isTipHeightSourceMethod(method)) return null;
        if (!response || typeof response !== 'object' || Array.isArray(response)) return null;
        if (response.ok !== true) return null;
        const expectedVersion = typeof request?.version === 'string' && request.version.length > 0
            ? request.version
            : null;
        if (expectedVersion !== null && response.version !== undefined && response.version !== expectedVersion) {
            return null;
        }
        const result = response.result;
        if (!result || typeof result !== 'object') return null;

        if (method === 'status') {
            return parseTipHeight(result.block_height ?? result.height);
        }
        if (method === 'server_info') {
            return parseTipHeight(result.ledger?.height ?? result.block_height ?? result.ledger_index);
        }
        if (method === 'ledger') {
            return parseTipHeight(result.ledger_index ?? result.block_height ?? result.height);
        }
        if (method === 'blocks') {
            if (request?.params?.from_height !== undefined && request?.params?.from_height !== null) {
                return null;
            }
            if (Array.isArray(result)) {
                return extractBlocksTipHeight(result);
            }
            return parseTipHeight(result.block_height ?? result.height)
                ?? extractBlocksTipHeight(result.blocks);
        }
        if (method === 'account') {
            return parseTipHeight(result.block_height ?? result.ledger_index);
        }
        if (isProposerPreferredSubmitMethod(method)) {
            return parseTipHeight(
                result.finality?.block?.header?.height
                ?? result.block?.header?.height
                ?? result.certificate?.block_height
                ?? result.certificate?.height
                ?? result.round?.certification?.height
                ?? result.block_height
                ?? result.height,
            );
        }
        return null;
    }

    function isTipObservationFresh(observation, now) {
        const ageMs = now - observation.observedAtMs;
        return ageMs >= 0 && ageMs <= PROPOSER_TIP_TTL_MS;
    }

    // A stale report is dropped for good, so a backward clock step cannot revive it.
    function pruneStaleValidatorTips(now) {
        for (const [key, observation] of validatorTipHeights) {
            if (!isTipObservationFresh(observation, now)) validatorTipHeights.delete(key);
        }
    }

    function validatorAddressKey(endpoint) {
        // DNS names are case-insensitive.
        return endpointAddressKey(endpoint).toLowerCase();
    }

    function isFleetValidatorEndpoint(endpoint) {
        if (!RPC_FLEET_CONFIGURED || !Array.isArray(RPC_FLEET)) return false;
        return RPC_FLEET.some((entry) => entry && entry.host === endpoint.host && entry.port === endpoint.port);
    }

    // Only fleet validators count: read replicas and single-upstream answers
    // never move the proposer choice.
    function recordObservedTipHeight(height, endpoint, now = tipClockMs()) {
        pruneStaleValidatorTips(now);
        if (typeof height !== 'bigint' || height < 0n) return;
        if (!isFleetValidatorEndpoint(endpoint)) return;
        const key = validatorAddressKey(endpoint);
        const previous = validatorTipHeights.get(key);
        if (!previous || height >= previous.height) {
            validatorTipHeights.set(key, { height, observedAtMs: now });
        }
    }

    // The tip height used for the proposer choice, from fresh reports only: the
    // highest height a BFT quorum of the fleet has reached, or a single report up
    // to PROPOSER_TIP_MAX_LEAD_BLOCKS above it, so a finality reply that names
    // the new block moves the choice at once. Reports further ahead are ignored
    // until a quorum reaches them. Null when fewer than a quorum have reported
    // within the TTL.
    function quorumObservedTipHeight(fleet, now) {
        pruneStaleValidatorTips(now);
        const heights = [];
        for (const key of new Set(fleet.map(validatorAddressKey))) {
            const observation = validatorTipHeights.get(key);
            if (observation) heights.push(observation.height);
        }
        const quorum = bftQuorumThreshold(fleet.length);
        if (heights.length < quorum) return null;
        heights.sort((a, b) => (a > b ? -1 : a < b ? 1 : 0));
        const leadLimit = heights[quorum - 1] + PROPOSER_TIP_MAX_LEAD_BLOCKS;
        return heights.find((height) => height <= leadLimit);
    }

    function observeTipHeightFromResponseLine(request, line, host, port) {
        if (!isTipHeightSourceMethod(request?.method)) return;
        if (typeof line !== 'string' || line.length === 0) return;
        try {
            const parsed = JSON.parse(line);
            const height = extractTipHeightFromResponse(request, parsed);
            if (height === null) return;
            recordObservedTipHeight(height, { host, port }, tipClockMs());
        } catch (_) {
            // Opportunistic height observation must never interfere with RPC forwarding.
        }
    }

    let proposerTimer;
    function startProposerRefresh() {
        if (!runtime.PROPOSER_REFRESH_ENABLED || !RPC_FLEET_CONFIGURED || proposerTimer) return null;
        const interval = Math.max(1, Math.floor(PROPOSER_TIP_TTL_MS / 3));
        let busy = false;
        const tick = async () => {
            if (busy || upstreamStopped) return;
            busy = true;
            try {
                // Normal status reads already feed observeTipHeightFromResponseLine.
                // Share the warmup wave if present, never refresh age from a cached reply.
                await collectFastpayFleetStatuses(RPC_FLEET, { forceRefresh: true, timeoutMs: interval });
            } finally { busy = false; }
        };
        const initial = tick();
        proposerTimer = setInterval(tick, interval);
        proposerTimer.unref?.();
        return { timer: proposerTimer, initial, tick };
    }

    function preferredNextProposerEndpoint(fleet = RPC_FLEET, now = upstreamClockMs(), tipNow = tipClockMs()) {
        if (!RPC_FLEET_CONFIGURED || !Array.isArray(fleet) || fleet.length === 0) return null;
        const seen = new Set();
        for (const entry of fleet) {
            if (!entry || typeof entry.validatorId !== 'string' || entry.validatorId.length === 0) {
                return null;
            }
            if (seen.has(entry.validatorId)) return null;
            seen.add(entry.validatorId);
        }
        const tipHeight = quorumObservedTipHeight(fleet, tipNow);
        if (tipHeight === null) return null;
        // Sort validator IDs by UTF-8 bytes to match Rust leader_for_view (BTreeSet<String>).
        const sorted = [...fleet].sort((a, b) => Buffer.compare(
            Buffer.from(a.validatorId, 'utf8'),
            Buffer.from(b.validatorId, 'utf8'),
        ));
        const nextHeight = tipHeight + 1n;
        const candidate = sorted[Number(nextHeight % BigInt(sorted.length))];
        if (!candidate || !isEndpointHealthy(candidate, now)) return null;
        return candidate;
    }

    function endpointAddressKey(endpoint) {
        return `${endpoint.host}:${endpoint.port}`;
    }

    function isEndpointHealthy(endpoint, now = upstreamClockMs()) {
        const key = endpointAddressKey(endpoint);
        const until = unhealthyEndpoints.get(key);
        if (until === undefined) return true;
        if (until <= now) {
            unhealthyEndpoints.delete(key);
            return true;
        }
        return false;
    }

    function markEndpointUnhealthy(endpoint, now = upstreamClockMs()) {
        unhealthyEndpoints.set(endpointAddressKey(endpoint), now + ENDPOINT_UNHEALTHY_COOLDOWN_MS);
    }

    function markEndpointHealthy(endpoint) {
        unhealthyEndpoints.delete(endpointAddressKey(endpoint));
    }

    function clearUnhealthyEndpoints() {
        unhealthyEndpoints.clear();
        forwardRoundRobinIndex = 0;
        lastRoundRobinEndpointKey = null;
        replicaRoundRobinIndex = 0;
        validatorTipHeights.clear();
    }

    if (RPC_FLEET_CONFIGURED && Array.isArray(RPC_FLEET)) {
        const addresses = new Set();
        for (const entry of RPC_FLEET) {
            const key = validatorAddressKey(entry);
            if (addresses.has(key)) {
                throw new Error(`invalid RPC_FLEET entry: ${entry.validatorId} duplicates validator endpoint ${key}`);
            }
            addresses.add(key);
        }
    }

    // Read replicas (RPC_READ_REPLICAS, same form as RPC_FLEET): non-voting
    // followers that answer committed-state reads from their own store. A
    // validator's rpc-serve shares one database file with consensus, so wallet
    // reads sent there take turns with block production. With replicas set,
    // the reads below go to a replica first and reach a validator only when
    // the replica declines (it is behind, wedged/overloaded, or does not serve
    // the method) or cannot be reached. Unset: every read goes to the
    // validators, as before.
    const READ_REPLICAS = parseReadReplicas(
        runtime.RPC_READ_REPLICAS !== undefined
            ? runtime.RPC_READ_REPLICAS
            : process.env.RPC_READ_REPLICAS,
    );
    if (READ_REPLICAS.length > 0) {
        const activeValidators = RPC_FLEET_CONFIGURED && Array.isArray(RPC_FLEET)
            ? RPC_FLEET
            : (typeof RPC_HOST === 'string' && RPC_HOST.length > 0 && Number.isInteger(RPC_PORT)
                ? [{ host: RPC_HOST, port: RPC_PORT }]
                : []);
        for (const replica of READ_REPLICAS) {
            if (activeValidators.some((v) => v && v.host === replica.host && v.port === replica.port)) {
                throw new Error(
                    `invalid RPC_READ_REPLICAS entry: ${replica.validatorId} overlaps validator endpoint ${replica.host}:${replica.port}`,
                );
            }
        }
    }
    const REPLICA_READ_METHODS = new Set([
        // FastPay unwrap credits can change the native balance without advancing
        // block height. Keep account and owned_objects on the validator fleet
        // for both direct reads and wallet subscriptions.
        'account_assets', 'account_bridge_holds', 'account_escrows',
        'account_lines', 'account_nfts', 'account_offers', 'account_tx',
        'asset_info', 'blocks', 'book_offers', 'bridge_status', 'fee', 'ledger',
        'nav_reserve_proof_status', 'navcoin_bridge_routes',
        'navcoin_bridge_supply_status', 'offer_info', 'receipts', 'tx', 'validators',
        'vault_bridge_route', 'vault_bridge_status',
    ]);
    const REPLICA_DECLINE_CODES = new Set([
        'replica_lagging',
        'method_not_served_by_profile',
        'rpc_rate_limited',
        'storage_unavailable',
        'rpc_child_timeout',
        'rpc_server_error',
    ]);
    let replicaRoundRobinIndex = 0;

    function isReadReplicaEndpoint(endpoint) {
        if (!endpoint || READ_REPLICAS.length === 0) return false;
        return READ_REPLICAS.some(
            (replica) => replica.host === endpoint.host && replica.port === endpoint.port,
        );
    }

    function replicaForRead(method) {
        if (READ_REPLICAS.length === 0 || !REPLICA_READ_METHODS.has(method)) return null;
        const replica = READ_REPLICAS[replicaRoundRobinIndex % READ_REPLICAS.length];
        replicaRoundRobinIndex = (replicaRoundRobinIndex + 1) % READ_REPLICAS.length;
        return replica;
    }

    // The replica's reply line, or null when a validator must answer instead.
    async function replicaReadLine(replica, request, timeoutMs, channel) {
        try {
            const line = await rpcTcpRequestLine(replica.host, replica.port, request, timeoutMs, channel);
            const parsed = JSON.parse(line);
            if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) return null;
            const expectedVersion = typeof request?.version === 'string' && request.version.length > 0
                ? request.version
                : 'postfiat-local-rpc-v1';
            if (parsed.version !== expectedVersion) return null;
            if (typeof parsed.ok !== 'boolean') return null;
            if (parsed.ok === true) {
                if (!Object.prototype.hasOwnProperty.call(parsed, 'result')) return null;
                return line;
            }
            const err = parsed.error;
            if (!err || typeof err !== 'object' || Array.isArray(err)) return null;
            if (typeof err.code !== 'string' || err.code.length === 0) return null;
            return REPLICA_DECLINE_CODES.has(err.code) ? null : line;
        } catch (_) {
            return null;
        }
    }

    function orderedForwardCandidates(fleet = RPC_FLEET, now = upstreamClockMs()) {
        if (!Array.isArray(fleet) || fleet.length === 0) {
            throw new Error('no RPC endpoints configured');
        }
        const start = forwardRoundRobinIndex % fleet.length;
        forwardRoundRobinIndex = (start + 1) % fleet.length;
        const rotated = [...fleet.slice(start), ...fleet.slice(0, start)];
        const healthy = rotated.filter((endpoint) => isEndpointHealthy(endpoint, now));
        return healthy.length > 0 ? healthy : rotated;
    }

    function failoverCandidatesForEndpoint(preferredEndpoint, fleet = RPC_FLEET, now = upstreamClockMs()) {
        if (!RPC_FLEET_CONFIGURED) {
            return [preferredEndpoint || { validatorId: 'primary', host: RPC_HOST, port: RPC_PORT }];
        }
        if (!Array.isArray(fleet) || fleet.length === 0) {
            throw new Error('no RPC endpoints configured');
        }
        if (!preferredEndpoint) {
            return orderedForwardCandidates(fleet, now);
        }
        const preferredKey = endpointAddressKey(preferredEndpoint);
        const startIndex = fleet.findIndex((entry) => endpointAddressKey(entry) === preferredKey);
        const rotated = startIndex >= 0
            ? [...fleet.slice(startIndex), ...fleet.slice(0, startIndex)]
            : [preferredEndpoint, ...fleet];
        const rest = rotated.slice(1);
        const restHealthy = rest.filter((entry) => isEndpointHealthy(entry, now));
        if (!isEndpointHealthy(rotated[0], now)) {
            if (restHealthy.length > 0) {
                lastRoundRobinEndpointKey = null;
                return restHealthy;
            }
            if (lastRoundRobinEndpointKey === preferredKey) {
                lastRoundRobinEndpointKey = null;
                return rotated;
            }
            lastRoundRobinEndpointKey = null;
            return orderedForwardCandidates(fleet, now);
        }
        lastRoundRobinEndpointKey = null;
        return restHealthy.length > 0
            ? [rotated[0], ...restHealthy]
            : [rotated[0]];
    }

    async function rpcForwardLine(request, timeoutMs = TCP_TIMEOUT_MS, channel = 'default', preferredEndpoint = null) {
        if (isReadReplicaEndpoint(preferredEndpoint)) {
            if (REPLICA_READ_METHODS.has(request?.method)) {
                const line = await replicaReadLine(preferredEndpoint, request, timeoutMs, channel);
                if (line !== null) return { line, endpoint: preferredEndpoint };
            }
            preferredEndpoint = null;
        }
        if (!preferredEndpoint && isProposerPreferredSubmitMethod(request?.method)) {
            preferredEndpoint = preferredNextProposerEndpoint(RPC_FLEET);
        }
        const candidates = failoverCandidatesForEndpoint(preferredEndpoint, RPC_FLEET);
        let lastError = null;
        for (const endpoint of candidates) {
            try {
                const line = await rpcTcpRequestLine(endpoint.host, endpoint.port, request, timeoutMs, channel);
                markEndpointHealthy(endpoint);
                return { line, endpoint };
            } catch (error) {
                // Fail over only when TCP connect failed before any request bytes
                // were written. Once bytes are written, keep single-shot semantics.
                if (RPC_FLEET_CONFIGURED && error && error.beforeWrite === true) {
                    // A full queue means the validator is busy, not unreachable.
                    if (error.transportClass !== 'rpc_upstream_busy') markEndpointUnhealthy(endpoint);
                    lastError = error;
                    continue;
                }
                throw error;
            }
        }
        throw lastError || rpcTransportError('rpc_unreachable', 'no reachable RPC validators');
    }

    function convergedFleetGroup(fleetStatuses, committeeMembers = null) {
        const okStatuses = fleetStatuses.filter((entry) => entry.ok);
        if (okStatuses.length === 0) {
            throw new Error('no reachable validators');
        }
        const groups = new Map();
        for (const entry of okStatuses) {
            const key = tipKey(entry.status);
            if (!groups.has(key)) groups.set(key, []);
            groups.get(key).push(entry);
        }
        const memberSet = committeeMembers instanceof Set ? committeeMembers : null;
        return [...groups.values()].sort((a, b) => {
            if (memberSet) {
                const aCommittee = a.filter((entry) => memberSet.has(entry.endpoint.validatorId)).length;
                const bCommittee = b.filter((entry) => memberSet.has(entry.endpoint.validatorId)).length;
                if (bCommittee !== aCommittee) return bCommittee - aCommittee;
            }
            return b.length - a.length;
        })[0];
    }

    function waitForFastpayConvergedGroup(fleet, options = {}) {
        if (options.committeeEpoch != null
            && (!Number.isSafeInteger(options.committeeEpoch) || options.committeeEpoch <= 0)) {
            return Promise.reject(new Error('FastPay committee epoch must be a positive integer'));
        }
        // Custom readers/committees are independent trust inputs. Only share
        // production lookups with identical epoch, quorum and retry policy.
        if (options.collectStatuses || options.resolveCommittee || options.committee) {
            return pollFastpayConvergence(fleet, options);
        }
        let pending = convergingRoutes.get(fleet);
        if (!pending) {
            pending = new Map();
            convergingRoutes.set(fleet, pending);
        }
        const key = JSON.stringify([options.committeeEpoch, options.requiredCount,
            options.timeoutMs, options.retryMs, options.channel, options.freshHeight, options.forceHeightRefresh,
            options.returnAtQuorum]);
        if (!pending.has(key)) {
            pending.set(key, pollFastpayConvergence(fleet, options).finally(() => pending.delete(key)));
        }
        return pending.get(key);
    }

    async function pollFastpayConvergence(fleet, options) {
        const timeoutMs = options.timeoutMs ?? FASTPAY_ROUTE_TIMEOUT_MS;
        const retryMs = options.retryMs ?? FASTPAY_ROUTE_RETRY_MS;
        const collectStatuses = options.collectStatuses || collectFastpayFleetStatuses;
        const explicitRequiredCount = Number.isInteger(options.requiredCount) && options.requiredCount > 0
            ? options.requiredCount
            : null;
        const committeeEpoch = options.committeeEpoch ?? null;
        const started = Date.now();
        let attempts = 0;
        let lastError = null;

        while (true) {
            attempts += 1;
            try {
                const refresh = { forceRefresh: attempts > 1, channel: options.channel };
                const resolveCommittee = options.resolveCommittee || resolveFastpayCommittee;
                const lookup = options.committee || (options.collectStatuses && !options.resolveCommittee
                    ? fleetFallbackCommittee(fleet)
                    : resolveCommittee(fleet, { ...refresh, epoch: committeeEpoch }));
                let committee, statuses, candidates;
                if (options.freshHeight && !options.collectStatuses) {
                    committee = await lookup;
                    ({ statuses, candidates } = await collectFreshHeight(fleet,
                        explicitRequiredCount ? fleetFallbackCommittee(fleet) : committee,
                        explicitRequiredCount ?? committee.quorum,
                        { ...refresh, forceRefresh: refresh.forceRefresh || options.forceHeightRefresh }));
                } else if (options.returnAtQuorum && !options.collectStatuses && !explicitRequiredCount) {
                    [committee, { statuses, candidates }] = await Promise.all([
                        lookup, collectFastpayFleetStatuses(fleet, { ...refresh, quorumCommittee: lookup }),
                    ]);
                } else {
                    [committee, statuses] = await Promise.all([
                        lookup,
                        collectStatuses(fleet, options.freshHeight ? { ...refresh, forceRefresh: true } : refresh),
                    ]);
                }
                const quorum = committee.quorum;
                const requiredCount = explicitRequiredCount ?? quorum;
                const majority = convergedFleetGroup(statuses, committee.members);
                const committeeConvergedCount = majority.filter(
                    (entry) => isFastpayCommitteeMember(committee, entry.endpoint.validatorId),
                ).length;
                const convergedForQuorum = explicitRequiredCount !== null
                    ? majority.length
                    : committeeConvergedCount;
                if (convergedForQuorum >= requiredCount) {
                    const tip = tipKey(majority[0].status);
                    const delivery = candidates ? candidates.map(read => read.then(
                        entry => entry && tipKey(entry.status) === tip ? entry : null,
                        () => null,
                    )) : majority;
                    return {
                        majority,
                        delivery,
                        deliveryById: candidates && new Map(fleet.map((e, i) => [e.validatorId, delivery[i]])),
                        committee,
                        committee_converged_count: committeeConvergedCount,
                        quorum,
                        required_count: requiredCount,
                        attempts,
                        wait_ms: Date.now() - started,
                    };
                }
                lastError = new Error(
                    explicitRequiredCount !== null
                        ? `fleet is not converged enough for FastPay routing: got ${majority.length}, need ${requiredCount}`
                        : `FastPay committee is not converged enough for routing: got ${committeeConvergedCount} committee members, need ${requiredCount}`,
                );
            } catch (error) {
                if (error?.code === 'fastpay_recovery_committee_unknown_epoch') {
                    throw error;
                }
                lastError = error;
            }

            if (Date.now() - started >= timeoutMs) {
                throw new Error(`${lastError?.message || lastError} after ${attempts} route attempt(s)`);
            }
            await sleep(Math.max(0, retryMs));
        }
    }

    async function chooseOwnedVoteEndpoint(request, method = 'owned_sign') {
        const validatorId = request?.params?.validator_id;
        if (!validatorId || typeof validatorId !== 'string') {
            throw new Error(`${method} requires validator_id`);
        }
        // A cancellation may be witnessed by a later epoch than the signed order.
        const committeeEpoch = method === 'owned_cancel_attest_v3'
            ? request.params.attesting_epoch ?? null
            : fastpayRequestCommitteeEpoch(request);
        if (committeeEpoch !== null && (!Number.isSafeInteger(committeeEpoch) || committeeEpoch <= 0)) {
            throw new Error('FastPay committee epoch must be a positive integer');
        }
        const { majority, deliveryById, committee, quorum, attempts, wait_ms } = await waitForFastpayConvergedGroup(
            RPC_FLEET,
            { committeeEpoch, returnAtQuorum: true },
        );
        const entry = majority.find((candidate) => candidate.endpoint.validatorId === validatorId)
            || await deliveryById?.get(validatorId);
        if (!entry) {
            throw new Error(`FastPay vote validator ${validatorId} is not in the converged majority`);
        }
        return {
            endpoint: entry.endpoint,
            route: {
                routed: true,
                route_kind: 'fastpay_vote',
                method,
                validator: validatorId,
                height: Number(entry.status.block_height),
                quorum,
                committee_epoch: committee.committee_epoch,
                committee_size: committee.validator_count,
                converged_count: majority.length,
                convergence_attempts: attempts,
                convergence_wait_ms: wait_ms,
            },
        };
    }

    async function resolveRpcTarget(method) {
        if (['owned_sign', 'owned_unwrap_sign', 'owned_sign_v3', 'owned_unwrap_sign_v3', 'owned_cancel_attest_v3'].includes(method)) {
            throw new Error(`${method} requires request-aware routing`);
        }
        const replica = replicaForRead(method);
        if (replica) return { endpoint: replica, route: null };
        if (!RPC_FLEET_CONFIGURED) {
            return {
                endpoint: { validatorId: 'primary', host: RPC_HOST, port: RPC_PORT },
                route: null,
            };
        }
        if (isProposerPreferredSubmitMethod(method)) {
            const preferredProposer = preferredNextProposerEndpoint(RPC_FLEET);
            if (preferredProposer) {
                lastRoundRobinEndpointKey = null;
                return {
                    endpoint: preferredProposer,
                    route: null,
                };
            }
        }
        const candidates = orderedForwardCandidates(RPC_FLEET);
        lastRoundRobinEndpointKey = endpointAddressKey(candidates[0]);
        return {
            endpoint: candidates[0],
            route: null,
        };
    }

    function addProxyRouteEvent(line, route) {
        if (!route) return line;
        try {
            const response = parseJsonWithBigInts(line);
            if (!Array.isArray(response.events)) response.events = [];
            const subject = route.read_validator || route.proposer || route.validator || route.route_kind || 'proxy';
            const message = route.route_kind === 'fastpay_vote'
                ? `FastPay vote request routed to ${route.validator} at height ${route.height}`
                : `request routed to ${subject}`;
            response.events.unshift({
                event_type: route.route_kind === 'fastpay_vote'
                    ? 'proxy_fastpay_vote_route'
                    : 'proxy_rpc_route',
                subject,
                message,
            });
            response.proxy_route = route;
            return stringifyJsonWithBigInts(response);
        } catch (e) {
            return line;
        }
    }

    function responseEnvelope(id, ok, result, error = null, events = []) {
        return {
            version: 'postfiat-local-rpc-v1',
            id,
            ok,
            result: ok ? result : null,
            error,
            events,
        };
    }

    function canonicalReadResult(method, result) {
        if (!result || typeof result !== 'object' || Array.isArray(result)) return result;
        if (method === 'owned_objects') {
            // Validators agree when they return the same object view
            // (view_digest, over every matching object) and the same page:
            // objects, totals and cursors. height and state_root are
            // dropped: they do not identify the view (FastPay effects change
            // it without a block), and equal views at two heights agree.
            // node_id and inventory_revision are dropped too: node_id differs
            // on every validator, fastpay_sequence can differ between honest
            // ones, and the incarnation is per data directory.
            // readFleetRpcMajority returns them beside the answer
            // (fleetRevisions). inventory_revision_unavailable follows each
            // server's owned-lane configuration, so it is dropped as well.
            const {
                height: _height,
                state_root: _stateRoot,
                node_id: _nodeId,
                inventory_revision: _inventoryRevision,
                inventory_revision_unavailable: _inventoryRevisionUnavailable,
                ...copy
            } = result;
            if (Array.isArray(copy.objects)) {
                copy.objects = [...copy.objects].sort((a, b) => {
                    const aKey = `${a?.id || ''}:${a?.version ?? ''}`;
                    const bKey = `${b?.id || ''}:${b?.version ?? ''}`;
                    return aKey.localeCompare(bKey);
                });
            }
            return copy;
        }
        return result;
    }

    function readGroupKey(method, result) {
        return JSON.stringify(canonicalReadResult(method, result));
    }

    // A u64 the parsed JSON carries exactly; above 2^53 - 1 JSON.parse may
    // have rounded it, and a rounded revision is an invented one.
    function exactUnsignedInteger(value) {
        return Number.isSafeInteger(value) && value >= 0;
    }

    // Like the Rust validator's clean string: nonempty, no surrounding
    // whitespace, no control characters.
    function cleanNodeId(value) {
        return typeof value === 'string'
            && value.length > 0
            && value === value.trim()
            && !/[\u0000-\u001f\u007f-\u009f]/.test(value);
    }

    // Each agreeing validator's well-formed pair, in fleet order:
    // endpoint_validator_id is the gateway's configured id for the endpoint
    // it asked; node_id is what the node says about itself (not
    // authenticated). A node that sends no pair, or a malformed one (unclean
    // id, a revision that is not {finalized_height, fastpay_sequence} as
    // exact unsigned integers, a finalized_height other than the page's
    // height, or an incarnation that is not 32 lowercase hex digits), has no
    // entry. A present incarnation passes on: revisions compare only within
    // one (node_id, incarnation).
    function fleetRevisions(group) {
        const revisions = [];
        for (const entry of group) {
            const result = entry.result;
            const revision = result?.inventory_revision;
            if (!cleanNodeId(result?.node_id)
                || !revision || typeof revision !== 'object' || Array.isArray(revision)) continue;
            const {
                finalized_height: finalizedHeight,
                fastpay_sequence: fastpaySequence,
                incarnation,
            } = revision;
            if (!exactUnsignedInteger(finalizedHeight)
                || !exactUnsignedInteger(fastpaySequence)
                || result.height !== finalizedHeight
                || (incarnation !== undefined
                    && !(typeof incarnation === 'string' && /^[0-9a-f]{32}$/.test(incarnation)))) continue;
            revisions.push({
                endpoint_validator_id: entry.validator_id,
                node_id: result.node_id,
                inventory_revision: {
                    finalized_height: finalizedHeight,
                    fastpay_sequence: fastpaySequence,
                    ...(incarnation !== undefined ? { incarnation } : {}),
                },
            });
        }
        return revisions;
    }

    function conciseRpcError(error, fallback = 'RPC request failed') {
        if (!error) return fallback;
        if (error.message) return error.message;
        if (error.code) return error.code;
        return String(error);
    }

    async function readFleetRpcMajority(method, params, timeoutMs = WALLET_SUBSCRIPTION_READ_TIMEOUT_MS) {
        const replica = replicaForRead(method);
        if (replica) {
            const line = await replicaReadLine(replica, {
                version: 'postfiat-local-rpc-v1',
                id: `proxy-live-${method}-${replica.validatorId}-${Date.now()}`,
                method,
                params,
            }, timeoutMs, 'default');
            let response = null;
            try { response = line === null ? null : parseJsonPreservingUnsafeIntegers(line); } catch (_) { response = null; }
            if (response && typeof response === 'object' && !Array.isArray(response)) {
                const source = {
                    method,
                    consensus_count: response.ok === true ? 1 : 0,
                    fleet_count: 1,
                    validators: [replica.validatorId],
                    read_replica: true,
                };
                return response.ok === true
                    ? { ok: true, result: JSON.parse(readGroupKey(method, response.result || null)), source, error: null }
                    : {
                        ok: false,
                        result: null,
                        source,
                        error: {
                            code: 'proxy_wallet_feed_read_failed',
                            message: conciseRpcError(response.error, `${method} unavailable from read replica`),
                        },
                    };
            }
        }
        const reads = RPC_FLEET.map(async (endpoint) => {
            const request = {
                version: 'postfiat-local-rpc-v1',
                id: `proxy-live-${method}-${endpoint.validatorId}-${Date.now()}`,
                method,
                params,
            };
            try {
                const response = await rpcTcpRequest(endpoint.host, endpoint.port, request, timeoutMs);
                return {
                    validator_id: endpoint.validatorId,
                    ok: response.ok === true,
                    result: response.result || null,
                    error: response.error || null,
                };
            } catch (error) {
                return {
                    validator_id: endpoint.validatorId,
                    ok: false,
                    result: null,
                    error: {
                        code: 'proxy_wallet_feed_read_error',
                        message: error?.message || String(error),
                    },
                };
            }
        });

        const results = await Promise.all(reads);
        const successes = results.filter((entry) => entry.ok);
        if (successes.length === 0) {
            const firstError = results.find((entry) => entry.error)?.error;
            return {
                ok: false,
                result: null,
                source: {
                    method,
                    consensus_count: 0,
                    fleet_count: RPC_FLEET.length,
                    validators: results,
                },
                error: {
                    code: 'proxy_wallet_feed_read_failed',
                    message: conciseRpcError(firstError, `${method} unavailable from validator fleet`),
                },
            };
        }

        const groups = new Map();
        for (const entry of successes) {
            const key = readGroupKey(method, entry.result);
            if (!groups.has(key)) groups.set(key, []);
            groups.get(key).push(entry);
        }
        const [key, group] = [...groups.entries()].sort((a, b) => b[1].length - a[1].length)[0];
        const result = JSON.parse(key);
        return {
            ok: true,
            result,
            source: {
                method,
                consensus_count: group.length,
                fleet_count: RPC_FLEET.length,
                validators: group.map((entry) => entry.validator_id),
                ...(method === 'owned_objects' ? { fleet_revisions: fleetRevisions(group) } : {}),
            },
            error: null,
        };
    }

    // owned_fence_status admission: one fan-out asks every validator, and an
    // uncached lock costs each one a signature. Identical reads for one lock
    // in flight share one fan-out; distinct fan-outs in flight are bounded
    // per caller and in total, with a typed busy answer above either bound.
    // Each new fan-out also spends one token from its source address's
    // budget and one from the gateway's; joining a fan-out in flight spends
    // none. A budget holds at most BURST tokens and regains one every
    // REFILL_MS.
    const FENCE_STATUS_MAX_FANOUTS = boundedEnvInteger('FASTPAY_FENCE_STATUS_MAX_FANOUTS', 16, 1024);
    const FENCE_STATUS_MAX_FANOUTS_PER_CALLER = boundedEnvInteger('FASTPAY_FENCE_STATUS_MAX_FANOUTS_PER_CALLER', 2, 1024);
    const FENCE_STATUS_SOURCE_BURST = boundedEnvInteger('FASTPAY_FENCE_STATUS_SOURCE_BURST', 8, 1_000_000);
    const FENCE_STATUS_SOURCE_REFILL_MS = boundedEnvInteger('FASTPAY_FENCE_STATUS_SOURCE_REFILL_MS', 2_000, 3_600_000);
    const FENCE_STATUS_GLOBAL_BURST = boundedEnvInteger('FASTPAY_FENCE_STATUS_GLOBAL_BURST', 64, 1_000_000);
    const FENCE_STATUS_GLOBAL_REFILL_MS = boundedEnvInteger('FASTPAY_FENCE_STATUS_GLOBAL_REFILL_MS', 250, 3_600_000);
    const fenceStatusInFlight = new Map();
    const fenceStatusCallerFanouts = new Map();
    const fenceStatusSourceBudgets = new Map();
    const fenceStatusGlobalBudget = { tokens: FENCE_STATUS_GLOBAL_BURST, at: Date.now() };

    // Tops a budget up to `now`; returns the wait for one whole token (0 when
    // one is available).
    function refillFenceStatusBudget(budget, burst, refillMs, now) {
        budget.tokens = Math.min(burst, budget.tokens + (now - budget.at) / refillMs);
        budget.at = now;
        return budget.tokens >= 1 ? 0 : Math.ceil((1 - budget.tokens) * refillMs);
    }

    // Spends one token of `source` and one of the gateway, or neither.
    function spendFenceStatusBudget(source, now = Date.now()) {
        const sourceBudget = fenceStatusSourceBudgets.get(source)
            || { tokens: FENCE_STATUS_SOURCE_BURST, at: now };
        const sourceWait = refillFenceStatusBudget(sourceBudget, FENCE_STATUS_SOURCE_BURST, FENCE_STATUS_SOURCE_REFILL_MS, now);
        if (sourceWait > 0) return { scope: 'source budget', retryAfterMs: sourceWait };
        const globalWait = refillFenceStatusBudget(
            fenceStatusGlobalBudget, FENCE_STATUS_GLOBAL_BURST, FENCE_STATUS_GLOBAL_REFILL_MS, now,
        );
        if (globalWait > 0) return { scope: 'gateway budget', retryAfterMs: globalWait };
        sourceBudget.tokens -= 1;
        fenceStatusGlobalBudget.tokens -= 1;
        // Only sources that spent are kept, and a full budget is the default,
        // so the map holds the sources still refilling.
        for (const [known, budget] of fenceStatusSourceBudgets) {
            if (budget.tokens + (now - budget.at) / FENCE_STATUS_SOURCE_REFILL_MS >= FENCE_STATUS_SOURCE_BURST) {
                fenceStatusSourceBudgets.delete(known);
            }
        }
        fenceStatusSourceBudgets.set(source, sourceBudget);
        return null;
    }

    function boundedEnvInteger(name, fallback, max) {
        const value = Number.parseInt(process.env[name] ?? '', 10);
        return Number.isInteger(value) && value >= 1 && value <= max ? value : fallback;
    }

    function fenceStatusBusy(request, scope, retryAfterMs = 250) {
        return {
            version: 'postfiat-local-rpc-v1',
            id: request.id,
            ok: false,
            result: null,
            error: {
                code: 'proxy_fence_status_busy',
                message: scope.endsWith('budget')
                    ? `owned_fence_status ${scope} exhausted`
                    : `too many owned_fence_status reads in flight (${scope})`,
                retry_after_ms: retryAfterMs,
            },
            events: [],
        };
    }

    // `caller` names the client (its connection) and `source` its address;
    // reads with the same lock id join the fan-out already in flight,
    // whoever started it, and spend no budget.
    async function readFastpayFenceStatuses(
        request, fleet = RPC_FLEET, timeoutMs = TCP_TIMEOUT_MS, caller = 'local', source = 'local',
    ) {
        const lockId = typeof request.params?.lock_id === 'string' ? request.params.lock_id : null;
        const key = lockId === null ? null : `${lockId}`;
        let shared = key === null ? undefined : fenceStatusInFlight.get(key);
        if (!shared) {
            const callerCount = fenceStatusCallerFanouts.get(caller) || 0;
            if (fenceStatusInFlight.size >= FENCE_STATUS_MAX_FANOUTS) return fenceStatusBusy(request, 'gateway');
            if (callerCount >= FENCE_STATUS_MAX_FANOUTS_PER_CALLER) return fenceStatusBusy(request, 'caller');
            const overBudget = spendFenceStatusBudget(source);
            if (overBudget) return fenceStatusBusy(request, overBudget.scope, overBudget.retryAfterMs);
            fenceStatusCallerFanouts.set(caller, callerCount + 1);
            const token = key ?? Symbol('fence-status');
            shared = fanOutFastpayFenceStatuses({ lock_id: request.params?.lock_id }, fleet, timeoutMs).finally(() => {
                fenceStatusInFlight.delete(token);
                const left = (fenceStatusCallerFanouts.get(caller) || 1) - 1;
                if (left > 0) fenceStatusCallerFanouts.set(caller, left);
                else fenceStatusCallerFanouts.delete(caller);
            });
            fenceStatusInFlight.set(token, shared);
        }
        const result = await shared;
        return { version: 'postfiat-local-rpc-v1', id: request.id, ok: true, result, error: null, events: [] };
    }

    // owned_fence_status: ask every validator and return each signed answer
    // with the validator it came from. The gateway computes no majority and
    // caches nothing; the wallet checks the signatures and the quorum itself.
    async function fanOutFastpayFenceStatuses(params, fleet, timeoutMs) {
        const answers = await Promise.all(fleet.map(async (endpoint) => {
            try {
                const response = await rpcTcpRequest(endpoint.host, endpoint.port, {
                    version: 'postfiat-local-rpc-v1',
                    id: `proxy-fence-status-${endpoint.validatorId}`,
                    method: 'owned_fence_status',
                    params,
                }, timeoutMs, 'default');
                return response.ok === true && response.result
                    ? { validator_id: endpoint.validatorId, ok: true, status: response.result, error: null }
                    : {
                        validator_id: endpoint.validatorId,
                        ok: false,
                        status: null,
                        error: response.error || { code: 'proxy_fence_status_empty', message: 'no status' },
                    };
            } catch (error) {
                return {
                    validator_id: endpoint.validatorId,
                    ok: false,
                    status: null,
                    error: { code: 'proxy_fence_status_unreachable', message: conciseRpcError(error) },
                };
            }
        }));
        const answered = answers.filter((answer) => answer.ok).length;
        return {
            schema: 'postfiat-proxy-fastpay-fence-statuses-v1',
            lock_id: params.lock_id ?? null,
            fleet_count: fleet.length,
            answered_count: answered,
            partial: answered < fleet.length,
            answers,
        };
    }

    async function fetchWalletSnapshot(params) {
        const address = typeof params.address === 'string' ? params.address.trim() : '';
        const ownerPublicKeyHex = typeof params.owner_public_key_hex === 'string'
            ? params.owner_public_key_hex.trim()
            : '';
        const asset = typeof params.asset === 'string' && params.asset.trim()
            ? params.asset.trim()
            : 'PFT';
        const ownedLimit = Number.isInteger(params.owned_limit)
            ? Math.max(1, Math.min(params.owned_limit, FASTPAY_OWNED_OBJECT_LOOKUP_LIMIT))
            : FASTPAY_OWNED_OBJECT_LOOKUP_LIMIT;

        const includeAssets = params.include_assets === true;
        const omitOwnerKeys = params.omit_owner_keys !== false;

        const [accountRead, ownedRead, assetsRead] = await Promise.all([
            address
                ? readFleetRpcMajority('account', { address })
                : Promise.resolve({ ok: false, result: null, error: null, source: null }),
            ownerPublicKeyHex
                ? readFleetRpcMajority('owned_objects', {
                    owner_public_key_hex: ownerPublicKeyHex,
                    asset,
                    limit: ownedLimit,
                    // Nodes send node_id and inventory_revision only when
                    // asked; older nodes ignore the parameter.
                    include_inventory_revision: true,
                    ...(omitOwnerKeys ? { omit_owner_keys: true } : {}),
                })
                : Promise.resolve({ ok: false, result: null, error: null, source: null }),
            includeAssets && address
                ? readFleetRpcMajority('account_assets', { account: address })
                : Promise.resolve({ ok: false, result: null, error: null, source: null }),
        ]);

        return {
            schema: 'postfiat-wallet-snapshot-v1',
            address: address || null,
            owner_public_key_hex: ownerPublicKeyHex || null,
            asset,
            include_assets: includeAssets,
            observed_at_ms: Date.now(),
            account: accountRead.ok ? accountRead.result : null,
            account_error: accountRead.ok ? null : accountRead.error,
            owned: ownedRead.ok ? ownedRead.result : null,
            // One page per validator per tick: a truncated page is not the
            // inventory, and wallets must not select from it.
            owned_complete: ownedRead.ok ? ownedRead.result?.truncated !== true : null,
            owned_error: ownedRead.ok ? null : ownedRead.error,
            assets: assetsRead.ok ? assetsRead.result : null,
            assets_error: includeAssets && !assetsRead.ok ? assetsRead.error : null,
            sources: {
                account: accountRead.source,
                owned: ownedRead.source,
                assets: assetsRead.source,
            },
        };
    }

    function walletSnapshotDigest(snapshot) {
        // The validated revisions count too: a newer revision with identical
        // objects is news to a wallet. Feeds without them digest as before.
        const revisions = snapshot.sources?.owned?.fleet_revisions;
        return crypto.createHash('sha256').update(JSON.stringify({
            account: snapshot.account,
            account_error: snapshot.account_error,
            owned: snapshot.owned,
            owned_error: snapshot.owned_error,
            assets: snapshot.assets,
            assets_error: snapshot.assets_error,
            ...(Array.isArray(revisions) && revisions.length > 0 ? { owned_revisions: revisions } : {}),
        })).digest('hex');
    }

    function normalizeWalletSubscriptionParams(params = {}) {
        const address = typeof params.address === 'string' ? params.address.trim() : '';
        const ownerPublicKeyHex = typeof params.owner_public_key_hex === 'string'
            ? params.owner_public_key_hex.trim()
            : '';
        if (!address && !ownerPublicKeyHex) {
            throw new Error('wallet_subscribe requires address or owner_public_key_hex');
        }
        const requestedInterval = Number.parseInt(params.interval_ms || WALLET_SUBSCRIPTION_INTERVAL_MS, 10);
        return {
            address,
            owner_public_key_hex: ownerPublicKeyHex,
            asset: typeof params.asset === 'string' && params.asset.trim() ? params.asset.trim() : 'PFT',
            include_assets: params.include_assets === true,
            omit_owner_keys: params.omit_owner_keys !== false,
            owned_limit: Number.isInteger(params.owned_limit)
                ? Math.max(1, Math.min(params.owned_limit, FASTPAY_OWNED_OBJECT_LOOKUP_LIMIT))
                : FASTPAY_OWNED_OBJECT_LOOKUP_LIMIT,
            interval_ms: Math.max(
                WALLET_SUBSCRIPTION_MIN_INTERVAL_MS,
                Number.isFinite(requestedInterval) ? requestedInterval : WALLET_SUBSCRIPTION_INTERVAL_MS,
            ),
        };
    }

    const activeWalletSubscriptions = new Set();
    const activeWalletSubscriptionsByOwner = new Map();
    const activeWalletSubscriptionsByAddress = new Map();
    const walletSnapshotInFlight = new Map();
    let fastpayApplyNotificationEpoch = 0;
    const SERVER_MAX_WS_OUTBOUND_BUFFERED_BYTES = Number.isInteger(runtime.MAX_WS_OUTBOUND_BUFFERED_BYTES)
        && runtime.MAX_WS_OUTBOUND_BUFFERED_BYTES > 0
        ? runtime.MAX_WS_OUTBOUND_BUFFERED_BYTES
        : Infinity;
    const RAW_WALLET_SUBSCRIPTION_MAX_BUFFERED_BYTES = Number.isInteger(runtime.WALLET_SUBSCRIPTION_MAX_BUFFERED_BYTES)
        && runtime.WALLET_SUBSCRIPTION_MAX_BUFFERED_BYTES > 0
        ? runtime.WALLET_SUBSCRIPTION_MAX_BUFFERED_BYTES
        : 1024 * 1024;
    const WALLET_SUBSCRIPTION_MAX_BUFFERED_BYTES = Math.min(
        RAW_WALLET_SUBSCRIPTION_MAX_BUFFERED_BYTES,
        SERVER_MAX_WS_OUTBOUND_BUFFERED_BYTES,
    );
    const WALLET_SUBSCRIPTION_MAX_FRAME_BYTES = Number.isInteger(runtime.WALLET_SUBSCRIPTION_MAX_FRAME_BYTES)
        && runtime.WALLET_SUBSCRIPTION_MAX_FRAME_BYTES > 0
        ? runtime.WALLET_SUBSCRIPTION_MAX_FRAME_BYTES
        : 1024 * 1024;

    function normalizeWalletIndexKey(value) {
        if (typeof value !== 'string') return '';
        return value.trim().toLowerCase();
    }

    function normalizeWalletPubkeyHex(value) {
        if (typeof value === 'string') {
            return value.trim().toLowerCase();
        }
        if (
            Array.isArray(value)
            && value.length > 0
            && value.every((byte) => Number.isInteger(byte) && byte >= 0 && byte <= 255)
        ) {
            return Buffer.from(value).toString('hex');
        }
        return '';
    }

    function walletSnapshotFlightKey(params, epoch) {
        const addressKey = normalizeWalletIndexKey(params.address);
        const ownerKey = normalizeWalletIndexKey(params.owner_public_key_hex);
        const asset = typeof params.asset === 'string' && params.asset.trim()
            ? params.asset.trim()
            : 'PFT';
        const includeAssets = params.include_assets === true;
        const omitOwnerKeys = params.omit_owner_keys !== false;
        const ownedLimit = Number.isInteger(params.owned_limit)
            ? Math.max(1, Math.min(params.owned_limit, FASTPAY_OWNED_OBJECT_LOOKUP_LIMIT))
            : FASTPAY_OWNED_OBJECT_LOOKUP_LIMIT;
        return JSON.stringify([epoch, addressKey, ownerKey, asset, includeAssets, omitOwnerKeys, ownedLimit]);
    }

    function fetchWalletSnapshotCoalesced(params) {
        const key = walletSnapshotFlightKey(params, fastpayApplyNotificationEpoch);
        const existing = walletSnapshotInFlight.get(key);
        if (existing) return existing;
        const promise = fetchWalletSnapshot(params);
        const cleanup = () => {
            if (walletSnapshotInFlight.get(key) === promise) {
                walletSnapshotInFlight.delete(key);
            }
        };
        promise.then(cleanup, cleanup);
        walletSnapshotInFlight.set(key, promise);
        return promise;
    }

    function isWalletSocketBackpressured(ws, additionalBytes = 0) {
        if (typeof ws?.bufferedAmount !== 'number' || !Number.isFinite(ws.bufferedAmount)) {
            return false;
        }
        return ws.bufferedAmount >= WALLET_SUBSCRIPTION_MAX_BUFFERED_BYTES
            || ws.bufferedAmount + additionalBytes > WALLET_SUBSCRIPTION_MAX_BUFFERED_BYTES;
    }

    function addWalletSubscriptionIndex(indexMap, key, subscription) {
        if (!key) return;
        let bucket = indexMap.get(key);
        if (!bucket) {
            bucket = new Set();
            indexMap.set(key, bucket);
        }
        bucket.add(subscription);
    }

    function removeWalletSubscriptionIndex(indexMap, key, subscription) {
        if (!key) return;
        const bucket = indexMap.get(key);
        if (!bucket) return;
        bucket.delete(subscription);
        if (bucket.size === 0) {
            indexMap.delete(key);
        }
    }

    function registerWalletSubscription(subscription) {
        if (!subscription || subscription.stopped) return;
        activeWalletSubscriptions.add(subscription);
        addWalletSubscriptionIndex(
            activeWalletSubscriptionsByOwner,
            subscription._ownerIndexKey,
            subscription,
        );
        addWalletSubscriptionIndex(
            activeWalletSubscriptionsByAddress,
            subscription._addressIndexKey,
            subscription,
        );
    }

    function unregisterWalletSubscription(subscription) {
        if (!subscription) return;
        activeWalletSubscriptions.delete(subscription);
        removeWalletSubscriptionIndex(
            activeWalletSubscriptionsByOwner,
            subscription._ownerIndexKey,
            subscription,
        );
        removeWalletSubscriptionIndex(
            activeWalletSubscriptionsByAddress,
            subscription._addressIndexKey,
            subscription,
        );
    }

    function getActiveWalletSubscriptionRegistryStats() {
        return {
            total: activeWalletSubscriptions.size,
            ownerKeyCount: activeWalletSubscriptionsByOwner.size,
            addressKeyCount: activeWalletSubscriptionsByAddress.size,
        };
    }

    function parseJsonObjectSafe(value) {
        if (value && typeof value === 'object' && !Array.isArray(value)) {
            return value;
        }
        if (typeof value !== 'string' || !value.trim()) {
            return null;
        }
        try {
            const parsed = JSON.parse(value);
            return parsed && typeof parsed === 'object' && !Array.isArray(parsed) ? parsed : null;
        } catch (_) {
            return null;
        }
    }

    function collectFastpayCertificateTargets(certObj, ownerKeys, addressKeys) {
        if (!certObj || typeof certObj !== 'object') return;
        const addOwner = (value) => {
            const key = normalizeWalletPubkeyHex(value);
            if (key) ownerKeys.add(key);
        };
        const addAddress = (value) => {
            const key = normalizeWalletIndexKey(value);
            if (key) addressKeys.add(key);
        };

        addOwner(certObj.owner_pubkey_hex);
        addOwner(certObj.owner_public_key_hex);
        addAddress(certObj.to_address);

        const order = certObj.order && typeof certObj.order === 'object'
            ? certObj.order
            : certObj;
        addOwner(order.owner_pubkey_hex);
        addOwner(order.owner_public_key_hex);
        addAddress(order.to_address);

        if (Array.isArray(order.outputs)) {
            for (const output of order.outputs) {
                if (!output || typeof output !== 'object') continue;
                addOwner(output.owner_pubkey_hex);
                addOwner(output.owner_public_key_hex);
            }
        }
    }

    function extractWalletTargetsForOwnedApply({ method, request, result, certificate } = {}) {
        const ownerKeys = new Set();
        const addressKeys = new Set();
        const addOwner = (value) => {
            const key = normalizeWalletPubkeyHex(value);
            if (key) ownerKeys.add(key);
        };
        const addAddress = (value) => {
            const key = normalizeWalletIndexKey(value);
            if (key) addressKeys.add(key);
        };

        const params = request?.params && typeof request.params === 'object' ? request.params : null;
        const resolvedMethod = typeof method === 'string' && method
            ? method
            : (typeof request?.method === 'string' ? request.method : '');

        if (resolvedMethod === 'mempool_submit_fastlane_primary_finality') {
            // Only extract targets from the authoritative fastlane_primary_json payload
            // that validators actually verify and execute.
            const tx = params ? parseJsonObjectSafe(params.fastlane_primary_json) : null;
            const op = tx?.operation && typeof tx.operation === 'object' ? tx.operation : null;
            const deposit = op?.signed?.deposit || null;
            if (deposit && typeof deposit === 'object') {
                addAddress(deposit.source_address);
                addOwner(deposit.destination_owner_pubkey);
            }
            const claim = op?.signed?.claim || null;
            if (claim && typeof claim === 'object') {
                addAddress(claim.to_address);
                addAddress(claim.destination_address);
                addOwner(claim.owner_pubkey);
                addOwner(claim.owner_pubkey_hex);
            }
            if (op?.certificate && typeof op.certificate === 'object') {
                collectFastpayCertificateTargets(op.certificate, ownerKeys, addressKeys);
            }
        } else if (certificate && typeof certificate === 'object') {
            collectFastpayCertificateTargets(certificate, ownerKeys, addressKeys);
        } else if (params) {
            // Only inspect the single authoritative certificate payload for owned_apply* / owned_unwrap_apply*.
            const rawCert = params.cert_json !== undefined
                ? params.cert_json
                : (params.certificate_json !== undefined
                    ? params.certificate_json
                    : (params.certificate !== undefined ? params.certificate : params.cert));
            const certFromParams = parseJsonObjectSafe(rawCert);
            if (certFromParams) {
                collectFastpayCertificateTargets(certFromParams, ownerKeys, addressKeys);
            }
        }

        if (result && typeof result === 'object' && Array.isArray(result.created_objects)) {
            for (const obj of result.created_objects) {
                if (!obj || typeof obj !== 'object') continue;
                addOwner(obj.owner_pubkey_hex);
                addOwner(obj.owner_public_key_hex);
            }
        }

        return { ownerKeys, addressKeys };
    }

    function notifyWalletSubscribersForOwnedApply({ method, request, result, certificate } = {}) {
        try {
            if (activeWalletSubscriptions.size === 0) return 0;
            const { ownerKeys, addressKeys } = extractWalletTargetsForOwnedApply({
                method,
                request,
                result,
                certificate,
            });
            if (ownerKeys.size === 0 && addressKeys.size === 0) return 0;

            const matched = new Set();
            for (const ownerKey of ownerKeys) {
                const bucket = activeWalletSubscriptionsByOwner.get(ownerKey);
                if (!bucket) continue;
                for (const subscription of bucket) {
                    matched.add(subscription);
                }
            }
            for (const addressKey of addressKeys) {
                const bucket = activeWalletSubscriptionsByAddress.get(addressKey);
                if (!bucket) continue;
                for (const subscription of bucket) {
                    matched.add(subscription);
                }
            }

            if (matched.size === 0) return 0;
            // Advance the single-flight epoch so post-apply immediate polls share one
            // fresh snapshot fetch with each other and never join a stale pre-apply flight.
            fastpayApplyNotificationEpoch += 1;

            let triggered = 0;
            for (const subscription of matched) {
                if (typeof subscription.triggerImmediatePoll === 'function') {
                    if (subscription.triggerImmediatePoll('fastpay_apply')) {
                        triggered += 1;
                    }
                }
            }
            return triggered;
        } catch (_) {
            return 0;
        }
    }

    function stopWalletSubscription(subscription) {
        if (!subscription) return;
        subscription.stopped = true;
        subscription.pendingImmediateReason = null;
        if (subscription.timer) {
            clearInterval(subscription.timer);
            subscription.timer = null;
        }
        if (subscription.initialHandle) {
            clearImmediate(subscription.initialHandle);
            subscription.initialHandle = null;
        }
        if (subscription.immediateHandle) {
            clearImmediate(subscription.immediateHandle);
            subscription.immediateHandle = null;
        }
        unregisterWalletSubscription(subscription);
    }

    function encodeWalletNotificationFrame(subscription, snapshot, reason) {
        const buildFrame = (payloadSnapshot) => JSON.stringify({
            version: 'postfiat-local-rpc-v1',
            method: 'wallet_update',
            params: {
                subscription_id: subscription.id,
                reason,
                interval_ms: subscription.params.interval_ms,
                snapshot: payloadSnapshot,
            },
            events: [{
                event_type: 'proxy_wallet_feed',
                subject: subscription.id,
                message: 'wallet snapshot changed',
            }],
        });
        let frame = buildFrame(snapshot);
        if (Buffer.byteLength(frame, 'utf8') <= WALLET_SUBSCRIPTION_MAX_FRAME_BYTES) {
            return frame;
        }
        // Keep push notifications under the WS frame ceiling so large wallets
        // never trigger >1 MiB gateway disconnect/reconnect storms.
        const compactSnapshot = {
            ...snapshot,
            owned: snapshot.owned && typeof snapshot.owned === 'object'
                ? { ...snapshot.owned, objects: [], truncated: true }
                : snapshot.owned,
            owned_complete: snapshot.owned ? false : snapshot.owned_complete,
            frame_truncated: true,
        };
        frame = buildFrame(compactSnapshot);
        if (Buffer.byteLength(frame, 'utf8') <= WALLET_SUBSCRIPTION_MAX_FRAME_BYTES) {
            return frame;
        }
        const minimalSnapshot = {
            schema: snapshot.schema || 'postfiat-wallet-snapshot-v1',
            address: snapshot.address ?? null,
            owner_public_key_hex: snapshot.owner_public_key_hex ?? null,
            asset: snapshot.asset || 'PFT',
            observed_at_ms: snapshot.observed_at_ms || Date.now(),
            owned_complete: false,
            frame_truncated: true,
        };
        frame = buildFrame(minimalSnapshot);
        if (Buffer.byteLength(frame, 'utf8') <= WALLET_SUBSCRIPTION_MAX_FRAME_BYTES) {
            return frame;
        }
        return null;
    }

    function sendWalletNotification(ws, subscription, snapshot, reason) {
        if (ws.readyState !== 1 || subscription.stopped) return false;
        if (isWalletSocketBackpressured(ws)) return false;
        try {
            const frame = encodeWalletNotificationFrame(subscription, snapshot, reason);
            if (frame === null) return false;
            const frameBytes = Buffer.byteLength(frame, 'utf8');
            if (isWalletSocketBackpressured(ws, frameBytes)) return false;
            ws.send(frame);
            return true;
        } catch (_) {
            // Socket closed concurrently while pushing a notification.
            return false;
        }
    }

    function startWalletSubscription(ws, request, subscriptions, maxFanout = 64) {
        const params = normalizeWalletSubscriptionParams(request.params || {});
        const id = `wallet-sub-${Date.now()}-${crypto.randomBytes(4).toString('hex')}`;
        const subscription = {
            id,
            params,
            timer: null,
            initialHandle: null,
            immediateHandle: null,
            stopped: false,
            polling: false,
            lastDigest: null,
            pendingImmediateReason: null,
            triggerImmediatePoll: null,
            _ownerIndexKey: normalizeWalletIndexKey(params.owner_public_key_hex),
            _addressIndexKey: normalizeWalletIndexKey(params.address),
        };
        subscriptions.set(id, subscription);
        registerWalletSubscription(subscription);

        const poll = async (initialReason) => {
            if (subscription.stopped || ws.readyState !== 1 || isWalletSocketBackpressured(ws)) return;
            if (subscription.polling) return;
            subscription.polling = true;
            let currentReason = initialReason;
            try {
                while (!subscription.stopped && ws.readyState === 1 && !isWalletSocketBackpressured(ws)) {
                    try {
                        const snapshot = await boundedRead(maxFanout, () => fetchWalletSnapshotCoalesced(subscription.params));
                        if (subscription.stopped || ws.readyState !== 1) break;
                        const digest = walletSnapshotDigest(snapshot);
                        if (currentReason === 'initial' || digest !== subscription.lastDigest) {
                            if (sendWalletNotification(ws, subscription, snapshot, currentReason)) {
                                subscription.lastDigest = digest;
                            }
                        }
                    } catch (error) {
                        if (subscription.stopped || ws.readyState !== 1) break;
                        const snapshot = {
                            schema: 'postfiat-wallet-snapshot-v1',
                            address: subscription.params.address || null,
                            owner_public_key_hex: subscription.params.owner_public_key_hex || null,
                            asset: subscription.params.asset,
                            observed_at_ms: Date.now(),
                            account: null,
                            account_error: {
                                code: 'proxy_wallet_feed_error',
                                message: error?.message || String(error),
                            },
                            owned: null,
                            owned_error: {
                                code: 'proxy_wallet_feed_error',
                                message: error?.message || String(error),
                            },
                            assets: null,
                            assets_error: subscription.params.include_assets ? {
                                code: 'proxy_wallet_feed_error',
                                message: error?.message || String(error),
                            } : null,
                            sources: { account: null, owned: null, assets: null },
                        };
                        sendWalletNotification(ws, subscription, snapshot, 'error');
                    }
                    if (!subscription.pendingImmediateReason) {
                        break;
                    }
                    currentReason = subscription.pendingImmediateReason;
                    subscription.pendingImmediateReason = null;
                }
            } finally {
                subscription.polling = false;
            }
        };

        subscription.triggerImmediatePoll = (reason = 'fastpay_apply') => {
            if (subscription.stopped || ws.readyState !== 1 || isWalletSocketBackpressured(ws)) return false;
            subscription.pendingImmediateReason = reason;
            if (subscription.polling || subscription.immediateHandle) {
                return true;
            }
            subscription.immediateHandle = setImmediate(() => {
                subscription.immediateHandle = null;
                if (subscription.stopped || ws.readyState !== 1 || isWalletSocketBackpressured(ws)) {
                    subscription.pendingImmediateReason = null;
                    return;
                }
                if (subscription.polling) {
                    return;
                }
                const nextReason = subscription.pendingImmediateReason;
                if (!nextReason) return;
                subscription.pendingImmediateReason = null;
                poll(nextReason);
            });
            return true;
        };

        subscription.timer = setInterval(() => poll('interval'), params.interval_ms);
        subscription.initialHandle = setImmediate(() => {
            subscription.initialHandle = null;
            poll('initial');
        });
        return subscription;
    }

    function normalizeFastpayBroadcastRequest(request) {
        const normalized = parseJsonWithBigInts(stringifyJsonWithBigInts(request));
        if (!normalized.params || typeof normalized.params !== 'object') {
            normalized.params = {};
        }
        return normalized;
    }

    function firstStructuredFastpayResult(results) {
        const hit = results.find((entry) => (
            entry.ok
            && entry.result
            && typeof entry.result === 'object'
            && !Array.isArray(entry.result)
        ));
        return hit ? hit.result : null;
    }

    const fastpayCertificateReplicationInFlight = new Map();

    function isFastpayCertificateApplyMethod(method) {
        return method === 'owned_apply'
            || method === 'owned_unwrap_apply'
            || method === 'owned_apply_v3'
            || method === 'owned_unwrap_apply_v3';
    }

    function parseFastpayCertificateRecord(request) {
        const certJson = request?.params?.cert_json;
        if (typeof certJson !== 'string' || certJson.length === 0) {
            throw new Error(`${request?.method || 'FastPay apply'} requires cert_json`);
        }
        let certificate;
        try {
            certificate = parseJsonWithBigInts(certJson);
        } catch (_) {
            throw new Error('FastPay certificate is not valid JSON');
        }
        const certificateId = crypto.createHash('sha256')
            .update('postfiat.fastpay.proxy-certificate.v1\0')
            .update(request.method)
            .update('\0')
            .update(certJson)
            .digest('hex');
        const committeeEpoch = extractFastpayCommitteeEpoch(certificate);
        return {
            record: {
                certificate_id: certificateId,
                method: request.method,
                request: normalizeFastpayBroadcastRequest(request),
                created_at_ms: Date.now(),
            },
            certificate,
            committeeEpoch,
        };
    }

    function fastpayApplyAck(response) {
        if (response?.ok === true) return { accepted: true, idempotent: false };
        const code = String(response?.error?.code || '');
        const message = String(response?.error?.message || '');
        // Validators verify owner auth and the quorum certificate before they
        // inspect live inputs. UnknownInput therefore means this valid,
        // quorum-locked certificate was already applied during a prior relay
        // attempt; a conflicting quorum certificate cannot exist without an
        // honest validator equivocating.
        if ((code === 'owned_apply_failed'
            || code === 'owned_unwrap_apply_failed'
            || code === 'owned_apply_v3_failed'
            || code === 'owned_unwrap_apply_v3_failed')
            && /UnknownInput/.test(message)) {
            return { accepted: true, idempotent: true };
        }
        return { accepted: false, idempotent: false };
    }

    function fastpayCertificateLockId(record) {
        try {
            const lockId = JSON.parse(record.request.params.cert_json)?.order?.recovery?.lock_id;
            return typeof lockId === 'string' && lockId.length > 0 ? lockId : null;
        } catch (_) {
            return null;
        }
    }

    function launchFastpayCertificateReplication(record, delivery, quorum, committee = null, proof = null) {
        const existing = fastpayCertificateReplicationInFlight.get(record.certificate_id);
        if (existing) return existing;

        const requiresSignedQuorum = record.method === 'owned_apply_v3'
            || record.method === 'owned_unwrap_apply_v3';
        const requestedEpoch = fastpayRequestCommitteeEpoch(record.request);
        const expectedEpoch = committee?.committee_epoch ?? requestedEpoch;
        const isCommitteeAck = (acknowledgement, validatorId) => {
            if (!acknowledgement || acknowledgement.schema !== 'postfiat-fastpay-apply-ack-v1') return false;
            if (acknowledgement.validator_id !== validatorId) return false;
            if (proof && !proof.validAck(acknowledgement)) return false;
            if (!isFastpayCommitteeMember(committee, validatorId)) return false;
            // Older orders can omit epoch metadata. An epoch-bound order
            // requires the matching epoch on every counted acknowledgement.
            if (acknowledgement.committee_epoch == null) return requestedEpoch === null;
            return expectedEpoch === null || acknowledgement.committee_epoch === expectedEpoch;
        };
        let resolveFirst;
        let rejectFirst;
        let firstSettled = false;
        const firstAck = new Promise((resolve, reject) => {
            resolveFirst = resolve;
            rejectFirst = reject;
        });
        const current = fastpayCertificateOutbox.pendingRecord(record.certificate_id) || record;
        const alreadyApplied = new Set(current.applied_validators || []);
        const signedAcknowledgements = new Map(
            (current.apply_acknowledgements || [])
                .filter(acknowledgement => isCommitteeAck(acknowledgement, acknowledgement?.validator_id))
                .map(acknowledgement => [acknowledgement.validator_id, acknowledgement]),
        );
        let resolveQuorum;
        let rejectQuorum;
        let quorumSettled = false;
        const quorumAck = new Promise((resolve, reject) => {
            resolveQuorum = resolve;
            rejectQuorum = reject;
        });
        const maybeResolveQuorum = (updated) => {
            if (quorumSettled || signedAcknowledgements.size < quorum) return;
            let matching = [...signedAcknowledgements.values()];
            if (proof) {
                const groups = new Map();
                for (const ack of matching) {
                    const bucket = groups.get(ack.terminal_state_digest) || [];
                    bucket.push(ack);
                    groups.set(ack.terminal_state_digest, bucket);
                }
                matching = [...groups.values()].find(bucket => bucket.length >= quorum);
                if (!matching) return;
            }
            quorumSettled = true;
            resolveQuorum({
                acknowledgements: matching
                    .sort((left, right) => left.validator_id.localeCompare(right.validator_id)),
                record: updated,
            });
        };
        if (alreadyApplied.size > 0) {
            firstSettled = true;
            resolveFirst({
                validator_id: [...alreadyApplied][0],
                response: null,
                idempotent: true,
                record: current,
            });
        }
        maybeResolveQuorum(current);

        // An older outbox can contain an unsigned UnknownInput delivery. It
        // cannot strand a verified transfer below quorum after an upgrade.
        if (proof && signedAcknowledgements.size < quorum) {
            for (const id of alreadyApplied) {
                if (committee.members.has(id) && !signedAcknowledgements.has(id)) alreadyApplied.delete(id);
            }
        }
        // Unwrap delivery is admitted only after an authenticated acceptance.
        const admitAccepted = () => {
            if (current.operation_digest || fastpayCertificateOutbox.hasPending(record.certificate_id)) return;
            if (proof && fastpayCertificateOutbox.forLock(fastpayCertificateLockId(record))) {
                throw Error('FastPay lock already admitted');
            }
            fastpayCertificateOutbox.enqueue(record);
        };
        const tasks = delivery.map(async candidate => {
            const entry = await candidate;
            if (!entry || alreadyApplied.has(entry.endpoint.validatorId)) return;
            const started = Date.now();
            const validatorId = entry.endpoint.validatorId;
            try {
                const outbound = (record.method === 'owned_apply_v3'
                    || record.method === 'owned_unwrap_apply_v3')
                    ? {
                        ...record.request,
                        params: {
                            ...record.request.params,
                            validator_id: validatorId,
                        },
                    }
                    : record.request;
                const response = await rpcTcpRequest(
                    entry.endpoint.host,
                    entry.endpoint.port,
                    outbound,
                    TCP_TIMEOUT_MS,
                    'fastpay-apply',
                );
                const ack = fastpayApplyAck(response);
                if (!ack.accepted || (requiresSignedQuorum && ack.idempotent)) {
                    return {
                        validator_id: validatorId,
                        ok: false,
                        duration_ms: Date.now() - started,
                        error: response?.error || { code: 'fastpay_apply_rejected' },
                    };
                }
                const structured = response?.result && typeof response.result === 'object'
                    && !Array.isArray(response.result) ? response.result : null;
                const isApplyAckSchema = structured?.schema === 'postfiat-fastpay-apply-ack-v1'
                    && structured.validator_id === validatorId;
                const isMember = isFastpayCommitteeMember(committee, validatorId);
                const signedAcknowledgement = isApplyAckSchema && isCommitteeAck(structured, validatorId)
                    ? structured : null;
                // A registered validator that is not a signer of this FastPay
                // committee (its key was rotated after the committee was recorded)
                // verifies and journals the certificate and answers with an unsigned
                // held-effect receipt. That is its final answer: the delivery to it
                // is done. It never counts toward the signed quorum.
                const heldEffect = !isApplyAckSchema
                    && structured?.schema === 'postfiat-fastpay-held-effect-v1'
                    && structured.signed === false
                    && structured.validator_id === validatorId
                    && typeof structured.lock_id === 'string'
                    && structured.lock_id === fastpayCertificateLockId(record)
                    && (!proof || structured.certificate_digest === proof.certificateDigest);
                if (requiresSignedQuorum && response?.ok === true && heldEffect) {
                    admitAccepted();
                    fastpayCertificateOutbox.markApplied(
                        record.certificate_id,
                        validatorId,
                        null,
                    );
                    return {
                        validator_id: validatorId,
                        ok: true,
                        held: true,
                        signed: false,
                        duration_ms: Date.now() - started,
                        result: structured,
                    };
                }
                if (requiresSignedQuorum && response?.ok === true && isApplyAckSchema && !isMember) {
                    return {
                        validator_id: validatorId,
                        ok: false,
                        duration_ms: Date.now() - started,
                        error: { code: 'proxy_fastpay_non_committee_ack' },
                    };
                }
                if (requiresSignedQuorum && response?.ok === true && !signedAcknowledgement) {
                    return {
                        validator_id: validatorId,
                        ok: false,
                        duration_ms: Date.now() - started,
                        error: { code: 'proxy_fastpay_signed_ack_missing' },
                    };
                }
                if (record.method === 'owned_unwrap_apply' && ack.idempotent && !current.operation_digest) {
                    return { validator_id: validatorId, ok: false };
                }
                admitAccepted();
                const ackStarted = performance.now();
                const updated = requiresSignedQuorum
                    ? await fastpayCertificateOutbox.markAppliedTogether(record.certificate_id, validatorId, signedAcknowledgement)
                    : fastpayCertificateOutbox.markApplied(record.certificate_id, validatorId, signedAcknowledgement);
                if (!updated) throw new Error('FastPay certificate missing from durable outbox');
                if (signedAcknowledgement) {
                    signedAcknowledgements.set(
                        validatorId,
                        structuredClone(signedAcknowledgement),
                    );
                    updated.proxy_ack_ms = performance.now() - ackStarted;
                    maybeResolveQuorum(updated);
                }
                const result = {
                    validator_id: validatorId,
                    ok: true,
                    idempotent: ack.idempotent,
                    duration_ms: Date.now() - started,
                    result: response?.result || null,
                };
                if (!firstSettled) {
                    firstSettled = true;
                    resolveFirst({
                        validator_id: validatorId,
                        response,
                        idempotent: ack.idempotent,
                        record: updated,
                    });
                }
                return result;
            } catch (error) {
                return {
                    validator_id: validatorId,
                    ok: false,
                    duration_ms: Date.now() - started,
                    error: { code: 'proxy_fastpay_endpoint_error', message: error?.message || String(error) },
                };
            }
        });

        const done = Promise.all(tasks).then((results) => {
            const updated = fastpayCertificateOutbox.pendingRecord(record.certificate_id);
            if (updated && RPC_FLEET.every(entry => updated.applied_validators.includes(entry.validatorId))) {
                fastpayCertificateOutbox.complete(record.certificate_id);
            }
            if (!firstSettled) {
                firstSettled = true;
                rejectFirst(new Error('FastPay certificate was not accepted by any validator'));
            }
            if (requiresSignedQuorum && !quorumSettled) {
                quorumSettled = true;
                rejectQuorum(new Error(
                    `FastPay certificate received ${signedAcknowledgements.size}/${quorum} signed durable apply acknowledgements`,
                ));
            }
            return results;
        }).finally(() => {
            fastpayCertificateReplicationInFlight.delete(record.certificate_id);
        });
        // Recovery observes only done. A failed write or an unreachable
        // committee must still reject foreground waiters without producing
        // an unhandled rejection on the unused receipt promise.
        done.catch(() => console.error(`FastPay replication deferred id=${record.certificate_id}`));
        firstAck.catch(() => {});
        quorumAck.catch(() => {});
        const launched = { firstAck, quorumAck, done };
        fastpayCertificateReplicationInFlight.set(record.certificate_id, launched);
        return launched;
    }

    const finishingCertificates = new Map();
    const earlyMargin = blockHeight(process.env.FASTPAY_EARLY_DURABLE_MIN_BLOCKS_REMAINING) ?? 2n;
    const transferVerifier = runtime.FASTPAY_VERIFY_ONCE_ENABLED
        ? require('./fastpay-verify-once').createTransferVerifier() : null;

    const recoverCertificate = createRecovery({
        fleet: RPC_FLEET,
        box: fastpayCertificateOutbox,
        request: async (endpoint, request) => parseJsonWithBigInts(await rpcTcpRequestLine(
            endpoint.host, endpoint.port, request, TCP_TIMEOUT_MS, 'fastpay-apply',
        )),
        refreshHeight: committee => waitForFastpayConvergedGroup(RPC_FLEET, {
            committee, freshHeight: true, forceHeightRefresh: true,
        }),
        async submit(id, fastlane_primary_json, majority, validateReceipt) {
            // The expected proposer may itself be silent. Use a responder from the fresh tip.
            const proposer = preferredNextProposerEndpoint(RPC_FLEET);
            // A finality connection stays occupied until a block commits. Fill
            // spare lanes on this same tip before queuing behind that block.
            const available = majority.filter(({ endpoint }) => {
                const gate = mempoolSubmitGates.get(endpointAddressKey(endpoint));
                return !gate || (!gate.plainRunning && !gate.waiting.length
                    && gate.finalityRunning < FINALITY_CONNECTIONS_PER_VALIDATOR);
            });
            if (!available.length) throw upstreamBusyError('FastPay recovery finality lanes occupied');
            const first = available.find(({ endpoint }) => endpoint === proposer) || available[0];
            const second = available.find(({ endpoint }) => endpoint.validatorId !== first.endpoint.validatorId
                && validatorAddressKey(endpoint) !== validatorAddressKey(first.endpoint));
            // A height-specific filing can be stale long before the ordinary
            // finality timeout. Release the socket, then reconcile on a fresh tip.
            const timeout = Math.min(runtime.FINALITY_TCP_TIMEOUT_MS ?? TCP_TIMEOUT_MS, 8 * recoveryItemMs);
            const request = {
                version: 'postfiat-local-rpc-v1', id: `proxy-recovery-${id}`,
                method: 'mempool_submit_fastlane_primary_finality', params: { fastlane_primary_json },
            };
            // Pin each copy to its own validator. Ordinary forwarding could fail
            // over to the other copy's endpoint or a different tip. Each RPC
            // keeps its gate until it settles, even after the first valid receipt.
            const targets = second ? [first, second] : [first];
            return Promise.any(targets.map(({ endpoint }) =>
                rpcTcpRequest(endpoint.host, endpoint.port, request, timeout, FINALITY_UPSTREAM_CHANNEL)
                    .then(validateReceipt)));
        },
    });

    function recoveryResponse(request, id, outcome) {
        const status = outcome.status;
        const fields = { certificate_id: id, status, reveal_status: status, certificate_final: false,
            applied_final: status === 'confirmed', tx_id: outcome.tx_id };
        if (status === 'confirmed') {
            return responseEnvelope(request.id, true, {
                ...fields, settled: true, finality_status: 'confirmed',
                apply_acknowledgements: outcome.apply_acknowledgements || [],
            }, null, []);
        }
        return responseEnvelope(request.id, false, null, {
            ...fields, code: 'fastpay_recovery_' + status, message: `FastPay recovery: ${status}`,
        }, []);
    }

    function timedRecovery(method, certificate) {
        if (!['owned_apply_v3', 'owned_unwrap_apply_v3'].includes(method)) return null;
        const recovery = certificate?.order?.recovery;
        if (certificate?.order?.domain?.schema === 'postfiat-owned-certificate-domain-v3') {
            if (!recovery) throw Error('Missing FastPay recovery window');
            return recovery;
        }
        // Older, untimed RPCs lack the signed v3 window.
        return recovery && ['expires_at_height', 'valid_from_height', 'recovery_closes_at_height']
            .some(field => Object.hasOwn(recovery, field)) ? recovery : null;
    }

    async function broadcastFastpayCertificate(request, recovering = false) {
        const requestedEarly = request.params?.return_on_durable_enqueue === true;
        if (Object.hasOwn(request.params || {}, 'return_on_durable_enqueue')) {
            request = { ...request, params: { ...request.params } };
            delete request.params.return_on_durable_enqueue;
        }
        const { record, certificate, committeeEpoch } = parseFastpayCertificateRecord(request);
        const id = record.certificate_id;
        // Keep a reference through verification and the fresh height read.
        const joined = finishingCertificates.get(id);
        const recovery = timedRecovery(request.method, certificate);
        const unwrap = ['owned_unwrap_apply_v3', 'owned_unwrap_apply'].includes(request.method);
        const pending = fastpayCertificateOutbox.pendingRecord(id);
        let replayedTerminal = fastpayCertificateOutbox.terminal(record);
        const strict = request.method === 'owned_apply_v3'
            && (recovery || runtime.FASTPAY_CERTIFY_ENABLED || runtime.fastpayV2 || pending?.verified_transfer);
        if (replayedTerminal && !recovery && !requestedEarly && !recovering && !strict) {
            return responseEnvelope(request.id, true, replayedTerminal, null, []);
        }
        const roster = recovery ? await resolveFastpayCommittee(RPC_FLEET, { epoch: committeeEpoch }) : null;
        const window = recovery ? validateWindow(recovery, roster.policy) : null;
        const verifyStarted = performance.now();
        let proof = null;
        if (strict || (unwrap && recovery)) {
            const group = roster || await resolveFastpayCommittee(RPC_FLEET, { epoch: committeeEpoch });
            if (unwrap) proof = await verifyUnwrap(certificate, group);
            else {
                proof = transferVerifier && !recovering
                    ? await transferVerifier.verify(record.request.params.cert_json, group)
                    : await verifyTransfer(certificate, group);
                record.verified_transfer = true;
            }
        }
        const checkEarly = window && requestedEarly && !pending && !replayedTerminal;
        // A historical roster can have too few seats left in today's fleet
        // even to read a height. Its keys and quorum still bind the certificate.
        const useActive = roster && (recovering || pending?.reveal || roster.active === false
            || RPC_FLEET.filter(e => roster.members.has(e.validatorId)).length < roster.quorum);
        let active = useActive || checkEarly
            ? await resolveFastpayCommittee(RPC_FLEET, { forceRefresh: Boolean(useActive) }) : null;
        const route = await waitForFastpayConvergedGroup(RPC_FLEET, {
            committeeEpoch, committee: useActive ? active : roster, freshHeight: Boolean(window || requestedEarly),
            returnAtQuorum: true,
            forceHeightRefresh: Boolean(window && (recovering || replayedTerminal)),
        });
        const { delivery, attempts, wait_ms } = route;
        const committee = roster || route.committee;
        const { quorum } = committee;
        let { majority } = route;
        let tip = blockHeight(majority[0].status.block_height);
        if (window && tip === null) throw Error('Missing FastPay fleet height');
        if (checkEarly && tip + 1n < window.expiry && (!active.roster || active.fingerprint !== roster.fingerprint)) {
            throw Error('Inactive FastPay committee');
        }
        // A warm epoch lookup may predate a rotation. Get active agreement
        // before reading the retained lock so concurrent retries see one owner.
        if (window && tip > window.expiry && !useActive) {
            active = await resolveFastpayCommittee(RPC_FLEET, { forceRefresh: true });
            if (active.fingerprint !== committee.fingerprint) {
                const current = await waitForFastpayConvergedGroup(RPC_FLEET, { committee: active, freshHeight: true });
                majority = current.majority;
                const currentTip = blockHeight(majority[0].status.block_height);
                if (currentTip < tip) return recoveryResponse(request, id, { status: 'pending' });
                tip = currentTip;
            }
        }
        const early = requestedEarly && window && window.expiry - tip > earlyMargin && window.expiry - tip >= 2n;
        replayedTerminal = fastpayCertificateOutbox.terminal(record);
        const distinctVotes = new Set(
            (Array.isArray(certificate?.votes) ? certificate.votes : [])
                .map(vote => vote?.validator_id)
                .filter(validatorId => isFastpayCommitteeMember(committee, validatorId)),
        );
        if (distinctVotes.size < quorum) {
            throw new Error(`FastPay certificate has ${distinctVotes.size} distinct committee votes, need ${quorum}`);
        }
        const enqueueStarted = performance.now();
        if (window) {
            let existing = fastpayCertificateOutbox.forLock(recovery.lock_id);
            if (existing && existing.certificate_id !== id) {
                // Recovery uses the original witness and its receipt set. Never
                // answer a direct request with receipts for a different witness.
                const original = parseFastpayCertificateRecord(existing.request);
                if (original.record.certificate_id !== existing.certificate_id
                    || (tip + 1n < window.expiry && !existing.reveal)) {
                    throw Error('FastPay lock already retained with different certificate bytes');
                }
                const response = await broadcastFastpayCertificate(existing.request, recovering);
                return response && { ...response, id: request.id };
            }
            // Redemption may activate after a historical order was archived.
            if (['expired', 'retired'].includes(existing?.status) && existing.reason !== 'reveal_pruned'
                && tip > window.expiry && redemptionActive(majority, active, tip)) {
                existing = fastpayCertificateOutbox.enqueue(record, true);
            }
            if (['confirmed', 'cancelled', 'expired', 'retired'].includes(existing?.status)) {
                return recoveryResponse(request, id, { ...existing.reveal, status: existing.status });
            }
            if (tip + 1n >= window.expiry || existing?.reveal) {
                const retained = existing || (unwrap ? record : fastpayCertificateOutbox.enqueue(record));
                if (tip <= window.expiry) return recoveryResponse(request, id, { status: 'pending' });
                const outcome = await recoverCertificate({
                    record: retained, certificate, committee, active, majority, proof, tip, close: window.close,
                });
                return recoveryResponse(request, id, outcome);
            }
        }
        if (replayedTerminal && !recovering) {
            if (proof && (replayedTerminal.certificate_quorum !== quorum
                || !replayedTerminal.apply_acknowledgements.every(proof.validAck)
                || new Set(replayedTerminal.apply_acknowledgements.map(a => a.terminal_state_digest)).size !== 1)) {
                throw new Error('Invalid stored FastPay quorum');
            }
            if (!early) return responseEnvelope(request.id, true, replayedTerminal, null, []);
        }
        const durable = unwrap && !pending && !replayedTerminal ? record : fastpayCertificateOutbox.enqueue(record);
        const fanoutStarted = performance.now();
        const timing = { convergence_wait_ms: wait_ms, proxy_verify_ms: enqueueStarted - verifyStarted,
            proxy_enqueue_ms: fanoutStarted - enqueueStarted };
        if (!replayedTerminal && !joined && !finishingCertificates.has(id)) {
            // One owner constructs the terminal result, including on crash recovery.
            const finish = async () => {
                const launched = launchFastpayCertificateReplication(durable, delivery, quorum, committee, proof);
                return finishFastpayCertificate({ launched, request, certificate, record, quorum, committee,
                    attempts, wait_ms, distinctVotes, timing, fanoutStarted });
            };
            const work = early ? new Promise(resolve => setImmediate(resolve)).then(finish) : finish();
            finishingCertificates.set(id, work);
            work.then(() => {
                // Keep the shared result available until a deferred terminal write has run.
                if (fastpayCertificateOutbox.wal) setImmediate(() => finishingCertificates.delete(id));
                else finishingCertificates.delete(id);
            }, () => {
                finishingCertificates.delete(id);
                console.error(`FastPay apply deferred id=${id}`);
            });
        }
        if (early) {
            return responseEnvelope(request.id, true, {
                schema: 'postfiat-fastpay-durable-certificate-v1', durable: true, durable_enqueued: true,
                certificate_id: id, certificate_digest: proof.certificateDigest,
                lock_id: certificate.order.recovery.lock_id,
                committee_epoch: committeeEpoch, certificate_quorum: quorum,
                apply_pending: !replayedTerminal, applied_final: Boolean(replayedTerminal),
                finality_status: replayedTerminal ? 'applied' : 'being_applied', ...timing,
            }, null, []);
        }
        if (replayedTerminal) {
            const launched = launchFastpayCertificateReplication(durable, delivery, quorum, committee, proof);
            if (!window) await launched.done;
            return;
        }
        // Replication and the terminal writer already own pre-expiry delivery.
        // A timer retry must release its slot even if quorum never arrives.
        if (recovering && window) return;
        const result = await (joined || finishingCertificates.get(id));
        if (window) {
            // A slow quorum can cross the cut-off during fan-out.
            const fresh = await waitForFastpayConvergedGroup(RPC_FLEET, {
                committee: route.committee, freshHeight: true, forceHeightRefresh: window.expiry - tip <= 4n,
            });
            const height = blockHeight(fresh.majority[0].status.block_height);
            if (height === null || height + 1n >= window.expiry) {
                return recoveryResponse(request, id, { status: 'pending' });
            }
        }
        return responseEnvelope(request.id, true, result, null, [{
            event_type: 'proxy_fastpay_certificate_finality', subject: request.method,
            message: `FastPay certificate finalized with ${result.apply_acknowledgements.length}/${quorum} signed durable apply acknowledgements. Background fleet replication continues.`,
        }]);
    }

    async function finishFastpayCertificate({ launched, request, certificate, record, quorum, committee,
        attempts, wait_ms, distinctVotes, timing, fanoutStarted }) {
        const requiresSignedQuorum = request.method === 'owned_apply_v3'
            || request.method === 'owned_unwrap_apply_v3';
        const finality = requiresSignedQuorum
            ? await launched.quorumAck
            : await launched.firstAck.then(acknowledgement => ({
                acknowledgements: [],
                record: acknowledgement.record,
                legacy_ack: acknowledgement,
            }));
        const quorumAt = performance.now();
        // Do not await launched.done: fleet replication continues from the
        // durable outbox and is replayed after proxy restart.
        const applied = finality.record?.applied_validators || [];
        const appliedFleetCount = RPC_FLEET.filter(entry => applied.includes(entry.validatorId)).length;
        const acknowledgements = finality.acknowledgements || [];
        const structured = acknowledgements[0]
            || (finality.legacy_ack?.response?.result
                && typeof finality.legacy_ack.response.result === 'object'
                ? finality.legacy_ack.response.result : null);
        const terminalResult = {
            schema: 'postfiat-fastpay-certificate-finality-v1',
            ...timing,
            proxy_durable_quorum_ms: quorumAt - fanoutStarted,
            proxy_ack_ms: finality.record.proxy_ack_ms ?? 0,
            method: request.method,
            certificate_id: record.certificate_id,
            certificate_final: true,
            certificate_quorum: quorum,
            certificate_vote_count: distinctVotes.size,
            committee_epoch: committee.committee_epoch,
            committee_validator_count: committee.validator_count,
            apply_ack_validator: finality.legacy_ack?.validator_id || null,
            apply_ack_idempotent: finality.legacy_ack?.idempotent || false,
            apply_acknowledgements: acknowledgements,
            applied_count: applied.length,
            fleet_count: RPC_FLEET.length,
            replication_pending_count: Math.max(0, RPC_FLEET.length - appliedFleetCount),
            convergence_attempts: attempts,
            convergence_wait_ms: wait_ms,
            created_objects: Array.isArray(structured?.created_objects) ? structured.created_objects : [],
            summary: structured?.summary || 'quorum certificate finalized; fleet replication continues asynchronously',
        };
        const persistTerminal = () => {
            const started = performance.now();
            const terminalRecord = fastpayCertificateOutbox.markTerminal(record.certificate_id, terminalResult);
            if (terminalRecord && RPC_FLEET.every(entry => terminalRecord.applied_validators.includes(entry.validatorId))) {
                fastpayCertificateOutbox.complete(record.certificate_id);
            }
            if (requiresSignedQuorum) {
                console.log(`[fastpay-${request.method}] id=${record.certificate_id} convergence_ms=${wait_ms}`
                    + ` enqueue_ms=${timing.proxy_enqueue_ms} durable_quorum_ms=${quorumAt - fanoutStarted}`
                    + ` terminal_ms=${performance.now() - started}`);
            }
        };
        if (requiresSignedQuorum && fastpayCertificateOutbox.wal) {
            setImmediate(() => {
                try { persistTerminal(); }
                catch { console.error(`FastPay terminal write deferred id=${record.certificate_id}`); }
            });
        } else persistTerminal();
        notifyWalletSubscribersForOwnedApply({
            method: request.method,
            request,
            result: terminalResult,
            certificate,
        });
        if (terminalResult.replication_pending_count > 0) {
            launched.done.then(() => {
                notifyWalletSubscribersForOwnedApply({
                    method: request.method,
                    request,
                    result: terminalResult,
                    certificate,
                });
            }).catch(() => {});
        }
        return terminalResult;
    }

    let fastpayRouteWarmupTimer = null;
    let fastpayRouteWarmupInitial = null;

    function startFastpayRouteWarmup() {
        if (runtime.FASTPAY_ROUTE_WARMUP_ENABLED !== true || fastpayRouteWarmupTimer) {
            return {
                timer: fastpayRouteWarmupTimer,
                initial: fastpayRouteWarmupInitial,
            };
        }

        const refreshMs = Number.isInteger(runtime.FASTPAY_ROUTE_REFRESH_MS)
            && runtime.FASTPAY_ROUTE_REFRESH_MS >= 250
            ? runtime.FASTPAY_ROUTE_REFRESH_MS
            : Math.max(250, Math.floor(FASTPAY_FLEET_STATUS_CACHE_MS / 2));
        // Budget for two committee waves within a normal refresh interval.
        // A single unreachable validator must not consume both cache TTLs.
        const probe = {
            forceRefresh: true,
            timeoutMs: Math.min(8000, Math.max(1000, Math.floor(refreshMs / 2))),
        };
        const refreshCommittee = async () => {
            const active = await resolveFastpayCommittee(RPC_FLEET, probe);
            // V3 orders name an epoch. Warm that exact lookup independently:
            // never alias an active/fallback answer to a historical request.
            if (active.committee_epoch === null || !FASTPAY_COMMITTEE_CACHE_MS) return active;
            return resolveFastpayCommittee(RPC_FLEET, { ...probe, epoch: active.committee_epoch });
        };
        const refresh = async () => {
            if (upstreamStopped) return null;
            if (ENABLE_UPSTREAM_KEEPALIVE) {
                runtime.fastpayV2?.preconnect();
                for (const { host, port } of RPC_FLEET) {
                    upstreamRpcConnection(host, port, 'fastpay-vote').preconnect();
                    upstreamRpcConnection(host, port, 'fastpay-apply').preconnect();
                }
            }
            const [statuses, committee] = await Promise.all([
                collectFastpayFleetStatuses(RPC_FLEET, probe),
                refreshCommittee(),
            ]);
            const majority = convergedFleetGroup(statuses, committee.members);
            const committeeConvergedCount = majority.filter(
                (entry) => isFastpayCommitteeMember(committee, entry.endpoint.validatorId),
            ).length;
            const quorum = committee.quorum;
            if (committeeConvergedCount < quorum) {
                throw new Error(
                    `FastPay route warmup found only ${committeeConvergedCount}/${committee.validator_count} converged committee validators (need ${quorum})`,
                );
            }
            return {
                converged_count: majority.length,
                committee_converged_count: committeeConvergedCount,
                quorum,
                committee_epoch: committee.committee_epoch,
                committee_size: committee.validator_count,
            };
        };

        let refreshing = false;
        const tick = async () => {
            if (refreshing) return null;
            refreshing = true;
            try {
                return await refresh();
            } catch (error) {
                console.error(`FastPay route warmup deferred: ${error.message || error}`);
                return null;
            } finally {
                refreshing = false;
            }
        };
        fastpayRouteWarmupInitial = tick();
        fastpayRouteWarmupTimer = setInterval(tick, refreshMs);
        fastpayRouteWarmupTimer.unref?.();
        return { timer: fastpayRouteWarmupTimer, initial: fastpayRouteWarmupInitial };
    }

    let fastpayCertificateRecoveryTimer = null;
    const recoveryItems = new Set();
    const recoveryItemMs = runtime.FASTPAY_RECOVERY_ITEM_TIMEOUT_MS ?? 1000;
    const recoveryWorkers = 12;

    async function retryCertificate({ id, delivered, tip }) {
        try {
            const record = fastpayCertificateOutbox.pendingRecord(id)
                || (tip !== undefined && fastpayCertificateOutbox.deliveredRecord(id));
            if (record) await broadcastFastpayCertificate(record.request, true);
        } catch (error) {
            if (delivered && error.code === 'fastpay_recovery_committee_unknown_epoch'
                && fastpayCertificateOutbox.retireLegacyDelivery(id, tip)) {
                console.warn(JSON.stringify({ event: 'fastpay_legacy_delivery_retired', certificate_id: id,
                    code: error.code, tip_height: String(tip), archived: true }));
                return;
            }
            throw error;
        }
    }

    function startFastpayCertificateRecovery() {
        if (!FASTPAY_CERTIFICATE_FINALITY_ENABLED || fastpayCertificateRecoveryTimer) return null;
        let running = false;
        let confirming = 0, nextConfirmation = 0;
        const recover = async () => {
            const pending = [], deferred = fastpayCertificateOutbox.deliveredWindows();
            for (const item of fastpayCertificateOutbox.pendingWindows()) {
                if (item.awaitingClose || fastpayCertificateReplicationInFlight.has(item.id) || finishingCertificates.has(item.id)) {
                    if (item.expiry !== null) deferred.push(item);
                } else pending.push(item);
            }
            // Delivery to every validator can finish before any block carries
            // the effect. Revisit these cached answers once the order expires.
            if (deferred.length) {
                const { statuses } = await collectFreshHeight(RPC_FLEET, fleetFallbackCommittee(RPC_FLEET),
                    Math.floor(RPC_FLEET.length / 2) + 1, { forceRefresh: true });
                const heights = statuses.map(s => blockHeight(s.status.block_height)).sort((a, b) => Number(b - a));
                const tip = heights[Math.floor(RPC_FLEET.length / 2)];
                const confirmations = [];
                for (const item of deferred) {
                    // A committed reveal needs no additional work before its
                    // first possible decision block. Leave those slots to unfiled locks.
                    if (item.expiry === null || !(tip > item.expiry) || recoveryItems.has(item.id)) continue;
                    if (!item.awaitingClose) pending.push({ ...item, tip });
                    else if (tip + 1n >= item.close) confirmations.push(item);
                }
                // Decisions target one block. Bound even calls that outlive their
                // worker, and rotate the batch so a stale height cannot pin the head.
                const slots = Math.min(3, FINALITY_CONNECTIONS_PER_VALIDATOR) - confirming;
                for (let i = 0; i < Math.min(slots, confirmations.length); i++) {
                    pending.push(confirmations[nextConfirmation++ % confirmations.length]);
                }
            }
            pending.sort(({ close: left }, { close: right }) => {
                if (left === right) return 0;
                return left !== null && (right === null || left < right) ? -1 : 1;
            });
            // Keep several filings in the same block. A slow RPC yields its
            // worker but keeps its certificate until the actual call finishes.
            const queue = pending.values();
            async function worker() {
                for (const item of queue) {
                    if (upstreamStopped) return;
                    const { id } = item;
                    if (recoveryItems.has(id)) continue;
                    recoveryItems.add(id);
                    if (item.awaitingClose) confirming++;
                    const work = retryCertificate(item)
                        .catch(error => console.error(`FastPay certificate recovery deferred: ${error.message || error}`))
                        .finally(() => {
                            recoveryItems.delete(id);
                            if (item.awaitingClose) confirming--;
                        });
                    let timer;
                    await Promise.race([work, new Promise(resolve => { timer = setTimeout(resolve, recoveryItemMs); })]);
                    clearTimeout(timer);
                }
            }
            await Promise.all(Array.from({ length: Math.min(recoveryWorkers, pending.length) }, worker));
        };
        const tick = () => {
            if (running) return;
            running = true;
            recover().catch(error => console.error('FastPay recovery deferred:', error.message))
                .finally(() => { running = false; });
        };
        tick();
        fastpayCertificateRecoveryTimer = setInterval(
            tick,
            Number.isInteger(FASTPAY_CERTIFICATE_RETRY_MS) && FASTPAY_CERTIFICATE_RETRY_MS >= 250
                ? FASTPAY_CERTIFICATE_RETRY_MS
                : 2000,
        );
        fastpayCertificateRecoveryTimer.unref?.();
        return fastpayCertificateRecoveryTimer;
    }

    async function broadcastFastpayMutation(request) {
        if (request.params?.return_on_durable_enqueue !== undefined
            && (request.method !== 'owned_apply_v3' || !runtime.FASTPAY_CERTIFY_ENABLED
                || !FASTPAY_CERTIFICATE_FINALITY_ENABLED || !fastpayCertificateOutbox
                || typeof request.params.return_on_durable_enqueue !== 'boolean')) {
            throw new Error('FastPay durable certification unavailable');
        }
        if (FASTPAY_CERTIFICATE_FINALITY_ENABLED
            && fastpayCertificateOutbox
            && isFastpayCertificateApplyMethod(request.method)) {
            return broadcastFastpayCertificate(request);
        }
        // BFT FastPay apply semantics: an owned-apply (wrap/unwrap/owned_apply) is
        // final once a quorum of committee validators apply it — the L1 execution
        // engine (apply_owned_certificate) accepts a certificate at the committee's
        // BFT quorum threshold. We still broadcast to every converged fleet
        // validator for replication, but resolve success at committee quorum.
        //
        // FASTPAY_BROADCAST_REQUIRED_COUNT overrides the threshold (e.g. set to
        // the fleet size to restore the old all-validator requirement for testing).
        const explicitRequiredCountRaw = Number.parseInt(
            process.env.FASTPAY_BROADCAST_REQUIRED_COUNT || '0',
            10,
        );
        const explicitRequiredCount = Number.isInteger(explicitRequiredCountRaw) && explicitRequiredCountRaw > 0
            ? explicitRequiredCountRaw
            : null;
        const committeeEpoch = fastpayRequestCommitteeEpoch(request);
        const recovery = ['owned_apply_v3', 'owned_unwrap_apply_v3'].includes(request.method)
            ? timedRecovery(request.method, parseJsonWithBigInts(request.params.cert_json)) : null;
        const {
            majority,
            delivery,
            committee,
            quorum,
            required_count,
            attempts,
            wait_ms,
        } = await waitForFastpayConvergedGroup(RPC_FLEET, {
            committeeEpoch,
            freshHeight: Boolean(recovery),
            ...(explicitRequiredCount !== null ? { requiredCount: explicitRequiredCount } : {}),
        });
        if (recovery) {
            const { expiry } = validateWindow(recovery, committee.policy);
            const height = blockHeight(majority[0].status.block_height);
            if (height === null || height + 1n >= expiry) return recoveryResponse(request, null, { status: 'pending' });
        }
        const requiredDenominator = explicitRequiredCount !== null
            ? RPC_FLEET.length
            : committee.validator_count;
        const normalized = normalizeFastpayBroadcastRequest(request);
        const primary = RPC_FLEET.find((entry) => entry.host === RPC_HOST && entry.port === RPC_PORT)
            || RPC_FLEET[0];

        return new Promise((resolve) => {
            const results = [];
            let converged = majority.length;
            let settled = 0;
            let resolved = false;

            const isHeldEffectResult = (result) => (
                Boolean(result)
                && typeof result === 'object'
                && !Array.isArray(result)
                && result.schema === 'postfiat-fastpay-held-effect-v1'
                && result.signed === false
            );
            const allSuccesses = () => results.filter((entry) => entry.ok);
            const quorumSuccesses = () => results.filter((entry) => {
                if (!entry.ok) return false;
                if (explicitRequiredCount !== null) return true;
                if (!isFastpayCommitteeMember(committee, entry.validator_id)) return false;
                if (isHeldEffectResult(entry.result)) return false;
                if (entry.result?.schema === 'postfiat-fastpay-apply-ack-v1') {
                    if (entry.result.validator_id !== entry.validator_id) return false;
                    if (
                        committee.committee_epoch !== null
                        && entry.result.committee_epoch !== undefined
                        && entry.result.committee_epoch !== null
                        && entry.result.committee_epoch !== committee.committee_epoch
                    ) {
                        return false;
                    }
                }
                return true;
            });
            const primarySucceeded = () => allSuccesses()
                .some((entry) => entry.validator_id === primary.validatorId);

            const successResponse = () => {
                const applied = quorumSuccesses();
                const structured = firstStructuredFastpayResult(applied);
                return responseEnvelope(
                    request.id,
                    true,
                    {
                        schema: 'postfiat-fastpay-broadcast-result-v1',
                        method: request.method,
                        applied_count: applied.length,
                        converged_count: converged,
                        fleet_count: RPC_FLEET.length,
                        quorum,
                        committee_epoch: committee.committee_epoch,
                        committee_validator_count: committee.validator_count,
                        required_count,
                        quorum_fast: true,
                        convergence_attempts: attempts,
                        convergence_wait_ms: wait_ms,
                        primary_validator: primary.validatorId,
                        primary_required: FASTPAY_REQUIRE_PRIMARY_SUCCESS,
                        primary_succeeded: primarySucceeded(),
                        pending_count: delivery.length - settled,
                        object_id: normalized.params.object_id || null,
                        created_objects: Array.isArray(structured?.created_objects)
                            ? structured.created_objects
                            : [],
                        summary: structured?.summary || null,
                        validators: results,
                    },
                    null,
                    [{
                        event_type: 'proxy_fastpay_broadcast',
                        subject: request.method,
                        message: `FastPay ${request.method} applied on ${applied.length}/${requiredDenominator} validators`,
                    }],
                );
            };

            const failureResponse = () => {
                const failures = results.filter((entry) => !entry.ok);
                return responseEnvelope(
                    request.id,
                    false,
                    null,
                    {
                        code: 'proxy_fastpay_broadcast_failed',
                        message: `FastPay ${request.method} failed before ${required_count}/${requiredDenominator} validator completion`,
                        validators: failures,
                    },
                    [{
                        event_type: 'proxy_fastpay_broadcast',
                        subject: request.method,
                        message: `FastPay ${request.method} broadcast failed before required validator completion`,
                    }],
                );
            };

            let resolvedSuccess = false;
            let resolvedPendingCount = 0;
            let resolvedResult = null;
            const resolveSuccess = () => {
                const response = successResponse();
                resolvedSuccess = true;
                resolvedPendingCount = response.result?.pending_count || 0;
                resolvedResult = response.result;
                notifyWalletSubscribersForOwnedApply({
                    method: request.method,
                    request,
                    result: response.result,
                });
                resolve(response);
            };

            const maybeResolve = () => {
                if (resolved) {
                    // If we resolved early at quorum while remaining validators were still
                    // replicating, notify once all remaining validators settle so lagging
                    // replicas/reads cannot leave subscribers stale until their next interval.
                    if (resolvedSuccess && resolvedPendingCount > 0 && settled === delivery.length) {
                        resolvedPendingCount = 0;
                        notifyWalletSubscribersForOwnedApply({
                            method: request.method,
                            request,
                            result: resolvedResult,
                        });
                    }
                    return;
                }
                if (
                    quorumSuccesses().length >= required_count
                    && (!FASTPAY_REQUIRE_PRIMARY_SUCCESS || primarySucceeded())
                ) {
                    resolved = true;
                    resolveSuccess();
                    return;
                }
                if (settled === delivery.length) {
                    resolved = true;
                    const ok = quorumSuccesses().length >= required_count
                        && (!FASTPAY_REQUIRE_PRIMARY_SUCCESS || primarySucceeded());
                    // DIAGNOSTIC: log the per-validator broadcast outcome so apply
                    // failures on individual validators are visible.
                    const tally = results.map((r) => ({
                        v: r.validator_id,
                        ok: r.ok,
                        err: r.error ? (r.error.message || r.error.code || JSON.stringify(r.error)).slice(0, 200) : null,
                    }));
                    console.log(`[fastpay-broadcast] method=${request.method} ok=${ok} applied=${quorumSuccesses().length}/${requiredDenominator} required=${required_count} tally=${JSON.stringify(tally)}`);
                    if (ok) {
                        resolveSuccess();
                    } else {
                        resolve(failureResponse());
                    }
                }
            };

            delivery.forEach(async candidate => {
                const entry = await candidate;
                if (!entry) {
                    settled += 1;
                    maybeResolve();
                    return;
                }
                if (!majority.includes(entry)) converged++;
                const started = Date.now();
                const outbound = (request.method === 'owned_apply_v3'
                    || request.method === 'owned_unwrap_apply_v3')
                    ? {
                        ...normalized,
                        params: {
                            ...normalized.params,
                            validator_id: entry.endpoint.validatorId,
                        },
                    }
                    : normalized;
                rpcTcpRequest(
                    entry.endpoint.host,
                    entry.endpoint.port,
                    outbound,
                    TCP_TIMEOUT_MS,
                    'fastpay-apply',
                )
                    .then((response) => {
                        results.push({
                            validator_id: entry.endpoint.validatorId,
                            ok: response.ok === true,
                            duration_ms: Date.now() - started,
                            result: response.result || null,
                            error: response.error || null,
                        });
                    })
                    .catch((error) => {
                        results.push({
                            validator_id: entry.endpoint.validatorId,
                            ok: false,
                            duration_ms: Date.now() - started,
                            result: null,
                            error: {
                                code: 'proxy_fastpay_endpoint_error',
                                message: error?.message || String(error),
                            },
                        });
                    })
                    .finally(() => {
                        settled += 1;
                        maybeResolve();
                    });
            });
        });
    }


    return { readFastpayFenceStatuses, UPSTREAM_IDLE_RETIRE_MS, UPSTREAM_MAX_REQUESTS_PER_CONNECTION, UpstreamRpcConnection,
FINALITY_MEMPOOL_SUBMIT_METHODS,
FINALITY_UPSTREAM_CHANNEL,
MempoolSubmitGate,
PLAIN_MEMPOOL_SUBMIT_METHODS,
READ_REPLICAS,
REPLICA_DECLINE_CODES,
REPLICA_READ_METHODS,
mempoolSubmitKind,
parseReadReplicas,
stopUpstreamRpc,
UpstreamRpcLanePool,
addProxyRouteEvent,
bftQuorumThreshold,
broadcastFastpayMutation,
canonicalReadResult,
chooseOwnedVoteEndpoint,
clearFastpayCommitteeCache,
clearFastpayFleetStatusCache,
clearUnhealthyEndpoints,
closeUpstreamRpcConnections,
collectFastpayFleetStatuses,
collectFleetStatuses,
conciseRpcError,
convergedFleetGroup,
fastpayRequestCommitteeEpoch,
fetchWalletSnapshot,
firstStructuredFastpayResult,
fleetFallbackCommittee,
getActiveWalletSubscriptionRegistryStats,
isFastpayBroadcastMethod,
isFastpayCertificateApplyMethod,
isFastpayCommitteeMember,
isFinalityMethod,
markEndpointHealthy,
markEndpointUnhealthy,
normalizeFastpayBroadcastRequest,
normalizeWalletSubscriptionParams,
notifyWalletSubscribersForOwnedApply,
parseFastpayCapabilitiesReport,
parseFastpayCommitteeReport,
readFleetRpcMajority,
readGroupKey,
resolveFastpayCommittee,
resolveRpcTarget,
responseEnvelope,
rpcForwardLine,
rpcTcpRequest,
rpcTcpRequestLine,
rpcTcpRequestOneShotLine,
sendWalletNotification,
sleep,
startFastpayCertificateRecovery,
startFastpayRouteWarmup,
startProposerRefresh,
startWalletSubscription,
stopWalletSubscription,
upstreamEndpointKey,
upstreamRpcConnection,
upstreamRpcConnections,
waitForFastpayConvergedGroup,
walletSnapshotDigest };
}

module.exports = { create, parseReadReplicas };
