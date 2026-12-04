# Check RPC upgrade compatibility offline

Before upgrading clients, compare two local JSON captures of the same public read probes. From the repository root with Python 3:

```sh
f=python/tests/fixtures/rpc_upgrade
scripts/rpc-upgrade-audit "$f/baseline.json" "$f/compatible.json"
scripts/rpc-upgrade-audit "$f/baseline.json" "$f/result-drift.json"
```

The second command exits 1 and reports `result_contract_changed` at `/methods/fee/fee-1/response/result/minimum_transfer_fee`. The CLI uses the checkout's method inventory, reads files only and prints one JSON line.

## Prepare comparable captures

Label each capture with its release and schema `postfiat.rpc-upgrade-capture.v1`. Under `methods`, key each method's probes by their string request IDs. Each probe contains the request's `params` object and the raw `response`. Use the same IDs, params, test identities and comparable node state across releases. Use only `read_only_public` methods from the checkout's inventory. Provide the complete availability list for your selected baseline methods in the candidate capture. Omitting a whole method declares it unavailable; an incomplete capture could produce a false removal. Omitting just one probe or changing its params makes the comparison inconclusive. Coverage extends only to the methods and responses you supply.

## Interpret the result

| Exit | Interpretation |
| --- | --- |
| 0 | All baseline probes remain compatible. Additional fields, changed metric values and reworded error messages are allowed. |
| 1 | Candidate has a removed method, malformed envelope, changed success/error outcome, incompatible result, or changed error contract. Inspect the code and JSON Pointer in stdout. |
| 2 | Check capture syntax, version, read-only method names, baseline validity, and probe pairing. Argument errors print usage on stderr. |

The envelope follows `RpcResponse`, `RpcError` and `RpcEvent` in `crates/rpc_sdk/src/protocol_requests.rs`. The audit requires the wire version and matching request ID, including the SDK's documented `remote-N` error exception, boolean success flag, and typed events. A success has a non-null result; an error has a string code and message. An inactive result or error can be null or omitted. For a repeated error the machine code must remain stable. The Python SDK's `_unwrap_response` and `node_placeholder_error` in `python/postfiat_rpc/client.py` document client handling.

The node's `rpc_fee_alias` in `crates/node/src/rpc_dispatch.rs` supplies the built-in validated fee schema, string identity fields and unsigned integer metrics. For every method, the baseline result also defines an observed shape. Existing object keys and their JSON types must remain usable. Array lengths may change; new elements must fit a type observed in the baseline array, with keys shared by all baseline objects required. Empty baseline arrays impose no element constraints. Integer, fractional number and boolean types are distinct. A top-level result schema tag must stay equal. A varying optional field present in a single captured object may trigger a finding; replay against comparable state before treating it as a release regression.

The versioned capture and diagnostic JSON Schemas live in `python/postfiat_ops/rpc_audit_schemas/`. Capture files are regular UTF-8 JSON files up to 8 MiB each. Duplicate keys and non-finite numbers are rejected. After validating the captures, the gate checks baseline then candidate envelopes, followed by paired probes in lexical method and request-ID order. The first finding identifies its source and RFC 6901 path.

## Reproduce the matrix

```sh
python3 -m pip install --require-hashes -r requirements-test.txt
PYTHONPATH=python python3 -m unittest discover -s python/tests -p test_rpc_upgrade_audit.py -v
```

The checked-in fixtures exercise additive compatibility, method removal, a fee field changing type, a mismatched envelope ID, and a changed error code. The CLI subprocess matrix forbids sockets, checks the guard, and executes each fixture twice. Dependency installation is a one-time environment setup. Auditing saved captures requires only Python's standard library and this checkout.
