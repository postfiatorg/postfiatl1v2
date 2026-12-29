import { readFileSync } from 'node:fs';
import { setTimeout as sleep } from 'node:timers/promises';
import { randomBytes } from 'node:crypto';
import * as wasm from '../../wallet-extension/wasm/postfiat_wallet_wasm.js';
import { appointmentId, transferId, depositId } from './ids.mjs';
import { check, Failure } from './rpc.mjs';
import verification from '../../wallet-proxy/fastpay-verification.js';
import { fastSteps } from './timing.mjs';

const WASM = new URL('../../wallet-extension/wasm/postfiat_wallet_wasm_bg.wasm', import.meta.url);
wasm.initSync({ module: readFileSync(WASM) });
const DEPOSIT_FEE = 1000;
const DEPOSIT_HEIGHTS = 100;
const CONSENT_BYTES = 4627;
const PFT = 'PFT';
const VOTE_RETRY_MS = 1500;
const TOO_EARLY_RESENDS = 3;
const hex = bytes => Buffer.from(bytes).toString('hex');
const bytes = value => Array.from(Buffer.from(value, 'hex'));

export function natural(n) {
  check(Number.isSafeInteger(n) && n >= 0, 'Invalid or unsafe amount, height or sequence');
  return n;
}

export function sameDomain(domain, other) {
  check(other?.chain_id === domain.chain_id && other.genesis_hash === domain.genesis_hash &&
    other.protocol_version === domain.protocol_version, 'Wrong network, genesis or protocol');
}

export function wallet(rootFile, everydayFile, domain) {
  const root = readFileSync(rootFile, 'utf8');
  const everyday = readFileSync(everydayFile, 'utf8');
  const r = JSON.parse(root);
  const e = JSON.parse(everyday);
  sameDomain(domain, { ...r, genesis_hash: r.genesis_hex });
  check(r.general_hash === 'SHA3-384', 'Expected SHA3-384 test wallets');
  const args = [domain.chain_id, domain.genesis_hash, domain.protocol_version];
  const keys = wasm.root_wallet_keygen(...args, hex(r.entropy), hex(e.seed));
  check(keys.address === r.address.toLowerCase() && keys.everyday_public_key_hex === e.public_hex,
    'Invalid wallet backup');
  return {
    address: keys.address, publicKey: e.public_hex,
    appoint: fee => wasm.root_wallet_appoint_everyday(...args, root, everyday, BigInt(fee)),
    transfer: (epoch, fields) => wasm.root_wallet_sign_transfer_fields(everyday, BigInt(epoch), JSON.stringify(fields)),
    sign: (epoch, kind, fields) => wasm.root_wallet_sign_everyday_tx(everyday, BigInt(epoch), kind, JSON.stringify(fields)),
  };
}

export async function account(call, w) {
  const a = await call('account', { address: w.address });
  const epoch = natural(a.root_authority?.epoch ?? 0);
  check(a.address === w.address && (epoch ? a.public_key_hex === w.publicKey : !a.public_key_hex),
    'Account or appointed key does not match the test wallet');
  const keyStart = natural(a.root_authority?.epochs?.at(-1)?.active_from_height ?? 0);
  return { epoch, keyStart, balance: natural(a.balance), sequence: natural(a.sequence) };
}

export async function inventory(call, w, domain) {
  const report = await call('owned_objects', {
    owner_public_key_hex: w.publicKey, asset: PFT, omit_owner_keys: true, limit: 16,
  });
  sameDomain(domain, report);
  const objects = report.objects;
  check(!report.truncated && !report.next_cursor && objects.every(o => o.asset === PFT &&
    (!o.owner_pubkey_hex || o.owner_pubkey_hex === w.publicKey)) &&
    objects.reduce((n, o) => n + natural(o.value), 0) === natural(report.total_value),
  'Expected a complete small FastPay inventory');
  return { objects, total: report.total_value };
}

export async function appointment({ call, wallets, domain, budget }, index, balance) {
  const w = wallets[index];
  // The quote prices the wire width. Consent is created locally only after the cap check.
  const operation = { operation: 'appoint_everyday_key', account: w.address, epoch: 0,
    everyday_public_key_base64: Buffer.from(w.publicKey, 'hex').toString('base64'),
    consent_signature_base64: Buffer.alloc(CONSENT_BYTES).toString('base64') };
  const q = await call('asset_fee_quote', { source: w.address, operation_json: JSON.stringify(operation) });
  sameDomain(domain, q);
  check(q.source === w.address && q.sequence === 1 && q.operation?.operation === operation.operation &&
    q.sender_meets_reserve_after_fee, 'Cannot appoint this everyday key');
  const fee = budget(q.minimum_fee, 0);
  const signed = w.appoint(fee);
  return { id: appointmentId(signed), fee, amount: 0, expected: { index, balance: balance - fee, epoch: 1 },
    method: 'mempool_submit_signed_asset_transaction_finality',
    params: { signed_asset_transaction_json: JSON.stringify(signed) } };
}

export async function normal({ call, wallets: [from, to], domain, budget, amount }, a, b) {
  const payment = { from: from.address, to: to.address, amount };
  const q = await call('transfer_fee_quote', payment);
  sameDomain(domain, q);
  check(q.from === payment.from && q.to === payment.to && q.amount === amount &&
    q.sequence === a.sequence + 1 && q.sender_meets_reserve_after_transfer, 'Invalid or unfunded transfer quote');
  const fee = budget(q.minimum_fee, amount);
  const signed = from.transfer(a.epoch || 1, { ...domain, ...payment, fee, sequence: q.sequence });
  return { id: transferId(signed, a.epoch || 1), fee, amount,
    expected: { index: 0, balance: a.balance - amount - fee, recipient: b.balance + amount },
    method: 'mempool_submit_signed_transfer_finality', params: { signed_transfer_json: JSON.stringify(signed) } };
}

export async function deposit({ call, wallets: [w], domain, budget, wrap }, a, owned) {
  // Neither r11 nor fee-schedule-v1 exposes a deposit quote. Use the wallet's
  // explicit deposit fee and read the chain fee policy and reserve first.
  const policy = await call('fee');
  sameDomain(domain, policy);
  const fee = budget(Math.max(DEPOSIT_FEE, natural(policy.minimum_transfer_fee)), wrap);
  const balance = a.balance - wrap - fee;
  check(balance >= natural(policy.account_reserve), 'Insufficient funds to enter FastPay');
  const status = await call('status');
  sameDomain(domain, status);
  const key = bytes(w.publicKey);
  const signed = w.sign(a.epoch || 1, 'owned-deposit', {
    domain: { ...domain, genesis_hash: bytes(domain.genesis_hash) },
    source_address: w.address, source_pubkey: key, sequence: a.sequence + 1, fee_pft: fee,
    destination_owner_pubkey: key, asset: PFT, amount_atoms: wrap,
    valid_through_height: natural(status.block_height) + DEPOSIT_HEIGHTS, nonce: [...randomBytes(32)],
  });
  return { id: depositId(signed, a.epoch || 1), fee, amount: wrap,
    expected: { index: 0, balance, owned: owned.total + wrap },
    method: 'mempool_submit_fastlane_primary_finality', params: { fastlane_primary_json: JSON.stringify(signed) } };
}

export async function committee(call, domain, validators) {
  const c = await call('owned_recovery_capabilities');
  const { active, committee: group } = await call('fastpay_recovery_committee');
  sameDomain(domain, c.domain);
  sameDomain(domain, group);
  const members = new Map(group.validators.map(v => [v.validator_id, v.public_key_hex]));
  const quorum = Math.floor(2 * validators / 3) + 1;
  check(active && members.size === validators && validators === c.validator_count &&
    c.quorum === quorum && group.quorum === quorum && group.registry_root === c.domain.registry_id &&
    group.committee_epoch === c.committee_epoch && c.current_height >= group.valid_from_height &&
    c.current_height <= group.new_orders_through_height, 'Inactive or inconsistent FastPay committee');
  return { c, members, quorum, first: natural(group.valid_from_height) };
}

// The wallet budgets 16 KiB each for order and owner signature, plus
// 128 bytes per input and 11,000 bytes for each full committee vote.
const ORDER_BYTES = 16384;
const OWNER_BYTES = 16384;
const INPUT_BYTES = 128;
const VOTE_BYTES = 11000;

export async function quoteFast(ctx, unwrap, inputs, quorum) {
  const operation = unwrap ? 'unwrap' : 'transfer';
  const weight = ORDER_BYTES + OWNER_BYTES + INPUT_BYTES * inputs + VOTE_BYTES * quorum;
  const q = await ctx.call('fastpay_fee_quote', {
    operation, owner_pubkey_hex: ctx.wallets[unwrap ? 1 : 0].publicKey,
    inputs_count: inputs, outputs_count: unwrap ? 1 : 2, memo_bytes: 0, estimated_weight_bytes: weight,
  });
  check(q.chain_id === ctx.domain.chain_id && q.operation === operation && q.inputs_count === inputs &&
    q.outputs_count === (unwrap ? 0 : 2) && q.weight_bytes === weight, 'Mismatched FastPay quote');
  const fee = natural(q.minimum_fee);
  check(fee <= ctx.maxFee, 'Fee exceeds --max-fee-atoms');
  return { fee, weight };
}

export async function fast(ctx, unwrap, a, owned, recipient, resume) {
  const { call, wallets, domain, validators, budget, amount: payment } = ctx;
  const index = unwrap ? 1 : 0;
  const w = wallets[index];
  const { c, members, quorum, first } = await committee(call, domain, validators);
  const operation = unwrap ? 'unwrap' : 'transfer';
  const inputs = [];
  let total = 0;
  let fee;
  let weight;
  for (const o of [...owned.objects].sort((a, b) => b.value - a.value)) {
    inputs.push({ id: o.id, version: natural(o.version) });
    total += o.value;
    if (unwrap && inputs.length < owned.objects.length) continue;
    ({ fee, weight } = await quoteFast(ctx, unwrap, inputs.length, quorum));
    if (total > fee + (unwrap ? 0 : payment)) break;
  }
  check(total > fee + (unwrap ? 0 : payment), 'Insufficient FastPay objects');
  const amount = unwrap ? total - fee : payment;
  budget(fee, amount);
  // One block back, so validators a block behind do not refuse the order as too
  // early. The committee and the appointed key must both be active at the start.
  const start = natural(resume?.valid_from_height ?? Math.max(c.current_height - 1, first, a.keyStart));
  const expires = start + natural(c.policy.max_validity_blocks);
  check(c.current_height <= expires, 'FastPay vote window expired');
  const order = {
    domain: c.domain,
    recovery: { schema: 'postfiat-fastpay-order-recovery-v1', owner_key_epoch: a.epoch,
      committee_epoch: c.committee_epoch, lock_id: '00'.repeat(48), valid_from_height: start,
      expires_at_height: expires, recovery_closes_at_height: expires + natural(c.policy.max_recovery_blocks) },
    inputs, fee, nonce: resume?.nonce ?? Date.now() * 1000,
    ...(unwrap ? { to_address: w.address, amount, asset: PFT } : { outputs: [
      { owner_pubkey_hex: wallets[1].publicKey, value: amount, asset: PFT },
      { owner_pubkey_hex: w.publicKey, value: total - amount - fee, asset: PFT },
    ] }),
  };
  const id = wasm['wallet_fastpay_' + operation + '_lock_id'](JSON.stringify(order));
  check(!resume || id === resume.id, 'FastPay order changed during recovery');
  order.recovery.lock_id = id;
  const signed = w.sign(a.epoch, 'fastpay-' + operation, order);
  return { id, amount, fee, quorum, members, operation, weight, signed,
    expected: { index, owned: owned.total - amount - fee,
      ...(unwrap ? { balance: a.balance + amount } : { recipientOwned: recipient.total + amount }) } };
}

export async function collectVotes(call, method, order_json, members, quorum, verify) {
  let first, deciding;
  async function voteFor(validator_id) {
    const params = { validator_id, order_json };
    async function request() {
      const timing = {};
      first ??= timing;
      const vote = await call(method, params, timing);
      return { vote, timing };
    }
    let rerouted = false;
    let resends = 0;
    for (;;) {
      try {
        return await request();
      } catch (e) {
        // A route failure occurs before dispatch and a too-early refusal before
        // the validator locks the inputs. Retry only that vote, with identical
        // signed bytes. Never retry a certificate application.
        if (e.code === 'proxy_fastpay_vote_route_unavailable' && !rerouted) rerouted = true;
        else if (e.tooEarly && resends < TOO_EARLY_RESENDS) resends++;
        else throw e;
        await sleep(VOTE_RETRY_MS);
        if (votes.length >= quorum) return {};
      }
    }
  }
  // Only validator votes for this one payment are concurrent.
  const votes = [];
  await new Promise((resolve, reject) => {
    let remaining = members.size;
    let failure;
    for (const validator_id of members.keys()) {
      voteFor(validator_id).then(({ vote, timing }) => {
        if (votes.length < quorum && vote?.validator_id === validator_id && vote.signature_hex && (!verify || verify(vote))) {
          votes.push({ validator_id, signature_hex: vote.signature_hex });
          if (votes.length === quorum) deciding = timing;
        }
        if (votes.length === quorum) resolve();
      }).catch(e => { failure ??= e; }).finally(() => {
        if (votes.length + --remaining < quorum) reject(failure ?? new Failure('No vote quorum'));
      });
    }
  });
  return { votes, first, deciding };
}

export async function certify(call, plan, save, measureCert = false) {
  const { operation, signed, members, quorum, id } = plan;
  const prefix = operation === 'unwrap' ? 'owned_unwrap_' : 'owned_';
  const order_json = JSON.stringify(signed);
  const transfer = operation === 'transfer';
  const verify = transfer ? await verification.voteVerifier(signed.order, members) : null;
  const started = performance.now();
  const { votes, first, deciding } = await collectVotes(call, prefix + 'sign_v3', order_json, members, quorum, verify);
  const elapsed = () => Math.round((performance.now() - (first.start_ms ?? started)) * 10) / 10;
  const cert_json = JSON.stringify({ ...signed, votes });
  check(Buffer.byteLength(cert_json) <= plan.weight, 'Certificate exceeds quoted size');
  const digest = wasm['wallet_fastpay_' + operation + '_certificate_digest'](cert_json);
  save(digest);
  const apply = {}, durable = {}, clocks_ms = {};
  let certificateId;
  if (measureCert && transfer) {
    const stored = await call('owned_apply_v3', { cert_json, return_on_durable_enqueue: true }, durable);
    check(stored?.schema === 'postfiat-fastpay-durable-certificate-v1' && stored.durable === true
      && stored.certificate_digest === digest && stored.lock_id === id && stored.certificate_quorum === quorum
      && stored.committee_epoch === signed.order.recovery.committee_epoch && /^[0-9a-f]{64}$/.test(stored.certificate_id),
    'Missing durable FastPay certificate');
    certificateId = stored.certificate_id;
    clocks_ms.CERT = elapsed();
  }
  let result;
  // Only rejoin a certificate already durably acknowledged by the proxy.
  for (let attempt = 0; ; attempt++) {
    try {
      result = await call(prefix + 'apply_v3', { cert_json }, apply);
      break;
    } catch (e) {
      if (!certificateId || e.code !== 'proxy_fastpay_broadcast_unavailable' || attempt >= 2) throw e;
      await sleep(2000);
    }
  }
  check(!certificateId || result.certificate_id === certificateId, 'Wrong FastPay operation');
  const seen = new Set();
  const domain = signed.order.domain;
  let terminal, order;
  for (const ack of result.apply_acknowledgements ?? []) {
    const key = members.get(ack.validator_id);
    if (!key || seen.has(ack.validator_id) || ack.lock_id !== id || ack.certificate_digest !== digest ||
        ack.committee_epoch !== signed.order.recovery.committee_epoch ||
        ack.domain?.registry_id !== domain.registry_id ||
        (terminal && (terminal !== ack.terminal_state_digest || order !== ack.order_digest))) continue;
    try {
      sameDomain(domain, ack.domain);
      if (!wasm.wallet_verify_fastpay_apply_ack(JSON.stringify(ack), key)) continue;
    } catch {
      continue;
    }
    terminal = ack.terminal_state_digest;
    order = ack.order_digest;
    seen.add(ack.validator_id);
  }
  check(result.certificate_final && seen.size >= quorum, 'Missing signed FastPay acknowledgements');
  if (transfer) clocks_ms.APPLY = elapsed();
  const substeps_ms = fastSteps(first, deciding, apply);
  if (substeps_ms) {
    for (const row of [deciding, apply, durable]) {
      for (const name of ['proxy_vote_ms', 'proxy_verify_ms', 'proxy_enqueue_ms', 'proxy_durable_quorum_ms', 'proxy_ack_ms']) {
        if (Number.isFinite(row[name])) substeps_ms[name] = row[name];
      }
    }
  }
  return { accepted: true, ...(transfer && { clocks_ms }), acknowledgements: seen.size, certificate_id: result.certificate_id,
    terminal_digest: terminal, substeps_ms };
}
