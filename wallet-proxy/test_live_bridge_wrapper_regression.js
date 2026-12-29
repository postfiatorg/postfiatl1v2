require('./isolated-test-home');
const assert = require('assert');
const fs = require('fs');
const path = require('path');

const root = path.resolve(__dirname, '..');
const capture = fs.readFileSync(
    path.join(root, 'tools/eth-l1-mainnet-fast-lane-p0/src/main.rs'),
    'utf8',
);
const stage = fs.readFileSync(
    path.join(root, 'scripts/a666-wallet-eth-bridge-stage.py'),
    'utf8',
);
const relay = fs.readFileSync(
    path.join(root, 'scripts/a666-mainnet-pfusdc-relay.sh'),
    'utf8',
);
const bridge = fs.readFileSync(
    path.join(root, 'wallet-web/src/components/Bridge.jsx'),
    'utf8',
);

assert.match(capture, /let depositor = receipt_sender\(&receipt\)\?/);
assert.match(capture, /depositor: format!\("\{depositor:#x\}"\)/);
assert.doesNotMatch(
    capture,
    /depositor:\s*"0x1455bd7fbfbf92a171ef36025e13959e3b0ad8c0"/,
);

assert.match(relay, /sponsor_recipient_if_needed/);
assert.match(relay, /transfer-peer-certified-mempool-round|transport-peer-certified-mempool-round/);
assert.match(relay, /finalize\.ops\.json/);
assert.match(relay, /claim\.ops\.json/);
assert.doesNotMatch(
    relay,
    /submit_round "\$run\/finalize-claim\.ops\.json"/,
);
assert.match(relay, /submit_round "\$run\/finalize\.ops\.json" "\$finalize_height" 1/);
assert.match(relay, /submit_round "\$run\/claim\.ops\.json" "\$claim_height" 1/);
assert.match(relay, /chown postfiat:postfiat '\$remote_ops'/);
assert.match(relay, /runuser -u postfiat -- '\$node' pftl-submit-certified-asset-ops/);
assert.match(relay, /runuser -u postfiat -- '\$node' transport-peer-certified-mempool-round/);
assert.match(relay, /--local-apply-before-certified-send \\\n+        --resume/);

assert.match(stage, /skip_finalize=deposit\.get\("status"\) == "finalized"/);
// The B23 stage takes its capture and prove binaries from pinned release
// variables (path plus SHA-256) instead of a hardcoded depositor-fix build.
assert.match(stage, /A100_CAPTURE = os\.environ\["B23_INGRESS_CAPTURE_BIN"\]/);
assert.match(stage, /A100_CAPTURE: os\.environ\["B23_INGRESS_CAPTURE_SHA256"\]/);
assert.match(stage, /A100_PROVE: os\.environ\["B23_INGRESS_PROVE_SHA256"\]/);
assert.match(stage, /raise RuntimeError\("invalid B23 ingress release pins"\)/);
assert.match(bridge, /rpc\.accountAssets\(address\)/);
assert.match(bridge, /function pfusdcLabel/);
assert.match(bridge, /<strong>\{pfusdcLabel\(pfusdcBalance\)\}<\/strong>/);
assert.match(bridge, /await waitForBridgeReadiness\(active\)/);
assert.doesNotMatch(bridge, /\bloadBridgeReadiness\b/);

console.log('live Ethereum pfUSDC browser-path regression passed');
