'use strict';

const assert = require('node:assert/strict');
const crypto = require('node:crypto');
const { once } = require('node:events');
const fs = require('node:fs');
const net = require('node:net');
const { tmpdir } = require('node:os');
const { join } = require('node:path');
const fixture = require('./fastpay-transfer');
const { FastpayCertificateOutbox } = require('../fastpay-certificate-outbox');
const { create } = require('../rpc-routing');

module.exports = async function fleetTest(t, options = {}) {
  const payment = await fixture(true, options.size ?? 4, { recoveryFiling: true, ...options });
  const { roster, acks, cert } = payment;
  const file = join(fs.mkdtempSync(join(tmpdir(), 'fastpay-reveal-')), 'box');
  const servers = [], fleet = [], held = new Set();
  const state = { fleet, file, held, ...payment, height: 10, accepts: roster.validators.length,
    statuses: 0, fences: 0, decision: null, filings: [], submissions: [], applies: 0, compact: 15,
    redemption: null, recoveryStatus: 'open_or_unknown', policy: { max_validity_blocks: 10, max_recovery_blocks: 10 } };
  const stop = () => {
    state.router?.stopUpstreamRpc();
    state.box?.close();
  };
  state.open = () => {
    stop();
    state.box = new FastpayCertificateOutbox(file, { wal: options.wal ?? true, expireMarginBlocks: 16,
      fleetSize: fleet.length });
    state.router = create({
      crypto, fs, net, FASTPAY_CERTIFY_ENABLED: true, FASTPAY_CERTIFICATE_FINALITY_ENABLED: true,
      fastpayCertificateOutbox: state.box, RPC_FLEET: fleet, RPC_FLEET_CONFIGURED: true,
      ENABLE_UPSTREAM_KEEPALIVE: options.keepAlive,
      FINALITY_CONNECTIONS_PER_VALIDATOR: options.connections,
      TCP_TIMEOUT_MS: options.tcpTimeoutMs ?? 2500, FASTPAY_ROUTE_TIMEOUT_MS: 1000,
      FASTPAY_CERTIFICATE_RETRY_MS: options.retryMs ?? 60_000,
      FASTPAY_FLEET_STATUS_CACHE_MS: 10000, FINALITY_METHODS: new Set(),
      // Tests advance simulated blocks without waiting a second.
      FASTPAY_FRESH_HEIGHT_CACHE_MS: options.cacheMs ?? 0, FASTPAY_RECOVERY_ITEM_TIMEOUT_MS: options.itemMs ?? 120,
    });
  };
  t.after(() => {
    stop();
    for (const socket of held) socket.destroy();
    servers.forEach(s => s.close());
    fs.rmSync(join(file, '..'), { recursive: true, force: true });
  });
  for (const [index, { validator_id }] of roster.validators.entries()) {
    const server = net.createServer(socket => {
      // Restart can close the client with the slower validator's reply still in flight.
      socket.on('error', error => assert.equal(error.code, 'ECONNRESET'));
      let line = '';
      socket.on('data', chunk => {
        line += chunk;
        if (!line.includes('\n')) return;
        const { id, method, params } = JSON.parse(line);
        line = '';
        let result, error;
        if (state.silent === index) {
          held.add(socket);
          return;
        }
        if (method === 'status') {
          state.statuses++;
          result = { validator_id, block_height: index === 0 && !state.converged ? 999 : state.height, state_root: 'root',
            block_tip_hash: 'tip', fastpay_pruning_v1_activation_height: 2, fastpay_compact_recovery_activation_height: state.disagree && index === 1 ? 1 : state.compact,
            fastpay_redemption_v1_activation_height: state.redemption };
        } else if (method === 'fastpay_recovery_committee') {
          if (state.unknownEpoch) error = { code: 'fastpay_recovery_committee_unknown_epoch' };
          else {
            const active = state.activeRoster || roster;
            const committee = params.epoch === roster.committee_epoch ? roster : active;
            result = { schema: 'postfiat-fastpay-recovery-committee-v1', active: committee === active, committee, policy: state.policy };
          }
        } else if (method === 'owned_fence_status') {
          assert.deepEqual(Object.keys(params), ['lock_id']);
          state.fences++;
          result = state.answer ? state.answer(index) : payment.fence(index, state.height, state.decision, params);
          if (!result) error = { code: 'fastpay_fence_status_signer_unavailable' };
        } else if (method === 'owned_recovery_status') {
          result = { schema: 'postfiat-fastpay-recovery-status-v1', lock_id: params.lock_id, status: state.recoveryStatus };
        } else if (method === 'owned_apply_v3' || method === 'owned_unwrap_apply_v3') {
          state.applies++;
          if (state.advance) state.height = state.advance;
          if (state.height > 12 || index > state.accepts) error = { code: method + '_failed' };
          else result = (state.currentAcks || acks)[index];
        } else {
          assert.equal(method, 'mempool_submit_fastlane_primary_finality');
          assert.deepEqual(Object.keys(params), ['fastlane_primary_json']);
          const filing = JSON.parse(params.fastlane_primary_json);
          state.filings.push(filing.operation);
          state.submissions.push({ id, validator_id, json: params.fastlane_primary_json });
          if (state.dropFiling === index) return socket.destroy();
          if (state.hang === filing.operation.certificate?.certificate.order.recovery.lock_id && state.hang) {
            held.add(socket);
            return;
          }
          if (state.refuseFiling === index) error = { code: 'rpc_finality_submit_failed' };
          else if (state.refuse) error = { code: state.refuse };
          else {
            const tx_id = 'ab'.repeat(48);
            const code = state.code || 'fastpay_recovery_certificate_revealed';
            result = { tx_id, finality: { confirmed: true, receipt: { tx_id, accepted: true, code } } };
          }
        }
        const respond = () => {
          const reply = JSON.stringify({ id, ok: !error, result, error }) + '\n';
          if (options.keepAlive) socket.write(reply);
          else socket.end(reply);
        };
        if (method === 'owned_apply_v3' && index === state.holdApply) {
          held.add(socket);
          state.releaseApply = respond;
        } else if (method === 'mempool_submit_fastlane_primary_finality' && state.holdFilings) {
          held.add(socket);
          state.holdFilings.push(respond);
        } else if (method === 'owned_fence_status' && state.delayFence?.(index)) setTimeout(respond, 60);
        else if (method === 'status' && index === state.slowStatus) setTimeout(respond, 60);
        else respond();
      });
    });
    server.listen(0, '127.0.0.1');
    await once(server, 'listening');
    servers.push(server);
    fleet.push({ validatorId: validator_id, host: '127.0.0.1', port: server.address().port });
  }
  state.open();
  state.send = (value = cert, suffix = '') => state.router.broadcastFastpayMutation({
    version: 'postfiat-local-rpc-v1', id: 'cert', method: options.unwrap ? 'owned_unwrap_apply_v3' : 'owned_apply_v3',
    params: { cert_json: JSON.stringify(value) + suffix, ...(!options.unwrap && { return_on_durable_enqueue: true }) },
  });
  return state;
};
