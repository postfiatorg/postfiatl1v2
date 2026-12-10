# Post Fiat: A Buy-Side Internet of Value

### NAVCoins, verifiable value, and confidential exchange on an authority-validated ledger

---

## Abstract

Institutional capital markets run on three questions that today live in separate silos: what backs a financial claim, how many claims share that backing, and how holders can exchange exposure without broadcasting their positions to the market. Traditional fund administration answers the first two through periodic off-chain reconciliation; dark pools and bilateral OTC desks attempt the third by sacrificing shared verifiability.

Post Fiat unifies all three inside one ledger architecture. Its financial primitive is the **NAVCoin**: a floating-value unit whose asset exposure, valuation methodology, custody perimeter, global supply, and settlement representation are separated into independently inspectable ledger objects. Before a NAVCoin epoch finalizes, validators verify a cryptographic reserve proof over attested holdings and liabilities. Primary subscriptions and redemptions execute strictly against that finalized state, while confidential exchanges between two instruments settle privately in one atomic transition under public per-asset pool conservation.

The ledger belongs to the authority-validated category—known institutional validators, deterministic Byzantine Fault Tolerant (BFT) finality, a fixed-supply native asset (100 billion PFT), transaction fee burn, and zero validator block subsidy—and extends it along four architectural axes:

1. **Verifiable reserve-gated issuance:** Execution enforces mark-to-market NAV rounding toward the reserve, liquidity-composition gates, cohort-segregated redemption queues, bonded fraud-challenge windows, and cross-representation supply conservation.
2. **Confidential multi-asset exchange:** **Asset-Orchard** (a typed-asset extension of Zcash Orchard) supports jointly constructed atomic two-leg shielded swaps, public per-asset conservation turnstiles, and selective audit disclosure, paired with a separate hash-based post-quantum private-payment pool.
3. **Dual-lane settlement:** Ordered blocks run a two-phase BFT protocol (**Consensus v2**) with an isolated signer enforcing cross-phase view monotonicity. Once balances are funded into fast-lane accounts, single-owner payments (**FastPay**) confirm in one committee round trip and two-party swaps (**FastSwap**) settle off the block critical path with deterministic ordered recovery.
4. **Protocol-governed validators and post-quantum keys from inception:** Validator transitions are ratified on-chain via **Cobalt** trust-graph governance and cross-registry quorum-intersection checks, while accounts, validators, governance, and peer links use a two-tier NIST post-quantum cryptographic stack from genesis.

This is an architectural whitepaper specifying the protocol design, mathematical invariants, source-trust boundaries, and institutional economics that Post Fiat is built to enforce. Components that remain specified extensions—the sealed shielded batch matcher, per-spend shielded eligibility circuits for restricted securities, and multi-asset post-quantum shielded swaps—are marked explicitly throughout and summarized in Part 3. No subsystem has yet undergone an independent external security audit, and the current multi-continent testnet is Foundation-operated.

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

Ledger execution enforces the accounting identities connecting these four layers and gates issuance strictly on verified state. Custodian solvency, undisclosed off-balance-sheet liabilities, and legal recovery in insolvency lie outside what any cryptographic proof establishes; they remain credit and legal inputs that the market must price, and the protocol surfaces them explicitly.

Two asset classes operate on the ledger. **Native PFT** has a fixed genesis supply of 100 billion units; every native fee burns, no validator block subsidy exists, and PFT meters block space, proof verification, and fast-lane anchoring (§1.8). **NAVCoins** are issued under issuer-registered profiles whose valuation epochs, primary spreads, optional deterministic fee schedules, and supply rules are enforced natively by execution.

### 1.2 NAV, liquidity-composition gates, and primary-market arithmetic

Fix a NAVCoin instance and an integer valuation unit $u$ (such as USD at $10^6$ or $10^8$ valuation atoms per unit). At epoch $t$, the registered profile observes holdings $j$ with quantities $q_j$ and market marks $p_j$, net of disclosed liabilities $L_t$. Because applying valuation haircuts $h_j < 1$ directly to *primary subscription and redemption pricing* would systematically transfer wealth between transacting and continuing holders, Post Fiat separates **mark-to-market pricing NAV** from a **haircut-weighted liquidity and asset-quality value**:

$$V_t^{\text{NAV}} = \sum_j q_j\,p_j - L_t, \qquad \mathrm{NAV}_t = \frac{V_t^{\text{NAV}}}{S_t} \quad (S_t > 0), \qquad V_t^{\text{liq}} = \sum_j h_j\,q_j\,p_j - L_t \quad (h_j \in [0, 1]),$$

where $S_t$ is the **valid global economic supply**: every live claim on the reserve across every settlement representation, counted once. When $S_t = 0$, an explicit genesis opening rule mints the initial tranche against the first finalized reserve proof.

In integer arithmetic over pricing net-asset atoms $v_t$, token atoms $s_t$, unit scale $u$, and epoch NAV $n_t$, strict profiles enforce the integer floor $n_t = \lfloor v_t u / s_t \rfloor$ (which satisfies $v_t u \ge s_t n_t$ by construction). Because a floating-NAV pro-rata claim is arithmetically consistent for any supplied denominator, the load-bearing integrity requirement is binding $s_t$ to authenticated global supply records independently of asset valuation so an understated $s_t$ cannot inflate $n_t$.

**Liquidity and asset-quality composition gate.** While $V_t^{\text{NAV}}$ sets primary pricing, $V_t^{\text{liq}}$ enforces a **liquidity and asset-quality floor** $\rho_{\min} \in (0, 1)$ registered per profile (strictly between the non-cash haircut $h$ and $1$ for cash). Execution verifies $V^{\text{liq}} \ge \rho_{\min}\,V^{\text{NAV}}$ on every state transition that changes reserve composition:

- *In-kind subscription cap:* An in-kind subscription delivers non-cash assets into custody first, is attested in the next NAV epoch alongside the subscriber's binding order receipt, and mints units only if adding market value $\Delta$ with haircut $h < \rho_{\min}$ satisfies

$$V_t^{\text{liq}} + h\,\Delta \ge \rho_{\min}\big(V_t^{\text{NAV}} + \Delta\big) \iff \Delta \le \Delta_{\max} = \frac{V_t^{\text{liq}} - \rho_{\min}\,V_t^{\text{NAV}}}{\rho_{\min} - h}.$$

- *Instant cash-redemption cap:* An instant cash redemption removes $r$ in valuation atoms ($h_{\text{cash}} = 1$) from both $V^{\text{liq}}$ and $V^{\text{NAV}}$, capping cumulative instant cash outflows within an epoch at

$$V_t^{\text{liq}} - r \ge \rho_{\min}\big(V_t^{\text{NAV}} - r\big) \iff r \le r_{\max} = \frac{V_t^{\text{liq}} - \rho_{\min}\,V_t^{\text{NAV}}}{1 - \rho_{\min}}.$$

For a portfolio holding $E$ in non-cash assets (haircut $h$), cash $C$ ($h_{\text{cash}} = 1$), and liabilities $L$, the liquidity ratio obeys

$$\frac{V_t^{\text{liq}}}{V_t^{\text{NAV}}} = \frac{h E + C - L}{E + C - L} = h + \frac{(1 - h)(C - L)}{E + C - L}.$$

When the fund holds net positive cash ($C > L$), draining cash via instant redemptions, growing liabilities, or expanding non-cash exposure drives the ratio toward $\rho_{\min}$; when the fund is net leveraged ($C < L$), a mark-to-market decline in $E$ shrinks the denominator and drives the ratio down. Once $r_{\max}$ is reached or $V_t^{\text{liq}} < \rho_{\min}\,V_t^{\text{NAV}}$, execution disables instant cash-sleeve redemptions and routes subsequent redemptions into cohort-segregated queued liquidation (§1.3).

**Freshness and dilution.** Valuation lag creates an exact wealth transfer. Suppose $S$ units back current net assets $S N^*$ while the active epoch permits subscriptions at an earlier finalized value $\bar{N}$. Issuing $x$ units against $x \bar{N}$ of principal yields

$$N_{\text{after}} = \frac{S N^* + x \bar{N}}{S + x}, \qquad N_{\text{after}} - N^* = \frac{x(\bar{N} - N^*)}{S + x}.$$

When the reserve appreciates ($\bar{N} < N^*$), the subscriber dilutes existing holders by $S x (N^* - \bar{N}) / (S + x)$ in aggregate—exactly matching the subscriber's gain. Symmetrically, when the reserve falls ($\bar{N} > N^*$), a redeemer extracts value from remaining holders. Every NAVCoin profile therefore enforces three temporal limits: a maximum snapshot age at submission, a deterministic fraud-challenge window (§1.5) before a verified packet activates, and a maximum epoch staleness horizon after which primary subscriptions and redemptions fail closed.

**Directional rounding.** Primary-market arithmetic rounds strictly toward the reserve. For $x$ token atoms subscribed at finalized pre-inflow value $n_t$ with subscription multiplier $m_I \ge 1$,

$$\text{base} = \left\lceil \frac{x\,n_t}{u} \right\rceil, \qquad \text{due} = \lceil \text{base} \cdot m_I \rceil, \qquad \text{fee} = \text{due} - \text{base},$$

all in valuation atoms. Redemption with multiplier $m_R \le 1$ uses integer floors: $\text{base} = \lfloor x n_t / u \rfloor$ and $\text{out} = \lfloor \text{base} \cdot m_R \rfloor$. Spread fees are custodied outside reserve assets so fee collection leaves NAV invariant while rounding residuals accrue to existing holders.

### 1.3 Supply perimeter, cohort-segregated redemptions, and the cash leg

Three balance-sheet transitions are strictly separated:

- A **primary subscription** moves counted settlement cash or verified in-kind assets into the reserve and mints units ($v \leftarrow v + \text{base},\ s \leftarrow s + x$).
- A **primary redemption** burns units and releases cash ($v \leftarrow v - \text{base},\ s \leftarrow s - x$). For off-chain-custodied reserves, instant redemptions draw first from a dedicated on-chain cash sleeve up to the epoch's post-redemption liquidity cap $r_{\max}$ (§1.2). Because instant redeemers exit in cash at mark-to-market NAV while later redeemers enter queued liquidation, a naive cash sleeve creates a classic open-end fund **first-mover advantage**. Profiles address this in two ways: (a) calibrating the instant-redemption multiplier $m_R < 1$ as an explicit anti-dilution buffer covering expected portfolio liquidation costs, or (b) setting $r_{\max} = 0$ for illiquid strategies so *all* redemptions route through the **cohort-segregated redemption queue**:
  1. *Escrow lock:* The redeeming cohort's $x_q$ units lock inside a redemption escrow within $s_{\text{native}}$ (keeping $s_{\text{authorized}}$ unchanged).
  2. *Segregated liquidation:* Pricing queued redemptions at a fund-wide post-liquidation NAV would spread liquidation slippage pro rata across continuing holders. Instead, the custodian liquidates a pro-rata slice for the cohort and settles strictly against **net realized liquidation proceeds** $P_{\text{realized}}$ (equivalently deducting a cohort-specific anti-dilution charge equal to realized slippage).
  3. *Worked slippage example:* Suppose $x_q = 10{,}000$ units (10% of $S_t = 100{,}000$ units at $100.00$ NAV) enter queued liquidation, and selling $1{,}000{,}000$ of marked equities yields $P_{\text{realized}} = \$990{,}000$ net of $10{,}000$ in slippage. Under fund-wide post-liquidation NAV, continuing holders would absorb $9{,}000$ (90%) of that slippage ($99.90$ NAV). Under cohort-segregated proceeds, the redeeming cohort receives **$99.00/unit** ($990{,}000$ total) upon burning $x_q$, while the remaining $90{,}000$ units keep their exact **$9{,}000{,}000 / 90{,}000 = \$100.00$ NAV**. If settlement fails within the profile's timeout, the escrow unlocks back to spendable $s_{\text{native}}$ without altering authorized supply.
- A **secondary exchange** (order-book fill, FastSwap, or confidential Asset-Orchard swap) transfers ownership while leaving $v$ and $s$ unchanged. Market marks, income, and expenses move $v$ alone.

Moving a claim across settlement representations changes its location without changing total claims. Authorized economic supply partitions into four disjoint buckets in identical token atoms:

$$s_{\text{native}} + s_{\text{shielded}} + s_{\text{external}} + s_{\text{in-flight}} = s_{\text{authorized}},$$

where $s_{\text{native}}$ includes spendable native balances and units escrowed in pending redemption queues. Escrow locks backing a wrapped token on a foreign chain represent one claim at its current venue—never counted twice as reserve backing.

**The cash leg.** Cross-chain settlement receipts (such as bridged USDC, denoted `pfUSDC`) obey an exact conservation identity at rest and in transit. With canonical source-chain vault balance $W_{\text{cash}}$, outstanding receipt atoms $S_{\text{cash}}$, deposits awaiting credit $D$, cumulative accepted burns $B$, and cumulative source-chain releases $R$,

$$W_{\text{cash}} = S_{\text{cash}} + D + B - R.$$

A verified deposit increments $W_{\text{cash}}$ and $D$; crediting moves $D$ into $S_{\text{cash}}$; a withdrawal burn moves $S_{\text{cash}}$ into $B$; final release raises $R$ and lowers $W_{\text{cash}}$. Reserve packets admit only finalized, allocated receipts. Each bridge route inherits its source chain's finality complexity: Ethereum ingress checks beacon-chain consensus and EIP-1186 storage proofs; rollup routes (Arbitrum Nitro) verify L1-posted settlement roots rather than soft sequencer confirmations; and high-throughput chains (Solana) require succinct verification of finality certificates and state roots rather than trusted relayers.

### 1.4 Market price and verified NAV

Let $P_t$ be a secondary-market price for a NAVCoin and $d_t = (P_t - \mathrm{NAV}_t) / \mathrm{NAV}_t$ its premium or discount. A valid reserve proof verifies the valuation computation over attested inputs; it does not force $P_t = \mathrm{NAV}_t$. Price convergence relies on an accessible primary arbitrage channel: redemption at $\mathrm{NAV}_t$ monetizes a persistent discount ($d_t < 0$) and subscription at $\mathrm{NAV}_t$ monetizes a persistent premium ($d_t > 0$).

The no-arbitrage band is bounded below by primary friction: round-trip spread fees ($m_I - m_R$), bridge and settlement costs, primary latency relative to epoch freshness, and participant eligibility. Post Fiat guarantees that primary operations clear strictly at cryptographically verified computation over attested inputs and within proven composition bounds rather than an opaque operator quote.

### 1.5 Source trust, reserve proving, and deterministic challenge adjudication

Reserve verification separates into four stages with explicit trust classes, building on cryptographic solvency protocols (Provisions [11]) and authenticated TLS oracles (DECO [12]):

```mermaid
flowchart LR
    A[Custody Evidence\nBroker API / Vault State] --> B[Attestation Layer\nPinned TEE Enclave / Source-Chain Consensus]
    B --> C[Off-Chain Computation\nSP1 zkVM Valuation & Supply Check]
    C --> D[On-Chain Verification & Bonded Challenge\nConsensus Finalizes NAV Epoch]
```

**Enclave operation and credential custody.** On-chain holdings are attested directly by source-chain consensus proofs (Class A). For off-chain brokerage or custodian holdings, both the issuer's submitter and at least one independent registered observer (such as an independent fund administrator) run a reproducible, open-source **AWS Nitro Enclave** image whose exact code measurements (`PCR0/PCR1/PCR2`) are pinned on-chain in the profile. Strictly read-only API credentials—scoped solely to position, cash, and canonical statement-ID queries, never withdrawal or trading authority—are provisioned inside the enclave. During capture, the enclave verifies the broker's TLS certificate chain, records the timestamped position response and statement identifier, and signs the payload with an enclave-ephemeral key chained to the AWS Nitro root CA.

Every registered methodology also enforces **deletion monotonicity**: for any incomplete evidence packet $E' \subseteq E$ omitting a required input (a liability record or constituent mark), authorized ledger actions satisfy $\mathcal{A}(E') \subseteq \mathcal{A}(E)$, blocking epoch finalization rather than dropping liabilities.

**Falsifiability matrix for NAV inputs.** Every input entering a NAV epoch has an explicit verification and challenge boundary:

| NAV Input | Source & Attestation | Objective Machine-Verifiable Fraud Proof | Who Can Challenge | Residual Non-Cryptographic Trust |
|---|---|---|---|---|
| **Quantities ($q_j$) & cash** | Class A: on-chain proof; Class B/C: pinned-PCR Nitro enclave TLS capture | **Fault 1:** Conflicting pinned-PCR attestation for the *exact same* brokerage statement ID / snapshot sequence | Independent registered observer holding read-only broker credentials | Custodian API truthfulness; issuer–observer collusion; AWS Nitro hardware root |
| **Price marks ($p_j$) — Class A/B** | Class A: canonical on-chain price/par; Class B: pinned-PCR enclave capture of registered exchange/composite feed | **Fault 2:** Secondary pinned-PCR feed attestation for the same close/timestamp deviating from submitted $p_j$ by $> \delta_{\max}$ | Any registered market-data observer running pinned enclave image | Exchange feed integrity; AWS Nitro hardware root |
| **Price marks ($p_j$) — Class C (illiquid)** | Signed valuation from designated independent valuation agent | *None for subjective valuation* (only signature validity, freshness, and haircut enforcement) | Public watcher (for expired/unsigned marks only) | Valuation agent independence and methodology integrity |
| **Disclosed liabilities ($L_t$)** | Broker margin/payable API or signed administrator schedule | Fault 1 if omitted from a conflicting same-statement attestation | Registered observer | Undisclosed off-balance-sheet liabilities lie strictly outside all proofs |
| **Global supply ($S_t$)** | Ledger state + authenticated cross-chain supply proofs | **Fault 3:** Authenticated cross-chain supply proof showing $S_{\text{actual}} > S_t$ at epoch height | Any public watcher | Source-chain bridge finality assumptions |
| **Timestamps & profile rules** | Enclave TLS timestamp, PCR hash, permitted asset whitelist | **Fault 4:** Stale timestamp, mismatched PCR, or prohibited holding | Any public watcher | None (fully deterministic on-chain check) |

**Worked off-chain NAV-epoch example.** Consider a $10,000,000 equity-and-cash NAVCoin with $S_t = 100{,}000$ units, equity liquidity haircut $h_{\text{eq}} = 0.80$, cash haircut $h_{\text{cash}} = 1.00$, and minimum liquidity-quality ratio $\rho_{\min} = 0.85$:
- *Holdings:* $E = \$7{,}000{,}000$ in listed equities at a prime broker (Class B), $C = \$3{,}200{,}000$ in cash ($2,500,000 broker cash Class B + $700,000 on-chain `pfUSDC` sleeve Class A), and $L_t = \$200{,}000$ in disclosed liabilities.
- *Baseline epoch (SP1 zkVM):*
  $$V_t^{\text{NAV}} = 7{,}000{,}000 + 3{,}200{,}000 - 200{,}000 = \$10{,}000{,}000 \implies \mathrm{NAV}_t = \$100.000000,$$
  $$V_t^{\text{liq}} = 0.80(7{,}000{,}000) + 1.00(3{,}200{,}000) - 200{,}000 = \$8{,}600{,}000 \implies \frac{V_t^{\text{liq}}}{V_t^{\text{NAV}}} = 86.00\% \ge \rho_{\min} = 85.00\%.$$
- *Post-mint in-kind equity cap (§1.2):* Adding in-kind equities $\Delta$ ($h_{\text{eq}} = 0.80 < \rho_{\min} = 0.85$) requires $8{,}600{,}000 + 0.80\Delta \ge 0.85(10{,}000{,}000 + \Delta)$, capping issuance at $\Delta_{\max} = \$100{,}000 / 0.05 = \$2{,}000{,}000$ (20,000 units), where post-mint $V^{\text{liq}} / V^{\text{NAV}} = \$10.2\text{M} / \$12.0\text{M} = 85.00\%$ exactly.
- *Post-redemption instant cash cap:* Instant cash redemptions $r$ must satisfy $8{,}600{,}000 - r \ge 0.85(10{,}000{,}000 - r)$, capping instant cash-sleeve release at $r_{\max} = \$100{,}000 / 0.15 = \$666{,}666.67$ (6,666 units—stopping before the $700,000 sleeve is exhausted, because draining the full $700,000$ would drop the ratio to $84.95\% < 85.00\%$). Further redemptions enter the cohort-segregated liquidation queue (§1.3).
- *On-chain proof wrapper:* SP1 wraps its Plonky3 STARK inside Groth16 (~260-byte proof) for constant-time consensus verification—inheriting Groth16's one-time public setup ceremony and classical pairing assumption, with versioned verifier keys allowing future migration to transparent post-quantum STARK wrappers.

**Bonded epoch submission and challenge adjudication.** Every proposed NAV epoch locks a slashable **submitter bond** $B_{\text{sub}}$ and enters a profile-configured challenge window $\Delta_{\text{chal}}$ (30–60 minutes for end-of-day equity funds; shorter for on-chain vaults). For Class A/B profiles where Faults 1–4 are objectively falsifiable, $B_{\text{sub}}$ is sized against single-epoch primary volume cap $Q_{\max,\text{epoch}}$ and reference-mark tolerance $\delta_{\max}$ ($B_{\text{sub}} \ge \delta_{\max}\,Q_{\max,\text{epoch}}$). For Class C assets, $B_{\text{sub}}$ covers only objective rule and supply faults, not subjective valuation judgment. Any challenger posting anti-spam bond $B_{\text{chal}}$ triggers deterministic consensus adjudication: a valid Fault 1–4 proof rejects the epoch, fails primary issuance closed, and awards $B_{\text{sub}}$ to the challenger; an invalid challenge burns $B_{\text{chal}}$.

### 1.6 Private per-asset conservation and atomic exchange

Public ledgers broadcast institutional inventories and rebalancing flow; opaque pools hide supply inflation if a zero-knowledge circuit ever suffers a soundness bug. Post Fiat reconciles confidentiality with public solvency through **Asset-Orchard**, a typed-asset extension of the Zcash Orchard shielded protocol (Halo 2 over Pasta curves, Sinsemilla note commitments and Sinsemilla Merkle tree, Poseidon PRF/nullifier derivation, and RedPallas spend authorization [7, 8, 9]).

**Prior art.** Asset-Orchard belongs to the typed shielded-pool family alongside **Zcash Shielded Assets (ZIP 226/227)** [17], **Namada's Multi-Asset Shielded Pool (MASP)** [18], and **Penumbra** [19]. Its architectural distinction is protocol coupling: Asset-Orchard binds typed shielded conservation directly to NAV-epoch reserve-proof issuance, per-asset public turnstiles, and authority-validated BFT/FastPay rails rather than operating as an unbacked standalone privacy chain.

Every shielded note hides an asset identifier, amount, recipient address, and randomness inside a Sinsemilla commitment; spending reveals a unique nullifier preventing double-spends without linking to the originating note. Two invariants govern the pool:

1. **Jointly constructed atomic two-leg exchange:** Two counterparties exchange off-chain swap proposals specifying their asset pair and amounts, each independently constructing their spend and output Orchard actions (never sharing spending keys) and combining them into one shared **action bundle**. The bundle's RedPallas binding signature proves that value commitments sum to zero for *each* asset across both legs simultaneously, settling the swap in one atomic state transition.
2. **Per-asset value-balance turnstiles:** The ledger maintains a public balance counter $B_a$ for every asset $a$. Ingress increments $B_a$; egress decrements $B_a$ and rejects any transition where cumulative public outflows would exceed cumulative accounted inflows:

$$B_a^{\text{after}} = B_a^{\text{before}} + \text{inflow}_a - \text{outflow}_a \ge 0$$

(for native `PFT`, fees burned from the shielded value balance count as public outflow from $B_{\text{PFT}}$; non-PFT NAVCoins pay fees in PFT without deducting NAVCoin principal). The turnstile caps worst-case public extraction from a soundness failure at legitimate pool backing. It cannot detect a counterfeit note inside the pool, and a legitimate depositor whose share a counterfeit consumes before the cap binds loses that share; an underflow rejection halts nothing automatically and triggers governed incident response.

**Cold-start privacy limits and selective disclosure.** Cryptographic note hiding does not create statistical anonymity on its own: public turnstile ingress and egress reveal source, destination, asset, amount, and timing, so thin pools offer weak statistical cover until transaction density and batched crossing grow (§1.7). For auditability without exposing master keys, local redacted disclosure packets (`orchard-disclose` / `orchard-disclosure-verify`) prove one decrypted output's chain context, commitment inclusion, nullifier, value, memo, and finality to an auditor or counterparty while omitting spending and full viewing keys. Continuous holder eligibility across shielded transfers of restricted securities requires a separate **shielded eligibility circuit extension** (§2.6, §3.2).

**Authorization boundary and post-quantum private payments.** Inside Asset-Orchard, shielded spends carry randomized RedPallas signatures over a chain-bound action digest; the batch that carries them has no account-level ML-DSA outer envelope. Transparent accounts and consensus block certificates are authorized by post-quantum signatures. Because Asset-Orchard rests on classical elliptic-curve assumptions, historical ciphertexts carry **harvest-now-decrypt-later** exposure and discrete-log soundness breaks could mint counterfeit notes up to the turnstile cap. Post Fiat therefore pairs Asset-Orchard with a separate **hash-based post-quantum private-payment pool** built on **Binius** [10] with **ML-KEM-1024** encrypted envelopes. To authorize spends publicly without linking across transactions, each spend publishes a **fresh one-time ML-DSA public key** $pk_{\text{ot}}$ and signature over the spend digest (verified directly by validators), while the Binius STARK proves in zero knowledge that $pk_{\text{ot}}$ is derived from the spent note's hidden spending key and per-spend randomness—closing HNDL and curve-soundness risk for single-asset private payments.

### 1.7 Market design for private exchange (specified batch extension)

Atomic settlement removes principal risk and shielded notes conceal individual balances, yet sequential trading still leaks information through observable order-by-order flow. Drawing on frequent batch auctions [2], dark-pool crossing [3], and Penumbra's sealed batch swaps [19], Post Fiat specifies a **sealed frequent batch auction** extension over Asset-Orchard.

During each discrete interval of duration $\tau$, participants submit sealed shielded limit orders (asset pair, limit price, and committed Asset-Orchard note input) to a threshold-encrypted or TEE-sealed batch committee. At window close, compatible buy and sell orders cross internally at a single uniform clearing price $P_{\text{clear}}$—filling the short side completely and the excess side pro rata—and settle atomically inside Asset-Orchard. Unlike continuous order books where sequential orders pay bid-ask spread and move quotes on gross volume $G = \sum_i |X_i|$ [1, 2, 3], unfilled excess either rests unexecuted or routes through an opt-in residual-sweep leg against external liquidity providers, exposing only the net uncrossed imbalance $N = \sum_i X_i$.

**Netting residual and leakage bounds.** For $n$ independent zero-mean signed orders $X_i$ with variance $\sigma_X^2$ and mean absolute size $\mu_{\text{abs}} = \mathbb{E}|X_i|$, expected gross volume is $\mathbb{E}[G] = n \mu_{\text{abs}}$, while by the central limit theorem $N = \sum_{i=1}^n X_i$ approaches $\mathcal{N}(0, n \sigma_X^2)$ with $\mathbb{E}|N| \approx \sqrt{2/\pi}\,\sigma_X \sqrt{n}$, giving

$$\frac{\mathbb{E}|N|}{\mathbb{E}[G]} \approx \sqrt{\frac{2}{\pi}}\,\frac{\sigma_X}{\mu_{\text{abs}}\sqrt{n}}.$$

Under exponential order sizes ($\sigma_X^2 = 2\mu_{\text{abs}}^2$), this equals $2 / \sqrt{\pi n}$: roughly **36%** at $n = 10$, **11%** at $n = 100$, and **3.6%** at $n = 1{,}000$ (bounded below by $|2p - 1|$ under persistently directional flow with buy probability $p$, and weakened by heavy-tailed institutional blocks). Under equal-variance Gaussian orders of variance $\sigma^2$, the mutual information revealed by the aggregate net $N$ about any single order $X_i$ is

$$I(X_i; N) = \frac{1}{2}\ln\!\left(1 + \frac{1}{n - 1}\right) = \frac{1}{2}\ln\frac{n}{n - 1} \approx \frac{1}{2n}\ \text{nats},$$

falling below $0.01$ nats at $n = 51$. Two limits qualify this bound: a dominant order in a small batch leaks $\frac{1}{2}\ln(1 + \sigma_i^2 / \sum_{k \neq i}\sigma_k^2)$ unless split across batches, and the published uniform clearing price $P_{\text{clear}}$ conveys directional information beyond $N$. Selecting $\tau$ balances netting depth—improving with order arrival rate $\alpha$ as $(\alpha \tau)^{-1/2}$—against resting price-drift exposure scaling with fundamental asset volatility $\sigma_F$ as $\sigma_F \tau^{1/2}$: active or volatile pairs clear over shorter windows, whereas thinner, lower-volatility pairs justify longer crossing intervals. Implementing this extension requires an independently audited sealed-order committee.

### 1.8 Authority-validated consensus, native PFT, and validator incentives

Proof-of-work and proof-of-stake chains rely on block subsidies—finite-cap issuance schedules or perpetual staking inflation—to purchase Sybil resistance from anonymous operators. Post Fiat inherits the authority-validated model: known institutional validators, deterministic BFT finality, fixed 100 billion PFT supply, transaction fee burn, and **no validator block subsidy**.

**Why a native burn token is required.** Metering fees in a bridged stablecoin (`pfUSDC`) would make consensus liveness and anti-spam pricing hostage to a third-party stablecoin issuer's freeze list or an external bridge halt. Native PFT decouples protocol metering from any external issuer: every transparent transfer, SP1 proof verification, shielded action, and fast-lane anchor burns PFT proportional to its verification-unit and byte footprint. Burning rather than redistributing fees removes direct proposer fee-capture and fee-rebate incentives, while transaction-ordering MEV remains a separate concern addressed by deterministic ordering and, for private flow, the batch extension of §1.7.

**Validator participation and coalition deterrence.** Let validator $i$ incur annual operating cost $C_i$ (bare-metal servers, multi-region bandwidth, isolated signing hardware, and security operations—typically tens of thousands of dollars per year per node) and derive direct institutional utility $U_i$ (deterministic settlement for its own products, direct reserve-proof verification, reduced reconciliation overhead, and franchise value). Because fee burn funds no validator directly, participation is rational only when $U_i > C_i$; otherwise free-riding is the default equilibrium. Natural validator operators are therefore regulated fund administrators, qualified custodians, NAVCoin issuers, prime market makers, and exchange venues whose commercial surplus exceeds $C_i$.

Without stake slashing, Byzantine coalition deterrence relies on accountable external stakes. A coalition $C$ over an influence window $W$ is deterred when attack gain $G_C(W)$ remains below franchise loss $L_C(W)$, probability-weighted legal and reputational accountability $p_C(W) A_C(W)$, and execution cost $E_C(W)$:

$$G_C(W) < L_C(W) + p_C(W)\,A_C(W) + E_C(W).$$

Individual break-even says nothing about correlated coalitions: shared cloud infrastructure, common custody vendors, or common corporate ownership can align otherwise honest operators. Admission governance therefore evaluates organizational control groups and infrastructure diversity explicitly.

### 1.9 The chain of authority: Consensus v2 and Cobalt governance

Two distinct quorum layers separate **block ordering** from **validator-set governance**.

**Block finality (Consensus v2).** For an active committee of $n$ validators tolerating $f$ Byzantine faults,

$$f = \left\lfloor \frac{n - 1}{3} \right\rfloor, \qquad q = \left\lfloor \frac{2n}{3} \right\rfloor + 1, \qquad 2q - n > f \quad \forall n \ge 1.$$

Writing $n = 3k + r$ ($r \in \{0, 1, 2\}$) gives $2q - n \in \{k + 2, k + 1, k + 2\}$ against $f \in \{k - 1, k, k\}$, so any two $q$-quorums intersect in at least one honest validator. Consensus v2 implements standard two-phase BFT—$q$ **prepare** votes establish a durable lock, $q$ **precommit** votes for the same non-nil block form the sole finality certificate, and any proposal at view $v + 1$ embeds a verified **timeout certificate** from view $v$ carrying its highest prepare-QC—adapted specifically to compact post-quantum `ML-DSA-87` vote budgets and direct integration with Cobalt registry handoffs and FastPay/FastSwap checkpoint anchoring.

**Cross-phase view monotonicity.** Separate per-phase high-water marks for prepare, precommit, and timeout are unsafe: in a four-validator committee, an adversary could withhold a view-0 prepare certificate for block $X$, open view 1 to prepare block $Y$ with an overlapping honest validator, then deliver $X$'s view-0 certificate to induce a lower-view precommit before replacing the lock with $Y$. Post Fiat enforces standard **durable cross-phase view monotonicity** inside the isolated signer: the signer persists the highest view entered across *all* phases and refuses any prepare, precommit, or timeout signature strictly below that floor, including after restart. Conditional on $f < n/3$ and honest signer integrity, safety holds across arbitrary network delays and validator restarts; liveness remains a separate partial-synchrony obligation requiring a pacemaker that propagates every honest validator's highest prepare-QC into subsequent timeout certificates during synchronous windows.

**Validator trust governance (Cobalt and root council).** Changing validator membership is governed separately from block ordering. Under **Cobalt** trust-graph governance [5], a trust view declares essential subsets; every subset $S$ of size $n_S$, fault budget $t_S$, and threshold $q_S$ must satisfy

$$t_S < 2q_S - n_S, \qquad 2t_S < q_S,$$

ensuring that any two threshold sets share an honest member and no threshold set is majority-Byzantine.

A transition from an old registry to a new registry must also pass a **cross-registry intersection check**. Let $\beta$ bound the union of distinct Byzantine identities across the transition's full influence window. For every covered old subset $S_o$ and new subset $S_n$ with shared validators $C_{on}$ retaining the same consensus identity across both registries,

$$I_{on} = \max\big(0,\ |C_{on}| - (|S_o| - q_o) - (|S_n| - q_n)\big) > \beta.$$

Local validity alone is insufficient—and the bound directly constrains how aggressively a committee may rotate in one step. Take an old subset $\{A,\dots,G\}$ and a new subset $\{A, B, H,\dots,L\}$, each with $n_S = 7$, $q_S = 5$, and $t_S = 2$. Both pass locally, yet with $|C_{on}| = 2$, $I_{on} = \max(0, 2 - 2 - 2) = 0$ (old quorum $\{C, D, E, F, G\}$ and new quorum $\{H, I, J, K, L\}$ share zero members). Even swapping one member ($|C_{on}| = 6$) at $q_S = 5$ gives $I_{on} = 6 - 2 - 2 = 2$: that passes when $\beta = 1$ ($2 > 1$), but fails closed when $\beta = 2$ ($2 \not> 2$). Rotating one validator per step under $\beta = 2$ therefore requires either raising the ratification threshold to $q_S = 6$ ($I_{on} = 6 - 1 - 1 = 4 > 2$) or performing a two-step expand-then-shrink transition (growing to $n = 8$ before removing the departing validator).

```mermaid
flowchart TD
    A[Admission Evidence Packet\nControls, Uptime, Diversity] --> B[Deterministic Selector\nreject > hold > add-candidate]
    B --> C[Cobalt RBC -> ABBA -> MVBA -> DABC\nTrust-Graph Ratification]
    C --> D[Current-Registry Post-Quantum Quorums\n>= q Authorizations Bound to Slot & Parent Lock]
    D --> E[Consensus v2 Orders Registry Update\nat Activation Height]
    E --> F[Execution Verifies Bindings & Activates Committee]
```

Each layer carries bounded authority: the selector evaluates supplied fields without claiming to detect concealed common control; Cobalt ratifies trust changes without finalizing blocks; current-registry signers authorize exact payloads and activation heights; and loss of quorum halts cleanly rather than lowering $q$. Root-key profiles pair Cobalt with a genesis-fixed **SLH-DSA root governance council** for bootstrapping and emergency boundaries.

### 1.10 Dual settlement lanes and post-quantum network architecture

Single-owner transfers and bilateral swaps do not require global total ordering across unrelated accounts. Once an account funds a reusable fast-lane balance via an ordered transaction (amortized across many subsequent transfers), settlement executes off the block critical path:

- **FastPay (single-owner payments):** Adapting Baudet, Danezis, and Sonnino [6], a sender broadcasts a sequence-numbered, signed transfer directly to validators. Once a Byzantine quorum ($q$) checks balance and sequence order, locks the sequence number against equivocation, and returns durable apply acknowledgements, the payment is final in **one committee round trip** and anchors asynchronously into ordered blocks.
- **FastSwap (atomic two-party swaps and split-vote recovery):** Multi-owner atomicity is enforced by a four-state machine per swap ID:
  1. *Escrow lock (pre-expiry):* Counterparties $A$ and $B$ allocate funds from their fast-lane balances (or ordered funding transactions) into an immutable swap-escrow object bound to the exact swap digest (assets, amounts, counterparties, and expiry height $H_{\text{exp}}$).
  2. *Mutual-exclusion voting:* Before $H_{\text{exp}}$, a validator signs `Confirm` only after verifying both funded locks. After $H_{\text{exp}}$, a validator signs `Cancel` only if it has *never* signed `Confirm`. Under $f < n/3$, quorum intersection ($2q - n > f$) prevents simultaneous valid `Confirm` and `Cancel` certificates.
  3. *Fast-path completion:* Once $q$ `Confirm` votes assemble, either party or any validator submits the `Confirm` quorum certificate to release both swapped outputs atomically.
  4. *Ordered recovery with honest-witness bound ($q - f$):* If a counterparty withholds a completed `Confirm` certificate, or locks arrive near $H_{\text{exp}}$ producing a **split vote** ($k < q$ `Confirm` votes and $n - k < q$ `Cancel` votes), either party files a recovery request into ordered consensus after $H_{\text{exp}}$. Consensus opens a bounded **reveal window** during which honest validators anchor any `Confirm` votes they signed for that swap ID into ordered blocks. Because any valid `Confirm` certificate requires $q$ signatures and at most $f$ signers are Byzantine, every valid `Confirm` certificate contains **at least $q - f$ honest signers** (for example, at $n = 7, f = 2, q = 5$, at least $q - f = 3$ honest signers). Consensus resolves deterministically at window close:
     - If **$\ge q - f$** valid `Confirm` votes are anchored (or a full `Confirm` QC is submitted), a valid `Confirm` certificate may exist even if $f$ Byzantine signers withheld their votes—so consensus **commits** the swap atomically once both funded escrow locks are verified on-chain, overriding any withholding attempt.
     - If **strictly fewer than $q - f$** `Confirm` votes are anchored, then under $f < n/3$ it is mathematically impossible for any valid `Confirm` certificate to exist (even with $f$ hidden Byzantine signatures, total `Confirm` votes are strictly below $q$), so consensus safely **cancels and refunds** both escrowed legs—eliminating both partial settlement and split-vote deadlock.

**Cross-lane account coexistence invariant.** To prevent double-spends across ordered blocks and fast lanes, balances are strictly partitioned and epoch-fenced: ordered transactions cannot debit active fast-lane balances or swap escrows, and fast-lane certificates carry explicit epoch identifiers so any equivocating sender is locked out of fast-lane progress until ordered consensus resolves the conflict or executes recovery.

**Two-tier post-quantum key hierarchy and transport.** Stateless hash-based signatures (`SLH-DSA`, FIPS 205 [15]) rely solely on hash-function security and suit cold root custody, but their 29.8 KB signatures are prohibitive for per-block voting. Post Fiat separates long-term identity from operational signing in a **two-tier key hierarchy**:

1. **Root / Emergency Tier (`SLH-DSA-SHA2-256s`, FIPS 205):** Cold root account custody, validator identity anchoring, governance council authority, and operational key rotation.
2. **Operational / Voting Tier (`ML-DSA-87`, FIPS 204 [14]):** Daily transaction authorization, Consensus v2 votes, FastPay/FastSwap certificates, and peer session authentication at NIST Level 5 security.

Validator peer links establish forward-secret channels using **ML-KEM-1024** (FIPS 203 [13]) authenticated via operational **ML-DSA-87** vote-key hellos, keeping sessions open across rounds so handshake overhead is amortized once at startup rather than paid per vote. Compact vote formats, explicit verification-unit and block byte budgets, and **keyed authenticated storage** (`redb` copy-on-write B-trees with incremental Merkle state commitments) eliminate $O(\text{ledger size})$ commit growth as ledger state scales.

### 1.11 Post-quantum security perimeter

Post Fiat deploys post-quantum cryptography across every permanent account, consensus, governance, and transport surface from genesis while isolating classical zero-knowledge surfaces behind explicit boundaries:

| Protocol Surface | Cryptographic Primitive | Post-Quantum Status | Isolation / Upgrade Boundary |
|---|---|---|---|
| Root accounts, validator roots, governance council | `SLH-DSA-SHA2-256s` (FIPS 205) | **Post-quantum (hash-based, Level 5)** | Minimal assumptions; rotates compromised operational keys. |
| Account txs, Consensus v2 votes, FastPay/FastSwap certs | `ML-DSA-87` (FIPS 204) | **Post-quantum (lattice, Level 5)** | Bounded by explicit verification-unit and certificate-size budgets. |
| Validator peer transport & encrypted off-chain pointers | `ML-KEM-1024` (FIPS 203) / X-Wing [16] | **Post-quantum (Level 5 / hybrid)** | Closes harvest-now-decrypt-later on peer and message traffic. |
| Hash-based private payment pool | Binius [10] + `ML-KEM-1024` + one-time `ML-DSA` | **Post-quantum (hash-based ZK)** | Single-asset shielded pool; closes HNDL and curve-soundness risk (non-production, unaudited). |
| Multi-asset confidential exchange (Asset-Orchard) | Halo 2 [8], RedPallas, Sinsemilla/Poseidon [9] | **Classical** | Public per-asset turnstile caps extraction; historical ciphertexts carry HNDL risk until PQ note migration. |
| Reserve & cross-chain bridge proofs | SP1 zkVM (Plonky3 STARK → Groth16) | **Classical outer wrapper** | Inherits Groth16 trusted setup; profile verifier keys upgradable to STARK/PQ wrapper. |

---

## Part 2 — Institutional Buy-Side Business Case

### 2.1 Why enter through the buy side

Early institutional ledgers targeted correspondent banking and interbank payments—a domain where clearing incumbents own the rails and are deploying their own tokenized deposit networks (such as SWIFT's multi-bank tokenized ledger initiatives [20]). Competing directly in interbank messaging pits a new ledger against the incumbents that control legacy settlement.

Capital-markets demand points instead to **the buy side**—asset managers, hedge funds, private-credit sponsors, ETF/index issuers, and institutional treasuries—where ownership recurs continuously through subscriptions, NAV marking, venue hedging (including deployer-extensible perpetual markets [21]), rebalancing, and bilateral exchange. Today, buy-side products absorb three structural frictions:

- **Periodic off-chain reconciliation:** Traditional funds reconcile custody, NAV, and shareholder registers off-chain on T+1 to T+30 cycles across separate administrators, transfer agents, and auditors.
- **Transparency leakage versus settlement risk:** Tokenizing funds on transparent public chains broadcasts institutional holdings and rebalancing flows to adverse counterparties, while off-chain bilateral settlement retains substantial principal risk—the BIS Triennial Survey documents trillions of dollars in daily FX obligations still settling without payment-versus-payment protection [4].
- **Per-product integration overhead:** Building regulated products on general-purpose smart-contract chains forces each issuer to assemble and audit bespoke mint/redeem contracts, external oracle pipelines, privacy middleware, and bridges.

Post Fiat's thesis is protocol reuse: one native reserve-proof interface, one global supply discipline, one confidential settlement model, and one governance path shared across many issuers.

### 2.2 Phased issuer capability: core protocol versus extensions

Institutional adoption requires separating what a sponsor can build on the **core protocol** (once mainnet launch, external audits, and independent validator onboarding complete) from capabilities gated on **specified extensions**:

- **Core protocol phase (verifiable NAVCoins, fast lanes & bilateral confidential swaps):** An issuer launching multiple strategies avoids rebuilding and re-auditing per-fund smart contracts and oracle pipelines: NAV-epoch proof verification, liquidity-composition gates, directional rounding, cohort-segregated redemption queues, cross-chain cash conservation (`pfUSDC`), on-chain identity/trust-line gating, single-RTT FastPay transfers, and prefunded FastSwap settlements are shared ledger primitives. Unrestricted or bilaterally eligible instruments where legal structure permits (such as currency baskets, treasury wrappers, or eligible bilateral OTC desks) can additionally settle atomic two-leg swaps inside Asset-Orchard with local redacted audit packets (`orchard-disclose`).
- **Extension phase (restricted-security shielded markets & batch crossing):** Broad secondary-market circulation of *restricted securities* (such as US §3(c)(7) or Reg D funds) inside Asset-Orchard requires the **shielded transfer-eligibility circuit extension**; institutional dark-pool crossing with statistical netting (§1.7) requires the **sealed frequent batch auction matcher**; and post-quantum multi-asset shielded swaps require extending the hash-based Binius pool beyond single-asset payments.

No regulated institutional issuance is viable prior to mainnet launch, independent external cryptographic and protocol audits, and multi-party validator decentralization.

### 2.3 One holder's lifecycle

Consider an institutional allocator subscribing into a Post Fiat NAVCoin:

1. **Funding:** The allocator bridges cash into canonical settlement receipts (`pfUSDC`), credited only after verifying the source-chain finality proof under $W_{\text{cash}} = S_{\text{cash}} + D + B - R$.
2. **Primary subscription:** The allocator submits a funded subscription priced against the latest finalized NAV epoch $n_t$ (verified within the profile's freshness window and past its challenge window). Execution applies directional rounding toward the reserve, segregates the issuer spread fee outside NAV assets, and mints units strictly after backing confirmation.
3. **Holding, exchange, and audit disclosure:** Eligible transparent holders transfer or settle bilateral FastSwap trades directly; where permitted by the instrument's compliance perimeter, holders shield units into Asset-Orchard (preserving $s_{\text{native}} + s_{\text{shielded}} + s_{\text{external}} + s_{\text{in-flight}} = s_{\text{authorized}}$), execute jointly built atomic two-leg swaps without broadcasting inventory, and generate a local redacted disclosure packet (`orchard-disclose`) whenever an auditor requires proof of a specific position.
4. **Exit:** The allocator either sells in the secondary market (at $P_t$, bounded by the primary arbitrage band) or initiates a primary redemption against a fresh finalized NAV epoch, drawing first from the on-chain cash sleeve (up to $r_{\max}$) or entering the cohort-segregated liquidation queue (§1.3).

### 2.4 Revenue, proving costs, and PFT monetary governance

Native transaction fees burn and fund no operator. A NAVCoin issuer earns strictly from its published product terms—primary-market spreads ($m_I, m_R$) and optional deterministic management or performance fees (`NavFeeSchedule`).

Take a reference spread schedule of 50 bps on subscription ($m_I = 10050/10000$) and 5 bps on redemption ($m_R = 9995/10000$), both custodied outside reserve assets. For subscription principal $Q_I$ and redemption principal $Q_R$ in a period, gross spread revenue before rounding is

$$R_{\text{spread}} = 0.005\,Q_I + 0.0005\,Q_R,$$

generating **$5{,}500$ in gross spread per $1 million of round-trip primary volume**. This is fee arithmetic, not a volume forecast. It also captures a direct market-structure trade-off: a 55 bps round-trip primary spread sets at least a 55 bps no-arbitrage band around verified NAV (§1.4) before bridge or settlement costs. Liquid, tight-tracking products (such as treasury or index wrappers) therefore require narrower primary spreads (10–25 bps) paired with recurring AUM fees, whereas higher-friction alternative strategies can support wider spreads.

**Proving and operating cost structure.** Against fee revenue, an issuer pays legal wrapper formation, qualified custody, fund administration and audit, portfolio management, investor distribution, and cryptographic proving/attestation infrastructure. Cryptographic proving costs are small relative to institutional compliance overhead: in project benchmarks on a 32-vCPU host, an Asset-Orchard swap proof generated in **5.78 seconds** (6,816 B proof, **66 ms** verification—roughly $0.0016 \times H$ per proof at hourly host cost $H$), while SP1 Groth16 reserve proofs run periodically per NAV epoch (hourly or daily) and amortize across total fund AUM. Fixed legal, custody, audit, and servicing overhead dominates break-even: each $100{,}000$ of fixed annual cost requires **$18.2 million** in annual round-trip primary volume at a 55 bps spread alone (or **$11.1 million** in AUM when paired with a 35 bps management fee at 1.0× turnover); realistic institutional fund budgets ($250K–$1M+ annually including audit, custody, legal servicing, portfolio management, and distribution) scale break-even proportionally ($28M–$111M+ AUM at 90 bps blended revenue) and improve sharply only when multiple NAVCoin series share one legal, custody, and proving stack.

**PFT supply, fee retargeting, and monetary tension.** The protocol fixes total PFT supply at 100 billion units with zero protocol inflation and 100% fee burn. Because PFT's market price can fluctuate, governance adjusts base-fee schedules in PFT against stable dollar operational-cost targets so institutional settlement costs stay predictable. This creates an explicit monetary trade-off: if PFT's price rises, dollar-targeted base fees burn *fewer* PFT tokens per transaction, so net supply contraction depends on aggregate dollar fee volume growing faster than PFT's price rather than on static per-transaction token burn. Launch genesis allocation (across foundation reserves, institutional ecosystem grants, and public distribution) is a launch-governance commitment published at mainnet genesis rather than a consensus rule, and real issuer demand remains an open commercial test.

### 2.5 Why a dedicated ledger: balanced comparison against incumbents

The strongest alternative to Post Fiat is deploying NAV-gated contracts and privacy middleware on an established network with deep liquidity and institutional track records. Any issuer must weigh protocol reuse against incumbents' decisive lead in adoption:

| Issuer Decision | **Post Fiat Architecture** | **Incumbent Alternatives (Canton, Ethereum/ERC-3643, XRPL, Stellar)** | **Open Evidence Needed to Choose** |
|---|---|---|---|
| **Valuation-gated issuance & supply accounting** | Registered reserve-proof profiles, liquidity-composition gates, directional rounding, and global supply buckets enforced natively by ledger execution. | Custom Solidity contracts + external oracles (Ethereum/L2s); participant-level Daml contracts (Canton); off-chain NAV checks (XRPL/Stellar). | Comparative audit, integration, and operating cost across multiple fund series. |
| **Confidential multi-asset exchange** | Native Asset-Orchard atomic two-leg swaps + public per-asset turnstiles + local selective disclosure (batch matcher & shielded eligibility are extensions). | Strong need-to-know sub-transaction privacy with segmented liquidity (Canton); transparent by default or external privacy rollups (Ethereum, XRPL, Stellar). | Real-world compliance acceptance, disclosure ergonomics, and attainable crossing depth. |
| **Settlement latency & fast lanes** | Consensus v2 ordered blocks + 1-RTT FastPay + two-stage FastSwap (ordered-block WAN latency currently measured at 5.6 s median on 6 validators; FastPay/FastSwap WAN latency unmeasured at scale). | 3–5 s deterministic consensus (XRPL/Stellar); synchronizer confirmation (Canton); fast centralized L2 sequencers with L1 finality lag (Ethereum L2s). | Measured multi-continent FastPay/FastSwap latency and sustained non-empty TPS under real load. |
| **Post-quantum cryptography** | Two-tier `SLH-DSA` + `ML-DSA-87` accounts/consensus and `ML-KEM-1024` transport from genesis; non-production Binius single-asset pool (Asset-Orchard & Groth16 remain classical). | Classical ECDSA, Ed25519, or BLS across all four incumbents today. | Institutional urgency for genesis PQ authorization versus cost of PQ certificate bandwidth. |
| **Liquidity, distribution & track record** | **Cold-start:** unaudited testnet, Foundation-operated validators, zero live institutional TVL. | **Decisive incumbent lead:** deep stablecoin/DeFi liquidity and live tokenized funds on Ethereum (e.g., BUIDL) and Stellar (e.g., BENJI), tier-1 bank/DTCC rails on Canton, decade-long uptime on XRPL. | Whether multi-series integration savings and confidential crossing offset cold-start liquidity friction. |

Post Fiat's intended advantage is **vertical reuse**: one audited reserve interface, supply perimeter, confidential settlement model, and governance path across an issuer's entire product line. That wager succeeds commercially only after external audits, independent validator onboarding, and demonstrable cost savings over assembling separate contracts on incumbent chains.

### 2.6 Legal wrapper, transfer-agent rules, and selective disclosure

Cryptographic settlement supports legal structure; it never substitutes for it. Every regulated NAVCoin requires an off-chain legal wrapper defining the holder's enforceable claim, bankruptcy-remote custody segregation, redemption rights, and insolvency priority under applicable securities and fund law—such as US Securities Act Reg D / Reg S, Investment Company Act §3(c)(1)/§3(c)(7), Exchange Act Transfer Agent recordkeeping (Rule 17Ad), or European frameworks for tokenized financial instruments (**MiFID II, AIFMD/UCITS, and the EU DLT Pilot Regime, Regulation (EU) 2022/858**, noting that MiCA largely excludes transferable securities and collective investment units).

Post Fiat aligns protocol primitives with institutional compliance and AML/FATF Travel Rule requirements across three layers:

1. **Identity, trust lines, and transfer-agent register:** On-chain identity registries (`did:pftl`), verifiable credential flags, and issuer trust lines restrict primary minting, redemption, and transparent transfers to KYC/AML-verified counterparties, giving the designated transfer agent a deterministic ledger of transparent holdings.
2. **Selective audit disclosure:** Local redacted Orchard disclosure packets allow a holder to prove an exact output's existence, value, memo, and finality to an auditor, regulator, or counterparty without exposing unrelated holdings or master keys.
3. **Shielded transfer eligibility (specified extension):** Because ingress-only screening leaves secondary shielded transfers unrestricted and cannot satisfy ongoing shareholder eligibility or Travel Rule controls, restricted securities cannot circulate in open Asset-Orchard until a **shielded eligibility circuit extension** (proving active allowlist or non-revocation membership on every spend) is implemented and externally audited.

### 2.7 Risks that define the claim

A NAVCoin's risks define the financial claim itself:

- **Source, observer, and enclave custody risk:** A broker or custodian can misreport positions, omit off-balance-sheet encumbrances, or enter insolvency; issuer–observer collusion can defeat same-statement fraud challenges; Class C illiquid valuations cannot be objectively falsified on-chain; and off-chain TEE attestation relies on AWS Nitro as a single-vendor hardware root of trust.
- **Fail-closed liquidity risk:** Halted proving, successful fraud challenges, or expired snapshots fail closed on primary operations to prevent dilution, which can temporarily trap holders until governed recovery or legal redemption resolves.
- **Cryptographic boundaries:** Asset-Orchard and Groth16 outer wrappers remain classical. A soundness break in Asset-Orchard allows extraction up to the public per-asset turnstile cap before rejection; historical Asset-Orchard ciphertexts face harvest-now-decrypt-later exposure until multi-asset exchange migrates to post-quantum primitives; Groth16 inherits its one-time public setup ceremony; and the non-production Binius pool has no external audit.
- **Governance and decentralization:** Fail-closed rejection preserves a captured or deadlocked registry as faithfully as an honest one. Bootstrapping under a Foundation-operated validator fleet and genesis root council provides no independent coalition deterrence (§1.8) until independent institutional validators are onboarded under Cobalt cross-registry checks.
- **Consensus liveness and PQ scaling:** Consensus v2 safety is conditional on $f < n/3$ and honest signer integrity under cross-phase view monotonicity; liveness under partial synchrony remains formally unproved, and scaling post-quantum certificates across 25+ global validators remains an active engineering constraint.

---

## Part 3 — Cryptographic Parameter Schedule and Maturity Ledger

### 3.1 Cryptographic parameter schedule

| Function | Algorithm / Standard | Public Key | Signature / Ciphertext | Role in Protocol |
|---|---|---|---|---|
| Root & governance signing | `SLH-DSA-SHA2-256s` (NIST FIPS 205 [15]) | 64 B | 29,792 B | Cold root authority, recovery, and validator identity anchor. |
| Account, vote & fast-lane signing | `ML-DSA-87` (NIST FIPS 204 [14]) | 2,592 B | 4,627 B | NIST Level 5; domain-separated contexts across tx, vote, and bridge domains. |
| Peer link key encapsulation | `ML-KEM-1024` (NIST FIPS 203 [13]) | 1,568 B | 1,568 B | Persistent validator sessions amortized across rounds. |
| Off-chain encrypted message pointers | X-Wing (`ML-KEM-768` + `X25519`) [16] + AEAD | 1,216 B | 1,120 B | Hybrid post-quantum key wrapping for encrypted off-chain protocol pointers. |
| Multi-asset confidential exchange | Halo 2 [8], RedPallas, Sinsemilla/Poseidon [9] | 32 B (rk) | 64 B (RedPallas) | Typed Asset-Orchard notes; per-asset public value-balance turnstile. |
| Post-quantum private payments | Binius [10] + `ML-KEM-1024` + one-time `ML-DSA` | 1,568 B / 2,592 B | Hash-based STARK | Single-asset shielded pool; zero elliptic-curve soundness assumptions. |
| Reserve & bridge proof verifier | SP1 zkVM (Plonky3 STARK → Groth16) | Profile VK hash | ~260 B (Groth16) | Deterministic public-values ABI verified inside consensus execution (one-time Groth16 setup). |

**Quorum bandwidth arithmetic.** Under `ML-DSA-87` (4,627 B per signature), a Byzantine quorum for a 7-validator committee ($q = 5$) carries $5 \times 4{,}627 = 23{,}135\text{ B}$ of raw signature bytes per certificate; for a 25-validator committee ($q = 17$), a single quorum certificate carries $17 \times 4{,}627 = 78{,}659\text{ B}$ before framing. Compact vote formats, persistent peer sessions, explicit verification-unit budgets, and offloading single-owner transfers to FastPay are therefore foundational architectural invariants.

### 3.2 Protocol scope, verification boundaries, and maturity ledger

No subsystem listed below has yet undergone an independent external security audit, and the current multi-continent testnet is Foundation-operated. Open-source code, Lean 4 models, and benchmark records are published at [github.com/postfiatorg/postfiatl1v2](https://github.com/postfiatorg/postfiatl1v2).

| Subsystem | Core Invariant | Current Stage | Verification & Explicit Boundary |
|---|---|---|---|
| **NAVCoin Vault & Primary Market** | $n_t = \lfloor v_t u / s_t \rfloor$; $V_t^{\text{liq}} \ge \rho_{\min} V_t^{\text{NAV}}$; directional rounding; cohort-segregated queues; bonded Fault 1–4 challenges; global supply partition | Implemented / Testnet | Abstract vault/fee models checked in Lean 4 (`formal/lean/`); does not verify undisclosed off-chain liabilities, Class C marks, or AWS Nitro hardware. |
| **Cross-Chain Bridges (`pfUSDC` / PFT)** | $W_{\text{cash}} = S_{\text{cash}} + D + B - R$; source-chain finality proof before credit | Implemented / Testnet | SP1 guests + conservation checker + Lean 4 bridge-finality models; inherits source-chain finality assumptions. |
| **Asset-Orchard Shielded Pool** | Jointly built atomic two-leg swap; unique nullifiers; public turnstile $B_a^{\text{after}} \ge 0$; local disclosure | Implemented | Classical Halo 2 circuit (5.78 s prove / 66 ms verify on 32 vCPU) & turnstile; no Lean 4 circuit proof; classical soundness & HNDL risk. |
| **Consensus v2 & Isolated Signer** | $2q - n > f$; durable cross-phase view monotonicity; isolated signing boundary | Implemented / Testnet | Abstract safety & compact-vote models checked in Lean 4; liveness under partial synchrony formally unproved. |
| **Cobalt Governance & Root Council** | $t_S < 2q_S - n_S$, $2t_S < q_S$, cross-registry $I_{on} > \beta$; genesis SLH-DSA root council | Implemented / Testnet | Deterministic trust-graph subset checker + adversarial rotation tests + Lean 4 account-governance models; cannot detect concealed common control. |
| **FastPay & FastSwap Lanes** | 1-RTT quorum apply acks (FastPay); two-stage escrow + mutual-exclusion voting + $q - f$ honest-witness ordered recovery (FastSwap); cross-lane balance partitioning | Implemented / Testnet | Multi-validator test suites + Lean 4 compact-recovery models; WAN FastPay/FastSwap latency at scale unmeasured; pruning of expired fast-lane epoch replay tables pending. |
| **Keyed State & PQ Transport** | Keyed `redb` Merkle state; `ML-KEM-1024` / `ML-DSA-87` persistent peer links | Implemented / Testnet | Measured 6-validator WAN benchmark (`docs/research/`, NYC/Amsterdam/Singapore): 14.3 s → 5.6 s median round; sustained non-empty TPS benchmarks pending. |
| **Hash-Based PQ Private Pool (Binius)** | Single-asset shielded payments over hash-based proofs + `ML-KEM-1024` + one-time `ML-DSA` | Implemented (non-production test environments only) | Unaudited prototype; single-asset only; multi-asset PQ swaps remain a specified extension. |
| **Shielded Batch Matcher & Transfer Eligibility** | Uniform-price sealed batch crossing (§1.7); per-spend allowlist proofs for restricted NAVCoins (§2.6) | Specified extension | Architecture & mathematical model only; required before restricted securities circulate in Asset-Orchard or access dark-pool netting. |

*Live network state, reproducible benchmark records, Lean 4 proof manifests, and implementation conformance reports are maintained separately in the Post Fiat repository (`docs/status/`, `docs/research/`, and `formal/lean/`).*

---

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
