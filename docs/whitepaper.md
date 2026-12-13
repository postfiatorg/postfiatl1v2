# Post Fiat: A Buy-Side Internet of Value

### NAVCoins, verifiable value, and confidential exchange on an authority-validated ledger

---

## Abstract

Institutional capital markets run on three questions that today live in separate silos: what backs a financial claim, how many claims share that backing, and how holders can exchange exposure without broadcasting their positions to the market. Traditional fund administration answers the first two through periodic off-chain reconciliation; dark pools and bilateral OTC desks attempt the third by sacrificing shared verifiability.

Post Fiat unifies all three inside one ledger architecture. Its financial primitive is the **NAVCoin**: a floating-value unit whose asset exposure, valuation methodology, custody perimeter, global supply, and settlement representation are separated into independently inspectable ledger objects. Before a NAVCoin epoch finalizes, validators verify a cryptographic reserve proof over attested holdings and liabilities. Primary subscriptions and redemptions execute strictly against that finalized state, while confidential exchanges between two instruments settle privately in one atomic transition under public per-asset pool conservation.

**Reading boundary.** This paper describes a design and its implementation at `db159c4e1`. Section 3.2 identifies the executable checks. Sections 1.2–1.5 use an illustrative fund to derive economic requirements. The proposed liquidity policy, off-chain custody arrangements, redemption waterfall and evidence classes are modeling assumptions unless separately identified in the implementation table. Part 2 describes possible uses, without asserting adoption or legal eligibility.

1. **Issuance.** A proof can verify a calculation over a committed portfolio. The quality and completeness of that portfolio remain external questions.
2. **Exchange.** A two-leg Asset-Orchard swap can settle under a common proof. Visibility at entry and exit still matters.
3. **Settlement.** Consensus v2 orders blocks. FastPay and FastSwap use specialized certificates and recovery rules with different acceptance points.
4. **Authority.** Registered keys determine who can vote. A deterministic overlap check constrains a proposed change of membership. Independent control over those keys remains an assumption.

### How to read this paper

Institutional issuers and asset managers may start with **Part 2** (buy-side rationale, phased adoption scope, fee and cost mechanics, balanced comparison against incumbents, and legal perimeter) and return to **Part 1** for the mathematical and cryptographic mechanisms. Protocol engineers and security reviewers should read **Part 1** sequentially and consult **Part 3** for the cryptographic parameter schedule and maturity ledger.

---

## Part 1 — Protocol Architecture and Theory

### 1.1 The financial object

A **NAVCoin** is a settlement representation of an asset defined by a methodology and held inside a custody perimeter. Separating those four nouns eliminates the category errors common in tokenized financial products:

- The **asset** is the economic exposure a unit represents: a pro-rata claim on a reserve portfolio, a rules-based index, an options overlay, a credit facility, or a currency basket.
- The **methodology** is the deterministic rule set governing eligible holdings, price-mark sources, liquidity haircuts, and rebalancing constraints.
- The **custody perimeter** is where the backing sits and who has authority to move it: a prime broker, a qualified custodian, an on-chain venue vault, or a source-chain bridge escrow.
- The **settlement representation** is the ledger object a holder owns and transfers: a transparent balance, a shielded note, or a bridged representation on an external chain.

Section 3.2 identifies the reserve and accounting checks for supported routes. Custodian solvency, undisclosed off-balance-sheet liabilities, and legal recovery in insolvency lie outside what any cryptographic proof establishes; they remain credit and legal inputs that the market must price, and the protocol surfaces them explicitly.

**Native PFT** meters ledger operations. `crates/types/src/core_chain.rs` sets `MAINNET_GENESIS_NATIVE_SUPPLY_ATOMS` to 10¹⁷ atoms, a target of 100 billion PFT at six decimals. `GENESIS_NATIVE_SUPPLY_ATOMS` is separately 10⁹ atoms. `crates/node/src/lifecycle_queries.rs` · `init_with_native_supply` accepts explicit supply. Read the chain's genesis before using either figure. The economic model below focuses on **NAVCoins**, claims valued under an issuer methodology.

### 1.2 NAV, liquidity-composition gates, and primary-market arithmetic

Fix a NAVCoin instance and an integer valuation unit $u$ (such as USD at $10^6$ or $10^8$ valuation atoms per unit). At epoch $t$, the registered profile observes holdings $j$ with quantities $q_j$ and market marks $p_j$, net of disclosed liabilities $L_t$. Because applying valuation haircuts $h_j < 1$ directly to *primary subscription and redemption pricing* would systematically transfer wealth between transacting and continuing holders, Post Fiat separates **mark-to-market pricing NAV** from a **haircut-weighted liquidity and asset-quality value**:

$$V_t^{\text{NAV}} = \sum_j q_j\,p_j - L_t, \qquad \mathrm{NAV}_t = \frac{V_t^{\text{NAV}}}{S_t} \quad (S_t > 0), \qquad V_t^{\text{liq}} = \sum_j h_j\,q_j\,p_j - L_t \quad (h_j \in [0, 1]),$$

where $S_t$ is the **valid global economic supply**: every live claim on the reserve across every settlement representation, counted once. When $S_t = 0$, an explicit genesis opening rule mints the initial tranche against the first finalized reserve proof.

In integer arithmetic over pricing net-asset atoms $v_t$, token atoms $s_t$, unit scale $u$, and epoch NAV $n_t$, the model uses the integer floor $n_t = \lfloor v_t u / s_t \rfloor$ (which satisfies $v_t u \ge s_t n_t$ by construction). Because a floating-NAV pro-rata claim is arithmetically consistent for any supplied denominator, the load-bearing integrity requirement is binding $s_t$ to authenticated global supply records independently of asset valuation so an understated $s_t$ cannot inflate $n_t$.

**Liquidity and asset-quality composition gate.** While $V_t^{\text{NAV}}$ sets primary pricing, $V_t^{\text{liq}}$ enforces a **liquidity and asset-quality floor** $\rho_{\min} \in (0, 1)$ registered per profile (strictly between the non-cash haircut $h$ and $1$ for cash). The proposed policy checks $V^{\text{liq}} \ge \rho_{\min}\,V^{\text{NAV}}$ on every state transition that changes reserve composition:

- *In-kind subscription cap:* An in-kind subscription delivers non-cash assets into custody first, is attested in the next NAV epoch alongside the subscriber's binding order receipt, and mints units only if adding market value $\Delta$ with haircut $h < \rho_{\min}$ satisfies

$$V_t^{\text{liq}} + h\,\Delta \ge \rho_{\min}\big(V_t^{\text{NAV}} + \Delta\big) \iff \Delta \le \Delta_{\max} = \frac{V_t^{\text{liq}} - \rho_{\min}\,V_t^{\text{NAV}}}{\rho_{\min} - h}.$$

- *Instant cash-redemption cap:* An instant cash redemption removes $r$ in valuation atoms ($h_{\text{cash}} = 1$) from both $V^{\text{liq}}$ and $V^{\text{NAV}}$, capping cumulative instant cash outflows within an epoch at

$$V_t^{\text{liq}} - r \ge \rho_{\min}\big(V_t^{\text{NAV}} - r\big) \iff r \le r_{\max} = \frac{V_t^{\text{liq}} - \rho_{\min}\,V_t^{\text{NAV}}}{1 - \rho_{\min}}.$$

For a portfolio holding $E$ in non-cash assets (haircut $h$), cash $C$ ($h_{\text{cash}} = 1$), and liabilities $L$, the liquidity ratio obeys

$$\frac{V_t^{\text{liq}}}{V_t^{\text{NAV}}} = \frac{h E + C - L}{E + C - L} = h + \frac{(1 - h)(C - L)}{E + C - L}.$$

When the fund holds net positive cash ($C > L$), draining cash via instant redemptions, growing liabilities, or expanding non-cash exposure drives the ratio toward $\rho_{\min}$; when the fund is net leveraged ($C < L$), a mark-to-market decline in $E$ shrinks the denominator and drives the ratio down. Once $r_{\max}$ is reached or $V_t^{\text{liq}} < \rho_{\min}\,V_t^{\text{NAV}}$, the model disables instant cash-sleeve redemptions and routes subsequent redemptions into cohort-segregated queued liquidation (§1.3).

**Freshness and dilution.** Valuation lag creates an exact wealth transfer. Suppose $S$ units back current net assets $S N^*$ while the active epoch permits subscriptions at an earlier finalized value $\bar{N}$. Issuing $x$ units against $x \bar{N}$ of principal yields

$$N_{\text{after}} = \frac{S N^* + x \bar{N}}{S + x}, \qquad N_{\text{after}} - N^* = \frac{x(\bar{N} - N^*)}{S + x}.$$

When the reserve appreciates ($\bar{N} < N^*$), the subscriber dilutes existing holders by $S x (N^* - \bar{N}) / (S + x)$ in aggregate—exactly matching the subscriber's gain. Symmetrically, when the reserve falls ($\bar{N} > N^*$), a redeemer extracts value from remaining holders. A proposed primary market therefore needs an age limit, an explicit challenge period and a maximum epoch lifetime. A verified but stale price still transfers value. Compare the realized mark with independent fresh quotes, limit volume by age and pause if no defensible price is available. A fixed spread alone cannot bound a jump in value.

**Directional rounding.** Primary-market arithmetic rounds strictly toward the reserve. For $x$ token atoms subscribed at finalized pre-inflow value $n_t$ with subscription multiplier $m_I \ge 1$,

$$\text{base} = \left\lceil \frac{x\,n_t}{u} \right\rceil, \qquad \text{due} = \lceil \text{base} \cdot m_I \rceil, \qquad \text{fee} = \text{due} - \text{base},$$

all in valuation atoms. Redemption with multiplier $m_R \le 1$ uses integer floors: $\text{base} = \lfloor x n_t / u \rfloor$ and $\text{out} = \lfloor \text{base} \cdot m_R \rfloor$. Spread fees are custodied outside reserve assets so fee collection leaves NAV invariant while rounding residuals accrue to existing holders.

### 1.3 Supply perimeter, cohort-segregated redemptions, and the cash leg

The model separates three balance-sheet transitions:

- A **primary subscription** moves counted settlement cash or verified in-kind assets into the reserve and mints units ($v \leftarrow v + \text{base},\ s \leftarrow s + x$).
- A **primary redemption** burns units and releases cash ($v \leftarrow v - \text{base},\ s \leftarrow s - x$). For off-chain-custodied reserves, instant redemptions draw first from a dedicated on-chain cash sleeve up to the epoch's post-redemption liquidity cap $r_{\max}$ (§1.2). Because instant redeemers exit in cash at mark-to-market NAV while later redeemers enter queued liquidation, a naive cash sleeve creates a classic open-end fund **first-mover advantage**. Profiles address this in two ways: (a) calibrating the instant-redemption multiplier $m_R < 1$ as an explicit anti-dilution buffer covering expected portfolio liquidation costs, or (b) setting $r_{\max} = 0$ for illiquid strategies so *all* redemptions route through the **cohort-segregated redemption queue**:
  1. *Escrow lock:* The redeeming cohort's $x_q$ units lock inside a redemption escrow within $s_{\text{native}}$ (keeping $s_{\text{authorized}}$ unchanged).
  2. *Segregated liquidation:* Pricing queued redemptions at a fund-wide post-liquidation NAV would spread liquidation slippage pro rata across continuing holders. Instead, the custodian liquidates a pro-rata slice for the cohort and settles strictly against **net realized liquidation proceeds** $P_{\text{realized}}$ (equivalently deducting a cohort-specific anti-dilution charge equal to realized slippage).
  3. *Worked slippage example:* Suppose $x_q = 10{,}000$ units (10% of $S_t = 100{,}000$ units at $100.00$ NAV) enter queued liquidation, and selling $1{,}000{,}000$ of marked equities yields $P_{\text{realized}} = \$990{,}000$ net of $10{,}000$ in slippage. Under fund-wide post-liquidation NAV, continuing holders would absorb $9{,}000$ (90%) of that slippage ($99.90$ NAV). Under cohort-segregated proceeds, the redeeming cohort receives **$99.00/unit** ($990{,}000$ total) upon burning $x_q$, while the remaining $90{,}000$ units keep their exact **$9{,}000{,}000 / 90{,}000 = \$100.00$ NAV**. If settlement fails within the profile's timeout, the escrow unlocks back to spendable $s_{\text{native}}$ without altering authorized supply.
- A **secondary exchange** (order-book fill, FastSwap, or confidential Asset-Orchard swap) transfers ownership while leaving $v$ and $s$ unchanged. Market marks, income, and expenses move $v$ alone.

Moving a claim across settlement representations changes its location without changing total claims. Authorized economic supply partitions into four disjoint buckets in identical token atoms:

$$s_{\text{native}} + s_{\text{shielded}} + s_{\text{external}} + s_{\text{in-flight}} = s_{\text{authorized}},$$

where $s_{\text{native}}$ includes spendable native balances and units escrowed in pending redemption queues. Escrow locks backing a wrapped token on a foreign chain represent one claim at its current venue—never counted twice as reserve backing.

**The cash leg.** Cross-chain settlement receipts (such as bridged USDC, denoted `pfUSDC`) have the following reconciliation target at rest and in transit. With canonical source-chain vault balance $W_{\text{cash}}$, outstanding receipt atoms $S_{\text{cash}}$, deposits awaiting credit $D$, cumulative accepted burns $B$, and cumulative source-chain releases $R$,

$$W_{\text{cash}} = S_{\text{cash}} + D + B - R.$$

This identity assumes matched cutoffs, no unsolicited transfers and no omitted refunds or fees. Remove refunded pending deposits from both custody and pending balances. For cancelled burns, account for restored claims and reverse the burn term or include an explicit compensating entry. Count each backing receipt once. A missing item is a reconciliation exception, even when the visible totals agree. The [Arc proof path](specs/pfusdc-arc-tier4-spec-20260828.md) and [Solana route](specs/pfusdc-solana-alpenglow-ingress-spec.md) have different trust roots and refund rules. The [PFT reserve lane](specs/pft-erc20-base-bridge-phase2-design-20261026.md) instead relies on committee-certified Base checkpoints.

### 1.4 Market price and verified NAV

Let $P_t$ be a secondary-market price for a NAVCoin and $d_t = (P_t - \mathrm{NAV}_t) / \mathrm{NAV}_t$ its premium or discount. A valid reserve proof verifies the valuation computation over attested inputs; it does not force $P_t = \mathrm{NAV}_t$. Price convergence relies on an accessible primary arbitrage channel: redemption at $\mathrm{NAV}_t$ monetizes a persistent discount ($d_t < 0$) and subscription at $\mathrm{NAV}_t$ monetizes a persistent premium ($d_t > 0$).

A primary spread, settlement delay, funding cost and participation constraints can all widen the observed discount. If the primary route is closed, the arbitrage argument gives no binding price floor.

### 1.5 Source trust, reserve proving, and deterministic challenge adjudication

The proposed custody profile separates into four stages with explicit trust classes, building on cryptographic solvency protocols (Provisions [11]) and authenticated TLS oracles (DECO [12]):

```mermaid
flowchart LR
    A[Custody Evidence\nBroker API / Vault State] --> B[Attestation Layer\nPinned TEE Enclave / Source-Chain Consensus]
    B --> C[Off-Chain Computation\nSP1 zkVM Valuation & Supply Check]
    C --> D[On-Chain Verification & Bonded Challenge\nConsensus Finalizes NAV Epoch]
```

**Proposed enclave operation.** An issuer and an independent observer would capture the same statement using pinned enclave measurements and narrowly scoped read access. Both must identify the source, account commitment, statement version and timestamp. An enclave can attest how data was read. A dishonest or incomplete custodian can still supply the same misleading record to both readers.

**Completeness and privacy.** Require a versioned input inventory and reject a missing mandatory item. The inventory itself needs independent reconciliation. A public observer can verify published commitments and disclosed contradictions. A challenge involving a confidential position needs authorized access or a proof about the hidden field. Do not publish raw statements to resolve this tension. Preventing two issuers from pledging the same collateral would require a common asset identifier and an independently checked allocation registry or privacy-preserving disjointness proof. Creditor inclusion also needs a checkable liability commitment and a way for each creditor to detect omission. Neither follows from verifying NAV arithmetic.

**Proposed challenge matrix.** These are evidence requirements for the example, independent of the narrower bond rule below.

| NAV Input | Source & Attestation | Objective Machine-Verifiable Fraud Proof | Who Can Challenge | Residual Non-Cryptographic Trust |
|---|---|---|---|---|
| **Quantities ($q_j$) & cash** | Class A: on-chain proof; Class B/C: pinned-PCR Nitro enclave TLS capture | **Fault 1:** Conflicting pinned-PCR attestation for the *exact same* brokerage statement ID / snapshot sequence | Independent registered observer holding read-only broker credentials | Custodian API truthfulness; issuer–observer collusion; AWS Nitro hardware root |
| **Price marks ($p_j$) — Class A/B** | Class A: canonical on-chain price/par; Class B: pinned-PCR enclave capture of registered exchange/composite feed | **Fault 2:** Secondary pinned-PCR feed attestation for the same close/timestamp deviating from submitted $p_j$ by $> \delta_{\max}$ | Any registered market-data observer running pinned enclave image | Exchange feed integrity; AWS Nitro hardware root |
| **Price marks ($p_j$) — Class C (illiquid)** | Signed valuation from designated independent valuation agent | *None for subjective valuation* (only signature validity, freshness, and haircut enforcement) | Public watcher (for expired/unsigned marks only) | Valuation agent independence and methodology integrity |
| **Disclosed liabilities ($L_t$)** | Broker margin/payable API or signed administrator schedule | Fault 1 if omitted from a conflicting same-statement attestation | Registered observer | Undisclosed off-balance-sheet liabilities lie strictly outside all proofs |
| **Global supply ($S_t$)** | Ledger state + authenticated cross-chain supply proofs | **Fault 3:** Authenticated cross-chain supply proof showing $S_{\text{actual}} > S_t$ at epoch height | Watcher with authenticated supply data | Source-chain bridge finality assumptions |
| **Timestamps & profile rules** | Enclave TLS timestamp, PCR hash, permitted asset whitelist | **Fault 4:** Stale timestamp, mismatched PCR, or prohibited holding | Watcher with the relevant openings | Only disclosed or proven predicates are checkable |

**Worked off-chain NAV-epoch example.** Consider a $10,000,000 equity-and-cash NAVCoin with $S_t = 100{,}000$ units, equity liquidity haircut $h_{\text{eq}} = 0.80$, cash haircut $h_{\text{cash}} = 1.00$, and minimum liquidity-quality ratio $\rho_{\min} = 0.85$:
- *Holdings:* $E = \$7{,}000{,}000$ in listed equities at a prime broker (Class B), $C = \$3{,}200{,}000$ in cash ($2,500,000 broker cash Class B + $700,000 on-chain `pfUSDC` sleeve Class A), and $L_t = \$200{,}000$ in disclosed liabilities.
- *Illustrative epoch:*
  $$V_t^{\text{NAV}} = 7{,}000{,}000 + 3{,}200{,}000 - 200{,}000 = \$10{,}000{,}000 \implies \mathrm{NAV}_t = \$100.000000,$$
  $$V_t^{\text{liq}} = 0.80(7{,}000{,}000) + 1.00(3{,}200{,}000) - 200{,}000 = \$8{,}600{,}000 \implies \frac{V_t^{\text{liq}}}{V_t^{\text{NAV}}} = 86.00\% \ge \rho_{\min} = 85.00\%.$$
- *Post-mint in-kind equity cap (§1.2):* Adding in-kind equities $\Delta$ ($h_{\text{eq}} = 0.80 < \rho_{\min} = 0.85$) requires $8{,}600{,}000 + 0.80\Delta \ge 0.85(10{,}000{,}000 + \Delta)$, capping issuance at $\Delta_{\max} = \$100{,}000 / 0.05 = \$2{,}000{,}000$ (20,000 units), where post-mint $V^{\text{liq}} / V^{\text{NAV}} = \$10.2\text{M} / \$12.0\text{M} = 85.00\%$ exactly.
- *Post-redemption instant cash cap:* Instant cash redemptions $r$ must satisfy $8{,}600{,}000 - r \ge 0.85(10{,}000{,}000 - r)$, capping instant cash-sleeve release at $r_{\max} = \$100{,}000 / 0.15 = \$666{,}666.67$ (6,666 units—stopping before the $700,000 sleeve is exhausted, because draining the full $700,000$ would drop the ratio to $84.95\% < 85.00\%$). Further redemptions enter the cohort-segregated liquidation queue (§1.3).
- *Proof wrapper.* Where a profile uses SP1 Groth16, the outer verification inherits classical pairing and setup assumptions. A replacement proof system requires a separately authorized verifier identity and transition.

**Actual challenge accounting.** `crates/execution/src/nav_vault_asset_execution.rs` · `resolve_nav_challenge_bonds` visits challenged packets for the asset through the finalized epoch. For the same epoch and a different finalized packet hash, the challenger receives the challenge bond. Otherwise the issuer receives it. The function clears the bond after checked credit. See `crates/execution/src/bridge_governance_execution_tests.rs` · `nav_bonded_challenge_resolves_refund_and_forfeit_paths`. This rule does not demonstrate automatic adjudication of every off-chain discrepancy in the matrix.

### 1.6 Private per-asset conservation and atomic exchange

Public ledgers broadcast institutional inventories and rebalancing flow; opaque pools hide supply inflation if a zero-knowledge circuit ever suffers a soundness bug. Post Fiat reconciles confidentiality with public solvency through **Asset-Orchard**, a typed-asset extension of the Zcash Orchard shielded protocol (Halo 2 over Pasta curves, Sinsemilla note commitments and Sinsemilla Merkle tree, Poseidon PRF/nullifier derivation, and RedPallas spend authorization [7, 8, 9]).

Asset-Orchard belongs to the typed shielded-pool family alongside Zcash Shielded Assets [17], Namada [18] and Penumbra [19]. A commitment can conceal a note opening while a nullifier identifies a spend. Different actions expose different public data.

1. **Two-leg exchange.** `crates/privacy_orchard/src/verify.rs` · `verify_serialized_asset_orchard_swap_action_for_execution` checks the serialized action under the applicable policy. `crates/node/src/orchard_state_application.rs` · `validate_asset_orchard_swap_accounting` compares the action's accounting records to the verified inputs and outputs. A signature alone cannot prove conservation across asset types.
2. **Per-asset value-balance turnstiles:** The ledger maintains a public balance counter $B_a$ for every asset $a$. Ingress increments $B_a$; egress decrements $B_a$ and rejects any transition where cumulative public outflows would exceed cumulative accounted inflows:

$$B_a^{\text{after}} = B_a^{\text{before}} + \text{inflow}_a - \text{outflow}_a \ge 0$$

(for native `PFT`, fees burned from the shielded value balance count as public outflow from $B_{\text{PFT}}$; non-PFT NAVCoins pay fees in PFT without deducting NAVCoin principal). The turnstile caps worst-case public extraction from a soundness failure at legitimate pool backing. It cannot detect a counterfeit note inside the pool, and a legitimate depositor whose share a counterfeit consumes before the cap binds loses that share; an underflow rejection halts nothing automatically and triggers governed incident response.

**Cold-start privacy limits and selective disclosure.** Cryptographic note hiding does not create statistical anonymity on its own: public turnstile ingress and egress reveal source, destination, asset, amount, and timing, so thin pools offer weak statistical cover until transaction density and batched crossing grow (§1.7). For auditability without exposing master keys, local redacted disclosure packets (`orchard-disclose` / `orchard-disclosure-verify`) prove one decrypted output's chain context, commitment inclusion, nullifier, value, memo, and finality to an auditor or counterparty while omitting spending and full viewing keys. Continuous holder eligibility across shielded transfers of restricted securities requires a separate **shielded eligibility circuit extension** (§2.6, §3.2).

**Authorization boundary and post-quantum private payments.** Inside Asset-Orchard, shielded spends carry randomized RedPallas signatures over a chain-bound action digest; the batch that carries them has no account-level ML-DSA outer envelope. Transparent accounts and consensus block certificates are authorized by post-quantum signatures. Because Asset-Orchard rests on classical elliptic-curve assumptions, historical ciphertexts carry **harvest-now-decrypt-later** exposure and discrete-log soundness breaks could mint counterfeit notes up to the turnstile cap. A separate hash-based payment prototype does not migrate already published ciphertexts or supply multi-asset post-quantum exchange. See `crates/types/src/shielded_bridge_governance.rs` · `ShieldedActionBatch`.

### 1.7 Market design for private exchange (specified batch extension)

Atomic settlement can remove one-sided delivery within a swap and shielded notes conceal individual balances, yet sequential trading still leaks information through observable order-by-order flow. Drawing on frequent batch auctions [2], dark-pool crossing [3], and Penumbra's sealed batch swaps [19], Post Fiat specifies a **sealed frequent batch auction** extension over Asset-Orchard.

During each discrete interval of duration $\tau$, participants submit sealed shielded limit orders (asset pair, limit price, and committed Asset-Orchard note input) to a threshold-encrypted or TEE-sealed batch committee. At window close, compatible buy and sell orders cross internally at a single uniform clearing price $P_{\text{clear}}$—filling the short side completely and the excess side pro rata—and settle atomically inside Asset-Orchard. Unlike continuous order books where sequential orders pay bid-ask spread and move quotes on gross volume $G = \sum_i |X_i|$ [1, 2, 3], unfilled excess either rests unexecuted or routes through an opt-in residual-sweep leg against external liquidity providers, revealing at least the routed portion of the net uncrossed imbalance $N = \sum_i X_i$.

**Netting residual and leakage bounds.** For $n$ independent zero-mean signed orders $X_i$ with variance $\sigma_X^2$ and mean absolute size $\mu_{\text{abs}} = \mathbb{E}|X_i|$, expected gross volume is $\mathbb{E}[G] = n \mu_{\text{abs}}$, while by the central limit theorem $N = \sum_{i=1}^n X_i$ approaches $\mathcal{N}(0, n \sigma_X^2)$ with $\mathbb{E}|N| \approx \sqrt{2/\pi}\,\sigma_X \sqrt{n}$, giving

$$\frac{\mathbb{E}|N|}{\mathbb{E}[G]} \approx \sqrt{\frac{2}{\pi}}\,\frac{\sigma_X}{\mu_{\text{abs}}\sqrt{n}}.$$

Under independently randomized signs and exponential order magnitudes ($\sigma_X^2 = 2\mu_{\text{abs}}^2$), this equals $2 / \sqrt{\pi n}$: roughly **36%** at $n = 10$, **11%** at $n = 100$, and **3.6%** at $n = 1{,}000$ (bounded below by $|2p - 1|$ under persistently directional flow with buy probability $p$, and weakened by heavy-tailed institutional blocks). Under independent equal-variance Gaussian orders of variance $\sigma^2$, the mutual information revealed by the aggregate net $N$ about any single order $X_i$ is

$$I(X_i; N) = \frac{1}{2}\ln\!\left(1 + \frac{1}{n - 1}\right) = \frac{1}{2}\ln\frac{n}{n - 1} \approx \frac{1}{2n}\ \text{nats},$$

falling below $0.01$ nats at $n = 51$. Two limits qualify this bound: a dominant order in a small batch leaks $\frac{1}{2}\ln(1 + \sigma_i^2 / \sum_{k \neq i}\sigma_k^2)$ and splitting across correlated batches can remain linkable, and the published uniform clearing price $P_{\text{clear}}$ conveys directional information beyond $N$. Selecting $\tau$ balances netting depth—improving with order arrival rate $\alpha$ as $(\alpha \tau)^{-1/2}$—against resting price-drift exposure scaling with fundamental asset volatility $\sigma_F$ as $\sigma_F \tau^{1/2}$: active or volatile pairs clear over shorter windows, whereas thinner, lower-volatility pairs justify longer crossing intervals. Implementing this extension requires an independently audited sealed-order committee.

**Selection changes the result.** In Kyle's model [1], order flow affects the market maker's conditional estimate of value. An optional external sweep can select disproportionately informed orders. Estimate price impact and post-fill returns separately for crossed, unmatched and routed orders. Condition on participation, correlated parent orders and quote age. Require committed quotes, a price limit and explicit no-fill behavior before routing. The equations above model independent flow. They give no execution guarantee or privacy bound for an adversarial batch.

### 1.8 Authority-validated consensus, native PFT, and validator incentives

A native fee asset removes a bridge dependency from metering. Fee treatment depends on activation and transaction class. See `crates/node/src/block_replay_wallet.rs` · `native_pft_fee_burn_total` and `crates/node/src/tests/external_lane_export_tests.rs` · `external_lane_export_in_a_block_burns_the_fee_only_after_fee_activation`. Resource accounting is separate. `crates/types/src/pq_proof_quota.rs` · `PqBlockMeter::charge` accounts against a configured quota.

**Validator participation and coalition deterrence.** Let validator $i$ incur annual operating cost $C_i$ (bare-metal servers, multi-region bandwidth, isolated signing hardware, and security operations) and derive direct institutional utility $U_i$ (deterministic settlement for its own products, direct reserve-proof verification, reduced reconciliation overhead, and franchise value). Because fee burn funds no validator directly, participation is rational only when $U_i > C_i$; otherwise free-riding is the default equilibrium. Natural validator operators are therefore regulated fund administrators, qualified custodians, NAVCoin issuers, prime market makers, and exchange venues whose commercial surplus exceeds $C_i$.

Without stake slashing, Byzantine coalition deterrence relies on accountable external stakes. A coalition $C$ over an influence window $W$ is deterred when attack gain $G_C(W)$ remains below franchise loss $L_C(W)$, probability-weighted legal and reputational accountability $p_C(W) A_C(W)$, and execution cost $E_C(W)$:

$$G_C(W) < L_C(W) + p_C(W)\,A_C(W) + E_C(W).$$

Individual break-even says nothing about correlated coalitions: shared cloud infrastructure, common custody vendors, or common corporate ownership can align otherwise honest operators. Assess organizational control and infrastructure diversity independently of key count.

### 1.9 The chain of authority: Consensus v2 and Cobalt governance

Two distinct quorum layers separate **block ordering** from **validator-set governance**.

**Block finality (Consensus v2).** For an active committee of $n$ validators tolerating $f$ Byzantine faults,

$$f = \left\lfloor \frac{n - 1}{3} \right\rfloor, \qquad q = \left\lfloor \frac{2n}{3} \right\rfloor + 1, \qquad 2q - n > f \quad \forall n \ge 1.$$

Two such quorums intersect in at least one honest validator under that fault budget. This is a counting argument. Safety across views also depends on voting rules, durable state and valid justification certificates. The [validator specification](specs/validator-service-and-signer-v1.md) describes prepare, precommit and timeout authorization. The isolated signer enforces phase and round restrictions. The node remains responsible for block agreement and cross-view lock checks.

**Validator trust governance.** The Cobalt subset model is separate from block ordering. Under **Cobalt** trust-graph governance [5], a trust view declares essential subsets; every subset $S$ of size $n_S$, fault budget $t_S$, and threshold $q_S$ must satisfy

$$t_S < 2q_S - n_S, \qquad 2t_S < q_S,$$

so two threshold sets drawn from the same subset share an honest member under the declared fault budget. No threshold set in that subset is majority-Byzantine.

A transition from an old registry to a new registry in the safety-witness model must also pass a **cross-registry intersection check**. Let $\beta$ bound the union of distinct Byzantine identities across the transition's full influence window. For every covered old subset $S_o$ and new subset $S_n$ with shared validators $C_{on}$ counted by validator identifier across both registries,

$$I_{on} = \max\big(0,\ |C_{on}| - (|S_o| - q_o) - (|S_n| - q_n)\big) > \beta.$$

Local validity alone is insufficient—and the bound directly constrains how aggressively a committee may rotate in one step. Take an old subset $\{A,\dots,G\}$ and a new subset $\{A, B, H,\dots,L\}$, each with $n_S = 7$, $q_S = 5$, and $t_S = 2$. Both pass locally, yet with $|C_{on}| = 2$, $I_{on} = \max(0, 2 - 2 - 2) = 0$ (old quorum $\{C, D, E, F, G\}$ and new quorum $\{H, I, J, K, L\}$ share zero members). Even swapping one member ($|C_{on}| = 6$) at $q_S = 5$ gives $I_{on} = 6 - 2 - 2 = 2$: that passes when $\beta = 1$ ($2 > 1$), but fails closed when $\beta = 2$ ($2 \not> 2$).

This example tests a single inequality. Raising the threshold to six would require six available members and could stall with two unavailable. A staged expansion requires a fresh check at each step. The checker compares validator identifiers, so stable identity and independent control across the window need separate evidence. The example proves neither full Cobalt linkage nor eventual activation.

`crates/consensus_cobalt/src/trust_graph_governance.rs` · `verify_cobalt_safety_witness` checks roots, parent, activation height, cover and configured challenge clearance. `internal_validation.rs` · `safety_witness_intersections` computes the bound. A passing witness cannot force an incumbent quorum to sign its own replacement. In `rbc_abba_mvba.rs`, `abba_common_coin` rejects both deterministic test randomness and the unauthenticated signed beacon in live mode. The test `unauthenticated_signed_beacon_cannot_select_a_live_coin` in `tests.rs` confirms that limit. Live asynchronous progress would need authenticated common randomness, an availability argument and evidence for transition timing and agreement. The node's separate profile approval path is described in the validator specification, §7.3.

### 1.10 Dual settlement lanes and post-quantum network architecture

**FastPay.** A signed order, a certificate, an apply acknowledgement and a finalized ledger effect answer different questions. `crates/execution/src/owned_transfer_recovery.rs` separates `resolve_fastpay_order_committee`, `verify_fastpay_apply_ack_v1` and `verify_fastpay_fence_status_quorum_ml_dsa_v2`. Acknowledge the exact order and committee epoch. On a stale replica, recover the missing evidence and recheck the input versions against the current fence before treating the output as spendable. For ordered settlement, verify the finalized effect. One network round trip cannot establish every step.

Where recovery v2 is active, `execute_fastpay_recovery_decision_v2` checks height, owner and domain. A selected reveal applies the certificate. A cancellation cannot override an overlapping reveal and requires cancellation attestations. Missing evidence can delay resolution across a committee change. Budget for inclusion, fees and verification capacity. Asset-specific admission can still reject a destination, as `crates/execution/src/train_a_regression_tests.rs` · `fastlane_deposit_checks_the_destination_through_the_asset_gate` illustrates. This differs from an unconditional asynchronous credit.

**FastSwap.** `crates/execution/src/fastswap_decision.rs` · `FastSwapDecisionMachineV1::accept_precommit_qc` checks a certified round, swap ID, effects digest and lock. `accept_decision_qc` requires a matching locked decision and rejects a conflicting terminal value. `objective_cancel_valid` uses dual-owner abort or finalized primary height strictly beyond expiry. A missing vote does not prove no certificate exists. See `terminal_decision_cannot_change` and `cancellation_uses_primary_height_not_wall_clock`.

**Authority and transport.** The root profile separates SLH-DSA roots from appointed operational keys. Legacy signing also exists. `crates/node/src/transport_session.rs` · `initiate` and `accept` use an ephemeral ML-KEM-1024 exchange. `HelloMode::parse` defaults to v1 link authentication. The v2 hello uses the vote key. Only `v2-only` rejects v1. `directional_records_bind_sequence_and_transcript` tests the record boundary. See the [wallet key profiles](specs/wallet-v1.md) for custody and recovery limits.

For sizing, `crates/types/src/fastpay_recovery_types.rs` sets
`MAX_FASTPAY_RECOVERY_REVEALS` to 4,096 and `MAX_FASTPAY_VERSION_FENCES` to 65,536.
The same file distinguishes `FASTPAY_PROFILE_INPUT_CAP` (16) from
`FASTPAY_COMPACT_INPUT_CAP` (64). Its compact filing example fits 17 of 25
votes at 64 inputs within 131,072 bytes. Adding all 25 votes exceeds that
budget. Check the selected profile and encoded evidence before promising
that a particular recovery can be filed.

### 1.11 Post-quantum security perimeter

The algorithm table describes selected profiles. A post-quantum account signature cannot strengthen another subsystem's proof or erase a recorded ciphertext.

| Protocol Surface | Cryptographic Primitive | Post-Quantum Status | Isolation / Upgrade Boundary |
|---|---|---|---|
| Root accounts, validator roots, governance council | `SLH-DSA-SHA2-256s` (FIPS 205) | **Post-quantum (hash-based, Level 5)** | Minimal assumptions; rotates compromised operational keys. |
| Account txs, Consensus v2 votes, FastPay/FastSwap certs | `ML-DSA-87` (FIPS 204) | **Post-quantum (lattice, Level 5)** | Bounded by explicit verification-unit and certificate-size budgets. |
| Validator peer transport & encrypted off-chain pointers | `ML-KEM-1024` (FIPS 203) / X-Wing [16] | **Post-quantum (Level 5 / hybrid)** | Static [message envelopes](specs/message-protocol-v1.md) lack forward secrecy after recipient-key compromise. |
| Hash-based private payment pool | Binius [10] + `ML-KEM-1024` + one-time `ML-DSA` | **Post-quantum (hash-based ZK)** | Single-asset shielded pool; separate research profile (non-production, unaudited). |
| Multi-asset confidential exchange (Asset-Orchard) | Halo 2 [8], RedPallas, Sinsemilla/Poseidon [9] | **Classical** | Public per-asset turnstile caps extraction; previously copied ciphertexts remain exposed even after migration. |
| Reserve & cross-chain bridge proofs | SP1 zkVM (Plonky3 STARK → Groth16) | **Classical outer wrapper** | Inherits Groth16 trusted setup; a replacement wrapper requires review and activation. |

---


## Part 2 — Institutional Buy-Side Business Case

### 2.1 Why enter through the buy side

An asset manager repeatedly reconciles investor claims, custody records, valuation and settlement. A reusable reserve interface could reduce repeated integrations across funds. Its value depends on the cost of maintaining independent data sources, handling disputed statements and giving each investor a credible exit.

### 2.2 Phased issuer capability: core protocol versus extensions

The existing paths support profile-specific valuation proofs, transfer checks and bilateral exchange. A sponsor still needs independent evidence for its chosen custody, price and liquidity policies. Restricted secondary trading would require enforceable eligibility at each relevant transfer. A sealed auction and post-quantum multi-asset exchange remain proposed extensions.

### 2.3 One holder's lifecycle

Consider an allocator evaluating the illustrative fund in §1.5.

1. **Funding.** Identify the source vault, receipt and backing series. Wait for the destination credit before considering a subscription funded.
2. **Subscription.** Verify the valuation cutoff, issuance capacity, allocated backing, units and spread against the selected profile. Check the finalized receipt independently of the quote.
3. **Holding.** Reconcile the position with the issuer's register. For private exchange, determine which information a counterparty or auditor can verify and what remains hidden.
4. **Exit.** Compare the available secondary bid with primary proceeds after fees and delay. Model a closed primary route and a failed external settlement separately.

### 2.4 Revenue, proving costs, and PFT monetary governance

The model treats burned transaction fees separately from issuer revenue. A NAVCoin issuer earns strictly from its published product terms—primary-market spreads ($m_I, m_R$) and optional deterministic management or performance fees (`NavFeeSchedule`).

Take a reference spread schedule of 50 bps on subscription ($m_I = 10050/10000$) and 5 bps on redemption ($m_R = 9995/10000$), both custodied outside reserve assets. For subscription principal $Q_I$ and redemption principal $Q_R$ in a period, gross spread revenue before rounding is

$$R_{\text{spread}} = 0.005\,Q_I + 0.0005\,Q_R,$$

generating **$5{,}500$ in gross spread per $1 million of round-trip primary volume**. This is fee arithmetic, not a volume forecast. It also captures a direct market-structure trade-off: a 55 bps round-trip primary spread sets at least a 55 bps no-arbitrage band around verified NAV (§1.4) before bridge or settlement costs. Liquid, tight-tracking products (such as treasury or index wrappers) therefore require narrower primary spreads (10–25 bps) paired with recurring AUM fees, whereas higher-friction alternative strategies can support wider spreads.

**Cost sensitivity.** Compare revenue with custody, legal administration, data licensing, proving, witness retention, settlement and reconciliation costs. Measure each proving and verification path on the target hardware. A local proof time cannot establish the cost of running an independent observer network.

**Fee risk.** An amount fixed in PFT has a variable cost in dollars. A policy targeting a dollar budget would require an explicit price source, change limits and governance. No stable dollar cost is assumed.

### 2.5 Why a dedicated ledger: balanced comparison against incumbents

| Decision | Evidence needed from Post Fiat | Comparison with an existing platform |
| --- | --- | --- |
| Issuance | Rebuild NAV inputs and reconcile every liability class | Compare operational exceptions and audit scope for the same portfolio. |
| Settlement | Measure certification, application, ordered inclusion and recovery separately | Compare time to the same usable, irreversible claim. |
| Privacy | Test source linkage and disclosure under realistic traffic | Include what operators and counterparties can infer. |
| Adoption | Verify market depth, independent operators and supported custody devices | Compare realized execution costs and exit capacity at the intended size. |

### 2.6 Legal wrapper, transfer-agent rules, and selective disclosure

An issuer must establish the holder's enforceable rights, custody arrangements and redemption process outside the ledger. An authenticated transaction does not identify the beneficial owner.

1. **Eligibility.** `crates/execution/src/issued_asset_ledger_helpers.rs` · `asset_gate` applies ledger policy. The [identity flag](specs/identity-flag-pipeline-spec-20261023.md) is shadow evidence. A trust line or absence of a flag cannot verify a real-world identity.
2. **Disclosure.** Agree on the claim, proof, audience and retention period. A disclosure about one note cannot establish completeness of a portfolio.
3. **Restricted instruments.** A future shielded eligibility proof would need current issuer authorization, revocation handling and transaction binding. An ingress check alone cannot enforce continuing eligibility.

### 2.7 Risks that define the claim

A NAVCoin's risks define the financial claim itself:

- **Source, observer, and enclave custody risk:** A broker or custodian can misreport positions, omit off-balance-sheet encumbrances, or enter insolvency; issuer–observer collusion can defeat same-statement fraud challenges; Class C illiquid valuations cannot be objectively falsified on-chain; and off-chain TEE attestation relies on AWS Nitro as a single-vendor hardware root of trust.
- **Fail-closed liquidity risk:** Halted proving, successful fraud challenges, or expired snapshots fail closed on primary operations to prevent dilution, which can temporarily trap holders until governed recovery or legal redemption resolves.
- **Cryptography.** Loss of classical proof soundness and disclosure of retained ciphertext are different failure modes. Changing future keys cannot repair a historical disclosure.
- **Governance.** A captured or unavailable committee can impede its own replacement. Independence must be established outside a validator-ID intersection check.

## Part 3 — Cryptographic Parameter Schedule and Maturity Ledger

### 3.1 Cryptographic parameter schedule

| Function | Algorithm / Standard | Public Key | Signature / Ciphertext | Role in Protocol |
|---|---|---|---|---|
| Root & governance signing | `SLH-DSA-SHA2-256s` (NIST FIPS 205 [15]) | 64 B | 29,792 B | Cold root authority, recovery, and validator identity anchor. |
| Account, vote & fast-lane signing | `ML-DSA-87` (NIST FIPS 204 [14]) | 2,592 B | 4,627 B | NIST Level 5; domain-separated contexts across tx, vote, and bridge domains. |
| Peer link key encapsulation | `ML-KEM-1024` (NIST FIPS 203 [13]) | 1,568 B | 1,568 B | Persistent validator sessions amortized across rounds. |
| Off-chain encrypted message pointers | X-Wing (`ML-KEM-768` + `X25519`) [16] + AEAD | 1,216 B | 1,120 B | Hybrid post-quantum key wrapping for encrypted off-chain protocol pointers. |
| Multi-asset confidential exchange | Halo 2 [8], RedPallas, Sinsemilla/Poseidon [9] | 32 B (rk) | 64 B (RedPallas) | Typed Asset-Orchard notes; per-asset public value-balance turnstile. |
| Post-quantum private payments | Binius [10] + `ML-KEM-1024` + one-time `ML-DSA` | 1,568 B / 2,592 B | Hash-based STARK | Single-asset shielded pool; research profile. |
| Reserve & bridge proof verifier | SP1 zkVM (Plonky3 STARK → Groth16) | Profile VK hash | Profile-dependent | Deterministic public-values ABI verified inside consensus execution (one-time Groth16 setup). |

**Quorum bandwidth arithmetic.** Under `ML-DSA-87` (4,627 B per signature), a Byzantine quorum for a 7-validator committee ($q = 5$) carries $5 \times 4{,}627 = 23{,}135\text{ B}$ of raw signature bytes per certificate; for a 25-validator committee ($q = 17$), a single quorum certificate carries $17 \times 4{,}627 = 78{,}659\text{ B}$ before framing. `crates/types/src/compact_vote.rs` · `CompactVoteSet` retains individual signatures. `CompactVoteDecodePolicy::max_encoded_bytes` budgets a header plus a capped number of records. The tests `profile_cap_changes_only_at_v2` and `preallocation_and_slot_checks` cover decoder limits. Compact encoding does not make the signature cost constant. Include framing, retransmission and verification in capacity measurements.

### 3.2 Protocol scope, verification boundaries, and maturity ledger

These checks identify source behavior. Activation, running verifier keys, audit coverage and operational capacity require separate evidence. Paths in the following table are relative to `crates/`.

| Question | Code and focused regression | Remaining limit |
| --- | --- | --- |
| Does a valuation refer to the intended state? | `execution/src/nav_sp1_verifier.rs` · `validate_nav_reserve_public_values_context_v2`, `verify_nav_reserve_sp1_groth16`. `execution/src/market_nav_execution_tests.rs` · `ar07_wrong_supply_fails_closed`, `ar07_stale_proof_fails_closed` | A committed input set may omit an external liability. |
| Does accounting treat the same claim consistently? | `execution/src/nav_overlay.rs` · `issued`, `nav_subscription_reserve_overlay_v2`. `execution/src/navcoin_vault_safety_tests.rs` · `split_redemption_cannot_extract_rounding_atoms_after_activation` | Check activation and denominator coverage for each profile. |
| Can a receipt be reused? | `execution/src/nav_vault_asset_execution.rs` · `apply_vault_bridge_nav_subscription_allocate_with_compatibility`. `execution/src/market_nav_execution_tests.rs` · `nav_subscription_vault_bridge_consumes_counted_receipt_allocation_once` | Local allocation cannot detect a pledge outside the ledger. |
| Can fast-lane evidence survive a membership change? | `execution/src/owned_transfer_recovery.rs` · `governed_committee_rotation_preserves_old_recovery_and_fences_overlap`. `execution/src/fastpay_recovery_v2_tests.rs` · `cancel_waits_while_two_committees_can_certify_the_inputs` | Safety can require waiting for multiple committees. |
| What does a rotation witness establish? | `consensus_cobalt/src/tests.rs` · `cobalt_quorum_overlap_property_matches_minimum_possible_quorum_intersection`, `cobalt_safety_witness_rejects_rotation_without_honest_quorum_overlap` | The supplied fault budget and continuity of control remain assumptions. |
| What does a shielded spend disclose? | `privacy_orchard/src/asset_orchard.rs` · `private_egress_action_serialization_does_not_disclose_note_opening`. `types/src/shielded_bridge_governance.rs` · `ShieldedActionBatch` | Amount, timing and other public fields can identify activity. |

## References

1. **Albert S. Kyle** (1985). "Continuous Auctions and Insider Trading." *Econometrica*, 53(6), 1315–1335.
2. **Eric Budish, Peter Cramton, and John Shim** (2015). "The High-Frequency Trading Arms Race: Frequent Batch Auctions as a Market Design Response." *Quarterly Journal of Economics*, 130(4), 1547–1621.
3. **Haoxiang Zhu** (2014). "Do Dark Pools Harm Price Discovery?" *Review of Financial Studies*, 27(3), 747–789.
4. **Bank for International Settlements** (2022). *FX Settlement Risk: An Unsettled Issue* (BIS Quarterly Review, December 2022, Triennial Central Bank Survey). [bis.org](https://www.bis.org/).
5. **Ethan MacBrough** (2018). "Cobalt: BFT Governance in Open Networks." *arXiv:1802.07240*. [arxiv.org/abs/1802.07240](https://arxiv.org/abs/1802.07240).
6. **Mathieu Baudet, George Danezis, and Alberto Sonnino** (2020). "FastPay: High-Performance Byzantine Fault Tolerant Settlement." *ACM Advances in Financial Technologies (AFT '20)*.
7. **Eli Ben-Sasson, Alessandro Chiesa, Christina Garman, Matthew Green, Ian Miers, Eran Tromer, and Madars Virza** (2014). "Zerocash: Decentralized Anonymous Payments from Bitcoin." *IEEE Symposium on Security and Privacy (S&P)*.
8. **Electric Coin Company** (2020–2024). *The Halo 2 Book* (PLONKish arithmetization over Pasta curves, building on Sean Bowe, Jack Grigg, and Daira Hopwood, "Recursive Proof Composition without a Trusted Setup," *IACR ePrint 2019/1021*). [zcash.github.io/halo2](https://zcash.github.io/halo2/).
9. **Zcash Improvement Proposal 224** (2022). *Orchard Shielded Protocol*. [zips.z.cash/zip-0224](https://zips.z.cash/zip-0224).
10. **Benjamin E. Diamond and Jim Posen** (2023). "Succinct Arguments over Towers of Binary Fields (Binius)." *IACR ePrint 2023/1784*.
11. **Gaby G. Dagher, Benedikt Bünz, Joseph Bonneau, Jeremy Clark, and Dan Boneh** (2015). "Provisions: Privacy-Preserving Proofs of Solvency for Bitcoin Exchanges." *ACM CCS*.
12. **Fan Zhang, Deepak Maram, Harjasleen Malvai, Steven Goldfeder, and Ari Juels** (2020). "DECO: Liberating Web Data Using Decentralized Oracles for TLS." *ACM CCS*.
13. **NIST FIPS 203** (2024). *Module-Lattice-Based Key-Encapsulation Mechanism Standard (ML-KEM)*. [csrc.nist.gov/pubs/fips/203/final](https://csrc.nist.gov/pubs/fips/203/final).
14. **NIST FIPS 204** (2024). *Module-Lattice-Based Digital Signature Standard (ML-DSA)*. [csrc.nist.gov/pubs/fips/204/final](https://csrc.nist.gov/pubs/fips/204/final).
15. **NIST FIPS 205** (2024). *Stateless Hash-Based Digital Signature Standard (SLH-DSA)*. [csrc.nist.gov/pubs/fips/205/final](https://csrc.nist.gov/pubs/fips/205/final).
16. **Deirdre Connolly, Peter Schwabe, and Bas Westerbaan** (2024). *X-Wing: General-Purpose Hybrid Post-Quantum KEM*. IETF CFRG Internet-Draft.
17. **Zcash Improvement Proposals 226 & 227** (2023). *Transfer and Burn of Zcash Shielded Assets / Issuance of Zcash Shielded Assets*. [zips.z.cash](https://zips.z.cash/).
18. **Namada** (2023). *Multi-Asset Shielded Pool (MASP) Specification*. [specs.namada.net](https://specs.namada.net/).
19. **Penumbra** (2023). *Penumbra Protocol Specification: Shielded Pool and Batch Swaps*. [protocol.penumbra.zone](https://protocol.penumbra.zone/).
20. **SWIFT** (2024). *Tokenised Asset and Deposit Settlement Interoperability Initiatives*. [swift.com](https://www.swift.com/).
21. **Hyperliquid** (2025). *HIP-3: Builder-Deployed Perpetuals*. [hyperliquid.gitbook.io](https://hyperliquid.gitbook.io/).

## Appendix: Academic Literature & Standards

1. [FastPay: High-Performance Byzantine Fault Tolerant Settlement](https://arxiv.org/pdf/2003.11506) — Mathieu Baudet, George Danezis, Alberto Sonnino (2020).
2. [Cobalt: BFT Governance in Open Networks](https://arxiv.org/pdf/1802.07240) — Ethan MacBrough (2018).
3. [Provisions: Privacy-Preserving Proofs of Solvency for Bitcoin Exchanges](https://eprint.iacr.org/2015/1008) — Gaby G. Dagher, Benedikt Bunz, Joseph Bonneau, Jeremy Clark, Dan Boneh (2015).
4. [Ethereum Foundation Post-Quantum Roadmap](https://pq.ethereum.org/) — Ethereum Foundation Post-Quantum Research (2025).
5. [Continuous Auctions and Insider Trading](https://www.jstor.org/stable/1913210) — Albert S. Kyle (1985).

| Paper invariant | Post Fiat design | Code location | Honest gap |
| --- | --- | --- | --- |
| [1] A single-owner transfer needs exclusive authorization, replay protection and a path to redemption | Distinguish apply acknowledgements from ordered recovery and version fencing | `crates/execution/src/owned_transfer_recovery.rs` · `execute_fastpay_recovery_decision_v2` | Eligibility, inclusion, committee availability and capacity can delay spendability |
| [2] Local subset thresholds and honest linkage protect agreement | Check the declared cover and cross-registry minimum intersection | `validate_essential_subset`, `verify_cobalt_safety_witness` and `safety_witness_intersections` | No proof of independent operators or live ABBA common randomness |
| [3] Solvency relates controlled assets to included liabilities | Verify the submitted reserve context and supply | `crates/execution/src/nav_sp1_verifier.rs` · `validate_nav_reserve_public_values_context_v2` | No universal creditor inclusion or cross-issuer disjointness proof |
| [4] Migration must cover each vulnerable primitive and operational dependency | Separate account, transport, proof and note assumptions | `crates/node/src/transport_session.rs` and `crates/types/src/compact_vote.rs` | Classical Orchard and Groth16 remain. Device support and archive confidentiality require separate review |
| [5] Informed trading affects price via observed order flow | Model net imbalance and adverse selection in §1.7 | `crates/privacy_orchard/src/verify.rs` · `verify_serialized_asset_orchard_swap_action_for_execution` | Bilateral verification supplies no batch matcher, measured price impact or guaranteed liquidity |
