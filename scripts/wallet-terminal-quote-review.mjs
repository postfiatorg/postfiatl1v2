import { createInterface } from 'node:readline/promises';
import { stdin, stdout } from 'node:process';
import { snapshotQuote } from '../wallet-web/src/lib/quote-review.js';
import { stringifyRpcJson } from '../wallet-web/src/lib/rpc-client.js';
import { assertWalletNetwork } from '../wallet-web/src/lib/utils.js';

export async function reviewTerminalQuote(rawQuote) {
  const quote = snapshotQuote(rawQuote);
  assertWalletNetwork(quote);
  if (!stdin.isTTY) throw new Error('Review the transaction in an interactive terminal');
  const terminal = createInterface({ input: stdin, output: stdout });
  try {
    const answer = await terminal.question(`Review this PFTL quote (fees in atoms):\n${stringifyRpcJson(quote)}\nSign? [y/N] `);
    if (answer.trim().toLowerCase() !== 'y') throw new Error('Transaction review cancelled');
    return quote;
  } finally {
    terminal.close();
  }
}
