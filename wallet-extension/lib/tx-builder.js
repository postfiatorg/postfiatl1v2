import { parseExactUint64 } from './units.js';

export function assertTransferQuoteMatchesIntent(quote, fromAddress, toAddress, amount) {
  const quoteAmount = parseExactUint64(quote?.amount);
  const intentAmount = parseExactUint64(amount);
  if (
    !quote
    || typeof quote !== 'object'
    || quote.from !== fromAddress
    || quote.to !== toAddress
    || quoteAmount === null
    || intentAmount === null
    || quoteAmount !== intentAmount
  ) {
    throw new Error('Transfer fee quote does not match the reviewed sender, recipient, and amount');
  }
}
