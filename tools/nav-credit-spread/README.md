# nav-credit-spread: what a NAVCoin's venues could cost its holder

A NAVCoin proves what its exchange or broker reports. It does not prove that the exchange or broker will survive. This
command puts a yearly charge on that risk, venue by venue, and says how it got each figure. It is a simplified reference
implementation of Phase A of [Pricing Counterparty Risk into the NAVCoin](https://postfiat.org/blog/navcoin-counterparty-risk/).

It is read-only and needs no key and no packages. Nothing in the protocol reads its output.

```bash
cd tools/nav-credit-spread
python3 nav_credit_spread.py quote examples/a666-epoch-8.json     # live quotes, about 7 seconds
python3 nav_credit_spread.py replay                               # November 2022, offline
python3 -m unittest test_nav_credit_spread
```

```text
A666: holdings of epoch 8, August 2026, quotes of 2026-12-25T04:20Z

holding               weight  yearly charge   crash risk in it  method
Hyperliquid account    62.8%  4.6% to 6.2%    100%              quoted: HYPE_USDC-26MAR27-30-P bid 0.336, ask 0.454
NEAR stake             29.1%  0.0%            -                 none: held on chain, no venue to fail; protocol risk is not counted
Solana stake            3.7%  0.0%            -                 none: held on chain, no venue to fail; protocol risk is not counted
Ethereum spot           2.2%  0.0%            -                 none: held on chain, no venue to fail; protocol risk is not counted
Aave on Arbitrum        2.0%  0.0%            -                 none: held on chain, no venue to fail; protocol risk is not counted
Monero                  0.2%  0.0%            -                 none: held on chain, no venue to fail; protocol risk is not counted

Whole coin: 2.9% to 3.9% a year, from quotes of 2026-12-25T04:20Z.
It is what a deep put on the venue's own token costs. Ordinary price moves are in it too, and the real risk can be higher.
Venue concentration 0.39 (1.00 is a single venue).
Model check, puts it prices under the real ask: BTC 2 of 5, ETH 1 of 3, SOL 2 of 3, HYPE 1 of 2. The post asks for this to be rare.
Methodology e2722098aaf38aba, snapshot ff470ed2a49cb5cc

Example: half on Binance: holdings of invented for this example, quotes of 2026-12-25T04:20Z

holding               weight  yearly charge   crash risk in it  method
Margin on Binance      45.0%  3.1% to 5.0%    100%              model: BNB volatility 59% times a premium of 1.32 to 1.44
Unnamed exchange       10.0%  10.2%           -                 penalty: nothing to price this venue with, so it gets the worst figure in these quotes
Coins on chain         45.0%  0.0%            -                 none: held on chain, no venue to fail; protocol risk is not counted

Whole coin: 2.4% to 3.3% a year, from quotes of 2026-12-25T04:20Z.
It is what a deep put on the venue's own token costs. Ordinary price moves are in it too, and the real risk can be higher.
Venue concentration 0.21 (1.00 is a single venue).
Model check, puts it prices under the real ask: BTC 2 of 5, ETH 1 of 3, SOL 2 of 3, HYPE 1 of 2. The post asks for this to be rare.
Methodology e2722098aaf38aba, snapshot ff470ed2a49cb5cc
```

## How to read it

- **A charge is not a cap on the risk.** It includes ordinary volatility: with no failure risk at all, 100% volatility
  still reads about 10% a year. It can also be too low: FTX's token read 1% on 5 November 2022, three days before
  withdrawals stopped, and the Binance model underprices some real puts.
- **"Crash risk in it"** is how much of the charge BTC's or ETH's own deep puts would already explain, at the same strike
  as a share of price. At 100% the options market is not singling this venue out at that strike.
  Strikes matter: on 25 December 2026 HYPE's $40 put, at 57% of the price, cost 11.9% to 12.7% a year against 9.9% for
  ETH's.
- **Do not rank Hyperliquid against Binance on these figures.** Hyperliquid is read at 42% of the price and Binance at
  50%. Read at 50%, Hyperliquid was about 8.6%.
- **"Not covered" is not zero.** If any holding is not covered, the command prints no total.
- **On-chain holdings get no venue charge,** as in the post. Smart-contract and staking risk is not counted.

| Method | When | Figure |
|---|---|---|
| `quoted` | Hyperliquid, from HYPE puts on Deribit | bid to ask of the highest strike at or under half the price that passes the gates |
| `model` | Binance, whose token has no independent options market, and Hyperliquid when its quotes fail the gates | a range, from the lowest to the highest premium that real deep puts carry in the snapshot |
| `penalty` | any venue the methodology does not list | the worst figure priced in the same run, so an unknown venue never looks better than a known one |
| `not covered` | Coinbase, Interactive Brokers, Schwab | none. Their stock options are quoted, but no keyless source was found |

To price another coin, copy a file in `examples/` and give each holding a `venue`, a `kind` (`exchange` or `on_chain`) and
a `value`. Any unit works, because only the shares matter. Venue names are
`hyperliquid`, `binance`, `coinbase`, `interactive_brokers` and `schwab`; any other name gets the penalty. Shares are of
gross assets, so a coin with debts loses more of its net value than shown. A666 is a historical deployment, used as the
example because its legs are public.

## Formulas

- Charge = share of the coin x hazard x loss. Loss is 1.0 at an exchange and 0 on chain.
- Hazard = -ln(1 - P / (K x DF)) / T, the post's single-put formula for a token that is worth nothing after a failure.
- Model volatility = forecast x index lift x premium, priced as a 90-day put at half the price.
  - Forecast: hourly falls only, averaged over a day, a week and a month.
  - Index lift: the larger of BTC's and ETH's (Deribit volatility index / own forecast), at least 1. In `quote` it
    cancels out, because the premium is measured above it. It moves the figure only in `replay`, where the premium is fixed.
  - Premium: what BTC, ETH, SOL and HYPE puts at half the price cost above that, taken from the ask.
- Gates: open interest of $100,000 or more, ask no more than twice the bid and below the discounted strike, strike 30% to
  62% of the price, expiry 60 to 130 days out. Only the expiry nearest 90 days is used.

Every parameter is in `methodology.json`. The output carries its SHA-256 and the snapshot's. `--save-snapshot` keeps the
quotes, and `--snapshot` works out the same answer from them later.

## Where it falls short

- **It fails one of the post's own tests.** The post says the model "must rarely undercut the quoted ask". On 25 December
  2026 it priced 6 of 13 real puts under the ask: BTC 2 of 5, ETH 1 of 3, SOL 2 of 3, HYPE 1 of 2. Five of the six are
  strikes under 45% of the price. The command prints this check on every run. Treat model figures as a rough guide.

  | Real put | Ask | Model |
  |---|---|---|
  | BTC-26MAR27-15000-P | $153.746 | $29.079 |
  | BTC-26MAR27-20000-P | $272.776 | $177.979 |
  | ETH-26MAR27-500-P | $5.514 | $2.021 |
  | SOL_USDC-26MAR27-20-P | $0.260 | $0.051 |
  | SOL_USDC-26MAR27-30-P | $0.750 | $0.580 |
  | HYPE_USDC-26MAR27-30-P | $0.454 | $0.452 |

- **It leaves parts of the post out:** the jump and hedging-cost terms, averaging quotes over an epoch, interpolating
  between expiries, stock options, the self-collateral flag, and attested weights.
- **The figures are not for haircuts, limits or liquidations.** The post says the analysis has to be redone first.

## November 2022

The post asks for "a full replay of November 2022 against archived market data as the acceptance test". This one runs the
model on FTX's token, FTT, and on BNB for comparison, every hour from May 2021 through 30 November 2022. Each hour uses
only prices that had closed.
Full output: [`replay/output.txt`](replay/output.txt), [`replay/results.json`](replay/results.json).

FTX stopped paying withdrawals at about 11:37 UTC on 8 November 2022, [according to on-chain data reported by The
Block](https://www.theblock.co/news/markets/2022-11-08-ftx-appears-to-have-stopped-processing-withdrawals-on-chain-data-show-184176).

| FTT, no premium | Gross | Net of BTC and ETH |
|---|---|---|
| First reading above everything since May 2021 | 8 Nov 15:00, **3.4 hours after** | 6 Nov 16:00, **43.6 hours before** |
| False alarms over 25% a year before 6 Nov 2022 | 11, covering 29.8% of hours | 9, covering 11.3% of hours |
| Highest earlier reading | 306% | 235% |

- **The gross charge gave no early warning.** It was as high in May 2021, when the whole market fell. Only the net figure
  stood out in time. BNB's net figure never set a new high.
- **It is not an alarm you could have traded on.** A new high depends on when the count starts, and the net figure was over
  25% for 99% of September 2021, when FTT itself was volatile.
- **It fell just before the end.** The net figure went from 191% at 00:00 on 7 November to 36% a day later. The post
  expected it to keep rising while FTT was held near $22.
- **One hour did most of it.** FTT fell 9.8% between 15:00 and 16:00 on 6 November. That set the new high, and the net
  figure dropped back once the hour left the one-day window.
- **FTT has no figure after 05:00 on 15 November 2022.** Binance's FTT prices stop there, so 342 of November's 720 hours are
  priced for FTT and all 720 for BNB. Both also miss 50 hours in August and September 2021, after gaps in Binance's
  prices. The output lists every gap.
- **The 2022 premium is an assumption.** No free quote of a deep 2022 put was found, so the replay runs with none and with
  1.44, the highest premium in the December 2026 snapshot. The times above are the same in both.

`replay/inputs.csv.gz` holds the hourly prices and volatility index. `replay --refetch DIR` rebuilds it from Binance's
public archive, checking each file's published SHA-256, and from Deribit's API, and stops unless the bytes are identical.
