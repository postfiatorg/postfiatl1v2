import React, { useState } from 'react';

export default function NavcoinForkChecks() {
  const [report, setReport] = useState(null);
  const [error, setError] = useState('');

  async function openReport(event) {
    const file = event.target.files[0];
    setReport(null);
    setError('');
    if (!file) return;
    try {
      if (file.size > 64_000) throw new Error();
      const value = JSON.parse(await file.text());
      if (value.schema !== 'navcoin-export-fork-checks-v1' || !Number.isSafeInteger(value.block)
        || value.block < 1 || !/^0x[0-9a-f]{64}$/.test(value.block_hash)
        || (value.scope !== undefined && typeof value.scope !== 'string')
        || !Array.isArray(value.checks) || !value.checks.length
        || !value.checks.every(row => typeof row?.label === 'string' && typeof row.passed === 'boolean')) {
        throw new Error();
      }
      setReport(value);
    } catch {
      setError('Select a JSON report produced by navcoin-verify-export.py.');
    }
  }

  return (
    <details className="pf-card navcoin-fork-checks">
      <summary>Local export checks</summary>
      <label>Open CLI report <input type="file" accept=".json,application/json" onChange={openReport} /></label>
      {error && <p role="alert">{error}</p>}
      {report && <>
        <h2>Ethereum fork · block {report.block.toLocaleString('en-US')}</h2>
        <code>{report.block_hash}</code>
        <p>{report.scope || 'EVM tests use an SP1 output fixture.'}</p>
        <ul>{report.checks.map(({ label, passed }, i) => <li key={i}>
          <strong className={passed ? 'check-pass' : 'check-fail'}>{passed ? 'PASS' : 'FAIL'}</strong> {label}
        </li>)}</ul>
      </>}
    </details>
  );
}
