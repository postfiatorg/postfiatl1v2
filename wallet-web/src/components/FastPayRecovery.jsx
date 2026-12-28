import React, { useCallback, useEffect, useRef, useState } from 'react';
import { fastPayStatusLabel, isVerifiedFastPayDecision } from '../lib/fastpay.js';
import {
  FASTPAY_RECOVERY_CHANGED, FASTPAY_RECOVERY_STORE_KEY, availableFastPayObjects,
  loadFastPayRecoveries, removeFastPayRecovery, saveFastPayRecovery,
} from '../lib/fastpay-recovery-store.js';
import { truncateMiddle } from '../lib/utils.js';

const HEIGHT_INTERVAL = 2000;
const MAX_PAUSE = 60000;

function Recovery({ record, result, check, disabled }) {
  const { lock_id, pending } = record;
  const stopped = pending.proxy_status || result?.proxy_status;
  const decided = isVerifiedFastPayDecision(result);
  const label = decided ? fastPayStatusLabel(result)
    : fastPayStatusLabel(pending.apply_acknowledgements?.length ? 'finalized' : stopped || result?.status);
  return (
    <div className="pf-card" role="status" style={{ marginTop: 14, display: 'grid', gap: 10 }}>
      <strong>FastPay recovery {label}</strong>
      <div>Lock {truncateMiddle(lock_id, 18)}</div>
      {result?.detail && <div>{result.detail}</div>}
      {!decided && <>
        {stopped && <div>The proxy stopped working on this certificate ({stopped}). Your coin may still be locked.</div>}
        <div>
          Do not resend. {pending.cancel_requested && 'Cancellation requested. Waiting for a verified decision.'}
          {result?.next_action_height && ` Check again at height ${result.next_action_height}.`}
        </div>
        <button className="pf-primary" onClick={() => check(record)} disabled={disabled}>
          {result?.busy ? 'Checking recovery…' : 'Check FastPay recovery'}
        </button>
        {(stopped || !pending.certificate) &&
          <button className="pf-ghost" onClick={() => check(record, { cancel: true })} disabled={disabled}>
            {pending.cancel_requested ? 'Retry cancellation' : 'Request cancellation'}
          </button>}
      </>}
    </div>
  );
}

export function useFastPayRecovery(publicKeyHex, txBuilder, onSettled) {
  const [records, setRecords] = useState([]);
  const [results, setResults] = useState({});
  const [notice, setNotice] = useState('');
  const checking = useRef(new Set());
  const lastHeight = useRef(new Map());

  useEffect(() => {
    lastHeight.current.clear();
    setResults({});
    setNotice('');
    function reload(event) {
      if (event?.key && event.key !== FASTPAY_RECOVERY_STORE_KEY) return;
      try {
        setRecords(loadFastPayRecoveries(window.localStorage, publicKeyHex));
      } catch (error) {
        setNotice(`FastPay recovery store is unreadable. ${error.message}`);
      }
    }
    reload();
    window.addEventListener('storage', reload);
    window.addEventListener(FASTPAY_RECOVERY_CHANGED, reload);
    return () => {
      window.removeEventListener('storage', reload);
      window.removeEventListener(FASTPAY_RECOVERY_CHANGED, reload);
    };
  }, [publicKeyHex]);

  const retain = useCallback((pending, storageWarning) => {
    const order = pending.certificate?.order || pending.signed_order.signed_order.order;
    const lock_id = order.recovery.lock_id;
    try {
      saveFastPayRecovery(window.localStorage, publicKeyHex, pending);
    } catch (error) {
      storageWarning ||= `FastPay recovery could not be saved. Keep this screen open. ${error.message}`;
      setRecords(previous => [...previous.filter(record => record.lock_id !== lock_id), { lock_id, pending }]);
    }
    if (storageWarning) setNotice(storageWarning);
  }, [publicKeyHex]);

  const check = useCallback(async ({ lock_id, pending }, options = {}) => {
    if (!txBuilder || checking.current.has(lock_id)) return;
    checking.current.add(lock_id);
    setResults(prev => ({ ...prev, [lock_id]: { ...prev[lock_id], busy: true } }));
    let next;
    try {
      next = await txBuilder.recoverFastPay(pending, options);
      if (isVerifiedFastPayDecision(next) && next.lock_id === lock_id) {
        lastHeight.current.set(lock_id, Infinity);
        try {
          removeFastPayRecovery(window.localStorage, lock_id);
          setNotice(`FastPay recovery ${fastPayStatusLabel(next)}`);
        } catch {
          setNotice('Could not clear the saved recovery record.');
        }
        onSettled();
      } else {
        const changes = {};
        if (next.status === 'finalized' && !pending.apply_acknowledgements && next.acknowledgements?.length) {
          changes.apply_acknowledgements = next.acknowledgements;
        }
        if (next.proxy_status && next.proxy_status !== pending.proxy_status) changes.proxy_status = next.proxy_status;
        if (next.cancel_requested && !pending.cancel_requested) changes.cancel_requested = true;
        if (Object.keys(changes).length) retain({ ...pending, ...changes });
      }
    } catch (error) {
      next = { status: 'pending', detail: error.message, retryError: true };
    } finally {
      checking.current.delete(lock_id);
    }
    setResults(prev => ({ ...prev, [lock_id]: next }));
    return next.retryError;
  }, [txBuilder, onSettled, retain]);

  // One height read for the screen. Never replay on an unchanged or lagging
  // tip. Back off only while there is time before the next filing window.
  useEffect(() => {
    if (!txBuilder || !records.length) return;
    let disposed = false;
    let pause = HEIGHT_INTERVAL;
    let timer;
    async function poll() {
      let tip;
      try {
        const response = await txBuilder.rpc.status();
        if (disposed) return;
        tip = response?.ok && response.result?.block_height;
        if (!Number.isSafeInteger(tip) || tip < 0) throw Error('Missing height');
        const due = records.filter(({ lock_id }) =>
          !checking.current.has(lock_id) && tip > (lastHeight.current.get(lock_id) ?? -1));
        const failures = await Promise.all(due.map(record => {
          lastHeight.current.set(record.lock_id, tip);
          return check(record, { tip });
        }));
        pause = failures.some(Boolean) ? Math.min(MAX_PAUSE, pause * 2) : HEIGHT_INTERVAL;
      } catch {
        tip = undefined;
        pause = Math.min(MAX_PAUSE, pause * 2);
      }
      // Leave one block of margin. An unknown tip could already be in the window.
      for (const { lock_id, pending } of records) {
        if (pause === HEIGHT_INTERVAL) break;
        const recovery = pending.certificate?.order?.recovery;
        if (!recovery || pending.proxy_status || pending.cancel_requested
          || (tip ?? lastHeight.current.get(lock_id)) >= recovery.recovery_closes_at_height) continue;
        const beforeExpiry = recovery.expires_at_height - 1;
        const blocks = tip != null && tip < beforeExpiry ? beforeExpiry - tip : 1;
        pause = Math.min(pause, blocks * HEIGHT_INTERVAL);
      }
      if (!disposed) timer = setTimeout(poll, pause);
    }
    timer = setTimeout(poll, pause);
    return () => { disposed = true; clearTimeout(timer); };
  }, [records, txBuilder, check]);

  const notices = <>
    {notice && <div className="pf-notice" role="status">{notice}</div>}
    {records.map(record => <Recovery key={record.lock_id} record={record} result={results[record.lock_id]}
      check={check} disabled={!txBuilder || results[record.lock_id]?.busy} />)}
  </>;
  return { retain, notices, setNotice, available: objects => availableFastPayObjects(objects, records) };
}
