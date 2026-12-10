use postfiat_rpc_sdk::{
    offer_quote_requested_operation, wallet_sign_offer_transaction_for_request,
    wallet_sign_offer_transaction_from_fields, RpcRequest, RpcResponse, WalletBackupFile,
    WalletSignOfferTransactionFields,
};
use postfiat_types::{OfferTransactionOperation, SignedOfferTransaction};
use serde_json::Value;

// Browser review compares JSON fields, while consensus signs typed fields. The
// consensus serializer omits a zero expiration for historical compatibility.
// Preserve an explicitly reviewed zero here without changing consensus bytes.
pub(crate) fn offer_envelope_for_browser(
    signed: &SignedOfferTransaction,
    reviewed_operation: &Value,
) -> Result<Value, String> {
    let mut envelope = serde_json::to_value(signed).map_err(|error| error.to_string())?;
    let mut operation =
        serde_json::to_value(&signed.unsigned.operation).map_err(|error| error.to_string())?;
    if let OfferTransactionOperation::OfferCreate(create) = &signed.unsigned.operation {
        if reviewed_operation.get("expiration_height").is_some() {
            envelope["unsigned"]["expiration_height"] = Value::from(create.expiration_height);
            operation["expiration_height"] = Value::from(create.expiration_height);
        }
    }
    // Do not return an envelope if serde discarded an unrecognized review field.
    // This is what holds the fields path (`sign_offer_fields_for_browser`),
    // where the caller's operation is read into a typed value here. For a quote
    // it cannot happen: the SDK has already refused, before signing, an
    // operation that would not hold every field of the request
    // (`wallet_sign_offer_transaction_for_request`).
    if operation != *reviewed_operation {
        return Err("offer signing cannot preserve the reviewed operation".to_string());
    }
    Ok(envelope)
}

pub(crate) fn sign_offer_fields_for_browser(
    backup: &WalletBackupFile,
    fields_json: &str,
) -> Result<Value, String> {
    let reviewed: Value = serde_json::from_str(fields_json).map_err(|error| error.to_string())?;
    let fields: WalletSignOfferTransactionFields =
        serde_json::from_value(reviewed.clone()).map_err(|error| error.to_string())?;
    super::check_wallet_fee(fields.fee)?;
    let signed = wallet_sign_offer_transaction_from_fields(backup, fields)
        .map_err(|error| error.to_string())?;
    offer_envelope_for_browser(&signed, &reviewed["operation"])
}

/// Signs the `offer_fee_quote` response in `quote_json`, but only for the
/// `offer_fee_quote` request in `request_json`, and gives the envelope the
/// browser submits. Without the request nothing is signed: a quote on its own
/// lets the node choose the terms of an offer, and the offer a cancellation
/// cancels. `request_json` is a required argument of the export, so a call
/// that leaves it out fails in the generated JavaScript before this runs; text
/// that is not the request fails here, before anything is signed.
pub(crate) fn sign_offer_quote_for_browser(
    backup_json: &str,
    quote_json: &str,
    request_json: &str,
) -> Result<Value, String> {
    let backup: WalletBackupFile =
        serde_json::from_str(backup_json).map_err(|error| format!("backup parse: {error}"))?;
    let quote_response: RpcResponse =
        serde_json::from_str(quote_json).map_err(|error| format!("quote parse: {error}"))?;
    let request: RpcRequest =
        serde_json::from_str(request_json).map_err(|error| format!("request parse: {error}"))?;
    sign_offer_quote_for_request(&backup, &request, &quote_response)
}

/// [`sign_offer_quote_for_browser`] with the request parsed. The SDK has
/// checked the quote against the request, so the envelope holds the operation
/// the caller asked for, which is what the browser reviewed.
fn sign_offer_quote_for_request(
    backup: &WalletBackupFile,
    request: &RpcRequest,
    quote_response: &RpcResponse,
) -> Result<Value, String> {
    super::check_quoted_wallet_fee(quote_response)?;
    let signed = wallet_sign_offer_transaction_for_request(backup, request, quote_response)
        .map_err(|error| error.to_string())?;
    let requested = offer_quote_requested_operation(request).map_err(|error| error.to_string())?;
    offer_envelope_for_browser(&signed, &requested)
}
