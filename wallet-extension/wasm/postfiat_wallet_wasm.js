/* @ts-self-types="./postfiat_wallet_wasm.d.ts" */

/**
 *
 * method: RPC method name
 * params_json: params as JSON object string
 * Returns: complete RPC request JSON string ready to send
 * @param {string} method
 * @param {string} params_json
 * @returns {string}
 */
export function make_rpc_request(method, params_json) {
    let deferred4_0;
    let deferred4_1;
    try {
        const ptr0 = passStringToWasm0(method, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(params_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ret = wasm.make_rpc_request(ptr0, len0, ptr1, len1);
        var ptr3 = ret[0];
        var len3 = ret[1];
        if (ret[3]) {
            ptr3 = 0; len3 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred4_0 = ptr3;
        deferred4_1 = len3;
        return getStringFromWasm0(ptr3, len3);
    } finally {
        wasm.__wbindgen_free(deferred4_0, deferred4_1, 1);
    }
}

/**
 * Parse and validate an RPC response.
 *
 * response_json: raw response JSON string from the server
 * Returns: JS object { ok, result, error }
 * @param {string} response_json
 * @returns {any}
 */
export function parse_rpc_response(response_json) {
    const ptr0 = passStringToWasm0(response_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.parse_rpc_response(ptr0, len0);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Check the public checksum and network before asking the native prover to pay.
 * @param {string} chain
 * @param {string} genesis_hex
 * @param {string} address
 */
export function pq_check_address(chain, genesis_hex, address) {
    const ptr0 = passStringToWasm0(chain, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(genesis_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(address, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    const ret = wasm.pq_check_address(ptr0, len0, ptr1, len1, ptr2, len2);
    if (ret[1]) {
        throw takeFromExternrefTable0(ret[0]);
    }
}

/**
 * Encode only the recipient's public owner commitment and ML-KEM encapsulation key.
 * @param {string} chain
 * @param {string} genesis_hex
 * @param {Uint8Array} owner
 * @param {Uint8Array} kem
 * @returns {string}
 */
export function pq_encode_address(chain, genesis_hex, owner, kem) {
    let deferred6_0;
    let deferred6_1;
    try {
        const ptr0 = passStringToWasm0(chain, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(genesis_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ptr2 = passArray8ToWasm0(owner, wasm.__wbindgen_malloc);
        const len2 = WASM_VECTOR_LEN;
        const ptr3 = passArray8ToWasm0(kem, wasm.__wbindgen_malloc);
        const len3 = WASM_VECTOR_LEN;
        const ret = wasm.pq_encode_address(ptr0, len0, ptr1, len1, ptr2, len2, ptr3, len3);
        var ptr5 = ret[0];
        var len5 = ret[1];
        if (ret[3]) {
            ptr5 = 0; len5 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred6_0 = ptr5;
        deferred6_1 = len5;
        return getStringFromWasm0(ptr5, len5);
    } finally {
        wasm.__wbindgen_free(deferred6_0, deferred6_1, 1);
    }
}

/**
 * Decode the same canonical payment as a validator. Amount strings preserve all u64 bits.
 * @param {string} action_json
 * @returns {string}
 */
export function pq_review_payment(action_json) {
    let deferred3_0;
    let deferred3_1;
    try {
        const ptr0 = passStringToWasm0(action_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ret = wasm.pq_review_payment(ptr0, len0);
        var ptr2 = ret[0];
        var len2 = ret[1];
        if (ret[3]) {
            ptr2 = 0; len2 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred3_0 = ptr2;
        deferred3_1 = len2;
        return getStringFromWasm0(ptr2, len2);
    } finally {
        wasm.__wbindgen_free(deferred3_0, deferred3_1, 1);
    }
}

/**
 * Generate a checksummed recovery code for a random 32-byte master seed.
 *
 * Uses getrandom with the `js` feature for browser-compatible randomness.
 * @returns {string}
 */
export function random_master_seed() {
    const ret = wasm.random_master_seed();
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Validate a 32-byte Option D `pf<64-hex>` address (lowercase or checksummed).
 * @param {string} address
 * @returns {boolean}
 */
export function root_address_is_valid(address) {
    const ptr0 = passStringToWasm0(address, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.root_address_is_valid(ptr0, len0);
    return ret !== 0;
}

/**
 * Sign an initial `AppointEverydayKey` control transaction (sequence 1, epoch 0 -> 1)
 * using the SLH-DSA-SHA2-256s root key and ML-DSA-87 everyday consent.
 * @param {string} chain_id
 * @param {string} genesis_hash_hex
 * @param {number} protocol_version
 * @param {string} root_backup_json
 * @param {string} everyday_backup_json
 * @param {bigint} fee
 * @returns {any}
 */
export function root_wallet_appoint_everyday(chain_id, genesis_hash_hex, protocol_version, root_backup_json, everyday_backup_json, fee) {
    const ptr0 = passStringToWasm0(chain_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(genesis_hash_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(root_backup_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    const ptr3 = passStringToWasm0(everyday_backup_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len3 = WASM_VECTOR_LEN;
    const ret = wasm.root_wallet_appoint_everyday(ptr0, len0, ptr1, len1, protocol_version, ptr2, len2, ptr3, len3, fee);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Add offline SLH-DSA-SHA2-256s root co-signature to an everyday-signed FastPay owned deposit
 * for guarded Option D accounts. Accepts either `FastLanePrimaryTransactionV1` or `SignedOwnedDepositV1` JSON.
 * @param {string} chain_id
 * @param {string} genesis_hash_hex
 * @param {number} protocol_version
 * @param {string} root_backup_json
 * @param {bigint} key_epoch
 * @param {string} signed_deposit_json
 * @returns {any}
 */
export function root_wallet_cosign_owned_deposit(chain_id, genesis_hash_hex, protocol_version, root_backup_json, key_epoch, signed_deposit_json) {
    const ptr0 = passStringToWasm0(chain_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(genesis_hash_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(root_backup_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    const ptr3 = passStringToWasm0(signed_deposit_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len3 = WASM_VECTOR_LEN;
    const ret = wasm.root_wallet_cosign_owned_deposit(ptr0, len0, ptr1, len1, protocol_version, ptr2, len2, key_epoch, ptr3, len3);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Deterministically derive the 32-byte X-Wing message-key seed (64 lowercase hex) from an
 * Option D `RootBackup` using canonical Contract C1 §4.3 HKDF-SHA256
 * (`salt = chain_id`, `info = "postfiat-l1-v2/message-key/v1"`).
 * Feed the returned 32-byte seed into `@noble/post-quantum` `ml_kem768_x25519.keygen(seed)`.
 * @param {string} root_backup_json
 * @param {string} chain_id
 * @returns {string}
 */
export function root_wallet_derive_message_key_seed(root_backup_json, chain_id) {
    let deferred4_0;
    let deferred4_1;
    try {
        const ptr0 = passStringToWasm0(root_backup_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(chain_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ret = wasm.root_wallet_derive_message_key_seed(ptr0, len0, ptr1, len1);
        var ptr3 = ret[0];
        var len3 = ret[1];
        if (ret[3]) {
            ptr3 = 0; len3 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred4_0 = ptr3;
        deferred4_1 = len3;
        return getStringFromWasm0(ptr3, len3);
    } finally {
        wasm.__wbindgen_free(deferred4_0, deferred4_1, 1);
    }
}

/**
 * Deterministically derive an Option D SLH-DSA-SHA2-256s root account + ML-DSA-87 everyday key
 * from 32-byte root entropy hex and 32-byte everyday seed hex.
 * @param {string} chain_id
 * @param {string} genesis_hash_hex
 * @param {number} protocol_version
 * @param {string} root_entropy_hex
 * @param {string} everyday_seed_hex
 * @returns {any}
 */
export function root_wallet_keygen(chain_id, genesis_hash_hex, protocol_version, root_entropy_hex, everyday_seed_hex) {
    const ptr0 = passStringToWasm0(chain_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(genesis_hash_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(root_entropy_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    const ptr3 = passStringToWasm0(everyday_seed_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len3 = WASM_VECTOR_LEN;
    const ret = wasm.root_wallet_keygen(ptr0, len0, ptr1, len1, protocol_version, ptr2, len2, ptr3, len3);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Option D recovery from a checksummed 256-bit English phrase.
 * @param {string} chain_id
 * @param {string} genesis_hash_hex
 * @param {number} protocol_version
 * @param {string} mnemonic
 * @param {string} passphrase
 * @param {number} account_index
 * @returns {any}
 */
export function root_wallet_keygen_from_mnemonic(chain_id, genesis_hash_hex, protocol_version, mnemonic, passphrase, account_index) {
    const ptr0 = passStringToWasm0(chain_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(genesis_hash_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(mnemonic, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    const ptr3 = passStringToWasm0(passphrase, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len3 = WASM_VECTOR_LEN;
    const ret = wasm.root_wallet_keygen_from_mnemonic(ptr0, len0, ptr1, len1, protocol_version, ptr2, len2, ptr3, len3, account_index);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Sign an Option D asset transaction (e.g. TrustSet, AssetTransfer, bridge exit) using the ML-DSA-87 everyday key.
 * @param {string} everyday_backup_json
 * @param {bigint} key_epoch
 * @param {string} fields_json
 * @returns {any}
 */
export function root_wallet_sign_asset_fields(everyday_backup_json, key_epoch, fields_json) {
    const ptr0 = passStringToWasm0(everyday_backup_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(fields_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.root_wallet_sign_asset_fields(ptr0, len0, key_epoch, ptr1, len1);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Sign a raw `postfiat.message.v1.Envelope` (zero re-serialization) using an Option D
 * ML-DSA-87 everyday key (`SIGNATURE_ALGORITHM_ML_DSA_87 = 2`).
 * @param {string} everyday_backup_json
 * @param {bigint} key_epoch
 * @param {string} envelope_input_json
 * @returns {any}
 */
export function root_wallet_sign_envelope_mldsa87(everyday_backup_json, key_epoch, envelope_input_json) {
    const ptr0 = passStringToWasm0(everyday_backup_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(envelope_input_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.root_wallet_sign_envelope_mldsa87(ptr0, len0, key_epoch, ptr1, len1);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Generic escape hatch: sign any Option D everyday transaction family from unsigned JSON.
 * @param {string} everyday_backup_json
 * @param {bigint} key_epoch
 * @param {string} family
 * @param {string} unsigned_json
 * @returns {any}
 */
export function root_wallet_sign_everyday_tx(everyday_backup_json, key_epoch, family, unsigned_json) {
    const ptr0 = passStringToWasm0(everyday_backup_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(family, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(unsigned_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    const ret = wasm.root_wallet_sign_everyday_tx(ptr0, len0, key_epoch, ptr1, len1, ptr2, len2);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Sign an Option D FastPay v3 transfer cancellation order with the appointed ML-DSA-87 everyday key.
 * @param {string} everyday_backup_json
 * @param {bigint} key_epoch
 * @param {string} order_json
 * @returns {any}
 */
export function root_wallet_sign_fastpay_cancel_transfer(everyday_backup_json, key_epoch, order_json) {
    const ptr0 = passStringToWasm0(everyday_backup_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(order_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.root_wallet_sign_fastpay_cancel_transfer(ptr0, len0, key_epoch, ptr1, len1);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Sign an Option D FastPay v3 unwrap cancellation order with the appointed ML-DSA-87 everyday key.
 * @param {string} everyday_backup_json
 * @param {bigint} key_epoch
 * @param {string} order_json
 * @returns {any}
 */
export function root_wallet_sign_fastpay_cancel_unwrap(everyday_backup_json, key_epoch, order_json) {
    const ptr0 = passStringToWasm0(everyday_backup_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(order_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.root_wallet_sign_fastpay_cancel_unwrap(ptr0, len0, key_epoch, ptr1, len1);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Sign an Option D FastPay v3 owned transfer order with the appointed ML-DSA-87 everyday key.
 * @param {string} everyday_backup_json
 * @param {bigint} key_epoch
 * @param {string} order_json
 * @returns {any}
 */
export function root_wallet_sign_fastpay_transfer(everyday_backup_json, key_epoch, order_json) {
    const ptr0 = passStringToWasm0(everyday_backup_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(order_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.root_wallet_sign_fastpay_transfer(ptr0, len0, key_epoch, ptr1, len1);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Sign an Option D FastPay v3 owned unwrap order with the appointed ML-DSA-87 everyday key.
 * @param {string} everyday_backup_json
 * @param {bigint} key_epoch
 * @param {string} order_json
 * @returns {any}
 */
export function root_wallet_sign_fastpay_unwrap(everyday_backup_json, key_epoch, order_json) {
    const ptr0 = passStringToWasm0(everyday_backup_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(order_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.root_wallet_sign_fastpay_unwrap(ptr0, len0, key_epoch, ptr1, len1);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Sign a `postfiat.message.v1.MessageKeyBinding` for an Option D `pf<64-hex>` account using
 * the appointed ML-DSA-87 everyday key (`SIGNATURE_ALGORITHM_ML_DSA_87 = 2`, `sender_key_epoch >= 1`).
 * @param {string} everyday_backup_json
 * @param {bigint} key_epoch
 * @param {string} binding_input_json
 * @returns {any}
 */
export function root_wallet_sign_message_key_binding(everyday_backup_json, key_epoch, binding_input_json) {
    const ptr0 = passStringToWasm0(everyday_backup_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(binding_input_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.root_wallet_sign_message_key_binding(ptr0, len0, key_epoch, ptr1, len1);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Sign an Option D offer transaction using the ML-DSA-87 everyday key.
 * @param {string} everyday_backup_json
 * @param {bigint} key_epoch
 * @param {string} fields_json
 * @returns {any}
 */
export function root_wallet_sign_offer_fields(everyday_backup_json, key_epoch, fields_json) {
    const ptr0 = passStringToWasm0(everyday_backup_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(fields_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.root_wallet_sign_offer_fields(ptr0, len0, key_epoch, ptr1, len1);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Sign an Option D FastPay owned deposit with the appointed ML-DSA-87 everyday key.
 * @param {string} everyday_backup_json
 * @param {bigint} key_epoch
 * @param {string} deposit_json
 * @returns {any}
 */
export function root_wallet_sign_owned_deposit(everyday_backup_json, key_epoch, deposit_json) {
    const ptr0 = passStringToWasm0(everyday_backup_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(deposit_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.root_wallet_sign_owned_deposit(ptr0, len0, key_epoch, ptr1, len1);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Sign an Option D PaymentV2 (with memos) from explicit fields using the ML-DSA-87 everyday key.
 * @param {string} everyday_backup_json
 * @param {bigint} key_epoch
 * @param {string} fields_json
 * @returns {any}
 */
export function root_wallet_sign_payment_v2(everyday_backup_json, key_epoch, fields_json) {
    const ptr0 = passStringToWasm0(everyday_backup_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(fields_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.root_wallet_sign_payment_v2(ptr0, len0, key_epoch, ptr1, len1);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Sign an Option D native PFT transfer from a fee quote and reviewed intent using the ML-DSA-87 everyday key.
 * @param {string} everyday_backup_json
 * @param {bigint} key_epoch
 * @param {string} quote_json
 * @param {string} intent_json
 * @returns {any}
 */
export function root_wallet_sign_transfer(everyday_backup_json, key_epoch, quote_json, intent_json) {
    const ptr0 = passStringToWasm0(everyday_backup_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(quote_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(intent_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    const ret = wasm.root_wallet_sign_transfer(ptr0, len0, key_epoch, ptr1, len1, ptr2, len2);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Sign an Option D transfer from explicit fields using the ML-DSA-87 everyday key.
 * @param {string} everyday_backup_json
 * @param {bigint} key_epoch
 * @param {string} fields_json
 * @returns {any}
 */
export function root_wallet_sign_transfer_fields(everyday_backup_json, key_epoch, fields_json) {
    const ptr0 = passStringToWasm0(everyday_backup_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(fields_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.root_wallet_sign_transfer_fields(ptr0, len0, key_epoch, ptr1, len1);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Derive only the address from a master seed (no full keygen output).
 * @param {string} chain_id
 * @param {string} master_seed_hex
 * @param {number} account_index
 * @returns {string}
 */
export function wallet_address_from_seed(chain_id, master_seed_hex, account_index) {
    let deferred4_0;
    let deferred4_1;
    try {
        const ptr0 = passStringToWasm0(chain_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(master_seed_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ret = wasm.wallet_address_from_seed(ptr0, len0, ptr1, len1, account_index);
        var ptr3 = ret[0];
        var len3 = ret[1];
        if (ret[3]) {
            ptr3 = 0; len3 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred4_0 = ptr3;
        deferred4_1 = len3;
        return getStringFromWasm0(ptr3, len3);
    } finally {
        wasm.__wbindgen_free(deferred4_0, deferred4_1, 1);
    }
}

/**
 * Derive a public-only unified KDF preview from BIP-39 inputs normalized internally to NFKD.
 * Zero secret material crosses the WASM boundary.
 * @param {string} mnemonic_nfkd
 * @param {string} passphrase_nfkd
 * @param {string} chain_id
 * @param {string} genesis_hash_hex
 * @param {number} account_index
 * @param {number} address_index
 * @returns {any}
 */
export function wallet_bip39_derive_public_preview(mnemonic_nfkd, passphrase_nfkd, chain_id, genesis_hash_hex, account_index, address_index) {
    const ptr0 = passStringToWasm0(mnemonic_nfkd, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(passphrase_nfkd, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(chain_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    const ptr3 = passStringToWasm0(genesis_hash_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len3 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_bip39_derive_public_preview(ptr0, len0, ptr1, len1, ptr2, len2, ptr3, len3, account_index, address_index);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Derive a local browser wallet initialization payload (ML-DSA backup + v2 Nostr identity)
 * from BIP-39 inputs normalized internally to NFKD.
 * @param {string} mnemonic_nfkd
 * @param {string} passphrase_nfkd
 * @param {string} chain_id
 * @param {string} genesis_hash_hex
 * @param {number} account_index
 * @param {number} address_index
 * @returns {any}
 */
export function wallet_bip39_derive_wallet_init(mnemonic_nfkd, passphrase_nfkd, chain_id, genesis_hash_hex, account_index, address_index) {
    const ptr0 = passStringToWasm0(mnemonic_nfkd, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(passphrase_nfkd, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(chain_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    const ptr3 = passStringToWasm0(genesis_hash_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len3 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_bip39_derive_wallet_init(ptr0, len0, ptr1, len1, ptr2, len2, ptr3, len3, account_index, address_index);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Build and validate a Pillar 8 `asset_access_set` operation payload.
 * @param {string} payload_json
 * @returns {any}
 */
export function wallet_build_asset_access_set(payload_json) {
    const ptr0 = passStringToWasm0(payload_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_build_asset_access_set(ptr0, len0);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Build and validate a Pillar 8 `bridge_hold_claim` operation payload.
 * @param {string} recipient
 * @param {string} asset_id
 * @param {bigint} amount
 * @returns {any}
 */
export function wallet_build_bridge_hold_claim(recipient, asset_id, amount) {
    const ptr0 = passStringToWasm0(recipient, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(asset_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_build_bridge_hold_claim(ptr0, len0, ptr1, len1, amount);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Build and validate a Pillar 8 `bridge_hold_return` operation payload.
 * @param {string} recipient
 * @param {string} asset_id
 * @param {bigint} amount
 * @param {boolean} burn
 * @returns {any}
 */
export function wallet_build_bridge_hold_return(recipient, asset_id, amount, burn) {
    const ptr0 = passStringToWasm0(recipient, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(asset_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_build_bridge_hold_return(ptr0, len0, ptr1, len1, amount, burn);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Build and validate a Pillar 8 `credential_accept` operation payload.
 * @param {string} subject
 * @param {string} credential_id
 * @returns {any}
 */
export function wallet_build_credential_accept(subject, credential_id) {
    const ptr0 = passStringToWasm0(subject, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(credential_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_build_credential_accept(ptr0, len0, ptr1, len1);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Assemble and verify a Pillar 8 `credential_create_and_accept` payload.
 * @param {string} signing_account
 * @param {string} input_json
 * @param {string} signed_json
 * @returns {any}
 */
export function wallet_build_credential_create_and_accept(signing_account, input_json, signed_json) {
    const ptr0 = passStringToWasm0(signing_account, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(input_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(signed_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_build_credential_create_and_accept(ptr0, len0, ptr1, len1, ptr2, len2);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Build and validate a Pillar 8 `credential_delete` operation payload.
 * @param {string} caller
 * @param {string} credential_id
 * @returns {any}
 */
export function wallet_build_credential_delete(caller, credential_id) {
    const ptr0 = passStringToWasm0(caller, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(credential_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_build_credential_delete(ptr0, len0, ptr1, len1);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Serialize a witness-free FastPay recovery confirmation decision in compact
 * (tag 10, `compact = true`) or legacy (tag 7, `compact = false`) form.
 * @param {string} transaction_json
 * @param {boolean | null} [compact]
 * @returns {string}
 */
export function wallet_build_fastpay_recovery_confirmation(transaction_json, compact) {
    let deferred3_0;
    let deferred3_1;
    try {
        const ptr0 = passStringToWasm0(transaction_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ret = wasm.wallet_build_fastpay_recovery_confirmation(ptr0, len0, isLikeNone(compact) ? 0xFFFFFF : compact ? 1 : 0);
        var ptr2 = ret[0];
        var len2 = ret[1];
        if (ret[3]) {
            ptr2 = 0; len2 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred3_0 = ptr2;
        deferred3_1 = len2;
        return getStringFromWasm0(ptr2, len2);
    } finally {
        wasm.__wbindgen_free(deferred3_0, deferred3_1, 1);
    }
}

/**
 * Verify collected witnesses and serialize the quorum filing before submission.
 * `compact` selects compact tags 9/10 (`true`, from
 * `fastpay_compact_recovery_activation_height`) or legacy tags 6/7 (`false`,
 * before activation or when unset). Defaults to `false` when omitted so
 * callers that do not supply activation status never emit compact tags on
 * pre-activation chains.
 * @param {string} committee_json
 * @param {string} transaction_json
 * @param {boolean | null} [compact]
 * @returns {string}
 */
export function wallet_build_fastpay_recovery_filing(committee_json, transaction_json, compact) {
    let deferred4_0;
    let deferred4_1;
    try {
        const ptr0 = passStringToWasm0(committee_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(transaction_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ret = wasm.wallet_build_fastpay_recovery_filing(ptr0, len0, ptr1, len1, isLikeNone(compact) ? 0xFFFFFF : compact ? 1 : 0);
        var ptr3 = ret[0];
        var len3 = ret[1];
        if (ret[3]) {
            ptr3 = 0; len3 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred4_0 = ptr3;
        deferred4_1 = len3;
        return getStringFromWasm0(ptr3, len3);
    } finally {
        wasm.__wbindgen_free(deferred4_0, deferred4_1, 1);
    }
}

/**
 * Build and validate a Pillar 8 `issuer_register` operation payload.
 * @param {string} params_json
 * @returns {any}
 */
export function wallet_build_issuer_register(params_json) {
    const ptr0 = passStringToWasm0(params_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_build_issuer_register(ptr0, len0);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Build and validate a Pillar 7 `nav_fee_claim` operation payload.
 * @param {string} recipient
 * @param {string} asset_id
 * @param {bigint} amount
 * @returns {any}
 */
export function wallet_build_nav_fee_claim(recipient, asset_id, amount) {
    const ptr0 = passStringToWasm0(recipient, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(asset_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_build_nav_fee_claim(ptr0, len0, ptr1, len1, amount);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Build and validate a Pillar 7 `nav_fee_schedule_attach` operation payload.
 * @param {string} issuer
 * @param {string} asset_id
 * @param {string} schedule_json
 * @returns {any}
 */
export function wallet_build_nav_fee_schedule_attach(issuer, asset_id, schedule_json) {
    const ptr0 = passStringToWasm0(issuer, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(asset_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(schedule_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_build_nav_fee_schedule_attach(ptr0, len0, ptr1, len1, ptr2, len2);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Build and validate a Pillar 7 `nav_fee_schedule_cancel` operation payload.
 * @param {string} issuer
 * @param {string} asset_id
 * @returns {any}
 */
export function wallet_build_nav_fee_schedule_cancel(issuer, asset_id) {
    const ptr0 = passStringToWasm0(issuer, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(asset_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_build_nav_fee_schedule_cancel(ptr0, len0, ptr1, len1);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Build and validate a Pillar 7 `nav_fee_schedule_set` operation payload.
 * @param {string} issuer
 * @param {string} asset_id
 * @param {string} schedule_json
 * @returns {any}
 */
export function wallet_build_nav_fee_schedule_set(issuer, asset_id, schedule_json) {
    const ptr0 = passStringToWasm0(issuer, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(asset_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(schedule_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_build_nav_fee_schedule_set(ptr0, len0, ptr1, len1, ptr2, len2);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Build and validate a Pillar 8 `offer_prune_ineligible` operation payload.
 * @param {string} pruner
 * @param {string} offer_ids_json
 * @returns {any}
 */
export function wallet_build_offer_prune_ineligible(pruner, offer_ids_json) {
    const ptr0 = passStringToWasm0(pruner, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(offer_ids_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_build_offer_prune_ineligible(ptr0, len0, ptr1, len1);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Build a Train A `nft_burn` payload (supporting optional `issuer` for `ISSUER_BURNABLE`).
 * @param {string} nft_id_hex
 * @param {string} owner
 * @param {string | null} [issuer]
 * @returns {any}
 */
export function wallet_build_train_a_nft_burn_payload(nft_id_hex, owner, issuer) {
    const ptr0 = passStringToWasm0(nft_id_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(owner, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    var ptr2 = isLikeNone(issuer) ? 0 : passStringToWasm0(issuer, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    var len2 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_build_train_a_nft_burn_payload(ptr0, len0, ptr1, len1, ptr2, len2);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Compute the deterministic Pillar 8 aggregated bridge hold key for `(asset_id, recipient)`.
 * @param {string} asset_id
 * @param {string} recipient
 * @returns {string}
 */
export function wallet_compute_asset_bridge_hold_key(asset_id, recipient) {
    let deferred4_0;
    let deferred4_1;
    try {
        const ptr0 = passStringToWasm0(asset_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(recipient, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ret = wasm.wallet_compute_asset_bridge_hold_key(ptr0, len0, ptr1, len1);
        var ptr3 = ret[0];
        var len3 = ret[1];
        if (ret[3]) {
            ptr3 = 0; len3 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred4_0 = ptr3;
        deferred4_1 = len3;
        return getStringFromWasm0(ptr3, len3);
    } finally {
        wasm.__wbindgen_free(deferred4_0, deferred4_1, 1);
    }
}

/**
 * Compute the deterministic Pillar 8 `credential_id` for `(subject, issuer_id, credential_type)`.
 * @param {string} subject
 * @param {string} issuer_id
 * @param {string} credential_type
 * @returns {string}
 */
export function wallet_compute_credential_id(subject, issuer_id, credential_type) {
    let deferred5_0;
    let deferred5_1;
    try {
        const ptr0 = passStringToWasm0(subject, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(issuer_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ptr2 = passStringToWasm0(credential_type, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len2 = WASM_VECTOR_LEN;
        const ret = wasm.wallet_compute_credential_id(ptr0, len0, ptr1, len1, ptr2, len2);
        var ptr4 = ret[0];
        var len4 = ret[1];
        if (ret[3]) {
            ptr4 = 0; len4 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred5_0 = ptr4;
        deferred5_1 = len4;
        return getStringFromWasm0(ptr4, len4);
    } finally {
        wasm.__wbindgen_free(deferred5_0, deferred5_1, 1);
    }
}

/**
 * Compute the deterministic Pillar 8 `issuer_id` for `(chain_id, admin_account, registration_nonce)`.
 * @param {string} chain_id
 * @param {string} admin_account
 * @param {bigint} registration_nonce
 * @returns {string}
 */
export function wallet_compute_credential_issuer_id(chain_id, admin_account, registration_nonce) {
    let deferred4_0;
    let deferred4_1;
    try {
        const ptr0 = passStringToWasm0(chain_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(admin_account, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ret = wasm.wallet_compute_credential_issuer_id(ptr0, len0, ptr1, len1, registration_nonce);
        var ptr3 = ret[0];
        var len3 = ret[1];
        if (ret[3]) {
            ptr3 = 0; len3 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred4_0 = ptr3;
        deferred4_1 = len3;
        return getStringFromWasm0(ptr3, len3);
    } finally {
        wasm.__wbindgen_free(deferred4_0, deferred4_1, 1);
    }
}

/**
 * Compute the salted SHA3-384 handle reservation commitment.
 * @param {string} handle
 * @param {string} nostr_pubkey_hex
 * @param {string} salt_hex
 * @returns {string}
 */
export function wallet_compute_handle_reservation_commitment(handle, nostr_pubkey_hex, salt_hex) {
    let deferred5_0;
    let deferred5_1;
    try {
        const ptr0 = passStringToWasm0(handle, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(nostr_pubkey_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ptr2 = passStringToWasm0(salt_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len2 = WASM_VECTOR_LEN;
        const ret = wasm.wallet_compute_handle_reservation_commitment(ptr0, len0, ptr1, len1, ptr2, len2);
        var ptr4 = ret[0];
        var len4 = ret[1];
        if (ret[3]) {
            ptr4 = 0; len4 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred5_0 = ptr4;
        deferred5_1 = len4;
        return getStringFromWasm0(ptr4, len4);
    } finally {
        wasm.__wbindgen_free(deferred5_0, deferred5_1, 1);
    }
}

/**
 * Compute the deterministic `link_id` for an identity link.
 * @param {string} account
 * @param {string} kind
 * @param {string} target
 * @param {bigint} identity_sequence
 * @returns {string}
 */
export function wallet_compute_identity_link_id(account, kind, target, identity_sequence) {
    let deferred5_0;
    let deferred5_1;
    try {
        const ptr0 = passStringToWasm0(account, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(kind, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ptr2 = passStringToWasm0(target, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len2 = WASM_VECTOR_LEN;
        const ret = wasm.wallet_compute_identity_link_id(ptr0, len0, ptr1, len1, ptr2, len2, identity_sequence);
        var ptr4 = ret[0];
        var len4 = ret[1];
        if (ret[3]) {
            ptr4 = 0; len4 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred5_0 = ptr4;
        deferred5_1 = len4;
        return getStringFromWasm0(ptr4, len4);
    } finally {
        wasm.__wbindgen_free(deferred5_0, deferred5_1, 1);
    }
}

/**
 * Compute the deterministic on-chain SHA3-384 `nft_id` for `(chain_id, issuer, collection_id, serial)`.
 * @param {string} chain_id
 * @param {string} issuer
 * @param {string} collection_id
 * @param {bigint} serial
 * @returns {string}
 */
export function wallet_compute_nft_id(chain_id, issuer, collection_id, serial) {
    let deferred5_0;
    let deferred5_1;
    try {
        const ptr0 = passStringToWasm0(chain_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(issuer, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ptr2 = passStringToWasm0(collection_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len2 = WASM_VECTOR_LEN;
        const ret = wasm.wallet_compute_nft_id(ptr0, len0, ptr1, len1, ptr2, len2, serial);
        var ptr4 = ret[0];
        var len4 = ret[1];
        if (ret[3]) {
            ptr4 = 0; len4 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred5_0 = ptr4;
        deferred5_1 = len4;
        return getStringFromWasm0(ptr4, len4);
    } finally {
        wasm.__wbindgen_free(deferred5_0, deferred5_1, 1);
    }
}

/**
 * Compute the deterministic bit-63-partitioned migrated NFT serial (returned as a decimal string
 * so JS callers never lose precision beyond `Number.MAX_SAFE_INTEGER`).
 * @param {string} source_chain
 * @param {string} nftoken_id
 * @returns {string}
 */
export function wallet_compute_nft_migrated_serial(source_chain, nftoken_id) {
    let deferred4_0;
    let deferred4_1;
    try {
        const ptr0 = passStringToWasm0(source_chain, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(nftoken_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ret = wasm.wallet_compute_nft_migrated_serial(ptr0, len0, ptr1, len1);
        var ptr3 = ret[0];
        var len3 = ret[1];
        if (ret[3]) {
            ptr3 = 0; len3 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred4_0 = ptr3;
        deferred4_1 = len3;
        return getStringFromWasm0(ptr3, len3);
    } finally {
        wasm.__wbindgen_free(deferred4_0, deferred4_1, 1);
    }
}

/**
 * Decode a NIP-19 bech32 `npub1...` into a 64-char lowercase hex x-only public key.
 * @param {string} npub
 * @returns {string}
 */
export function wallet_decode_npub(npub) {
    let deferred3_0;
    let deferred3_1;
    try {
        const ptr0 = passStringToWasm0(npub, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ret = wasm.wallet_decode_npub(ptr0, len0);
        var ptr2 = ret[0];
        var len2 = ret[1];
        if (ret[3]) {
            ptr2 = 0; len2 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred3_0 = ptr2;
        deferred3_1 = len2;
        return getStringFromWasm0(ptr2, len2);
    } finally {
        wasm.__wbindgen_free(deferred3_0, deferred3_1, 1);
    }
}

/**
 * Derive the canonical Contract C1 §4.3 32-byte X-Wing message-key seed (64 lowercase hex)
 * from 32-byte master entropy hex using `HKDF-SHA256(salt = chain_id, info = "postfiat-l1-v2/message-key/v1")`.
 * @param {string} master_entropy_hex
 * @param {string} chain_id
 * @returns {string}
 */
export function wallet_derive_c1_message_key_seed(master_entropy_hex, chain_id) {
    let deferred4_0;
    let deferred4_1;
    try {
        const ptr0 = passStringToWasm0(master_entropy_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(chain_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ret = wasm.wallet_derive_c1_message_key_seed(ptr0, len0, ptr1, len1);
        var ptr3 = ret[0];
        var len3 = ret[1];
        if (ret[3]) {
            ptr3 = 0; len3 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred4_0 = ptr3;
        deferred4_1 = len3;
        return getStringFromWasm0(ptr3, len3);
    } finally {
        wasm.__wbindgen_free(deferred4_0, deferred4_1, 1);
    }
}

/**
 * Derive the public Pillar 6 v2 Nostr identity (`nostr_pubkey_hex` + `npub`) from a 64-byte BIP-39 seed.
 * @param {string} bip39_seed64_hex
 * @param {number} account_index
 * @param {number} key_index
 * @returns {any}
 */
export function wallet_derive_nostr_v2_public_identity(bip39_seed64_hex, account_index, key_index) {
    const ptr0 = passStringToWasm0(bip39_seed64_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_derive_nostr_v2_public_identity(ptr0, len0, account_index, key_index);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Encode a 32-byte lowercase hex x-only Nostr public key as NIP-19 bech32 `npub1...`.
 * @param {string} xonly_pubkey_hex
 * @returns {string}
 */
export function wallet_encode_npub(xonly_pubkey_hex) {
    let deferred3_0;
    let deferred3_1;
    try {
        const ptr0 = passStringToWasm0(xonly_pubkey_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ret = wasm.wallet_encode_npub(ptr0, len0);
        var ptr2 = ret[0];
        var len2 = ret[1];
        if (ret[3]) {
            ptr2 = 0; len2 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred3_0 = ptr2;
        deferred3_1 = len2;
        return getStringFromWasm0(ptr2, len2);
    } finally {
        wasm.__wbindgen_free(deferred3_0, deferred3_1, 1);
    }
}

/**
 * @param {string} certificate_json
 * @returns {string}
 */
export function wallet_fastpay_transfer_certificate_digest(certificate_json) {
    let deferred3_0;
    let deferred3_1;
    try {
        const ptr0 = passStringToWasm0(certificate_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ret = wasm.wallet_fastpay_transfer_certificate_digest(ptr0, len0);
        var ptr2 = ret[0];
        var len2 = ret[1];
        if (ret[3]) {
            ptr2 = 0; len2 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred3_0 = ptr2;
        deferred3_1 = len2;
        return getStringFromWasm0(ptr2, len2);
    } finally {
        wasm.__wbindgen_free(deferred3_0, deferred3_1, 1);
    }
}

/**
 * @param {string} order_json
 * @returns {string}
 */
export function wallet_fastpay_transfer_lock_id(order_json) {
    let deferred3_0;
    let deferred3_1;
    try {
        const ptr0 = passStringToWasm0(order_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ret = wasm.wallet_fastpay_transfer_lock_id(ptr0, len0);
        var ptr2 = ret[0];
        var len2 = ret[1];
        if (ret[3]) {
            ptr2 = 0; len2 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred3_0 = ptr2;
        deferred3_1 = len2;
        return getStringFromWasm0(ptr2, len2);
    } finally {
        wasm.__wbindgen_free(deferred3_0, deferred3_1, 1);
    }
}

/**
 * @param {string} certificate_json
 * @returns {string}
 */
export function wallet_fastpay_unwrap_certificate_digest(certificate_json) {
    let deferred3_0;
    let deferred3_1;
    try {
        const ptr0 = passStringToWasm0(certificate_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ret = wasm.wallet_fastpay_unwrap_certificate_digest(ptr0, len0);
        var ptr2 = ret[0];
        var len2 = ret[1];
        if (ret[3]) {
            ptr2 = 0; len2 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred3_0 = ptr2;
        deferred3_1 = len2;
        return getStringFromWasm0(ptr2, len2);
    } finally {
        wasm.__wbindgen_free(deferred3_0, deferred3_1, 1);
    }
}

/**
 * @param {string} order_json
 * @returns {string}
 */
export function wallet_fastpay_unwrap_lock_id(order_json) {
    let deferred3_0;
    let deferred3_1;
    try {
        const ptr0 = passStringToWasm0(order_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ret = wasm.wallet_fastpay_unwrap_lock_id(ptr0, len0);
        var ptr2 = ret[0];
        var len2 = ret[1];
        if (ret[3]) {
            ptr2 = 0; len2 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred3_0 = ptr2;
        deferred3_1 = len2;
        return getStringFromWasm0(ptr2, len2);
    } finally {
        wasm.__wbindgen_free(deferred3_0, deferred3_1, 1);
    }
}

/**
 * Generate a wallet backup and identity from a master seed.
 *
 * Returns a JS object: { address, public_key_hex, backup_json }
 * @param {string} chain_id
 * @param {string} master_seed_hex
 * @param {number} account_index
 * @returns {any}
 */
export function wallet_keygen(chain_id, master_seed_hex, account_index) {
    const ptr0 = passStringToWasm0(chain_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(master_seed_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_keygen(ptr0, len0, ptr1, len1, account_index);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Fill and validate a proof-bound PFTL -> Ethereum mint packet locally.
 *
 * The policy commitment and EVM digest are consensus-critical. Computing both
 * in the same Rust implementation used by validators avoids a browser-side
 * ABI reimplementation while keeping the reviewed destination/amount fields
 * inside the wallet custody boundary.
 * @param {string} policy_hash
 * @param {string} packet_json
 * @returns {any}
 */
export function wallet_prepare_pftl_uniswap_mint_packet(policy_hash, packet_json) {
    const ptr0 = passStringToWasm0(policy_hash, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(packet_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_prepare_pftl_uniswap_mint_packet(ptr0, len0, ptr1, len1);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Sign an asset transaction using a fee quote from the RPC server, only when
 * the quote matches the `asset_fee_quote` request the caller sent.
 *
 * backup_json: WalletBackupFile as JSON string
 * quote_json: raw RPC response JSON string containing AssetFeeQuoteSummary
 * request_json: the asset_fee_quote RPC request the caller sent, as a JSON string
 * Returns: SignedAssetTransaction as JS object
 * @param {string} backup_json
 * @param {string} quote_json
 * @param {string} request_json
 * @returns {any}
 */
export function wallet_sign_asset_transaction(backup_json, quote_json, request_json) {
    const ptr0 = passStringToWasm0(backup_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(quote_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(request_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_sign_asset_transaction(ptr0, len0, ptr1, len1, ptr2, len2);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Sign an asset transaction from explicit fields (no quote needed).
 *
 * backup_json: WalletBackupFile as JSON string
 * fields_json: WalletSignAssetTransactionFields as JSON string
 * Returns: SignedAssetTransaction as JS object
 * @param {string} backup_json
 * @param {string} fields_json
 * @returns {any}
 */
export function wallet_sign_asset_transaction_fields(backup_json, fields_json) {
    const ptr0 = passStringToWasm0(backup_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(fields_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_sign_asset_transaction_fields(ptr0, len0, ptr1, len1);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Sign a Pillar 8 delegated 0-PFT credential acceptance locally with the subject's ML-DSA-65 key.
 * @param {string} subject_backup_json
 * @param {string} input_json
 * @returns {any}
 */
export function wallet_sign_delegated_credential_accept(subject_backup_json, input_json) {
    const ptr0 = passStringToWasm0(subject_backup_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(input_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_sign_delegated_credential_accept(ptr0, len0, ptr1, len1);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Sign an escrow transaction using a fee quote from the RPC server, only when
 * the quote matches the `escrow_fee_quote` request the caller sent.
 *
 * backup_json: WalletBackupFile as JSON string
 * quote_json: raw RPC response JSON string containing EscrowFeeQuoteSummary
 * request_json: the escrow_fee_quote RPC request the caller sent, as a JSON string
 * Returns: SignedEscrowTransaction as JS object
 * @param {string} backup_json
 * @param {string} quote_json
 * @param {string} request_json
 * @returns {any}
 */
export function wallet_sign_escrow_transaction(backup_json, quote_json, request_json) {
    const ptr0 = passStringToWasm0(backup_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(quote_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(request_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_sign_escrow_transaction(ptr0, len0, ptr1, len1, ptr2, len2);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Sign an escrow transaction from explicit fields (no quote needed).
 *
 * backup_json: WalletBackupFile as JSON string
 * fields_json: WalletSignEscrowTransactionFields as JSON string
 * Returns: SignedEscrowTransaction as JS object
 * @param {string} backup_json
 * @param {string} fields_json
 * @returns {any}
 */
export function wallet_sign_escrow_transaction_fields(backup_json, fields_json) {
    const ptr0 = passStringToWasm0(backup_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(fields_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_sign_escrow_transaction_fields(ptr0, len0, ptr1, len1);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Sign human-controller ML-DSA-65 co-signature for an `agent_controller` identity link.
 * @param {string} controller_backup_json
 * @param {string} agent_account
 * @param {bigint} tx_sequence
 * @returns {any}
 */
export function wallet_sign_identity_controller_link_proof(controller_backup_json, agent_account, tx_sequence) {
    const ptr0 = passStringToWasm0(controller_backup_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(agent_account, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_sign_identity_controller_link_proof(ptr0, len0, ptr1, len1, tx_sequence);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Sign destination-account ML-DSA-65 co-signature for `identity_set` `rotate_account`.
 * @param {string} new_account_backup_json
 * @param {string} old_account
 * @param {bigint} identity_sequence
 * @returns {any}
 */
export function wallet_sign_identity_rotate_account_cosig(new_account_backup_json, old_account, identity_sequence) {
    const ptr0 = passStringToWasm0(new_account_backup_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(old_account, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_sign_identity_rotate_account_cosig(ptr0, len0, ptr1, len1, identity_sequence);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Sign linked-key ML-DSA-65 self-unlink proof committing strictly to `link_id`.
 * @param {string} linked_backup_json
 * @param {string} link_id
 * @returns {any}
 */
export function wallet_sign_identity_self_unlink_proof(linked_backup_json, link_id) {
    const ptr0 = passStringToWasm0(linked_backup_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(link_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_sign_identity_self_unlink_proof(ptr0, len0, ptr1, len1);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Sign a Pillar 6 `identity_set` `mint` dual-key bundle preserving a legacy v1 Nostr key.
 * @param {string} backup_json
 * @param {string} nostr_v1_secret_hex
 * @param {string} params_json
 * @returns {any}
 */
export function wallet_sign_identity_set_mint_v1(backup_json, nostr_v1_secret_hex, params_json) {
    const ptr0 = passStringToWasm0(backup_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(nostr_v1_secret_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(params_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_sign_identity_set_mint_v1(ptr0, len0, ptr1, len1, ptr2, len2);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Sign a Pillar 6 `identity_set` `mint` dual-key bundle (ML-DSA-65 + BIP-340 Schnorr)
 * using unified v2 BIP-39 Nostr derivation.
 * @param {string} backup_json
 * @param {string} bip39_seed64_hex
 * @param {string} params_json
 * @returns {any}
 */
export function wallet_sign_identity_set_mint_v2(backup_json, bip39_seed64_hex, params_json) {
    const ptr0 = passStringToWasm0(backup_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(bip39_seed64_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(params_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_sign_identity_set_mint_v2(ptr0, len0, ptr1, len1, ptr2, len2);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Sign a Pillar 6 `identity_set` `rotate` dual-key bundle to a new unified v2 Nostr key.
 * @param {string} backup_json
 * @param {string} bip39_seed64_hex
 * @param {string} params_json
 * @returns {any}
 */
export function wallet_sign_identity_set_rotate_v2(backup_json, bip39_seed64_hex, params_json) {
    const ptr0 = passStringToWasm0(backup_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(bip39_seed64_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(params_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_sign_identity_set_rotate_v2(ptr0, len0, ptr1, len1, ptr2, len2);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Sign a Pillar 4 `pf.nft.claim.v1` migration claim envelope locally with ML-DSA-65.
 * @param {string} backup_json
 * @param {string} claim_json
 * @param {bigint} created_at_unix_ms
 * @returns {any}
 */
export function wallet_sign_nft_claim_envelope(backup_json, claim_json, created_at_unix_ms) {
    const ptr0 = passStringToWasm0(backup_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(claim_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_sign_nft_claim_envelope(ptr0, len0, ptr1, len1, created_at_unix_ms);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Sign a Pillar 4 `pf.nft.metadata.v1` envelope locally with ML-DSA-65.
 * @param {string} backup_json
 * @param {string} metadata_json
 * @param {bigint} created_at_unix_ms
 * @returns {any}
 */
export function wallet_sign_nft_metadata_envelope(backup_json, metadata_json, created_at_unix_ms) {
    const ptr0 = passStringToWasm0(backup_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(metadata_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_sign_nft_metadata_envelope(ptr0, len0, ptr1, len1, created_at_unix_ms);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Sign an on-chain NFT transaction (`nft_mint`, `nft_transfer`, `nft_burn`) from an RPC fee quote.
 * @param {string} backup_json
 * @param {string} quote_json
 * @returns {any}
 */
export function wallet_sign_nft_transaction(backup_json, quote_json) {
    const ptr0 = passStringToWasm0(backup_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(quote_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_sign_nft_transaction(ptr0, len0, ptr1, len1);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Sign an on-chain NFT transaction (`nft_mint`, `nft_transfer`, `nft_burn`) from explicit fields.
 * @param {string} backup_json
 * @param {string} fields_json
 * @returns {any}
 */
export function wallet_sign_nft_transaction_fields(backup_json, fields_json) {
    const ptr0 = passStringToWasm0(backup_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(fields_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_sign_nft_transaction_fields(ptr0, len0, ptr1, len1);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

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
 * @param {string} backup_json
 * @param {string} quote_json
 * @param {string} request_json
 * @returns {any}
 */
export function wallet_sign_offer_transaction(backup_json, quote_json, request_json) {
    const ptr0 = passStringToWasm0(backup_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(quote_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(request_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_sign_offer_transaction(ptr0, len0, ptr1, len1, ptr2, len2);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Sign an offer transaction from explicit fields (no quote needed).
 *
 * backup_json: WalletBackupFile as JSON string
 * fields_json: WalletSignOfferTransactionFields as JSON string
 * Returns: SignedOfferTransaction as JS object
 * @param {string} backup_json
 * @param {string} fields_json
 * @returns {any}
 */
export function wallet_sign_offer_transaction_fields(backup_json, fields_json) {
    const ptr0 = passStringToWasm0(backup_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(fields_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_sign_offer_transaction_fields(ptr0, len0, ptr1, len1);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Sign an account-to-FastPay deposit locally and return the consensus primary
 * transaction. The wallet backup never crosses the browser boundary.
 * @param {string} backup_json
 * @param {string} deposit_json
 * @returns {any}
 */
export function wallet_sign_owned_deposit(backup_json, deposit_json) {
    const ptr0 = passStringToWasm0(backup_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(deposit_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_sign_owned_deposit(ptr0, len0, ptr1, len1);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Sign a FastPay owned-transfer order with the wallet owner's key.
 *
 * backup_json: WalletBackupFile as JSON string
 * order_json: OwnedTransferOrder as JSON string
 * Returns: JS object { owner_pubkey_hex, owner_signature_hex, order }
 * @param {string} backup_json
 * @param {string} order_json
 * @returns {any}
 */
export function wallet_sign_owned_transfer(backup_json, order_json) {
    const ptr0 = passStringToWasm0(backup_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(order_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_sign_owned_transfer(ptr0, len0, ptr1, len1);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Sign a recovery-safe FastPay v3 transfer against the exact live capability
 * returned by `owned_recovery_capabilities`.
 * @param {string} backup_json
 * @param {string} order_json
 * @param {string} capabilities_json
 * @returns {any}
 */
export function wallet_sign_owned_transfer_v3(backup_json, order_json, capabilities_json) {
    const ptr0 = passStringToWasm0(backup_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(order_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(capabilities_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_sign_owned_transfer_v3(ptr0, len0, ptr1, len1, ptr2, len2);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Sign a FastPay owned-unwrap order with the wallet owner's key.
 *
 * backup_json: WalletBackupFile as JSON string
 * order_json: OwnedUnwrapOrder as JSON string
 * Returns: JS object { owner_pubkey_hex, owner_signature_hex, order }
 * @param {string} backup_json
 * @param {string} order_json
 * @returns {any}
 */
export function wallet_sign_owned_unwrap(backup_json, order_json) {
    const ptr0 = passStringToWasm0(backup_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(order_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_sign_owned_unwrap(ptr0, len0, ptr1, len1);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Sign a recovery-safe FastPay v3 unwrap against the exact live capability.
 * @param {string} backup_json
 * @param {string} order_json
 * @param {string} capabilities_json
 * @returns {any}
 */
export function wallet_sign_owned_unwrap_v3(backup_json, order_json, capabilities_json) {
    const ptr0 = passStringToWasm0(backup_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(order_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(capabilities_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_sign_owned_unwrap_v3(ptr0, len0, ptr1, len1, ptr2, len2);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Sign a payment v2 (transfer with memos).
 *
 * backup_json: WalletBackupFile as JSON string
 * fields_json: WalletSignPaymentV2Fields as JSON string
 * Returns: SignedPaymentV2 as JS object
 * @param {string} backup_json
 * @param {string} fields_json
 * @returns {any}
 */
export function wallet_sign_payment_v2(backup_json, fields_json) {
    const ptr0 = passStringToWasm0(backup_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(fields_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_sign_payment_v2(ptr0, len0, ptr1, len1);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Sign one bounded resident private-primary issue or redeem intent locally.
 *
 * The browser submits only the public intent, ML-DSA public key, and
 * domain-separated signature. The wallet backup and derived private key stay
 * inside WASM memory.
 * @param {string} backup_json
 * @param {string} intent_json
 * @returns {any}
 */
export function wallet_sign_pftl_swap_intent(backup_json, intent_json) {
    const ptr0 = passStringToWasm0(backup_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(intent_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_sign_pftl_swap_intent(ptr0, len0, ptr1, len1);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Sign transfer fields from an RPC quote only when they match the exact
 * locally reviewed sender, recipient, and amount.
 *
 * backup_json: WalletBackupFile as JSON string
 * quote_json: TransferFeeQuoteSummary as JSON string
 * intent_json: closed object with the reviewed `from`, `to`, and `amount`
 * Returns: SignedTransfer as JS object
 * @param {string} backup_json
 * @param {string | null} [quote_json]
 * @param {string | null} [intent_json]
 * @returns {any}
 */
export function wallet_sign_transfer(backup_json, quote_json, intent_json) {
    const ptr0 = passStringToWasm0(backup_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    var ptr1 = isLikeNone(quote_json) ? 0 : passStringToWasm0(quote_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    var len1 = WASM_VECTOR_LEN;
    var ptr2 = isLikeNone(intent_json) ? 0 : passStringToWasm0(intent_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    var len2 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_sign_transfer(ptr0, len0, ptr1, len1, ptr2, len2);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Sign a transfer from explicit fields (no quote needed).
 *
 * backup_json: WalletBackupFile as JSON string
 * fields_json: WalletSignTransferFields as JSON string
 * Returns: SignedTransfer as JS object
 * @param {string} backup_json
 * @param {string} fields_json
 * @returns {any}
 */
export function wallet_sign_transfer_fields(backup_json, fields_json) {
    const ptr0 = passStringToWasm0(backup_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(fields_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_sign_transfer_fields(ptr0, len0, ptr1, len1);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Identify the locally signed envelope using the node's canonical transaction ID.
 * @param {string} kind
 * @param {string} signed_json
 * @returns {string}
 */
export function wallet_transaction_id(kind, signed_json) {
    let deferred4_0;
    let deferred4_1;
    try {
        const ptr0 = passStringToWasm0(kind, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(signed_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ret = wasm.wallet_transaction_id(ptr0, len0, ptr1, len1);
        var ptr3 = ret[0];
        var len3 = ret[1];
        if (ret[3]) {
            ptr3 = 0; len3 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred4_0 = ptr3;
        deferred4_1 = len3;
        return getStringFromWasm0(ptr3, len3);
    } finally {
        wasm.__wbindgen_free(deferred4_0, deferred4_1, 1);
    }
}

/**
 * Validate a serialized `IdentitySetOperationPayload` locally before submission.
 * @param {string} operation_json
 * @returns {boolean}
 */
export function wallet_validate_identity_set_operation(operation_json) {
    const ptr0 = passStringToWasm0(operation_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_validate_identity_set_operation(ptr0, len0);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return ret[0] !== 0;
}

/**
 * Enforce the Pillar 6 §1 client-side v1 signing guard (`"collaboration"` or `"nostr_v1_derivation"`).
 * @param {string} purpose
 * @param {string} message
 * @returns {boolean}
 */
export function wallet_validate_v1_signing_guard(purpose, message) {
    const ptr0 = passStringToWasm0(purpose, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(message, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_validate_v1_signing_guard(ptr0, len0, ptr1, len1);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return ret[0] !== 0;
}

/**
 * Verify a Pillar 8 delegated 0-PFT credential acceptance signature.
 * @param {string} input_json
 * @param {string} signed_json
 * @returns {boolean}
 */
export function wallet_verify_delegated_credential_accept(input_json, signed_json) {
    const ptr0 = passStringToWasm0(input_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(signed_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_verify_delegated_credential_accept(ptr0, len0, ptr1, len1);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return ret[0] !== 0;
}

/**
 * @param {string} acknowledgement_json
 * @param {string} validator_public_key_hex
 * @returns {boolean}
 */
export function wallet_verify_fastpay_apply_ack(acknowledgement_json, validator_public_key_hex) {
    const ptr0 = passStringToWasm0(acknowledgement_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(validator_public_key_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_verify_fastpay_apply_ack(ptr0, len0, ptr1, len1);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return ret[0] !== 0;
}

/**
 * Verify both the ML-DSA-65 binding signature and BIP-340 Nostr Schnorr proof on a bundle.
 * @param {string} bundle_json
 * @returns {boolean}
 */
export function wallet_verify_identity_set_bundle(bundle_json) {
    const ptr0 = passStringToWasm0(bundle_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_verify_identity_set_bundle(ptr0, len0);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return ret[0] !== 0;
}

/**
 * Verify a raw signed PUBLIC Pillar 2/4 NFT envelope without re-serializing protobuf bytes.
 * @param {string} envelope_hex
 * @param {string} expected_schema_name
 * @param {string} expected_sender_account
 * @param {string | null} [expected_metadata_hash_sha3_384]
 * @returns {any}
 */
export function wallet_verify_nft_envelope(envelope_hex, expected_schema_name, expected_sender_account, expected_metadata_hash_sha3_384) {
    const ptr0 = passStringToWasm0(envelope_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(expected_schema_name, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(expected_sender_account, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    var ptr3 = isLikeNone(expected_metadata_hash_sha3_384) ? 0 : passStringToWasm0(expected_metadata_hash_sha3_384, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    var len3 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_verify_nft_envelope(ptr0, len0, ptr1, len1, ptr2, len2, ptr3, len3);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Verify a standalone BIP-340 Nostr binding proof for an `identity_set` `mint` or `rotate`.
 * @param {string} nostr_pubkey_hex
 * @param {string} nostr_proof_sig_hex
 * @param {string} op
 * @param {string} chain_id
 * @param {string} account
 * @param {bigint} tx_sequence
 * @returns {boolean}
 */
export function wallet_verify_nostr_binding_proof(nostr_pubkey_hex, nostr_proof_sig_hex, op, chain_id, account, tx_sequence) {
    const ptr0 = passStringToWasm0(nostr_pubkey_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(nostr_proof_sig_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(op, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    const ptr3 = passStringToWasm0(chain_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len3 = WASM_VECTOR_LEN;
    const ptr4 = passStringToWasm0(account, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len4 = WASM_VECTOR_LEN;
    const ret = wasm.wallet_verify_nostr_binding_proof(ptr0, len0, ptr1, len1, ptr2, len2, ptr3, len3, ptr4, len4, tx_sequence);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return ret[0] !== 0;
}
function __wbg_get_imports() {
    const import0 = {
        __proto__: null,
        __wbg_Error_92b29b0548f8b746: function(arg0, arg1) {
            const ret = Error(getStringFromWasm0(arg0, arg1));
            return ret;
        },
        __wbg___wbindgen_is_function_1ff95bcc5517c252: function(arg0) {
            const ret = typeof(arg0) === 'function';
            return ret;
        },
        __wbg___wbindgen_is_object_a27215656b807791: function(arg0) {
            const val = arg0;
            const ret = typeof(val) === 'object' && val !== null;
            return ret;
        },
        __wbg___wbindgen_is_string_ea5e6cc2e4141dfe: function(arg0) {
            const ret = typeof(arg0) === 'string';
            return ret;
        },
        __wbg___wbindgen_is_undefined_c05833b95a3cf397: function(arg0) {
            const ret = arg0 === undefined;
            return ret;
        },
        __wbg___wbindgen_string_get_b0ca35b86a603356: function(arg0, arg1) {
            const obj = arg1;
            const ret = typeof(obj) === 'string' ? obj : undefined;
            var ptr1 = isLikeNone(ret) ? 0 : passStringToWasm0(ret, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
            var len1 = WASM_VECTOR_LEN;
            getDataViewMemory0().setInt32(arg0 + 4 * 1, len1, true);
            getDataViewMemory0().setInt32(arg0 + 4 * 0, ptr1, true);
        },
        __wbg___wbindgen_throw_344f42d3211c4765: function(arg0, arg1) {
            throw new Error(getStringFromWasm0(arg0, arg1));
        },
        __wbg_call_a6e5c5dce5018821: function() { return handleError(function (arg0, arg1, arg2) {
            const ret = arg0.call(arg1, arg2);
            return ret;
        }, arguments); },
        __wbg_crypto_38df2bab126b63dc: function(arg0) {
            const ret = arg0.crypto;
            return ret;
        },
        __wbg_defineProperty_d680f9c4ff344910: function() { return handleError(function (arg0, arg1, arg2) {
            const ret = Reflect.defineProperty(arg0, arg1, arg2);
            return ret;
        }, arguments); },
        __wbg_getRandomValues_c44a50d8cfdaebeb: function() { return handleError(function (arg0, arg1) {
            arg0.getRandomValues(arg1);
        }, arguments); },
        __wbg_length_1f0964f4a5e2c6d8: function(arg0) {
            const ret = arg0.length;
            return ret;
        },
        __wbg_msCrypto_bd5a034af96bcba6: function(arg0) {
            const ret = arg0.msCrypto;
            return ret;
        },
        __wbg_new_b667d279fd5aa943: function(arg0, arg1) {
            const ret = new Error(getStringFromWasm0(arg0, arg1));
            return ret;
        },
        __wbg_new_da52cf8fe3429cb2: function() {
            const ret = new Object();
            return ret;
        },
        __wbg_new_with_length_e6785c33c8e4cce8: function(arg0) {
            const ret = new Uint8Array(arg0 >>> 0);
            return ret;
        },
        __wbg_new_with_length_f8cbc3a5b9ff9368: function(arg0) {
            const ret = new Array(arg0 >>> 0);
            return ret;
        },
        __wbg_node_84ea875411254db1: function(arg0) {
            const ret = arg0.node;
            return ret;
        },
        __wbg_process_44c7a14e11e9f69e: function(arg0) {
            const ret = arg0.process;
            return ret;
        },
        __wbg_prototypesetcall_4770620bbe4688a0: function(arg0, arg1, arg2) {
            Uint8Array.prototype.set.call(getArrayU8FromWasm0(arg0, arg1), arg2);
        },
        __wbg_randomFillSync_6c25eac9869eb53c: function() { return handleError(function (arg0, arg1) {
            arg0.randomFillSync(arg1);
        }, arguments); },
        __wbg_require_b4edbdcf3e2a1ef0: function() { return handleError(function () {
            const ret = module.require;
            return ret;
        }, arguments); },
        __wbg_set_8535240470bf2500: function() { return handleError(function (arg0, arg1, arg2) {
            const ret = Reflect.set(arg0, arg1, arg2);
            return ret;
        }, arguments); },
        __wbg_set_8a16b38e4805b298: function(arg0, arg1, arg2) {
            arg0[arg1 >>> 0] = arg2;
        },
        __wbg_static_accessor_GLOBAL_4ef717fb391d88b7: function() {
            const ret = typeof global === 'undefined' ? null : global;
            return isLikeNone(ret) ? 0 : addToExternrefTable0(ret);
        },
        __wbg_static_accessor_GLOBAL_THIS_8d1badc68b5a74f4: function() {
            const ret = typeof globalThis === 'undefined' ? null : globalThis;
            return isLikeNone(ret) ? 0 : addToExternrefTable0(ret);
        },
        __wbg_static_accessor_SELF_146583524fe1469b: function() {
            const ret = typeof self === 'undefined' ? null : self;
            return isLikeNone(ret) ? 0 : addToExternrefTable0(ret);
        },
        __wbg_static_accessor_WINDOW_f2829a2234d7819e: function() {
            const ret = typeof window === 'undefined' ? null : window;
            return isLikeNone(ret) ? 0 : addToExternrefTable0(ret);
        },
        __wbg_subarray_3ed232c8a6baee09: function(arg0, arg1, arg2) {
            const ret = arg0.subarray(arg1 >>> 0, arg2 >>> 0);
            return ret;
        },
        __wbg_versions_276b2795b1c6a219: function(arg0) {
            const ret = arg0.versions;
            return ret;
        },
        __wbindgen_cast_0000000000000001: function(arg0) {
            // Cast intrinsic for `F64 -> Externref`.
            const ret = arg0;
            return ret;
        },
        __wbindgen_cast_0000000000000002: function(arg0) {
            // Cast intrinsic for `I64 -> Externref`.
            const ret = arg0;
            return ret;
        },
        __wbindgen_cast_0000000000000003: function(arg0, arg1) {
            // Cast intrinsic for `Ref(Slice(U8)) -> NamedExternref("Uint8Array")`.
            const ret = getArrayU8FromWasm0(arg0, arg1);
            return ret;
        },
        __wbindgen_cast_0000000000000004: function(arg0, arg1) {
            // Cast intrinsic for `Ref(String) -> Externref`.
            const ret = getStringFromWasm0(arg0, arg1);
            return ret;
        },
        __wbindgen_cast_0000000000000005: function(arg0) {
            // Cast intrinsic for `U64 -> Externref`.
            const ret = BigInt.asUintN(64, arg0);
            return ret;
        },
        __wbindgen_init_externref_table: function() {
            const table = wasm.__wbindgen_externrefs;
            const offset = table.grow(4);
            table.set(0, undefined);
            table.set(offset + 0, undefined);
            table.set(offset + 1, null);
            table.set(offset + 2, true);
            table.set(offset + 3, false);
        },
    };
    return {
        __proto__: null,
        "./postfiat_wallet_wasm_bg.js": import0,
    };
}

function addToExternrefTable0(obj) {
    const idx = wasm.__externref_table_alloc();
    wasm.__wbindgen_externrefs.set(idx, obj);
    return idx;
}

function getArrayU8FromWasm0(ptr, len) {
    ptr = ptr >>> 0;
    return getUint8ArrayMemory0().subarray(ptr / 1, ptr / 1 + len);
}

let cachedDataViewMemory0 = null;
function getDataViewMemory0() {
    if (cachedDataViewMemory0 === null || cachedDataViewMemory0.buffer.detached === true || (cachedDataViewMemory0.buffer.detached === undefined && cachedDataViewMemory0.buffer !== wasm.memory.buffer)) {
        cachedDataViewMemory0 = new DataView(wasm.memory.buffer);
    }
    return cachedDataViewMemory0;
}

function getStringFromWasm0(ptr, len) {
    return decodeText(ptr >>> 0, len);
}

let cachedUint8ArrayMemory0 = null;
function getUint8ArrayMemory0() {
    if (cachedUint8ArrayMemory0 === null || cachedUint8ArrayMemory0.byteLength === 0) {
        cachedUint8ArrayMemory0 = new Uint8Array(wasm.memory.buffer);
    }
    return cachedUint8ArrayMemory0;
}

function handleError(f, args) {
    try {
        return f.apply(this, args);
    } catch (e) {
        const idx = addToExternrefTable0(e);
        wasm.__wbindgen_exn_store(idx);
    }
}

function isLikeNone(x) {
    return x === undefined || x === null;
}

function passArray8ToWasm0(arg, malloc) {
    const ptr = malloc(arg.length * 1, 1) >>> 0;
    getUint8ArrayMemory0().set(arg, ptr / 1);
    WASM_VECTOR_LEN = arg.length;
    return ptr;
}

function passStringToWasm0(arg, malloc, realloc) {
    if (realloc === undefined) {
        const buf = cachedTextEncoder.encode(arg);
        const ptr = malloc(buf.length, 1) >>> 0;
        getUint8ArrayMemory0().subarray(ptr, ptr + buf.length).set(buf);
        WASM_VECTOR_LEN = buf.length;
        return ptr;
    }

    let len = arg.length;
    let ptr = malloc(len, 1) >>> 0;

    const mem = getUint8ArrayMemory0();

    let offset = 0;

    for (; offset < len; offset++) {
        const code = arg.charCodeAt(offset);
        if (code > 0x7F) break;
        mem[ptr + offset] = code;
    }
    if (offset !== len) {
        if (offset !== 0) {
            arg = arg.slice(offset);
        }
        ptr = realloc(ptr, len, len = offset + arg.length * 3, 1) >>> 0;
        const view = getUint8ArrayMemory0().subarray(ptr + offset, ptr + len);
        const ret = cachedTextEncoder.encodeInto(arg, view);

        offset += ret.written;
        ptr = realloc(ptr, len, offset, 1) >>> 0;
    }

    WASM_VECTOR_LEN = offset;
    return ptr;
}

function takeFromExternrefTable0(idx) {
    const value = wasm.__wbindgen_externrefs.get(idx);
    wasm.__externref_table_dealloc(idx);
    return value;
}

let cachedTextDecoder = new TextDecoder('utf-8', { ignoreBOM: true, fatal: true });
cachedTextDecoder.decode();
const MAX_SAFARI_DECODE_BYTES = 2146435072;
let numBytesDecoded = 0;
function decodeText(ptr, len) {
    numBytesDecoded += len;
    if (numBytesDecoded >= MAX_SAFARI_DECODE_BYTES) {
        cachedTextDecoder = new TextDecoder('utf-8', { ignoreBOM: true, fatal: true });
        cachedTextDecoder.decode();
        numBytesDecoded = len;
    }
    return cachedTextDecoder.decode(getUint8ArrayMemory0().subarray(ptr, ptr + len));
}

const cachedTextEncoder = new TextEncoder();

if (!('encodeInto' in cachedTextEncoder)) {
    cachedTextEncoder.encodeInto = function (arg, view) {
        const buf = cachedTextEncoder.encode(arg);
        view.set(buf);
        return {
            read: arg.length,
            written: buf.length
        };
    };
}

let WASM_VECTOR_LEN = 0;

let wasmModule, wasmInstance, wasm;
function __wbg_finalize_init(instance, module) {
    wasmInstance = instance;
    wasm = instance.exports;
    wasmModule = module;
    cachedDataViewMemory0 = null;
    cachedUint8ArrayMemory0 = null;
    wasm.__wbindgen_start();
    return wasm;
}

async function __wbg_load(module, imports) {
    if (typeof Response === 'function' && module instanceof Response) {
        if (typeof WebAssembly.instantiateStreaming === 'function') {
            try {
                return await WebAssembly.instantiateStreaming(module, imports);
            } catch (e) {
                const validResponse = module.ok && expectedResponseType(module.type);

                if (validResponse && module.headers.get('Content-Type') !== 'application/wasm') {
                    console.warn("`WebAssembly.instantiateStreaming` failed because your server does not serve Wasm with `application/wasm` MIME type. Falling back to `WebAssembly.instantiate` which is slower. Original error:\n", e);

                } else { throw e; }
            }
        }

        const bytes = await module.arrayBuffer();
        return await WebAssembly.instantiate(bytes, imports);
    } else {
        const instance = await WebAssembly.instantiate(module, imports);

        if (instance instanceof WebAssembly.Instance) {
            return { instance, module };
        } else {
            return instance;
        }
    }

    function expectedResponseType(type) {
        switch (type) {
            case 'basic': case 'cors': case 'default': return true;
        }
        return false;
    }
}

function initSync(module) {
    if (wasm !== undefined) return wasm;


    if (module !== undefined) {
        if (Object.getPrototypeOf(module) === Object.prototype) {
            ({module} = module)
        } else {
            console.warn('using deprecated parameters for `initSync()`; pass a single object instead')
        }
    }

    const imports = __wbg_get_imports();
    if (!(module instanceof WebAssembly.Module)) {
        module = new WebAssembly.Module(module);
    }
    const instance = new WebAssembly.Instance(module, imports);
    return __wbg_finalize_init(instance, module);
}

async function __wbg_init(module_or_path) {
    if (wasm !== undefined) return wasm;


    if (module_or_path !== undefined) {
        if (Object.getPrototypeOf(module_or_path) === Object.prototype) {
            ({module_or_path} = module_or_path)
        } else {
            console.warn('using deprecated parameters for the initialization function; pass a single object instead')
        }
    }

    if (module_or_path === undefined) {
        module_or_path = new URL('postfiat_wallet_wasm_bg.wasm', import.meta.url);
    }
    const imports = __wbg_get_imports();

    if (typeof module_or_path === 'string' || (typeof Request === 'function' && module_or_path instanceof Request) || (typeof URL === 'function' && module_or_path instanceof URL)) {
        module_or_path = fetch(module_or_path);
    }

    const { instance, module } = await __wbg_load(await module_or_path, imports);

    return __wbg_finalize_init(instance, module);
}

export { initSync, __wbg_init as default };
