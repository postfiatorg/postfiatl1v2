'use strict';

// Load before any proxy module, including when running a single file with node.
// Never inherit an operator's explicit outbox override either.
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
// Place subprocess homes under the test parent so even a deliberately
// SIGKILLed WAL writer leaves no directory behind after its parent exits.
const root = process.env.WALLET_PROXY_TEST_ROOT || os.tmpdir();
const home = fs.mkdtempSync(path.join(root, 'wallet-proxy-test-'));
process.env.WALLET_PROXY_TEST_ROOT = home;
process.env.HOME = home;
process.env.USERPROFILE = home;
delete process.env.FASTPAY_CERTIFICATE_OUTBOX_PATH;
process.once('exit', () => fs.rmSync(home, { recursive: true, force: true }));
