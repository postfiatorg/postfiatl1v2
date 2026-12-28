import { snapshotQuote } from '../../../wallet-extension/lib/reviewed-signing.js';
import { assertWalletNetwork } from './utils.js';
import { stringifyRpcJson } from './rpc-client.js';

export { snapshotQuote };

// Show protocol amounts in their exact integer units, including nested asset operations.
export function confirmWalletQuote(raw, confirm = text => window.confirm(text)) {
  const quote = snapshotQuote(raw);
  assertWalletNetwork(quote);
  const fee = quote.minimum_fee ?? quote.fee;
  if (fee == null) throw new Error('The quote has no fee');
  const action = quote.operation ? stringifyRpcJson(quote.operation) :
    `${quote.kind || 'transfer'}: ${quote.amount} atoms to ${quote.to}`;
  const text = [action, `Fee: ${fee} PFT atoms`, `Chain: ${quote.chain_id}`,
    `Genesis: ${quote.genesis_hash}`, `Protocol: ${quote.protocol_version}`].join('\n');
  if (!confirm(text)) throw new Error('Transaction review cancelled');
  return quote;
}
