/* tslint:disable */
/* eslint-disable */

/**
 *
 * method: RPC method name
 * params_json: params as JSON object string
 * Returns: complete RPC request JSON string ready to send
 */
export function make_rpc_request(method: string, params_json: string): string;

/**
 * Parse and validate an RPC response.
 *
 * response_json: raw response JSON string from the server
 * Returns: JS object { ok, result, error }
 */
export function parse_rpc_response(response_json: string): any;

/**
 * Check the public checksum and network before asking the native prover to pay.
 */
export function pq_check_address(chain: string, genesis_hex: string, address: string): void;

/**
 * Encode only the recipient's public owner commitment and ML-KEM encapsulation key.
 */
export function pq_encode_address(chain: string, genesis_hex: string, owner: Uint8Array, kem: Uint8Array): string;

/**
 * Decode the same canonical payment as a validator. Amount strings preserve all u64 bits.
 */
export function pq_review_payment(action_json: string): string;

/**
 * Generate a random 32-byte master seed (64 hex chars).
 *
 * Uses getrandom with the `js` feature for browser-compatible randomness.
 */
export function random_master_seed(): string;

/**
 * Derive only the address from a master seed (no full keygen output).
 */
export function wallet_address_from_seed(chain_id: string, master_seed_hex: string, account_index: number): string;

/**
 * Derive a public-only unified KDF preview from BIP-39 inputs normalized internally to NFKD.
 * Zero secret material crosses the WASM boundary.
 */
export function wallet_bip39_derive_public_preview(mnemonic_nfkd: string, passphrase_nfkd: string, chain_id: string, genesis_hash_hex: string, account_index: number, address_index: number): any;

/**
 * Derive a local browser wallet initialization payload (ML-DSA backup + v2 Nostr identity)
 * from BIP-39 inputs normalized internally to NFKD.
 */
export function wallet_bip39_derive_wallet_init(mnemonic_nfkd: string, passphrase_nfkd: string, chain_id: string, genesis_hash_hex: string, account_index: number, address_index: number): any;

/**
 * Build and validate a Pillar 8 `asset_access_set` operation payload.
 */
export function wallet_build_asset_access_set(payload_json: string): any;

/**
 * Build and validate a Pillar 8 `bridge_hold_claim` operation payload.
 */
export function wallet_build_bridge_hold_claim(recipient: string, asset_id: string, amount: bigint): any;

/**
 * Build and validate a Pillar 8 `bridge_hold_return` operation payload.
 */
export function wallet_build_bridge_hold_return(recipient: string, asset_id: string, amount: bigint, burn: boolean): any;

/**
 * Build and validate a Pillar 8 `credential_accept` operation payload.
 */
export function wallet_build_credential_accept(subject: string, credential_id: string): any;

/**
 * Assemble and verify a Pillar 8 `credential_create_and_accept` payload.
 */
export function wallet_build_credential_create_and_accept(signing_account: string, input_json: string, signed_json: string): any;

/**
 * Build and validate a Pillar 8 `credential_delete` operation payload.
 */
export function wallet_build_credential_delete(caller: string, credential_id: string): any;

/**
 * Build and validate a Pillar 8 `issuer_register` operation payload.
 */
export function wallet_build_issuer_register(params_json: string): any;

/**
 * Build and validate a Pillar 7 `nav_fee_claim` operation payload.
 */
export function wallet_build_nav_fee_claim(recipient: string, asset_id: string, amount: bigint): any;

/**
 * Build and validate a Pillar 7 `nav_fee_schedule_attach` operation payload.
 */
export function wallet_build_nav_fee_schedule_attach(issuer: string, asset_id: string, schedule_json: string): any;

/**
 * Build and validate a Pillar 7 `nav_fee_schedule_cancel` operation payload.
 */
export function wallet_build_nav_fee_schedule_cancel(issuer: string, asset_id: string): any;

/**
 * Build and validate a Pillar 7 `nav_fee_schedule_set` operation payload.
 */
export function wallet_build_nav_fee_schedule_set(issuer: string, asset_id: string, schedule_json: string): any;

/**
 * Build and validate a Pillar 8 `offer_prune_ineligible` operation payload.
 */
export function wallet_build_offer_prune_ineligible(pruner: string, offer_ids_json: string): any;

/**
 * Build a Train A `nft_burn` payload (supporting optional `issuer` for `ISSUER_BURNABLE`).
 */
export function wallet_build_train_a_nft_burn_payload(nft_id_hex: string, owner: string, issuer?: string | null): any;

/**
 * The compact form of a FastPay recovery filing (a compact filing is
 * returned unchanged). Wallets submit this form only for root-profile orders
 * on a chain whose `fastpay_compact_recovery_activation_height` is reached.
 * It takes a filing that already keeps a quorum of votes (or attestations),
 * such as a confirmation of a revealed order; a filing above the byte limit is
 * refused, never trimmed here.
 */
export function wallet_compact_fastpay_recovery_filing(transaction_json: string): string;

/**
 * Compute the deterministic Pillar 8 aggregated bridge hold key for `(asset_id, recipient)`.
 */
export function wallet_compute_asset_bridge_hold_key(asset_id: string, recipient: string): string;

/**
 * Compute the deterministic Pillar 8 `credential_id` for `(subject, issuer_id, credential_type)`.
 */
export function wallet_compute_credential_id(subject: string, issuer_id: string, credential_type: string): string;

/**
 * Compute the deterministic Pillar 8 `issuer_id` for `(chain_id, admin_account, registration_nonce)`.
 */
export function wallet_compute_credential_issuer_id(chain_id: string, admin_account: string, registration_nonce: bigint): string;

/**
 * Compute the salted SHA3-384 handle reservation commitment.
 */
export function wallet_compute_handle_reservation_commitment(handle: string, nostr_pubkey_hex: string, salt_hex: string): string;

/**
 * Compute the deterministic `link_id` for an identity link.
 */
export function wallet_compute_identity_link_id(account: string, kind: string, target: string, identity_sequence: bigint): string;

/**
 * Compute the deterministic on-chain SHA3-384 `nft_id` for `(chain_id, issuer, collection_id, serial)`.
 */
export function wallet_compute_nft_id(chain_id: string, issuer: string, collection_id: string, serial: bigint): string;

/**
 * Compute the deterministic bit-63-partitioned migrated NFT serial (returned as a decimal string
 * so JS callers never lose precision beyond `Number.MAX_SAFE_INTEGER`).
 */
export function wallet_compute_nft_migrated_serial(source_chain: string, nftoken_id: string): string;

/**
 * Decode a NIP-19 bech32 `npub1...` into a 64-char lowercase hex x-only public key.
 */
export function wallet_decode_npub(npub: string): string;

/**
 * Derive the canonical Contract C1 §4.3 32-byte X-Wing message-key seed (64 lowercase hex)
 * from 32-byte master entropy hex using `HKDF-SHA256(salt = chain_id, info = "postfiat-l1-v2/message-key/v1")`.
 */
export function wallet_derive_c1_message_key_seed(master_entropy_hex: string, chain_id: string): string;

/**
 * Derive the public Pillar 6 v2 Nostr identity (`nostr_pubkey_hex` + `npub`) from a 64-byte BIP-39 seed.
 */
export function wallet_derive_nostr_v2_public_identity(bip39_seed64_hex: string, account_index: number, key_index: number): any;

/**
 * Encode a 32-byte lowercase hex x-only Nostr public key as NIP-19 bech32 `npub1...`.
 */
export function wallet_encode_npub(xonly_pubkey_hex: string): string;

export function wallet_fastpay_transfer_certificate_digest(certificate_json: string): string;

export function wallet_fastpay_transfer_lock_id(order_json: string): string;

export function wallet_fastpay_unwrap_certificate_digest(certificate_json: string): string;

export function wallet_fastpay_unwrap_lock_id(order_json: string): string;

/**
 * Generate a wallet backup and identity from a master seed.
 *
 * Returns a JS object: { address, public_key_hex, backup_json }
 */
export function wallet_keygen(chain_id: string, master_seed_hex: string, account_index: number): any;

/**
 * Fill and validate a proof-bound PFTL -> Ethereum mint packet locally.
 *
 * The policy commitment and EVM digest are consensus-critical. Computing both
 * in the same Rust implementation used by validators avoids a browser-side
 * ABI reimplementation while keeping the reviewed destination/amount fields
 * inside the wallet custody boundary.
 */
export function wallet_prepare_pftl_uniswap_mint_packet(policy_hash: string, packet_json: string): any;

/**
 * Sign an asset transaction using a fee quote from the RPC server, only when
 * the quote matches the `asset_fee_quote` request the caller sent.
 *
 * backup_json: WalletBackupFile as JSON string
 * quote_json: raw RPC response JSON string containing AssetFeeQuoteSummary
 * request_json: the asset_fee_quote RPC request the caller sent, as a JSON string
 * Returns: SignedAssetTransaction as JS object
 */
export function wallet_sign_asset_transaction(backup_json: string, quote_json: string, request_json: string): any;

/**
 * Sign an asset transaction from explicit fields (no quote needed).
 *
 * backup_json: WalletBackupFile as JSON string
 * fields_json: WalletSignAssetTransactionFields as JSON string
 * Returns: SignedAssetTransaction as JS object
 */
export function wallet_sign_asset_transaction_fields(backup_json: string, fields_json: string): any;

/**
 * Sign a Pillar 8 delegated 0-PFT credential acceptance locally with the subject's ML-DSA-65 key.
 */
export function wallet_sign_delegated_credential_accept(subject_backup_json: string, input_json: string): any;

/**
 * Sign an escrow transaction using a fee quote from the RPC server, only when
 * the quote matches the `escrow_fee_quote` request the caller sent.
 *
 * backup_json: WalletBackupFile as JSON string
 * quote_json: raw RPC response JSON string containing EscrowFeeQuoteSummary
 * request_json: the escrow_fee_quote RPC request the caller sent, as a JSON string
 * Returns: SignedEscrowTransaction as JS object
 */
export function wallet_sign_escrow_transaction(backup_json: string, quote_json: string, request_json: string): any;

/**
 * Sign an escrow transaction from explicit fields (no quote needed).
 *
 * backup_json: WalletBackupFile as JSON string
 * fields_json: WalletSignEscrowTransactionFields as JSON string
 * Returns: SignedEscrowTransaction as JS object
 */
export function wallet_sign_escrow_transaction_fields(backup_json: string, fields_json: string): any;

/**
 * Sign human-controller ML-DSA-65 co-signature for an `agent_controller` identity link.
 */
export function wallet_sign_identity_controller_link_proof(controller_backup_json: string, agent_account: string, tx_sequence: bigint): any;

/**
 * Sign destination-account ML-DSA-65 co-signature for `identity_set` `rotate_account`.
 */
export function wallet_sign_identity_rotate_account_cosig(new_account_backup_json: string, old_account: string, identity_sequence: bigint): any;

/**
 * Sign linked-key ML-DSA-65 self-unlink proof committing strictly to `link_id`.
 */
export function wallet_sign_identity_self_unlink_proof(linked_backup_json: string, link_id: string): any;

/**
 * Sign a Pillar 6 `identity_set` `mint` dual-key bundle preserving a legacy v1 Nostr key.
 */
export function wallet_sign_identity_set_mint_v1(backup_json: string, nostr_v1_secret_hex: string, params_json: string): any;

/**
 * Sign a Pillar 6 `identity_set` `mint` dual-key bundle (ML-DSA-65 + BIP-340 Schnorr)
 * using unified v2 BIP-39 Nostr derivation.
 */
export function wallet_sign_identity_set_mint_v2(backup_json: string, bip39_seed64_hex: string, params_json: string): any;

/**
 * Sign a Pillar 6 `identity_set` `rotate` dual-key bundle to a new unified v2 Nostr key.
 */
export function wallet_sign_identity_set_rotate_v2(backup_json: string, bip39_seed64_hex: string, params_json: string): any;

/**
 * Sign a Pillar 4 `pf.nft.claim.v1` migration claim envelope locally with ML-DSA-65.
 */
export function wallet_sign_nft_claim_envelope(backup_json: string, claim_json: string, created_at_unix_ms: bigint): any;

/**
 * Sign a Pillar 4 `pf.nft.metadata.v1` envelope locally with ML-DSA-65.
 */
export function wallet_sign_nft_metadata_envelope(backup_json: string, metadata_json: string, created_at_unix_ms: bigint): any;

/**
 * Sign an on-chain NFT transaction (`nft_mint`, `nft_transfer`, `nft_burn`) from an RPC fee quote.
 */
export function wallet_sign_nft_transaction(backup_json: string, quote_json: string): any;

/**
 * Sign an on-chain NFT transaction (`nft_mint`, `nft_transfer`, `nft_burn`) from explicit fields.
 */
export function wallet_sign_nft_transaction_fields(backup_json: string, fields_json: string): any;

/**
 * Sign an offer transaction using a fee quote from the RPC server, only when
 * the quote is for the request the caller sent.
 *
 * backup_json: WalletBackupFile as JSON string
 * quote_json: raw RPC response JSON string containing OfferFeeQuoteSummary
 * request_json: the offer_fee_quote request the caller sent, as a JSON string.
 *   It is a required argument, so the TypeScript declaration has it as a
 *   required string. Without it nothing is signed: on its own a quote lets the
 *   node choose the terms of an offer, and the offer a cancellation cancels.
 * Returns: SignedOfferTransaction as JS object
 */
export function wallet_sign_offer_transaction(backup_json: string, quote_json: string, request_json: string): any;

/**
 * Sign an offer transaction from explicit fields (no quote needed).
 *
 * backup_json: WalletBackupFile as JSON string
 * fields_json: WalletSignOfferTransactionFields as JSON string
 * Returns: SignedOfferTransaction as JS object
 */
export function wallet_sign_offer_transaction_fields(backup_json: string, fields_json: string): any;

/**
 * Sign an account-to-FastPay deposit locally and return the consensus primary
 * transaction. The wallet backup never crosses the browser boundary.
 */
export function wallet_sign_owned_deposit(backup_json: string, deposit_json: string): any;

/**
 * Sign a FastPay owned-transfer order with the wallet owner's key.
 *
 * backup_json: WalletBackupFile as JSON string
 * order_json: OwnedTransferOrder as JSON string
 * Returns: JS object { owner_pubkey_hex, owner_signature_hex, order }
 */
export function wallet_sign_owned_transfer(backup_json: string, order_json: string): any;

/**
 * Sign a recovery-safe FastPay v3 transfer against the exact live capability
 * returned by `owned_recovery_capabilities`.
 */
export function wallet_sign_owned_transfer_v3(backup_json: string, order_json: string, capabilities_json: string): any;

/**
 * Sign a FastPay owned-unwrap order with the wallet owner's key.
 *
 * backup_json: WalletBackupFile as JSON string
 * order_json: OwnedUnwrapOrder as JSON string
 * Returns: JS object { owner_pubkey_hex, owner_signature_hex, order }
 */
export function wallet_sign_owned_unwrap(backup_json: string, order_json: string): any;

/**
 * Sign a recovery-safe FastPay v3 unwrap against the exact live capability.
 */
export function wallet_sign_owned_unwrap_v3(backup_json: string, order_json: string, capabilities_json: string): any;

/**
 * Sign a payment v2 (transfer with memos).
 *
 * backup_json: WalletBackupFile as JSON string
 * fields_json: WalletSignPaymentV2Fields as JSON string
 * Returns: SignedPaymentV2 as JS object
 */
export function wallet_sign_payment_v2(backup_json: string, fields_json: string): any;

/**
 * Sign one bounded resident private-primary issue or redeem intent locally.
 *
 * The browser submits only the public intent, ML-DSA public key, and
 * domain-separated signature. The wallet backup and derived private key stay
 * inside WASM memory.
 */
export function wallet_sign_pftl_swap_intent(backup_json: string, intent_json: string): any;

/**
 * Sign transfer fields from an RPC quote only when they match the exact
 * locally reviewed sender, recipient, and amount.
 *
 * backup_json: WalletBackupFile as JSON string
 * quote_json: TransferFeeQuoteSummary as JSON string
 * intent_json: closed object with the reviewed `from`, `to`, and `amount`
 * Returns: SignedTransfer as JS object
 */
export function wallet_sign_transfer(backup_json: string, quote_json?: string | null, intent_json?: string | null): any;

/**
 * Sign a transfer from explicit fields (no quote needed).
 *
 * backup_json: WalletBackupFile as JSON string
 * fields_json: WalletSignTransferFields as JSON string
 * Returns: SignedTransfer as JS object
 */
export function wallet_sign_transfer_fields(backup_json: string, fields_json: string): any;

/**
 * Identify the locally signed envelope using the node's canonical transaction ID.
 */
export function wallet_transaction_id(kind: string, signed_json: string): string;

/**
 * Validate a serialized `IdentitySetOperationPayload` locally before submission.
 */
export function wallet_validate_identity_set_operation(operation_json: string): boolean;

/**
 * Enforce the Pillar 6 §1 client-side v1 signing guard (`"collaboration"` or `"nostr_v1_derivation"`).
 */
export function wallet_validate_v1_signing_guard(purpose: string, message: string): boolean;

/**
 * Verify a Pillar 8 delegated 0-PFT credential acceptance signature.
 */
export function wallet_verify_delegated_credential_accept(input_json: string, signed_json: string): boolean;

export function wallet_verify_fastpay_apply_ack(acknowledgement_json: string, validator_public_key_hex: string): boolean;

/**
 * Verify both the ML-DSA-65 binding signature and BIP-340 Nostr Schnorr proof on a bundle.
 */
export function wallet_verify_identity_set_bundle(bundle_json: string): boolean;

/**
 * Verify a raw signed PUBLIC Pillar 2/4 NFT envelope without re-serializing protobuf bytes.
 */
export function wallet_verify_nft_envelope(envelope_hex: string, expected_schema_name: string, expected_sender_account: string, expected_metadata_hash_sha3_384?: string | null): any;

/**
 * Verify a standalone BIP-340 Nostr binding proof for an `identity_set` `mint` or `rotate`.
 */
export function wallet_verify_nostr_binding_proof(nostr_pubkey_hex: string, nostr_proof_sig_hex: string, op: string, chain_id: string, account: string, tx_sequence: bigint): boolean;

export type InitInput = RequestInfo | URL | Response | BufferSource | WebAssembly.Module;

export interface InitOutput {
    readonly memory: WebAssembly.Memory;
    readonly make_rpc_request: (a: number, b: number, c: number, d: number) => [number, number, number, number];
    readonly parse_rpc_response: (a: number, b: number) => [number, number, number];
    readonly pq_check_address: (a: number, b: number, c: number, d: number, e: number, f: number) => [number, number];
    readonly pq_encode_address: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number) => [number, number, number, number];
    readonly pq_review_payment: (a: number, b: number) => [number, number, number, number];
    readonly random_master_seed: () => [number, number, number];
    readonly wallet_address_from_seed: (a: number, b: number, c: number, d: number, e: number) => [number, number, number, number];
    readonly wallet_bip39_derive_public_preview: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number, i: number, j: number) => [number, number, number];
    readonly wallet_bip39_derive_wallet_init: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number, i: number, j: number) => [number, number, number];
    readonly wallet_build_asset_access_set: (a: number, b: number) => [number, number, number];
    readonly wallet_build_bridge_hold_claim: (a: number, b: number, c: number, d: number, e: bigint) => [number, number, number];
    readonly wallet_build_bridge_hold_return: (a: number, b: number, c: number, d: number, e: bigint, f: number) => [number, number, number];
    readonly wallet_build_credential_accept: (a: number, b: number, c: number, d: number) => [number, number, number];
    readonly wallet_build_credential_create_and_accept: (a: number, b: number, c: number, d: number, e: number, f: number) => [number, number, number];
    readonly wallet_build_credential_delete: (a: number, b: number, c: number, d: number) => [number, number, number];
    readonly wallet_build_issuer_register: (a: number, b: number) => [number, number, number];
    readonly wallet_build_nav_fee_claim: (a: number, b: number, c: number, d: number, e: bigint) => [number, number, number];
    readonly wallet_build_nav_fee_schedule_attach: (a: number, b: number, c: number, d: number, e: number, f: number) => [number, number, number];
    readonly wallet_build_nav_fee_schedule_cancel: (a: number, b: number, c: number, d: number) => [number, number, number];
    readonly wallet_build_nav_fee_schedule_set: (a: number, b: number, c: number, d: number, e: number, f: number) => [number, number, number];
    readonly wallet_build_offer_prune_ineligible: (a: number, b: number, c: number, d: number) => [number, number, number];
    readonly wallet_build_train_a_nft_burn_payload: (a: number, b: number, c: number, d: number, e: number, f: number) => [number, number, number];
    readonly wallet_compact_fastpay_recovery_filing: (a: number, b: number) => [number, number, number, number];
    readonly wallet_compute_asset_bridge_hold_key: (a: number, b: number, c: number, d: number) => [number, number, number, number];
    readonly wallet_compute_credential_id: (a: number, b: number, c: number, d: number, e: number, f: number) => [number, number, number, number];
    readonly wallet_compute_credential_issuer_id: (a: number, b: number, c: number, d: number, e: bigint) => [number, number, number, number];
    readonly wallet_compute_handle_reservation_commitment: (a: number, b: number, c: number, d: number, e: number, f: number) => [number, number, number, number];
    readonly wallet_compute_identity_link_id: (a: number, b: number, c: number, d: number, e: number, f: number, g: bigint) => [number, number, number, number];
    readonly wallet_compute_nft_id: (a: number, b: number, c: number, d: number, e: number, f: number, g: bigint) => [number, number, number, number];
    readonly wallet_compute_nft_migrated_serial: (a: number, b: number, c: number, d: number) => [number, number, number, number];
    readonly wallet_decode_npub: (a: number, b: number) => [number, number, number, number];
    readonly wallet_derive_c1_message_key_seed: (a: number, b: number, c: number, d: number) => [number, number, number, number];
    readonly wallet_derive_nostr_v2_public_identity: (a: number, b: number, c: number, d: number) => [number, number, number];
    readonly wallet_encode_npub: (a: number, b: number) => [number, number, number, number];
    readonly wallet_fastpay_transfer_certificate_digest: (a: number, b: number) => [number, number, number, number];
    readonly wallet_fastpay_transfer_lock_id: (a: number, b: number) => [number, number, number, number];
    readonly wallet_fastpay_unwrap_certificate_digest: (a: number, b: number) => [number, number, number, number];
    readonly wallet_fastpay_unwrap_lock_id: (a: number, b: number) => [number, number, number, number];
    readonly wallet_keygen: (a: number, b: number, c: number, d: number, e: number) => [number, number, number];
    readonly wallet_prepare_pftl_uniswap_mint_packet: (a: number, b: number, c: number, d: number) => [number, number, number];
    readonly wallet_sign_asset_transaction: (a: number, b: number, c: number, d: number, e: number, f: number) => [number, number, number];
    readonly wallet_sign_asset_transaction_fields: (a: number, b: number, c: number, d: number) => [number, number, number];
    readonly wallet_sign_delegated_credential_accept: (a: number, b: number, c: number, d: number) => [number, number, number];
    readonly wallet_sign_escrow_transaction: (a: number, b: number, c: number, d: number, e: number, f: number) => [number, number, number];
    readonly wallet_sign_escrow_transaction_fields: (a: number, b: number, c: number, d: number) => [number, number, number];
    readonly wallet_sign_identity_controller_link_proof: (a: number, b: number, c: number, d: number, e: bigint) => [number, number, number];
    readonly wallet_sign_identity_rotate_account_cosig: (a: number, b: number, c: number, d: number, e: bigint) => [number, number, number];
    readonly wallet_sign_identity_self_unlink_proof: (a: number, b: number, c: number, d: number) => [number, number, number];
    readonly wallet_sign_identity_set_mint_v1: (a: number, b: number, c: number, d: number, e: number, f: number) => [number, number, number];
    readonly wallet_sign_identity_set_mint_v2: (a: number, b: number, c: number, d: number, e: number, f: number) => [number, number, number];
    readonly wallet_sign_identity_set_rotate_v2: (a: number, b: number, c: number, d: number, e: number, f: number) => [number, number, number];
    readonly wallet_sign_nft_claim_envelope: (a: number, b: number, c: number, d: number, e: bigint) => [number, number, number];
    readonly wallet_sign_nft_metadata_envelope: (a: number, b: number, c: number, d: number, e: bigint) => [number, number, number];
    readonly wallet_sign_nft_transaction: (a: number, b: number, c: number, d: number) => [number, number, number];
    readonly wallet_sign_nft_transaction_fields: (a: number, b: number, c: number, d: number) => [number, number, number];
    readonly wallet_sign_offer_transaction: (a: number, b: number, c: number, d: number, e: number, f: number) => [number, number, number];
    readonly wallet_sign_offer_transaction_fields: (a: number, b: number, c: number, d: number) => [number, number, number];
    readonly wallet_sign_owned_deposit: (a: number, b: number, c: number, d: number) => [number, number, number];
    readonly wallet_sign_owned_transfer: (a: number, b: number, c: number, d: number) => [number, number, number];
    readonly wallet_sign_owned_transfer_v3: (a: number, b: number, c: number, d: number, e: number, f: number) => [number, number, number];
    readonly wallet_sign_owned_unwrap: (a: number, b: number, c: number, d: number) => [number, number, number];
    readonly wallet_sign_owned_unwrap_v3: (a: number, b: number, c: number, d: number, e: number, f: number) => [number, number, number];
    readonly wallet_sign_payment_v2: (a: number, b: number, c: number, d: number) => [number, number, number];
    readonly wallet_sign_pftl_swap_intent: (a: number, b: number, c: number, d: number) => [number, number, number];
    readonly wallet_sign_transfer: (a: number, b: number, c: number, d: number, e: number, f: number) => [number, number, number];
    readonly wallet_sign_transfer_fields: (a: number, b: number, c: number, d: number) => [number, number, number];
    readonly wallet_transaction_id: (a: number, b: number, c: number, d: number) => [number, number, number, number];
    readonly wallet_validate_identity_set_operation: (a: number, b: number) => [number, number, number];
    readonly wallet_validate_v1_signing_guard: (a: number, b: number, c: number, d: number) => [number, number, number];
    readonly wallet_verify_delegated_credential_accept: (a: number, b: number, c: number, d: number) => [number, number, number];
    readonly wallet_verify_fastpay_apply_ack: (a: number, b: number, c: number, d: number) => [number, number, number];
    readonly wallet_verify_identity_set_bundle: (a: number, b: number) => [number, number, number];
    readonly wallet_verify_nft_envelope: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number) => [number, number, number];
    readonly wallet_verify_nostr_binding_proof: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number, i: number, j: number, k: bigint) => [number, number, number];
    readonly __wbindgen_malloc: (a: number, b: number) => number;
    readonly __wbindgen_realloc: (a: number, b: number, c: number, d: number) => number;
    readonly __wbindgen_exn_store: (a: number) => void;
    readonly __externref_table_alloc: () => number;
    readonly __wbindgen_externrefs: WebAssembly.Table;
    readonly __externref_table_dealloc: (a: number) => void;
    readonly __wbindgen_free: (a: number, b: number, c: number) => void;
    readonly __wbindgen_start: () => void;
}

export type SyncInitInput = BufferSource | WebAssembly.Module;

/**
 * Instantiates the given `module`, which can either be bytes or
 * a precompiled `WebAssembly.Module`.
 *
 * @param {{ module: SyncInitInput }} module - Passing `SyncInitInput` directly is deprecated.
 *
 * @returns {InitOutput}
 */
export function initSync(module: { module: SyncInitInput } | SyncInitInput): InitOutput;

/**
 * If `module_or_path` is {RequestInfo} or {URL}, makes a request and
 * for everything else, calls `WebAssembly.instantiate` directly.
 *
 * @param {{ module_or_path: InitInput | Promise<InitInput> }} module_or_path - Passing `InitInput` directly is deprecated.
 *
 * @returns {Promise<InitOutput>}
 */
export default function __wbg_init (module_or_path?: { module_or_path: InitInput | Promise<InitInput> } | InitInput | Promise<InitInput>): Promise<InitOutput>;
