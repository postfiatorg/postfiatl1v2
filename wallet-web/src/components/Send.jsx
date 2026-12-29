import { confirmWalletQuote, snapshotQuote } from '../lib/quote-review.js';
import React, { useState, useCallback, useEffect, useMemo, useRef } from 'react';
import { assertWalletNetwork, atomsToPft, isValidAddress, formatBalance, formatAssetBalance, parseIssuedAssetAmount, pftToAtoms, shortenAssetId } from '../lib/utils.js';
import { displayAssetSymbol } from '../lib/navcoin-markets.js';
import { assertTransferQuoteMatchesIntent, buildTrustSetOperation, encodePaymentMemoFields, hasMemoFields, PAYMENT_MEMO_LIMITS } from '../lib/tx-builder.js';
import {
  FASTPAY_OWNED_OBJECT_LOOKUP_LIMIT,
  fetchOwnedObjectsSnapshot,
  humanRpcErrorMessage,
  parseAccountResult,
  pollOwnedObjectsTotal,
  rpcErrorMessage,
  stringifyRpcJson,
} from '../lib/rpc-client.js';
import { fastPayStatusLabel, resolveFastpayRecipientPublicKey } from '../lib/fastpay.js';
import { useFastPayRecovery } from './FastPayRecovery.jsx';
import { createFastpayInventory } from '../lib/fastpay-inventory.js';

export default function Send({ markets = [], rpc, txBuilder, backupJson, address, publicKeyHex, initialSource = 'account', onToast, chainCapabilities, liveSnapshot = null, walletFeedStatus = null, visible = true }) {
  const fastpayEnabled = false;
  const [lane, setLane] = useState(initialSource === 'asset' ? 'asset' : initialSource);
  const [amt, setAmt] = useState('');
  const [to, setTo] = useState('');
  const [memoType, setMemoType] = useState('');
  const [memoFormat, setMemoFormat] = useState('');
  const [memoData, setMemoData] = useState('');
  const [assets, setAssets] = useState([]);
  const [selectedAsset, setSelectedAsset] = useState('');
  const [accountBalance, setAccountBalance] = useState(null);
  const [accountStatus, setAccountStatus] = useState('loading');
  const [accountError, setAccountError] = useState('');
  const [ownKeyPublished, setOwnKeyPublished] = useState(null); // null=unknown, true/false after account fetch
  const [inventoryObjects, setInventoryObjects] = useState(null);
  const [fastpayStatus, setFastpayStatus] = useState('loading');
  const [fastpayError, setFastpayError] = useState('');
  const [fastpayRefreshing, setFastpayRefreshing] = useState(false);
  const [addAssetId, setAddAssetId] = useState('');
  const [addAssetLimit, setAddAssetLimit] = useState('');
  const [addAssetBusy, setAddAssetBusy] = useState(false);
  const [quote, setQuote] = useState(null);
  const [error, setError] = useState('');
  const [offerNormal, setOfferNormal] = useState(false);
  const [success, setSuccess] = useState('');
  const [busy, setBusy] = useState(false);
  const [signing, setSigning] = useState(false);
  const lastSignTime = useRef(0);
  const quoteVersion = useRef(0);
  const invalidateQuote = () => {
    quoteVersion.current++;
    setQuote(null);
  };

  useEffect(() => {
    setLane(initialSource === 'asset' ? 'asset' : initialSource);
    setQuote(null);
    setError('');
  }, [initialSource]);

  useEffect(() => {
    if (!fastpayEnabled && lane === 'fastpay') setLane('account');
  }, [fastpayEnabled, lane]);

  const fetchAccountBalance = useCallback(async () => {
    if (!rpc || !address) {
      setAccountBalance(null);
      setAccountStatus('missing_wallet');
      setAccountError('');
      return;
    }
    setAccountStatus('loading');
    setAccountError('');
    try {
      const resp = await rpc.account(address);
      const account = parseAccountResult(resp);
      setAccountBalance(account.balance);
      setOwnKeyPublished(!!account.public_key_hex);
      setAccountStatus('ok');
    } catch (e) {
      setAccountStatus('error');
      setAccountError(`Account balance unavailable: ${humanRpcErrorMessage(e)}`);
    }
  }, [rpc, address]);

  useEffect(() => {
    if (visible) fetchAccountBalance();
  }, [visible, fetchAccountBalance]);

  const publishFastpay = useCallback(({ status, snapshot, error }) => {
    if (status === 'ok') {
      setInventoryObjects(snapshot.objects ?? []);
    }
    setFastpayStatus(status);
    setFastpayError(error);
  }, []);

  // Only confirmed all-pages reads reach fastpayObjects; see fastpay-inventory.js.
  const fastpayInventory = useMemo(() => createFastpayInventory({
    read: () => fetchOwnedObjectsSnapshot(rpc, publicKeyHex, { asset: 'PFT', limit: FASTPAY_OWNED_OBJECT_LOOKUP_LIMIT }),
    publish: publishFastpay,
  }), [rpc, publicKeyHex, publishFastpay]);
  // A replaced coordinator's outstanding read must not publish over its successor.
  useEffect(() => {
    fastpayInventory.attach();
    return () => fastpayInventory.dispose();
  }, [fastpayInventory]);

  const fetchFastpayBalance = useCallback(async ({ showLoading = true, retry = false } = {}) => {
    if ((!fastpayEnabled && !chainCapabilities?.owned_lane_enabled) || !publicKeyHex) {
      setInventoryObjects(null);
      setFastpayStatus('missing_public_key');
      setFastpayError('');
      return { totalValue: 0, objects: [] };
    }

    if (showLoading) setFastpayStatus('loading');
    return retry ? fastpayInventory.retry() : fastpayInventory.refresh();
  }, [publicKeyHex, fastpayInventory, fastpayEnabled, chainCapabilities?.owned_lane_enabled]);

  useEffect(() => {
    if (visible) fetchFastpayBalance().catch(() => {});
  }, [visible, fetchFastpayBalance]);

  const refreshAfterRecovery = useCallback(() => {
    void Promise.allSettled([fetchAccountBalance(), fetchFastpayBalance()]);
  }, [fetchAccountBalance, fetchFastpayBalance]);
  const recovery = useFastPayRecovery(publicKeyHex, chainCapabilities?.read_only ? null : txBuilder, refreshAfterRecovery);
  const fastpayObjects = recovery.available(inventoryObjects);
  const fastpayBalance = fastpayObjects.reduce((sum, coin) => sum + BigInt(coin.value ?? coin.amount ?? 0), 0n);

  useEffect(() => {
    if (!visible || !liveSnapshot) return;
    if (liveSnapshot.address && address && liveSnapshot.address.toLowerCase() !== address.toLowerCase()) return;
    if (
      liveSnapshot.owner_public_key_hex
      && publicKeyHex
      && liveSnapshot.owner_public_key_hex.toLowerCase() !== publicKeyHex.toLowerCase()
    ) return;

    if (liveSnapshot.account) {
      try {
        const account = parseAccountResult({ ok: true, result: liveSnapshot.account });
        setAccountBalance(account.balance);
        setOwnKeyPublished(!!account.public_key_hex);
        setAccountStatus('ok');
        setAccountError('');
      } catch (e) {
        setAccountStatus('error');
        setAccountError(`Account balance unavailable: ${humanRpcErrorMessage(e)}`);
      }
    } else if (liveSnapshot.account_error && accountBalance === null) {
      setAccountStatus('error');
      setAccountError(`Account balance unavailable: ${humanRpcErrorMessage(liveSnapshot.account_error)}`);
    }

    if (liveSnapshot.owned) {
      fastpayInventory.applyFeed(liveSnapshot.owned);
    } else if (liveSnapshot.owned_error && inventoryObjects === null) {
      setFastpayStatus('error');
      setFastpayError(`FastPay balance unavailable: ${humanRpcErrorMessage(liveSnapshot.owned_error)}`);
    }
  }, [visible, liveSnapshot, address, publicKeyHex, accountBalance, inventoryObjects, fastpayInventory]);

  useEffect(() => {
    const fetchAssets = async () => {
      if (!rpc || !address) return;
      try {
        const resp = await rpc.accountAssets(address);
        if (resp.ok && resp.result) {
          const items = Array.isArray(resp.result) ? resp.result : (resp.result.assets || []);
          setAssets(items);
        }
      } catch (e) { setAssets([]); }
    };
    if (visible) fetchAssets();
  }, [visible, rpc, address]);

  const getAssetCode = (assetOrId) => {
    const asset = typeof assetOrId === 'object' ? assetOrId : assets.find(row => (row.asset_id || row.id) === assetOrId);
    const assetId = asset ? (asset.asset_id || asset.id) : assetOrId;
    const chainCode = String(asset?.code || '');
    const fallback = chainCode.toUpperCase() === 'PFUSDC' ? 'pfUSDC' : chainCode || shortenAssetId(assetId);
    const code = displayAssetSymbol(markets, assetId, fallback);
    return String(code).toUpperCase() === 'PFUSDC' ? 'pfUSDC' : code;
  };

  const currentMemos = () => ({
    memo_type: memoType,
    memo_format: memoFormat,
    memo_data: memoData,
  });

  const setLaneSafe = (next) => {
    setOfferNormal(false);
    setLane(next);
    invalidateQuote();
    setError('');
    setSuccess('');
  };

  const handleWrap = async () => {
    setError('');
    setSuccess('');
    if (!rpc || !txBuilder || !backupJson || !address || !publicKeyHex) { setError('Wallet not connected'); return; }
    const depositAtoms = pftToAtoms(amt);
    if (!depositAtoms || depositAtoms <= 0n) { setError('Enter an amount to deposit'); return; }
    if (accountStatus !== 'ok' || accountBalance === null) { setError('Account balance is unavailable. Refresh before depositing.'); return; }
    if (depositAtoms + 1n > BigInt(accountBalance)) {
      setError(`Insufficient Account balance. Available: ${formatBalance(accountBalance)} PFT`);
      return;
    }
    setBusy(true);
    setFastpayRefreshing(true);
    try {
      const reviewedQuote = confirmWalletQuote(await txBuilder.quoteDeposit(address, publicKeyHex, amt));
      const result = await txBuilder.depositToFastPay(
        backupJson,
        address,
        publicKeyHex,
        amt,
        reviewedQuote,
      );
      setSuccess(`Deposited ${formatBalance(depositAtoms)} PFT to FastPay through consensus. Receipt: ${result.receipt.code}.`);
      setOwnKeyPublished(true);
      onToast('FastPay deposit accepted');
      setAmt('');
      await Promise.allSettled([
        fetchFastpayBalance({ showLoading: false }),
        fetchAccountBalance(),
      ]);
    } catch (e) {
      setError('FastPay deposit error: ' + e.message);
    } finally {
      setFastpayRefreshing(false);
      setBusy(false);
    }
  };

  function retainFastPay(error) {
    invalidateQuote();
    setAmt('');
    recovery.retain(error.recovery, error.storageWarning);
  }

  function showFastPayStatus(operation, result) {
    const label = fastPayStatusLabel(result);
    const message = `FastPay ${operation} ${label}`;
    if (result.storageWarning) recovery.retain(result.recovery, result.storageWarning);
    else recovery.setNotice(result.cert?.order?.recovery ? '' : message);
    if (label === 'final') setSuccess(message);
    onToast(message);
  }

  function offerNormalPayment(error) {
    invalidateQuote();
    setError(error.message);
    setOfferNormal(true);
  }

  const handleUnwrap = async () => {
    setError('');
    setSuccess('');
    if (!rpc || !txBuilder || !backupJson || !address || !publicKeyHex) { setError('Wallet not connected'); return; }
    const unwrapAmt = pftToAtoms(amt);
    if (!unwrapAmt || unwrapAmt <= 0n) { setError('Enter an amount to unwrap'); return; }
    if (fastpayStatus !== 'ok') { setError('FastPay balance is unavailable. Refresh before unwrapping.'); return; }
    if (!fastpayObjects || fastpayObjects.length === 0) { setError('No owned objects to unwrap'); return; }
    if (unwrapAmt > BigInt(fastpayBalance ?? 0)) {
      setError(`Insufficient FastPay balance. Available: ${formatBalance(fastpayBalance ?? 0)} PFT`);
      return;
    }
    setBusy(true);
    setFastpayRefreshing(true);
    try {
      const validatorsResp = await rpc.validators();
      if (!validatorsResp.ok || !validatorsResp.result) {
        setError('Could not fetch FastPay validators');
        return;
      }
      const validators = Array.isArray(validatorsResp.result)
        ? validatorsResp.result
        : (validatorsResp.result.validators || []);
      const reviewedQuote = confirmWalletQuote(await txBuilder.quoteOwned('unwrap', address, amt, 0));
      const result = await txBuilder.unwrapOwnedTransfer(
        backupJson,
        publicKeyHex,
        fastpayObjects,
        address,
        amt,
        0,
        validators,
        reviewedQuote,
      );
      showFastPayStatus('unwrap', result);
      setAmt('');
      await Promise.allSettled([
        fetchFastpayBalance({ showLoading: false }),
        fetchAccountBalance(),
      ]);
    } catch (e) {
      if (e?.code === 'fastpay_recovery_pending' && e.recovery) retainFastPay(e);
      else if (e?.code === 'fastpay_not_sent') offerNormalPayment(e);
      else setError('Unwrap error: ' + e.message);
    } finally {
      setFastpayRefreshing(false);
      setBusy(false);
    }
  };

  const handleQuote = async () => {
    setOfferNormal(false);
    const version = ++quoteVersion.current;
    setError('');
    setSuccess('');
    setQuote(null);

    if (lane === 'fastpay') {
      if (fastpayStatus !== 'ok' || !fastpayObjects || fastpayObjects.length === 0) {
        setError('No owned objects available for FastPay transfer. Wrap account balance to owned objects first.');
        return;
      }
      // FastPay uses owned objects directly — no fee quote needed
      // Show a review card with the owned object to be consumed
      const parsed = pftToAtoms(amt);
      if (!parsed || parsed <= 0n) { setError('Enter a positive PFT amount with at most six decimal places. Use a period for decimals and no grouping separators.'); return; }
      const fee = 1n; // 1 atom fee for FastPay
      const input = fastpayObjects.find(o => BigInt(o?.value ?? 0) >= parsed + fee);
      if (!input) {
        setError(`Insufficient owned object balance. Largest object: ${formatBalance(fastpayObjects[0]?.value || 0)} PFT`);
        return;
      }
      setBusy(true);
      try {
        const recipientPubkeyHex = await resolveFastpayRecipientPublicKey({
          rpc,
          recipient: to,
          ownAddress: address,
          ownPublicKeyHex: publicKeyHex,
        });
        const fields = await txBuilder.quoteOwned('owned_transfer', recipientPubkeyHex, amt, atomsToPft(fee), publicKeyHex);
        if (version !== quoteVersion.current) return;
        setQuote({
          fields: snapshotQuote(fields),
          _isFastpay: true,
          _input: input,
          _fee: fee,
          _amount: parsed,
          _recipient: to,
          _recipientPubkeyHex: recipientPubkeyHex,
        });
      } catch (e) {
        setError(e.message);
      } finally {
        setBusy(false);
      }
      return;
    }

    if (!isValidAddress(to)) { setError('Invalid recipient address'); return; }
    let memoFields;
    let memoInput;
    if (lane === 'account') {
      memoInput = currentMemos();
      if (hasMemoFields(memoInput)) {
        try {
          memoFields = encodePaymentMemoFields(memoInput);
        } catch (e) {
          setError(e.message);
          return;
        }
      }
    }

    setBusy(true);
    try {
      if (lane === 'asset') {
        const asset = assets.find(row => (row.asset_id || row.id) === selectedAsset);
        if (!asset) throw new Error('Select an asset');
        const amount = parseIssuedAssetAmount(amt, asset.precision);
        const operation = {
          operation: 'issued_payment', from: address, to, issuer: asset.issuer, asset_id: selectedAsset, amount,
        };
        const operationJson = stringifyRpcJson(operation);
        const quoteResp = await rpc.assetFeeQuote(address, operationJson);
        if (!quoteResp.ok) { setError('Quote failed: ' + (quoteResp.error?.message || 'unknown')); return; }
        if (version !== quoteVersion.current) return;
        assertWalletNetwork(quoteResp.result);
        setQuote({ fields: snapshotQuote(quoteResp.result), _isAsset: true, _operation: operation, _precision: asset.precision });
      } else {
        const parsed = pftToAtoms(amt);
        if (parsed <= 0n) throw new Error('Enter a positive PFT amount with at most six decimal places. Use a period for decimals and no grouping separators.');
        const resp = await rpc.transferFeeQuote(address, to, parsed, memoFields);
        if (!resp.ok) { setError('Quote failed: ' + (resp.error?.message || 'unknown')); return; }
        if (version !== quoteVersion.current) return;
        assertWalletNetwork(resp.result);
        assertTransferQuoteMatchesIntent(resp.result, address, to, parsed);
        setQuote({
          fields: snapshotQuote(resp.result),
          _memos: memoFields || null,
          _memoInput: memoInput || { memo_type: '', memo_format: '', memo_data: '' },
        });
      }
    } catch (e) {
      setError('Quote error: ' + e.message);
    } finally {
      setBusy(false);
    }
  };

  const handleConfirm = async () => {
    setError('');
    setSuccess('');
    if (!quote) { setError('Get a quote first'); return; }
    if (!backupJson) { setError('Wallet not unlocked'); return; }

    const now = Date.now();
    if (now - lastSignTime.current < 3000) { setError('Please wait 3 seconds between sign attempts'); return; }
    lastSignTime.current = now;

    setSigning(true);
    try {
      let result;
      if (quote._isFastpay) {
        // FastPay owned-transfer flow
        // Get validators list
        const validatorsResp = await rpc.validators();
        if (!validatorsResp.ok || !validatorsResp.result) {
          throw new Error('Failed to fetch validator list');
        }
        const validators = Array.isArray(validatorsResp.result) ? validatorsResp.result : (validatorsResp.result.validators || []);

        result = await txBuilder.sendOwnedTransfer(
          backupJson,
          publicKeyHex,
          [quote._input],
          quote._recipientPubkeyHex,
          atomsToPft(quote._amount),
          atomsToPft(quote._fee),
          validators,
          quote.fields,
        );

        showFastPayStatus('transfer', result);
      } else if (quote._isAsset) {
        result = await txBuilder.sendAssetTransfer(backupJson, address, { operation: quote._operation, reviewedQuote: quote.fields });

        if (await txBuilder.hasAcceptedReceipt('asset', result)) {
          setSuccess(`Transaction accepted. TX ID: ${result.txId}`);
          onToast('Transfer successful');
        } else if (result.receipt?.accepted === false) {
          setError(`Transaction rejected: ${result.receipt.code || ''} ${result.receipt.message || ''}`);
        } else {
          setError(`Transaction was submitted but no final receipt was returned. TX ID: ${result.txId}. Do not treat it as final.`);
        }
      } else {
        result = await txBuilder.sendTransfer(
          backupJson,
          address,
          quote.fields.to,
          quote.fields.amount,
          quote._memoInput,
          quote.fields,
        );

        if (await txBuilder.hasAcceptedReceipt(result.paymentV2 ? 'payment_v2' : 'transfer', result)) {
          setSuccess(`Transaction accepted. TX ID: ${result.txId}`);
          onToast('Transfer successful');
        } else if (result.receipt?.accepted === false) {
          setError(`Transaction rejected: ${result.receipt.code || ''} ${result.receipt.message || ''}`);
        } else {
          setError(`Transaction was submitted but no final receipt was returned. TX ID: ${result.txId}. Do not treat it as final.`);
        }
      }
      setQuote(null);
      setTo('');
      setAmt('');
      setMemoType('');
      setMemoFormat('');
      setMemoData('');
      setSelectedAsset('');
      // Refresh balances
      fetchAccountBalance();
      fetchFastpayBalance().catch(() => {});
    } catch (e) {
      if (e?.code === 'fastpay_recovery_pending' && e.recovery && publicKeyHex) {
        retainFastPay(e);
      } else if (e?.code === 'fastpay_not_sent') {
        offerNormalPayment(e);
      } else {
        setError('Send failed: ' + e.message);
      }
    } finally {
      setSigning(false);
    }
  };

  const addAssetIdNorm = addAssetId.trim();
  const addAssetIdValid = /^[0-9a-f]{96}$/.test(addAssetIdNorm);
  const addAssetLimitNum = Number(addAssetLimit.trim());
  const addAssetLimitValid = /^\d+$/.test(addAssetLimit.trim()) && Number.isSafeInteger(addAssetLimitNum) && addAssetLimitNum > 0;

  const handleAddAsset = async () => {
    setError('');
    setSuccess('');
    if (!rpc || !txBuilder || !backupJson || !address) { setError('Wallet not unlocked'); return; }
    if (!addAssetIdValid) { setError('Asset ID must be exactly 96 lowercase hex characters'); return; }
    if (!addAssetLimitValid) { setError('Trust limit must be a positive whole number'); return; }
    setAddAssetBusy(true);
    try {
      const infoResp = await rpc.assetInfo(addAssetIdNorm);
      const asset = infoResp?.ok && infoResp.result?.found === true ? infoResp.result.asset : null;
      if (!asset || asset.asset_id !== addAssetIdNorm) { setError('Asset not found, or the node returned info for a different asset ID'); return; }
      const issuer = typeof asset.issuer === 'string' ? asset.issuer.trim() : '';
      if (!issuer) { setError('Asset issuer is unavailable for the provided ID'); return; }
      const operation = buildTrustSetOperation({ account: address, issuer, assetId: addAssetIdNorm, limit: addAssetLimitNum });
      const reviewedQuote = confirmWalletQuote(await txBuilder.quoteAsset(address, operation));
      const result = await txBuilder.sendAssetTransfer(backupJson, address, { operation, reviewedQuote });
      if (await txBuilder.hasAcceptedReceipt('asset', result)) {
        setSuccess(`Trustline accepted. TX ID: ${result.txId}`);
        onToast('Trustline created');
        setAddAssetId('');
        setAddAssetLimit('');
        fetchAccountBalance();
      } else if (result.receipt?.accepted === false) {
        setError(`Trustline rejected: ${result.receipt.code || ''} ${result.receipt.message || ''}`);
      } else {
        setError(`Trustline was submitted but no final receipt was returned. TX ID: ${result.txId}. Do not treat it as final.`);
      }
    } catch (e) {
      setError('Add asset failed: ' + e.message);
    } finally {
      setAddAssetBusy(false);
    }
  };

  const settleLabel = lane === 'fastpay' ? 'Certified block or verified recovery' : 'PFTL finality · usually about 1.5 seconds';
  const accountBalanceLabel = accountStatus === 'loading'
    ? '…'
    : accountStatus === 'ok'
      ? `${formatBalance(accountBalance)} PFT`
      : 'Unavailable';
  const fastpayBalanceLabel = fastpayStatus === 'loading'
    ? '…'
    : fastpayStatus === 'ok'
      ? `${formatBalance(fastpayBalance)} PFT`
      : fastpayStatus === 'missing_public_key'
        ? 'No public key'
        : 'Unavailable';
  return (
    <div className="pf-page">
      <div className="pf-stage-inner" style={{ maxWidth: 900 }}>
        <div className="pf-eyebrow">Choose an asset and recipient</div>
        <h1 className="pf-h1" style={{ marginBottom: 22 }}>Send</h1>

        {chainCapabilities && chainCapabilities.read_only && (
          <div className="pf-warning">This wallet is in view-only mode; sending is disabled.</div>
        )}
        {accountError && <div className="pf-error">{accountError}</div>}
        {recovery.notices}

        <div className="pf-two">
          <div onChangeCapture={invalidateQuote} style={{ display: 'grid', gap: 16 }}>
            {/* asset type */}
            <div className="pf-even">
              <button className={`pf-ghost${lane === 'account' ? ' on' : ''}`} onClick={() => setLaneSafe('account')}>PFT</button>
              {assets.length > 0 && <button className={`pf-ghost${lane === 'asset' ? ' on' : ''}`} onClick={() => setLaneSafe('asset')}>Issued asset</button>}
            </div>

            {/* account balance info */}
            {lane === 'account' && (
              <div className="pf-card" style={{ display: 'grid', gap: 8 }}>
                <div className="pf-row">
                  <span className="pf-rk">Account balance</span>
                  <span className="pf-rv">
                    {accountBalanceLabel}
                  </span>
                </div>
                {fastpayStatus === 'ok' && chainCapabilities?.owned_lane_enabled && (
                  <div className="pf-row">
                    <span className="pf-rk">Available FastPay</span>
                    <span className="pf-rv">{fastpayBalanceLabel}</span>
                  </div>
                )}
                {accountStatus === 'ok' && BigInt(accountBalance ?? 0) > 0n && BigInt(accountBalance ?? 0) < 1_000n && (
                  <div className="pf-warning">This PFT balance is below the approximate 0.001 PFT network fee. Add PFT before attempting a transaction.</div>
                )}
              </div>
            )}

            {/* asset selector */}
            {lane === 'asset' && (
              <div>
                <div className="pf-eyebrow" style={{ marginBottom: 8 }}>Asset</div>
                <select className="pf-select" value={selectedAsset} onChange={e => setSelectedAsset(e.target.value)}>
                  <option value="">Select asset…</option>
                  {assets.map((asset, i) => (
                    <option key={i} value={asset.asset_id || asset.id}>
                      {getAssetCode(asset)} — {formatAssetBalance(asset.precision, asset.balance ?? asset.amount)}
                    </option>
                  ))}
                </select>
              </div>
            )}

            {/* amount */}
            <div className="pf-card">
              <div className="pf-eyebrow" style={{ marginBottom: 10 }}>Amount</div>
              <div style={{ display: 'flex', alignItems: 'baseline', gap: 8 }}>
                <input value={amt} onChange={e => setAmt(e.target.value)} placeholder="0" inputMode="decimal"
                  style={{ background: 'transparent', border: 'none', outline: 'none', color: amt ? 'var(--text)' : 'var(--dim)', fontSize: 46, fontWeight: 700, letterSpacing: '-0.03em', width: '100%' }} />
                <span style={{ fontFamily: 'var(--mono)', fontSize: 14, color: 'var(--muted)' }}>
                  {lane === 'asset' ? (selectedAsset ? getAssetCode(selectedAsset) : 'ASSET') : 'PFT'}
                </span>
              </div>
            </div>

            {/* recipient */}
            <div>
              <div className="pf-eyebrow" style={{ marginBottom: 8 }}>Recipient</div>
              <input
                className="pf-input"
                value={to}
                onChange={e => setTo(e.target.value)}
                placeholder={lane === 'fastpay' ? 'pf… or public key hex' : 'pf…'}
              />
            </div>

            {lane === 'account' && (
              <details className="pf-card" style={{ display: 'grid', gap: 12 }}>
                <summary className="pf-eyebrow" style={{ cursor: 'pointer', listStylePosition: 'inside' }}>Memo (optional)</summary>
                <div style={{ display: 'grid', gap: 12, paddingTop: 4 }}>
                  <label style={{ display: 'grid', gap: 8 }}>
                    <span className="pf-eyebrow">Memo Type</span>
                    <input
                      className="pf-input"
                      value={memoType}
                      onChange={e => setMemoType(e.target.value)}
                      maxLength={PAYMENT_MEMO_LIMITS.memo_type}
                    />
                  </label>
                  <label style={{ display: 'grid', gap: 8 }}>
                    <span className="pf-eyebrow">Memo Format</span>
                    <input
                      className="pf-input"
                      value={memoFormat}
                      onChange={e => setMemoFormat(e.target.value)}
                      maxLength={PAYMENT_MEMO_LIMITS.memo_format}
                    />
                  </label>
                  <label style={{ display: 'grid', gap: 8 }}>
                    <span className="pf-eyebrow">Memo Data</span>
                    <input
                      className="pf-input"
                      value={memoData}
                      onChange={e => setMemoData(e.target.value)}
                      maxLength={PAYMENT_MEMO_LIMITS.memo_data}
                    />
                  </label>
                </div>
              </details>
            )}

            {/* fastpay balance info */}
            {lane === 'fastpay' && (
              <div className="pf-card" style={{ display: 'grid', gap: 8 }}>
                <div className="pf-row">
                  <span className="pf-rk">Available FastPay</span>
                  <span className="pf-rv">
                    {fastpayBalanceLabel}
                  </span>
                </div>
                {ownKeyPublished === false && (
                  <div className="pf-warning">
                    Your public key is not published on the ledger. You can still <strong>send</strong> FastPay transfers, but <strong>other wallets cannot send FastPay to you</strong>. Go to the Wallet tab and tap “Publish public key” (costs only the network fee) to enable incoming FastPay.
                  </div>
                )}
                {fastpayRefreshing && (
                  <div className="pf-notice">Refreshing owned objects.</div>
                )}
                {walletFeedStatus?.status === 'live' && !fastpayRefreshing && (
                  <div className="pf-notice">Live balance feed connected.</div>
                )}
                {fastpayStatus === 'error' && (
                  <div className="pf-warning" style={{ display: 'flex', gap: 8, alignItems: 'center' }}>
                    <span style={{ flex: 1 }}>{fastpayError || 'FastPay balance is unavailable.'}</span>
                    <button className="pf-ghost" style={{ fontSize: 11, padding: '6px 10px' }} onClick={() => fetchFastpayBalance({ retry: true }).catch(() => {})}>Retry</button>
                  </div>
                )}
                {fastpayStatus === 'ok' && fastpayObjects.length === 0 && (
                  <div className="pf-notice">No owned objects yet. Wrap account balance below to use FastPay.</div>
                )}
                {fastpayStatus === 'ok' && fastpayObjects.length > 0 && (
                  <div className="pf-notice">{fastpayObjects.length} owned object(s). Unwrap uses the amount field and returns FastPay change automatically.</div>
                )}
                {/* Wrap / Unwrap controls */}
                <div style={{ display: 'flex', gap: 8, marginTop: 4 }}>
                  <button className="pf-ghost" style={{ flex: 1, fontSize: 12 }} onClick={handleWrap} disabled={busy || signing || !amt || accountStatus !== 'ok'}>
                    Account → FastPay
                  </button>
                  <button className="pf-ghost" style={{ flex: 1, fontSize: 12 }} onClick={handleUnwrap} disabled={busy || signing || fastpayObjects.length === 0 || !amt}>
                    Unwrap → Account
                  </button>
                </div>
              </div>
            )}

            <button className="pf-primary" disabled={!amt || !to || (lane === 'asset' && !selectedAsset)} onClick={handleQuote}>
              {busy ? 'Getting quote…' : 'Review send'}
            </button>

            {/* add asset trustline */}
            <details className="pf-card">
              <summary style={{ cursor: 'pointer', fontSize: 13, fontWeight: 650 }}>Advanced: add an asset by ID</summary>
              <div style={{ display: 'grid', gap: 10, paddingTop: 14 }}>
              <div style={{ color: 'var(--muted)', fontSize: 12, lineHeight: 1.5 }}>Only use an asset ID and trust limit from an issuer you have independently verified.</div>
              <input
                className="pf-input"
                data-testid="add-asset-id"
                value={addAssetId}
                onChange={e => setAddAssetId(e.target.value)}
                placeholder="Asset ID (96 hex)"
              />
              <input
                className="pf-input"
                data-testid="add-asset-limit"
                value={addAssetLimit}
                onChange={e => setAddAssetLimit(e.target.value)}
                placeholder="Trust limit"
                inputMode="numeric"
              />
              <button
                className="pf-ghost"
                data-testid="add-asset"
                onClick={handleAddAsset}
                disabled={!backupJson || busy || signing || addAssetBusy || !addAssetIdValid || !addAssetLimitValid}
              >
                {addAssetBusy ? 'Adding asset…' : 'Add asset'}
              </button>
              </div>
            </details>
          </div>

          {/* what happens panel */}
          <div className="pf-card" style={{ display: 'grid', gap: 14, background: 'var(--surface2)' }}>
            <div className="pf-eyebrow">What happens</div>
            <div className="pf-row"><span className="pf-rk">Asset</span><span className="pf-rv">{lane === 'account' ? 'PFT' : lane === 'fastpay' ? 'FastPay PFT' : selectedAsset ? getAssetCode(selectedAsset) : 'Choose an asset'}</span></div>
            <div className="pf-row"><span className="pf-rk">Settlement</span><span className="pf-rv">{settleLabel}</span></div>
            <div className="pf-row"><span className="pf-rk">Privacy</span><span className="pf-rv">Public PFTL transaction</span></div>
            <div className="pf-row"><span className="pf-rk">Network fee</span><span className="pf-rv">≈ 0.001 PFT</span></div>
            <div style={{ borderTop: '1px solid var(--border-soft)', paddingTop: 12, fontSize: 13, color: 'var(--muted)', lineHeight: 1.5 }}>
              {lane === 'account'
                ? 'The recipient receives PFT after the transaction reaches PFTL finality.'
                : lane === 'fastpay'
                  ? 'Validators may accept a payment before it settles. Wait for the wallet to show final.'
                  : `The recipient receives ${selectedAsset ? getAssetCode(selectedAsset) : 'the selected asset'} on PFTL after finality.`}
            </div>
          </div>
        </div>

        {/* review card */}
        {quote && (
          <div className="pf-card" style={{ marginTop: 20, display: 'grid', gap: 12, borderColor: 'var(--green-border)', background: 'var(--green-soft)' }}>
            <div className="pf-eyebrow">Review</div>
            <div className="pf-row"><span className="pf-rk">Network</span><span className="pf-rv">{quote.fields.chain_id} · protocol {quote.fields.protocol_version}</span></div>
            <div className="pf-row"><span className="pf-rk">Genesis</span><span className="pf-rv" style={{ overflowWrap: 'anywhere' }}>{quote.fields.genesis_hash}</span></div>
            {quote._isFastpay ? (
              <>
                <div className="pf-row"><span className="pf-rk">You send</span><span className="pf-rv">{formatBalance(quote._amount)} PFT</span></div>
                <div className="pf-row"><span className="pf-rk">Network fee</span><span className="pf-rv">{formatBalance(quote._fee)} PFT</span></div>
                <div className="pf-row"><span className="pf-rk">Recipient key</span><span className="pf-rv" style={{ fontFamily: 'var(--mono)', fontSize: 11 }}>{quote._recipientPubkeyHex?.slice(0, 16)}…</span></div>
                <div className="pf-row"><span className="pf-rk">Input object</span><span className="pf-rv" style={{ fontFamily: 'var(--mono)', fontSize: 11 }}>{quote._input.id?.slice(0, 16)}…</span></div>
                <div className="pf-row"><span className="pf-rk">Lane</span><span className="pf-rv">FastPay</span></div>
                <div className="pf-notice">Signs the owned-transfer order, collects validator votes, and applies the certificate.</div>
              </>
            ) : (
              <>
                <div className="pf-row"><span className="pf-rk">You send</span><span className="pf-rv">{quote._isAsset
                  ? `${formatAssetBalance(quote._precision, quote._operation.amount)} ${getAssetCode(quote._operation.asset_id)}`
                  : `${formatBalance(quote.fields.amount)} PFT`}</span></div>
                <div className="pf-row"><span className="pf-rk">Network fee</span><span className="pf-rv">{formatBalance(quote.fields.minimum_fee)} PFT</span></div>
                <div className="pf-row"><span className="pf-rk">Recipient</span><span className="pf-rv">{quote._isAsset ? quote._operation.to : quote.fields.to}</span></div>
                {!quote._isAsset && quote.fields.sender_balance_after_amount_and_fee !== undefined && (
                  <div className="pf-row"><span className="pf-rk">Balance after</span><span className="pf-rv">{formatBalance(quote.fields.sender_balance_after_amount_and_fee)} PFT</span></div>
                )}
                <div className="pf-row"><span className="pf-rk">Sequence</span><span className="pf-rv">{quote.fields.sequence}</span></div>
                {!quote._isAsset && hasMemoFields(quote._memoInput) && (
                  <>
                    <div className="pf-row"><span className="pf-rk">Payment version</span><span className="pf-rv">v2 memo</span></div>
                    {quote._memoInput.memo_type && (
                      <div className="pf-row"><span className="pf-rk">Memo type</span><span className="pf-rv">{quote._memoInput.memo_type}</span></div>
                    )}
                    {quote._memoInput.memo_format && (
                      <div className="pf-row"><span className="pf-rk">Memo format</span><span className="pf-rv">{quote._memoInput.memo_format}</span></div>
                    )}
                    {quote._memoInput.memo_data && (
                      <div className="pf-row"><span className="pf-rk">Memo data</span><span className="pf-rv">{quote._memoInput.memo_data}</span></div>
                    )}
                  </>
                )}
                {!quote._isAsset && quote.fields.recipient_exists !== undefined && (
                  <div className="pf-row"><span className="pf-rk">Recipient exists</span><span className="pf-rv">{quote.fields.recipient_exists ? 'Yes' : 'No, account will be created'}</span></div>
                )}
                {!quote._isAsset && quote.fields.sender_meets_reserve_after_transfer === false && (
                  <div className="pf-warning">Insufficient balance after transfer.</div>
                )}
              </>
            )}
            <button className="pf-primary" onClick={handleConfirm} disabled={signing || (!quote._isFastpay && !quote._isAsset && quote.fields.sender_meets_reserve_after_transfer === false)}>
              {signing ? 'Signing and submitting…' : 'Confirm and Sign'}
            </button>
          </div>
        )}

        {error && <div className="pf-error" style={{ marginTop: 16 }}>{error}</div>}
        {offerNormal && <button className="pf-ghost" onClick={() => {
          setLaneSafe('account');
          if (!isValidAddress(to)) setTo('');
        }}>Use normal payment</button>}
        {success && <div className="pf-success" style={{ marginTop: 16 }}>{success}</div>}
      </div>
    </div>
  );
}
