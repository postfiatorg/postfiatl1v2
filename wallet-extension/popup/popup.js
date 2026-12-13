import { assertNetwork, walletApi, hasAcceptedReceipt, snapshotQuote, submittedId } from '../lib/reviewed-signing.js';
import { RpcClient } from '../lib/rpc-client.js';
import { MIN_PASSPHRASE_LENGTH, keystore, sanitizeVault } from '../lib/keystore.js';
import { assertTransferQuoteMatchesIntent } from '../lib/tx-builder.js';
import { displayAddress, parseAddress } from '../lib/address.js';
import {
  formatPftAtoms,
  parsePftToAtoms,
  stringifyRpcJson,
} from '../lib/units.js';
import * as wasmMod from '../wasm/postfiat_wallet_wasm.js';

let rpc = null;
let wasmReady = false;
let currentBackup = null;
let walletAddress = null;
const CURRENT_CHAIN_ID = 'postfiat-wan-devnet-2';
const CURRENT_GENESIS_HASH = 'ce22ca8c932da0998b484483a09647138a30e0bf44408dd49a8d6d452787ad25521aff3ed334da07e150a7233a3e90a9';
let signingDomain = null;
let genesisHash = null;
let signReviewed = null;
const configuredNetwork = () => ({ chain_id: signingDomain, genesis_hash: genesisHash, protocol_version: 1 });
let reviewed = null;
let reviewVersion = 0;
let pendingImport = null;
const LEGACY_CHAIN_ID = 'postfiat-wan-devnet';

// Pending seed is kept in module scope (not window global) so it doesn't
// persist after popup close. Cleared on lock and after wallet creation.
let pendingSeed = null;
let pendingBackupJson = null;

function clearSensitiveMemory() {
  currentBackup = null;
  signReviewed = null;
  pendingImport = null;
  invalidateReview();
  pendingSeed = null;
  pendingBackupJson = null;
  // Clear the seed display from DOM
  const seedText = document.getElementById('seedText');
  if (seedText) seedText.textContent = '';
}

// Init WASM synchronously from ArrayBuffer
async function initWasm() {
  if (wasmReady) return;
  const url = chrome.runtime.getURL('wasm/postfiat_wallet_wasm_bg.wasm');
  const resp = await fetch(url);
  const buf = await resp.arrayBuffer();
  wasmMod.initSync({ module: buf });
  wasmReady = true;
}

async function init() {
  // Show a view IMMEDIATELY so the user never sees a blank popup.
  // Check wallet state first — this doesn't need WASM or RPC.
  const wallet = await keystore.loadWallet();
  if (!wallet) {
    showView('noWallet');
  } else {
    showView('locked');
  }

  // Now load WASM in the background — non-blocking
  try {
    await initWasm();
  } catch (e) {
    document.getElementById('chainStatus').textContent = 'wasm err';
    document.getElementById('chainStatus').classList.add('offline');
    return;
  }

  // Load settings and create RPC client
  const settings = await keystore.loadSettings();
  try {
    rpc = new RpcClient(settings.rpcEndpoint);
  } catch (e) {
    document.getElementById('chainStatus').textContent = 'bad rpc';
    document.getElementById('chainStatus').classList.add('offline');
    return;
  }

  // Check chain status (non-fatal if it fails)
  try {
    const status = await rpc.status();
    if (status.ok) {
      document.getElementById('chainStatus').textContent = 'H:' + status.result.block_height;
    } else {
      document.getElementById('chainStatus').textContent = 'offline';
      document.getElementById('chainStatus').classList.add('offline');
    }
  } catch (e) {
    document.getElementById('chainStatus').textContent = 'offline';
    document.getElementById('chainStatus').classList.add('offline');
  }

  // Check background unlock state
  chrome.runtime.sendMessage({ type: 'getState' }, (state) => {
    if (chrome.runtime.lastError) {
      return;
    }
    // Either way, popup shows locked view — user must re-unlock to get backup back
  });
}

function showView(name) {
  ['noWalletView', 'lockedView', 'walletView'].forEach(id => {
    document.getElementById(id).classList.add('hidden');
  });
  document.getElementById('cancelImportBtn').classList[pendingImport ? 'remove' : 'add']('hidden');
  document.getElementById(name + 'View').classList.remove('hidden');
}

function showWalletView(domain, pin) {
  invalidateReview();
  signingDomain = domain;
  genesisHash = domain === CURRENT_CHAIN_ID ? CURRENT_GENESIS_HASH : (/^[0-9a-f]{96}$/.test(pin) ? pin : null);
  signReviewed = walletApi(wasmMod, configuredNetwork()).signReviewed;
  const pinView = document.getElementById('pinGenesisView');
  if (genesisHash) pinView.classList.add('hidden');
  else pinView.classList.remove('hidden');
  document.getElementById('walletNetwork').textContent = domain === CURRENT_CHAIN_ID
    ? domain
    : domain + ' (this address signs on its original network only)';
  document.getElementById('walletNetwork').textContent += ' · Genesis: ' + (genesisHash || 'pin required to sign') + ' · Protocol: 1';
  showView('wallet');
  // Show the checksummed form; the canonical lowercase form is what is
  // stored, copied and signed.
  document.getElementById('walletAddress').textContent = displayAddress(walletAddress);
  loadBalance();
}

document.getElementById('pinGenesisBtn').addEventListener('click', async () => {
  const pin = document.getElementById('pinGenesis').value.trim();
  if (!currentBackup || genesisHash || signingDomain === CURRENT_CHAIN_ID) return;
  if (!/^[0-9a-f]{96}$/.test(pin)) {
    document.getElementById('pinGenesisError').textContent = 'Enter the 96 lowercase hex digits from your network configuration.';
    return;
  }
  if (!confirm('Pin genesis ' + pin + ' for ' + signingDomain + '?')) return;
  const wallet = await keystore.loadWallet();
  if (!wallet || wallet.metadata.address !== walletAddress || !currentBackup) return;
  await keystore.saveWallet(wallet.blob, { ...wallet.metadata, chainId: signingDomain, genesisHash: pin });
  showWalletView(signingDomain, pin);
});

async function loadBalance() {
  try {
    const resp = await rpc.account(walletAddress);
    if (resp.ok && resp.result?.balance != null) {
      const bal = resp.result.balance;
      document.getElementById('walletBalance').textContent = formatPftAtoms(bal);
    } else {
      document.getElementById('walletBalance').textContent = 'Unavailable';
    }
  } catch (e) {
    document.getElementById('walletBalance').textContent = '?';
  }
}

// Each derivation owns a 64 MiB matrix. Prevent repeated clicks from starting
// concurrent workers or racing two writes to the single wallet slot.
function onVaultAction(id, action) {
  const button = document.getElementById(id);
  const controls = ['createBtn', 'importBtn', 'unlockBtn'].map(name => document.getElementById(name));
  button.addEventListener('click', async () => {
    if (button.disabled) return;
    for (const control of controls) control.disabled = true;
    try {
      await action();
    } catch (error) {
      alert(error.message || 'Wallet operation failed');
    } finally {
      for (const control of controls) control.disabled = false;
    }
  });
}

// --- Create wallet ---
onVaultAction('createBtn', async () => {
  // Prevent creating if a wallet already exists
  const existing = await keystore.loadWallet();
  if (existing) {
    alert('A wallet already exists. Remove it first in Settings if you want to create a new one.');
    return;
  }
  const pass = document.getElementById('createPassphrase').value;
  if (!pass || pass.length < MIN_PASSPHRASE_LENGTH) {
    alert(`Passphrase must be at least ${MIN_PASSPHRASE_LENGTH} characters`);
    return;
  }
  await initWasm();
  const savedCheck = document.getElementById('seedSavedCheck');
  if (!savedCheck.checked || !pendingSeed) {
    savedCheck.checked = false;
    // Show seed first, require checkbox
    const seed = wasmMod.random_master_seed();
    const result = wasmMod.wallet_keygen(CURRENT_CHAIN_ID, seed, 0);
    document.getElementById('seedText').textContent = seed;
    document.getElementById('newWalletAddress').textContent = displayAddress(result.address);
    document.getElementById('seedDisplay').classList.remove('hidden');
    // Keep in module scope only — NOT window global
    pendingSeed = seed;
    pendingBackupJson = result.backup_json;
    alert('Please save your seed, check the box, then click Create again.');
    return;
  }
  const seed = pendingSeed;
  const backupJson = pendingBackupJson;
  const address = wasmMod.wallet_address_from_seed(CURRENT_CHAIN_ID, seed, 0);

  const metadata = { address, accountIndex: 0, chainId: CURRENT_CHAIN_ID };
  const blob = await keystore.encrypt(seed, pass, metadata);
  await keystore.saveWallet(blob, metadata);

  currentBackup = backupJson;
  walletAddress = address;
  // Notify background of unlock — send only the address, NOT the seed or backup
  // (seed/backup stay in popup module scope; background only needs to track lock state)
  chrome.runtime.sendMessage({ type: 'unlock', address: walletAddress });

  // Clear sensitive data immediately
  pendingSeed = null;
  pendingBackupJson = null;
  document.getElementById('seedText').textContent = '';
  document.getElementById('seedDisplay').classList.add('hidden');
  document.getElementById('seedSavedCheck').checked = false;
  document.getElementById('createPassphrase').value = '';
  showWalletView(CURRENT_CHAIN_ID);
});

// --- Import wallet ---
onVaultAction('importBtn', async () => {
  // Prevent importing if a wallet already exists
  const existing = await keystore.loadWallet();
  if (existing) {
    alert('A wallet already exists. Remove it first in Settings if you want to import a different one.');
    return;
  }
  const seed = document.getElementById('importSeed').value.trim();
  const pass = document.getElementById('createPassphrase').value;
  if (!seed || seed.length !== 64 || !/^[0-9a-f]{64}$/.test(seed)) {
    alert('Seed must be 64 hex characters');
    return;
  }
  if (!pass || pass.length < MIN_PASSPHRASE_LENGTH) {
    alert(`Passphrase must be at least ${MIN_PASSPHRASE_LENGTH} characters`);
    return;
  }
  await initWasm();
  const result = wasmMod.wallet_keygen(CURRENT_CHAIN_ID, seed, 0);

  const metadata = { address: result.address, accountIndex: 0, chainId: CURRENT_CHAIN_ID };
  const blob = await keystore.encrypt(seed, pass, metadata);
  await keystore.saveWallet(blob, metadata);

  currentBackup = result.backup_json;
  walletAddress = result.address;
  // Only send address to background — not seed or backup
  chrome.runtime.sendMessage({ type: 'unlock', address: walletAddress });

  // Clear sensitive fields
  document.getElementById('importSeed').value = '';
  document.getElementById('createPassphrase').value = '';
  alert('Wallet imported!\nAddress: ' + displayAddress(result.address));
  showWalletView(CURRENT_CHAIN_ID);
});

// Earlier popups could save RPC's new chain ID after deriving on the old
// default. An address match proves which domain that vault actually used.
function validDomain(domain) {
  return typeof domain === 'string' && domain.length > 0 && domain.trim() === domain
    && !/\p{Cc}/u.test(domain) && new TextEncoder().encode(domain).length <= 256;
}

function accountIndex(metadata) {
  const index = Object.hasOwn(metadata || {}, 'accountIndex') ? metadata.accountIndex : 0;
  if (!Number.isSafeInteger(index) || index < 0 || index > 0xffffffff) {
    throw new Error('Invalid stored account index');
  }
  return index;
}

function deriveStoredWallet(seed, metadata) {
  const index = accountIndex(metadata);
  const domains = new Set([metadata?.chainId, LEGACY_CHAIN_ID, CURRENT_CHAIN_ID]);
  for (const domain of domains) {
    if (!validDomain(domain)) continue;
    const result = wasmMod.wallet_keygen(domain, seed, index);
    if (result.address === metadata?.address) return { domain, result };
  }
  throw new Error('Address mismatch — check your backup');
}

// --- Unlock ---
onVaultAction('unlockBtn', async () => {
  const pass = document.getElementById('unlockPass').value;
  if (!pass) {
    document.getElementById('unlockError').textContent = 'Enter your passphrase';
    return;
  }
  const candidate = pendingImport;
  const wallet = candidate || await keystore.loadWallet();
  if (!wallet) {
    document.getElementById('unlockError').textContent = 'No wallet found';
    return;
  }
  try {
    const seed = await keystore.decrypt(wallet.blob, pass, wallet.metadata);
    await initWasm();
    const { domain, result } = deriveStoredWallet(seed, wallet.metadata);
    if (candidate !== pendingImport) return;
    if (candidate || wallet.blob.version !== 2) {
      const metadata = { ...wallet.metadata, chainId: domain };
      if (wallet.metadata.chainId !== domain) delete metadata.genesisHash;
      const blob = await keystore.upgrade(wallet.blob, seed, pass, metadata);
      if (!candidate && (await keystore.loadWallet())?.blob.ciphertext !== wallet.blob.ciphertext) {
        throw new Error('Wallet changed during upgrade');
      }
      if (candidate !== pendingImport) return;
      await keystore.saveWallet(blob, metadata);
      pendingImport = null;
    }
    currentBackup = result.backup_json;
    walletAddress = result.address;
    // Only send address — not seed or backup
    chrome.runtime.sendMessage({ type: 'unlock', address: walletAddress });
    // Clear passphrase from input
    document.getElementById('unlockPass').value = '';
    document.getElementById('unlockError').textContent = '';
    showWalletView(domain, wallet.metadata.chainId === domain && wallet.metadata.genesisHash);
  } catch (e) {
    document.getElementById('unlockError').textContent = e.name === 'OperationError'
      ? 'Wrong passphrase or damaged backup' : (e.message || String(e));
  }
});

document.getElementById('cancelImportBtn').addEventListener('click', async () => {
  pendingImport = null;
  document.getElementById('unlockPass').value = '';
  document.getElementById('unlockError').textContent = '';
  showView(await keystore.loadWallet() ? 'locked' : 'noWallet');
});

// --- Lock ---
document.getElementById('lockBtn').addEventListener('click', () => {
  chrome.runtime.sendMessage({ type: 'lock' });
  clearSensitiveMemory();
  showView('locked');
});

// --- Copy address ---
document.getElementById('walletAddress').addEventListener('click', () => {
  navigator.clipboard.writeText(walletAddress);
  showToast('Address copied');
});

function showToast(msg) {
  const t = document.createElement('div');
  t.className = 'copy-toast';
  t.textContent = msg;
  document.body.appendChild(t);
  setTimeout(() => t.remove(), 2000);
}

// --- Send flow ---
function invalidateReview() {
  reviewVersion++;
  reviewed = null;
  document.getElementById('quoteView').classList.add('hidden');
}

for (const id of ['sendTo', 'sendAmount']) document.getElementById(id).addEventListener('input', invalidateReview);

document.getElementById('sendBtn').addEventListener('click', () => {
  invalidateReview();
  document.getElementById('sendView').classList.remove('hidden');
  document.getElementById('historyView').classList.add('hidden');
  document.getElementById('settingsView').classList.add('hidden');
  document.getElementById('quoteView').classList.add('hidden');
  document.getElementById('sendError').textContent = '';
  document.getElementById('sendSuccess').textContent = '';
});

// Accepts the lowercase or the checksummed form and returns the canonical
// lowercase address that is quoted and signed, or null after showing why.
function readRecipient(err) {
  let to;
  try {
    to = parseAddress(document.getElementById('sendTo').value.trim());
  } catch (e) {
    err.textContent = 'Invalid recipient address: ' + e.message;
    return null;
  }
  if (!to.startsWith('pf') || to.length !== 42 || !/^pf[0-9a-f]{40}$/.test(to)) {
    err.textContent = 'Invalid recipient address (must be pf + 40 hex chars)';
    return null;
  }
  return to;
}

document.getElementById('quoteBtn').addEventListener('click', async () => {
  invalidateReview();
  const version = reviewVersion;
  const amount = parsePftToAtoms(document.getElementById('sendAmount').value);
  const err = document.getElementById('sendError');
  err.textContent = '';

  const to = readRecipient(err);
  if (!to) return;
  if (amount <= 0n) {
    err.textContent = 'Enter a positive PFT amount with up to six decimal places. Use a period for decimals and no grouping separators.';
    return;
  }

  try {
    const quote = await rpc.transferFeeQuote(walletAddress, to, amount);
    if (!quote.ok) {
      err.textContent = quote.error?.message || 'Quote failed';
      return;
    }
    if (version !== reviewVersion || !currentBackup) return;
    const q = quote.result;
    assertTransferQuoteMatchesIntent(q, walletAddress, to, amount);
    assertNetwork(q, configuredNetwork());
    if (q.sender_meets_reserve_after_transfer !== true) throw new Error('Sender reserve is insufficient or unknown');
    document.getElementById('quoteTo').textContent = to;
    document.getElementById('quoteAmount').textContent = formatPftAtoms(amount) + ' PFT';
    const feeAtoms = BigInt(q.minimum_fee ?? 0);
    document.getElementById('quoteFee').textContent = formatPftAtoms(feeAtoms) + ' PFT';
    document.getElementById('quoteTotal').textContent = formatPftAtoms(amount + feeAtoms) + ' PFT';
    document.getElementById('quoteSeq').textContent = q.sequence;
    document.getElementById('quoteAfter').textContent = (q.sender_balance_after_amount_and_fee !== null && q.sender_balance_after_amount_and_fee !== undefined) ? formatPftAtoms(q.sender_balance_after_amount_and_fee) + ' PFT' : '-';
    reviewed = { quote: snapshotQuote(q), to, amount };
    document.getElementById('quoteView').classList.remove('hidden');
  } catch (e) {
    err.textContent = e.message || String(e);
  }
});

document.getElementById('confirmSendBtn').addEventListener('click', async () => {
  const amount = parsePftToAtoms(document.getElementById('sendAmount').value);
  const err = document.getElementById('sendError');
  const success = document.getElementById('sendSuccess');
  err.textContent = '';
  success.textContent = '';
  const to = readRecipient(err);

  // Validate inputs before attempting send
  if (!to) return;
  if (amount <= 0n) {
    err.textContent = 'Enter a positive PFT amount with up to six decimal places. Use a period for decimals and no grouping separators.';
    return;
  }
  if (!currentBackup) {
    err.textContent = 'Wallet not unlocked. Please unlock first.';
    return;
  }

  success.textContent = 'Signing...';

  try {
    if (!reviewed || reviewed.amount !== amount || reviewed.to !== to) {
      throw new Error('Review the current amount and recipient before signing');
    }
    const { quote } = reviewed;
    invalidateReview();
    const signed = signReviewed(currentBackup, 'transfer', quote, { from: walletAddress, to, amount });
    const signedJson = stringifyRpcJson(signed);

    // Submit
    success.textContent = 'Submitting...';
    const submit = await rpc.submitSignedTransfer(signedJson);
    if (!submit.ok) {
      err.textContent = submit.error?.message || 'Submit failed';
      success.textContent = '';
      return;
    }

    const txId = submittedId(wasmMod, 'transfer', signedJson, submit.result);
    success.textContent = 'Submitted! tx_id: ' + txId.slice(0, 16) + '... Polling...';

    // Poll for receipt
    let receipt = null;
    for (let i = 0; i < 15; i++) {
      await new Promise(r => setTimeout(r, 2000));
      const rResp = await rpc.receipts(txId);
      if (rResp.ok && rResp.result && rResp.result.length > 0) {
        receipt = rResp.result.find(row => row?.tx_id === txId);
        if (receipt) break;
      }
    }

    if (hasAcceptedReceipt('transfer', receipt, txId)) {
      success.textContent = 'Confirmed! tx_id: ' + txId.slice(0, 16) + '...';
    } else if (receipt?.accepted === false) {
      err.textContent = 'Rejected: ' + (receipt.code || '') + ' - ' + (receipt.message || '');
      success.textContent = '';
    } else {
      success.textContent = 'Pending (no receipt yet). tx_id: ' + txId;
    }

    loadBalance();
    document.getElementById('quoteView').classList.add('hidden');
  } catch (e) {
    err.textContent = e.message || String(e);
    success.textContent = '';
  }
});

// --- History ---
// HTML-escape function to prevent XSS from RPC response data
function escapeHtml(s) {
  if (s == null) return '';
  return String(s)
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#039;');
}

document.getElementById('historyBtn').addEventListener('click', async () => {
  document.getElementById('historyView').classList.remove('hidden');
  document.getElementById('sendView').classList.add('hidden');
  document.getElementById('settingsView').classList.add('hidden');
  document.getElementById('quoteView').classList.add('hidden');
  document.getElementById('txList').textContent = 'Loading...';

  try {
    const resp = await rpc.accountTx(walletAddress, { limit: 20 });
    if (!resp.ok || !resp.result || !resp.result.rows) {
      document.getElementById('txList').textContent = 'History unavailable';
      return;
    }
    const rows = resp.result.rows;
    if (rows.length === 0) {
      document.getElementById('txList').textContent = 'No transactions yet';
      return;
    }
    document.getElementById('txList').innerHTML = rows.map(function(r) {
      var isIn = r.recipient === walletAddress;
      var counterparty = displayAddress(isIn ? (r.sender || '?') : (r.recipient || '?'));
      var amt = formatPftAtoms(r.amount ?? 0);
      return '<div class="tx-item"><span class="from">H:' + escapeHtml(r.block_height || '?') + ' ' + escapeHtml(counterparty.slice(0, 12)) + '...</span><span class="amt ' + (isIn ? 'in' : 'out') + '">' + (isIn ? '+' : '-') + escapeHtml(amt) + ' PFT</span></div>';
    }).join('');
  } catch (e) {
    document.getElementById('txList').textContent = 'Error: ' + (e.message || String(e));
  }
});

// --- Settings ---
document.getElementById('settingsBtn').addEventListener('click', async () => {
  document.getElementById('settingsView').classList.remove('hidden');
  document.getElementById('sendView').classList.add('hidden');
  document.getElementById('historyView').classList.add('hidden');
  const settings = await keystore.loadSettings();
  const select = document.getElementById('rpcEndpointSelect');
  const customInput = document.getElementById('rpcEndpointCustom');
  const current = settings.rpcEndpoint || 'ws://127.0.0.1:8080';
  // Check if current matches a preset
  const presetOption = Array.from(select.options).find(o => o.value === current);
  if (presetOption) {
    select.value = current;
    customInput.style.display = 'none';
  } else {
    select.value = 'custom';
    customInput.value = current;
    customInput.style.display = 'block';
  }
  document.getElementById('autoLockSelect').value = settings.autoLockMinutes || 15;
  document.getElementById('settingsError').textContent = '';
  document.getElementById('settingsSuccess').textContent = '';
});

// Show/hide custom endpoint input based on dropdown selection
document.getElementById('rpcEndpointSelect').addEventListener('change', () => {
  const select = document.getElementById('rpcEndpointSelect');
  const customInput = document.getElementById('rpcEndpointCustom');
  if (select.value === 'custom') {
    customInput.style.display = 'block';
  } else {
    customInput.style.display = 'none';
  }
});

document.getElementById('saveSettingsBtn').addEventListener('click', async () => {
  const select = document.getElementById('rpcEndpointSelect');
  let endpoint;
  if (select.value === 'custom') {
    endpoint = document.getElementById('rpcEndpointCustom').value.trim();
  } else {
    endpoint = select.value;
  }
  const autoLock = parseInt(document.getElementById('autoLockSelect').value);
  if (!endpoint || (!endpoint.startsWith('ws://') && !endpoint.startsWith('wss://'))) {
    document.getElementById('settingsError').textContent = 'Endpoint must start with ws:// or wss://';
    return;
  }
  invalidateReview();
  await keystore.saveSettings({ rpcEndpoint: endpoint, autoLockMinutes: autoLock });
  rpc = new RpcClient(endpoint);
  document.getElementById('settingsError').textContent = '';
  document.getElementById('settingsSuccess').textContent = 'Settings saved!';
  // Re-check chain status with new endpoint
  try {
    const status = await rpc.status();
    if (status.ok) {
      document.getElementById('chainStatus').textContent = 'H:' + status.result.block_height;
      document.getElementById('chainStatus').classList.remove('offline');
    } else {
      document.getElementById('chainStatus').textContent = 'offline';
      document.getElementById('chainStatus').classList.add('offline');
    }
  } catch (e) {
    document.getElementById('chainStatus').textContent = 'offline';
    document.getElementById('chainStatus').classList.add('offline');
  }
  setTimeout(() => { document.getElementById('settingsSuccess').textContent = ''; }, 2000);
});

// --- Export Backup ---
document.getElementById('exportBackupBtn').addEventListener('click', async () => {
  const wallet = await keystore.loadWallet();
  if (!wallet) return;
  const blob = new Blob([JSON.stringify(wallet, null, 2)], { type: 'application/json' });
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = 'postfiat-wallet-backup-' + (wallet.metadata?.address || 'unknown') + '.json';
  a.click();
  URL.revokeObjectURL(url);
});

// --- Import Backup ---
for (const id of ['importBackupBtn', 'restoreBackupBtn', 'restoreLockedBtn']) {
  document.getElementById(id).addEventListener('click', () => {
    document.getElementById('importBackupFile').click();
  });
}

document.getElementById('importBackupFile').addEventListener('change', async (e) => {
  const file = e.target.files[0];
  if (!file) return;
  const error = document.getElementById('backupError');
  error.textContent = '';
  try {
    const text = await file.text();
    const data = JSON.parse(text);
    // Validate structure — reject if missing required fields
    if (!data.blob || typeof data.blob !== 'object' ||
        !data.blob.salt || !data.blob.iv || !data.blob.ciphertext ||
        !data.metadata || typeof data.metadata !== 'object' ||
        !data.metadata.address || typeof data.metadata.address !== 'string') {
      error.textContent = 'Invalid backup file format';
      return;
    }
    // Validate address format
    if (!/^pf[0-9a-f]{40}$/.test(data.metadata.address)) {
      error.textContent = 'Invalid address in backup';
      return;
    }
    const cleanBlob = sanitizeVault(data.blob);
    const index = accountIndex(data.metadata);
    if (Object.hasOwn(data.metadata, 'chainId') && !validDomain(data.metadata.chainId)) {
      throw new Error('Invalid backup chain ID');
    }
    // Warn if a wallet already exists
    const existing = await keystore.loadWallet();
    if (existing && !confirm('A wallet already exists. Importing will replace it. Continue?')) {
      return;
    }
    // Only store known fields — don't blindly persist unknown keys
    const cleanMeta = {
      address: data.metadata.address,
      accountIndex: index,
      ...(typeof data.metadata.chainId === 'string' ? { chainId: data.metadata.chainId } : {})
    };

    document.getElementById('unlockError').textContent = '';
    document.getElementById('settingsError').textContent = '';
    walletAddress = null;
    clearSensitiveMemory();
    pendingImport = { blob: cleanBlob, metadata: cleanMeta };
    document.getElementById('unlockError').textContent = 'Unlock the imported backup to finish restoring it.';
    chrome.runtime.sendMessage({ type: 'lock' });
    showView('locked');
  } catch (err) {
    error.textContent = 'Import failed: ' + err.message;
  } finally {
    e.target.value = '';
  }
});

// --- Remove Wallet ---
document.getElementById('removeWalletBtn').addEventListener('click', async () => {
  if (!confirm('Are you sure? This will permanently delete your wallet from this browser. Make sure you have your seed saved!')) {
    return;
  }
  await keystore.removeWallet();
  chrome.runtime.sendMessage({ type: 'lock' });
  clearSensitiveMemory();
  walletAddress = null;
  document.getElementById('settingsSuccess').textContent = 'Wallet removed';
  // Clear settings view state
  document.getElementById('settingsView').classList.add('hidden');
  setTimeout(() => showView('noWallet'), 1000);
});

init();
