import React, { useEffect, useState } from 'react';
import { fastPayStatusLabel } from '../lib/fastpay.js';
import { loadFastPayRecoveries, removeFastPayRecovery, saveFastPayRecovery } from '../lib/fastpay-recovery-store.js';
import { truncateMiddle } from '../lib/utils.js';

function Recovery({ record, txBuilder, onSettled }) {
  const { lock_id, pending } = record;
  const [result, setResult] = useState({ status: 'pending' });
  const [busy, setBusy] = useState(false);
  const label = fastPayStatusLabel(result.status);

  async function check() {
    setBusy(true);
    let next;
    try {
      next = await txBuilder.recoverFastPay(pending);
    } catch (error) {
      next = { status: 'pending', detail: error.message };
    }
    if (fastPayStatusLabel(next.status) !== 'pending') {
      try {
        removeFastPayRecovery(window.localStorage, lock_id);
      } catch {
        next = { ...next, detail: 'Could not clear the saved recovery record.' };
      }
      onSettled();
    }
    setResult(next);
    setBusy(false);
  }

  useEffect(() => {
    // Only replay a complete certificate automatically. An order without
    // quorum can require a cancellation decision, which stays user-initiated.
    if (!txBuilder || !pending.certificate || busy || label !== 'pending') return;
    const timer = setTimeout(check, 2000);
    return () => clearTimeout(timer);
  }, [txBuilder, pending, busy, result]);

  return (
    <div className="pf-card" role="status" style={{ marginTop: 14, display: 'grid', gap: 10 }}>
      <strong>FastPay recovery {label}</strong>
      <div>Lock {truncateMiddle(lock_id, 18)}</div>
      {result.detail && <div>{result.detail}</div>}
      {label === 'pending' && <>
        <div>
          Do not resend. {pending.certificate && txBuilder && 'The wallet is checking this certificate automatically.'}
          {result.next_action_height && ` Check again at height ${result.next_action_height}.`}
        </div>
        <button className="pf-primary" onClick={check} disabled={!txBuilder || busy}>
          {busy ? 'Checking recovery…' : 'Continue FastPay recovery'}
        </button>
      </>}
    </div>
  );
}

export function useFastPayRecovery(publicKeyHex, txBuilder, onSettled) {
  const [records, setRecords] = useState([]);
  const [notice, setNotice] = useState('');
  useEffect(() => {
    try {
      setRecords(loadFastPayRecoveries(window.localStorage, publicKeyHex));
    } catch (error) {
      setNotice(`FastPay recovery store is unreadable. ${error.message}`);
    }
  }, [publicKeyHex]);

  function retain(pending) {
    const order = pending.certificate?.order || pending.signed_order.signed_order.order;
    const lock_id = order.recovery.lock_id;
    try {
      saveFastPayRecovery(window.localStorage, publicKeyHex, pending);
    } catch (error) {
      setNotice(`FastPay recovery could not be saved. Keep this screen open. ${error.message}`);
    }
    setRecords(previous => [...previous.filter(record => record.lock_id !== lock_id), { lock_id, pending }]);
  }

  const notices = <>
    {notice && <div className="pf-notice" role="status">{notice}</div>}
    {records.map(record => <Recovery key={record.lock_id} record={record} txBuilder={txBuilder} onSettled={onSettled} />)}
  </>;
  return { retain, notices, setNotice };
}
