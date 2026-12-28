use postfiat_rpc_sdk::{
    offer_quote_requested_operation, validate_request, validate_response_kind,
    wallet_identity_from_backup, wallet_sign_asset_transaction_from_fields,
    wallet_sign_asset_transaction_from_quote, wallet_sign_escrow_transaction_from_fields,
    wallet_sign_escrow_transaction_from_quote, wallet_sign_offer_transaction_for_request,
    wallet_sign_offer_transaction_from_fields, RpcRequest, RpcRequestKind, RpcResponse,
    RpcResponseKind, WalletBackupFile, WalletSignAssetTransactionFields,
    WalletSignEscrowTransactionFields, WalletSignOfferTransactionFields,
};
use postfiat_types::{
    AssetTransactionOperation, EscrowTransactionOperation, OfferTransactionOperation,
    SignedAssetTransaction, SignedEscrowTransaction, SignedOfferTransaction,
};
use serde::{
    de::{self, DeserializeOwned, MapAccess, SeqAccess, Visitor},
    Deserialize, Deserializer, Serialize,
};
use serde_json::{json, Map, Number, Value};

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

const SIGNED_OPERATION_FIELDS_TOP_LEVEL_KEYS: &[&str] = &[
    "chain_id",
    "genesis_hash",
    "protocol_version",
    "source",
    "fee",
    "sequence",
    "operation",
];

struct UniqueKeyJsonValue(Value);

impl<'de> Deserialize<'de> for UniqueKeyJsonValue {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct UniqueKeyVisitor;

        impl<'de> Visitor<'de> for UniqueKeyVisitor {
            type Value = UniqueKeyJsonValue;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("any valid JSON value without duplicate object keys")
            }

            fn visit_bool<E>(self, value: bool) -> Result<Self::Value, E> {
                Ok(UniqueKeyJsonValue(Value::Bool(value)))
            }

            fn visit_i64<E>(self, value: i64) -> Result<Self::Value, E> {
                Ok(UniqueKeyJsonValue(Value::Number(Number::from(value))))
            }

            fn visit_u64<E>(self, value: u64) -> Result<Self::Value, E> {
                Ok(UniqueKeyJsonValue(Value::Number(Number::from(value))))
            }

            fn visit_f64<E>(self, value: f64) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                Number::from_f64(value)
                    .map(|num| UniqueKeyJsonValue(Value::Number(num)))
                    .ok_or_else(|| de::Error::custom("non-finite JSON number"))
            }

            fn visit_str<E>(self, value: &str) -> Result<Self::Value, E> {
                Ok(UniqueKeyJsonValue(Value::String(value.to_owned())))
            }

            fn visit_string<E>(self, value: String) -> Result<Self::Value, E> {
                Ok(UniqueKeyJsonValue(Value::String(value)))
            }

            fn visit_none<E>(self) -> Result<Self::Value, E> {
                Ok(UniqueKeyJsonValue(Value::Null))
            }

            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(UniqueKeyJsonValue(Value::Null))
            }

            fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
            where
                A: SeqAccess<'de>,
            {
                let mut items = Vec::new();
                while let Some(item) = seq.next_element::<UniqueKeyJsonValue>()? {
                    items.push(item.0);
                }
                Ok(UniqueKeyJsonValue(Value::Array(items)))
            }

            fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
            where
                A: MapAccess<'de>,
            {
                let mut entries = Map::new();
                while let Some((key, value)) = map.next_entry::<String, UniqueKeyJsonValue>()? {
                    if entries.contains_key(&key) {
                        return Err(de::Error::custom(format!("duplicate JSON key `{key}`")));
                    }
                    entries.insert(key, value.0);
                }
                Ok(UniqueKeyJsonValue(Value::Object(entries)))
            }
        }

        deserializer.deserialize_any(UniqueKeyVisitor)
    }
}

fn parse_json_value_no_duplicate_keys(raw: &str) -> Result<Value, String> {
    serde_json::from_str::<UniqueKeyJsonValue>(raw)
        .map(|parsed| parsed.0)
        .map_err(|error| error.to_string())
}

#[derive(Clone, Copy)]
enum JsonPathStep<'a> {
    Key(&'a str),
    Index(usize),
}

fn is_serde_default_value(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Bool(flag) => !*flag,
        Value::Number(num) => num.as_u64() == Some(0) || num.as_i64() == Some(0),
        Value::String(text) => text.is_empty(),
        Value::Array(items) => items.is_empty(),
        Value::Object(_) => false,
    }
}

fn set_json_path(root: &mut Value, path: &[JsonPathStep<'_>], replacement: Value) -> bool {
    let mut current = root;
    for step in path {
        match step {
            JsonPathStep::Key(key) => {
                let Some(map) = current.as_object_mut() else {
                    return false;
                };
                let Some(next) = map.get_mut(*key) else {
                    return false;
                };
                current = next;
            }
            JsonPathStep::Index(index) => {
                let Some(items) = current.as_array_mut() else {
                    return false;
                };
                let Some(next) = items.get_mut(*index) else {
                    return false;
                };
                current = next;
            }
        }
    }
    *current = replacement;
    true
}

fn format_json_path(path: &[JsonPathStep<'_>]) -> String {
    let mut out = String::from("operation");
    for step in path {
        match step {
            JsonPathStep::Key(key) => {
                out.push('.');
                out.push_str(key);
            }
            JsonPathStep::Index(index) => {
                out.push('[');
                out.push_str(&index.to_string());
                out.push(']');
            }
        }
    }
    out
}

/// Probes whether a field present in `reviewed_root` at `path` (and omitted by
/// `serde_json::to_value`) is a known typed field with `skip_serializing_if` or
/// an unrecognized field that serde silently ignored during deserialization.
fn is_known_omitted_field<T: DeserializeOwned>(
    reviewed_root: &Value,
    path: &[JsonPathStep<'_>],
) -> bool {
    let mut probed = reviewed_root.clone();
    // Heterogeneous array `[false, 0, ""]` cannot match any concrete consensus
    // field type (scalar, String, Option<T>, Vec<T>, struct, or enum).
    if !set_json_path(&mut probed, path, json!([false, 0, ""])) {
        return false;
    }
    serde_json::from_value::<T>(probed).is_err()
}

fn check_value_preserved<'a, T: DeserializeOwned>(
    reviewed_root: &Value,
    path: &mut Vec<JsonPathStep<'a>>,
    reviewed: &'a Value,
    round_trip: &'a Value,
    label: &str,
) -> Result<(), String> {
    match (reviewed, round_trip) {
        (Value::Object(rev_map), Value::Object(rt_map)) => {
            for (key, rev_val) in rev_map {
                path.push(JsonPathStep::Key(key.as_str()));
                if let Some(rt_val) = rt_map.get(key) {
                    check_value_preserved::<T>(reviewed_root, path, rev_val, rt_val, label)?;
                } else if !is_serde_default_value(rev_val)
                    || !is_known_omitted_field::<T>(reviewed_root, path)
                {
                    let field_path = format_json_path(path);
                    path.pop();
                    return Err(format!(
                        "{label} signing cannot preserve the reviewed operation: unrecognized or altered field `{field_path}`"
                    ));
                }
                path.pop();
            }
            for (key, rt_val) in rt_map {
                if !rev_map.contains_key(key) && !is_serde_default_value(rt_val) {
                    path.push(JsonPathStep::Key(key.as_str()));
                    let field_path = format_json_path(path);
                    path.pop();
                    return Err(format!(
                        "{label} signing cannot preserve the reviewed operation: missing field `{field_path}`"
                    ));
                }
            }
            Ok(())
        }
        (Value::Array(rev_items), Value::Array(rt_items)) => {
            if rev_items.len() != rt_items.len() {
                return Err(format!(
                    "{label} signing cannot preserve the reviewed operation: array length mismatch at `{}`",
                    format_json_path(path)
                ));
            }
            for (index, (rev_item, rt_item)) in rev_items.iter().zip(rt_items.iter()).enumerate() {
                path.push(JsonPathStep::Index(index));
                check_value_preserved::<T>(reviewed_root, path, rev_item, rt_item, label)?;
                path.pop();
            }
            Ok(())
        }
        _ => {
            if reviewed == round_trip {
                Ok(())
            } else {
                Err(format!(
                    "{label} signing cannot preserve the reviewed operation: mismatch at `{}`",
                    format_json_path(path)
                ))
            }
        }
    }
}

pub(crate) fn check_operation_round_trip<T>(
    reviewed: &Value,
    typed: &T,
    label: &str,
) -> Result<(), String>
where
    T: Serialize + DeserializeOwned,
{
    if !reviewed.is_object() {
        return Err(format!("{label} operation must be a JSON object"));
    }
    let round_trip = serde_json::to_value(typed)
        .map_err(|error| format!("{label} operation serialize: {error}"))?;
    let mut path = Vec::new();
    check_value_preserved::<T>(reviewed, &mut path, reviewed, &round_trip, label)
}

fn check_fields_top_level_keys(reviewed: &Value, label: &str) -> Result<(), String> {
    let map = reviewed
        .as_object()
        .ok_or_else(|| format!("{label} fields must be a JSON object"))?;
    for key in map.keys() {
        if !SIGNED_OPERATION_FIELDS_TOP_LEVEL_KEYS.contains(&key.as_str()) {
            return Err(format!(
                "{label} signing cannot preserve the reviewed fields: unrecognized field `{key}`"
            ));
        }
    }
    Ok(())
}

fn validate_quote_request_and_operation<Op>(
    backup: &WalletBackupFile,
    request: &RpcRequest,
    quote_response: &RpcResponse,
    response_kind: RpcResponseKind,
    request_kind: RpcRequestKind,
    label: &str,
) -> Result<(), String>
where
    Op: Serialize + DeserializeOwned + PartialEq,
{
    super::check_quoted_wallet_fee(quote_response)?;
    validate_response_kind(quote_response, response_kind)
        .map_err(|error| format!("{label} fee quote invalid: {error}"))?;
    validate_request(request, Some(&quote_response.id), Some(request_kind))
        .map_err(|error| format!("{label} quote request invalid: {error}"))?;

    let result = quote_response
        .result
        .as_ref()
        .and_then(Value::as_object)
        .ok_or_else(|| format!("{label} fee quote result must be an object"))?;
    let params = request
        .params
        .as_object()
        .ok_or_else(|| format!("{label} quote request params must be an object"))?;

    let expected_source = params
        .get("source")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{label} quote request source is missing"))?;
    let quoted_source = result
        .get("source")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{label} fee quote source is missing"))?;
    if expected_source != quoted_source {
        return Err(format!(
            "{label} quote source `{quoted_source}` does not match request `{expected_source}`"
        ));
    }
    let identity = wallet_identity_from_backup(backup).map_err(|error| error.to_string())?;
    if quoted_source != identity.address {
        return Err(format!(
            "{label} quote source `{quoted_source}` does not match wallet address `{}`",
            identity.address
        ));
    }
    let quoted_chain_id = result
        .get("chain_id")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{label} fee quote chain_id is missing"))?;
    if quoted_chain_id != backup.chain_id {
        return Err(format!(
            "{label} quote chain_id `{quoted_chain_id}` does not match wallet backup chain_id `{}`",
            backup.chain_id
        ));
    }
    if let Some(expected_sequence) = params.get("sequence").and_then(Value::as_u64) {
        let quoted_sequence = result
            .get("sequence")
            .and_then(Value::as_u64)
            .ok_or_else(|| format!("{label} fee quote sequence is missing"))?;
        if expected_sequence != quoted_sequence {
            return Err(format!(
                "{label} quote sequence `{quoted_sequence}` does not match request `{expected_sequence}`"
            ));
        }
    }

    let operation_json = params
        .get("operation_json")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{label} quote request operation_json is missing"))?;
    let requested_op_val = parse_json_value_no_duplicate_keys(operation_json).map_err(|error| {
        format!("{label} quote request operation_json is not valid JSON: {error}")
    })?;
    if !requested_op_val.is_object() {
        return Err(format!(
            "{label} quote request operation_json must be a JSON object"
        ));
    }
    let quoted_op_val = result
        .get("operation")
        .ok_or_else(|| format!("{label} fee quote operation is missing"))?;
    if !quoted_op_val.is_object() {
        return Err(format!("{label} fee quote operation must be a JSON object"));
    }

    let typed_requested: Op = serde_json::from_value(requested_op_val.clone())
        .map_err(|error| format!("{label} quote request operation parse failed: {error}"))?;
    check_operation_round_trip(&requested_op_val, &typed_requested, label)?;

    let typed_quoted: Op = serde_json::from_value(quoted_op_val.clone())
        .map_err(|error| format!("{label} fee quote operation parse failed: {error}"))?;
    check_operation_round_trip(quoted_op_val, &typed_quoted, label)?;

    if typed_requested != typed_quoted {
        return Err(format!(
            "{label} fee quote operation does not match the requested operation"
        ));
    }
    Ok(())
}

/// Signs an `asset_fee_quote` response only when it matches the caller's
/// `asset_fee_quote` request (`request_json`), preventing rogue RPC quote
/// substitution.
pub(crate) fn sign_asset_quote_for_browser(
    backup_json: &str,
    quote_json: &str,
    request_json: &str,
) -> Result<SignedAssetTransaction, String> {
    let backup: WalletBackupFile =
        serde_json::from_str(backup_json).map_err(|error| format!("backup parse: {error}"))?;
    let quote_value = parse_json_value_no_duplicate_keys(quote_json)
        .map_err(|error| format!("quote parse: {error}"))?;
    let quote_response: RpcResponse =
        serde_json::from_value(quote_value).map_err(|error| format!("quote parse: {error}"))?;
    let request_value = parse_json_value_no_duplicate_keys(request_json)
        .map_err(|error| format!("request parse: {error}"))?;
    let request: RpcRequest =
        serde_json::from_value(request_value).map_err(|error| format!("request parse: {error}"))?;
    validate_quote_request_and_operation::<AssetTransactionOperation>(
        &backup,
        &request,
        &quote_response,
        RpcResponseKind::AssetFeeQuote,
        RpcRequestKind::AssetFeeQuote,
        "asset",
    )?;
    wallet_sign_asset_transaction_from_quote(&backup, &quote_response)
        .map_err(|error| error.to_string())
}

/// Signs an asset transaction from explicit reviewed fields, refusing unknown
/// or duplicate JSON fields before signing.
pub(crate) fn sign_asset_fields_for_browser(
    backup: &WalletBackupFile,
    fields_json: &str,
) -> Result<SignedAssetTransaction, String> {
    let reviewed = parse_json_value_no_duplicate_keys(fields_json)
        .map_err(|error| format!("fields parse: {error}"))?;
    let fields: WalletSignAssetTransactionFields = serde_json::from_value(reviewed.clone())
        .map_err(|error| format!("fields parse: {error}"))?;
    super::check_wallet_fee(fields.fee)?;
    check_fields_top_level_keys(&reviewed, "asset")?;
    check_operation_round_trip(&reviewed["operation"], &fields.operation, "asset")?;
    wallet_sign_asset_transaction_from_fields(backup, fields).map_err(|error| error.to_string())
}

/// Signs an `escrow_fee_quote` response only when it matches the caller's
/// `escrow_fee_quote` request (`request_json`), preventing rogue RPC quote
/// substitution.
pub(crate) fn sign_escrow_quote_for_browser(
    backup_json: &str,
    quote_json: &str,
    request_json: &str,
) -> Result<SignedEscrowTransaction, String> {
    let backup: WalletBackupFile =
        serde_json::from_str(backup_json).map_err(|error| format!("backup parse: {error}"))?;
    let quote_value = parse_json_value_no_duplicate_keys(quote_json)
        .map_err(|error| format!("quote parse: {error}"))?;
    let quote_response: RpcResponse =
        serde_json::from_value(quote_value).map_err(|error| format!("quote parse: {error}"))?;
    let request_value = parse_json_value_no_duplicate_keys(request_json)
        .map_err(|error| format!("request parse: {error}"))?;
    let request: RpcRequest =
        serde_json::from_value(request_value).map_err(|error| format!("request parse: {error}"))?;
    validate_quote_request_and_operation::<EscrowTransactionOperation>(
        &backup,
        &request,
        &quote_response,
        RpcResponseKind::EscrowFeeQuote,
        RpcRequestKind::EscrowFeeQuote,
        "escrow",
    )?;
    wallet_sign_escrow_transaction_from_quote(&backup, &quote_response)
        .map_err(|error| error.to_string())
}

/// Signs an escrow transaction from explicit reviewed fields, refusing unknown
/// or duplicate JSON fields before signing.
pub(crate) fn sign_escrow_fields_for_browser(
    backup: &WalletBackupFile,
    fields_json: &str,
) -> Result<SignedEscrowTransaction, String> {
    let reviewed = parse_json_value_no_duplicate_keys(fields_json)
        .map_err(|error| format!("fields parse: {error}"))?;
    let fields: WalletSignEscrowTransactionFields = serde_json::from_value(reviewed.clone())
        .map_err(|error| format!("fields parse: {error}"))?;
    super::check_wallet_fee(fields.fee)?;
    check_fields_top_level_keys(&reviewed, "escrow")?;
    check_operation_round_trip(&reviewed["operation"], &fields.operation, "escrow")?;
    wallet_sign_escrow_transaction_from_fields(backup, fields).map_err(|error| error.to_string())
}
