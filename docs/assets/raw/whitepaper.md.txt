# Post Fiat: A Buy-Side Internet of Value

### NAVCoins, verified value, and private exchange of economic exposure on an authority-validated ledger

---

## Abstract

Investors need to know what backs a financial claim, how many claims share that backing, and how they can trade without exposing their positions. Fund administration supplies valuations and ownership records; a shared ledger can make their reconciliation continuous and independently checkable. Confidential settlement lets that shared accounting coexist with private holdings.

Post Fiat treats these three questions as one design problem. Its instrument is the NAVCoin: a floating-value unit whose reserve valuation, valid supply, methodology, custody perimeter, primary-market operations, and settlement representation can each be inspected on their own. For a NAVCoin bound to a registered reserve-proof profile, validators verify the required reserve proof before finalizing a NAV epoch, price funded primary subscriptions and redemptions against that finalized state, and settle exchanges of two units privately in one atomic transition while publishing per-asset pool accounting.

The chain inherits the authority-validated category—known validators, deterministic finality, a fixed-supply native asset (100 billion PFT in the Post Fiat mainnet and root-key genesis profile), fee burn, no validator subsidy—and extends it in four ways. Prefunded owned-object payments (**FastPay**, confirmed by quorum durable apply acknowledgements) and atomic two-party swaps (**FastSwap**, terminating in a `Confirm` effects quorum certificate) finalize off the block critical path and anchor back into ordered blocks. Accounts, validators, and peer links use a two-tier post-quantum key hierarchy and post-quantum transport, bounded by explicit work and certificate-size discipline. Validator governance supports both Cobalt trust-graph ratification and a genesis-fixed post-quantum profile council. Confidential settlement runs through Asset-Orchard (a classical typed-asset extension of Zcash Orchard) alongside a separate hash-based post-quantum single-asset private-payment pool.

All evidence is project-authored and pinned to immutable commits: the root-key profile, fast lanes, keyed storage, and isolated-signer tests at frozen `public/main` (`999cfb821`); historical single-subsystem trials on the legacy devnet (`devnet-2`) for primary markets (A666), private FX swaps (pNOK), a legacy post-quantum payment run, and Cobalt governance; and off-chain index replays. The cited records contain no single end-to-end run covering all subsystems, and live fleet deployments are tracked separately. Part 1 explains the mechanisms and their limits, Part 2 the issuer's decision, and Part 3 maps each claim and parameter to its proof and source.

### How to read this paper

Issuers and investment professionals may begin with Part 2 and return to Part 1 for the mechanism behind each step. Protocol reviewers should read Part 1 in order and check Part 3 against the pinned sources. Two words carry precise meaning throughout. *Demonstrated* means a retained record exists at the cited commit, produced by the project under named conditions. *Proposed* means a specified requirement with no retained execution. Neither word means independently audited, and one organization (the Post Fiat Foundation) administers the current validator fleet.

| Subsystem | Frozen `public/main` (`999cfb821`) | Historical `devnet-2` / off-chain record | Open / proposed |
|---|---|---|---|
| NAV epochs & primary market | Execution rules, SP1 Groth16 verifier, tests | A666 Ethereum-mainnet primary route (20 m 12 s) | Cross-chain denominator binding; emergency exit; index registry |
| Private exchange (Asset-Orchard) | Classical Halo2 two-leg circuit & local disclosure | pNOK controlled bilateral swaps (19 jobs) | Shielded batch matcher; transfer eligibility |
| PQ private-payment pool | Hash-based Binius pool (rehearsal-gated, 20-byte exits) | Legacy devnet-2 blocks 1912–1914 | External audit; 32-byte root-account exits |
| Consensus v2 & governance | Prepare/precommit lock, Lean 4 safety, genesis-fixed SLH-DSA council, up to 7 active validators | Cobalt 6-validator adversarial campaign (E1–E5) | Independent operators (E6); council rotation; liveness proof |
| FastPay & FastSwap lanes | Protocol, omission veto, recovery, 6-validator tests | — (implemented post-`devnet-2`) | Epoch fence/reveal pruning; mid-epoch committee updates |
| PQ keys, storage & transport | Two-tier SLH-DSA/ML-DSA-87, ML-KEM-1024, `redb` keyed Merkle, isolated signers | Single-scheme `ML-DSA-65` on legacy `devnet-2` | Committee scaling beyond 7 validators |
| External bridges (ETH / SOL) | SP1 ingress/egress guests, conservation checker, `PFSOLRC2` 32-byte receipts | Ethereum mainnet & legacy Solana USDC trials | Live `PFSOLRC2` activation (tracked separately) |

---

## Part 1 — Theory

### 1.1 The financial object

A NAVCoin is a settlement representation of an asset defined by a methodology and held inside a custody perimeter. Those four nouns govern the paper, because conflating them produces most of the overclaims in this field.

- The **asset** is the economic exposure a unit represents: a pro-rata share of a reserve portfolio, an index, an options program, a currency claim.
- The **methodology** is the rule set that decides what the reserve holds and how each holding is valued.
- The **custody perimeter** is where the backing sits and who can move it: a broker, a venue vault, a source-chain contract.
- The **settlement representation** is what a holder owns and transfers: a transparent balance, a shielded note, or a wrapped token on another chain.

The protocol verifies the arithmetic linking them and gates issuance on that arithmetic. Custodian honesty, undisclosed liabilities, and legal recovery in insolvency lie outside what any proof establishes; they are inputs the market must price, and the design makes them visible so that it can.

Two kinds of unit live on the ledger. Native PFT has a fixed, genesis-configured supply (100 billion PFT, or $10^{17}$ atoms at six decimals, in the Post Fiat mainnet and root-key genesis profile; earlier legacy networks used smaller genesis supplies); every native fee burns, no validator subsidy exists, and PFT pays for ordering, verification, and operational bonds. NAVCoins are issued by issuers under their own registered profiles and reserve accounting. Issuers define their economic terms and bear their obligations; execution enforces the registered issuance rules.

### 1.2 NAV as net marked assets per valid unit

Fix an instance and a valuation unit (USD at six or eight decimals). At epoch $t$ the issuer's proof profile admits holdings $j$ with quantities $q_j$, marks $p_j$, and policy retention multipliers $h_j\in[0,1]$ (so a 10% haircut corresponds to $h_j=0.90$), together with disclosed liabilities $L_t$:

$$V_t=\sum_j h_j\,q_j\,p_j - L_t,\qquad \mathrm{NAV}_t=\frac{V_t}{S_t}\quad(S_t>0),$$

where $S_t$ is the **valid global economic supply**: every claim on this reserve across every representation, counted once. When $S_t=0$ there is no NAV; an explicit opening rule creates the first supply against a finalized reserve proof. The A666 lineage opened at 31,386.197455 units against \$31,386.19745591 of verified net assets—an opening NAV of \$1.000000 with \$0.00000091 of rounding overcollateral—with the entire opening supply locked in an ownerless migration contract and released only as legacy a651 burned against it ([primary-market accounting][pma]).

Consensus computes in integers. Let $v_t$ be net assets in valuation atoms, $s_t$ supply in token atoms, $u=10^d$ token atoms per whole unit, and $n_t$ the stored valuation atoms per whole unit. Reserve submission enforces

$$v_t\,u\ \ge\ s_t\,n_t,$$

and the provider-neutral SP1 profile additionally requires the conservative floor $n_t=\lfloor v_t u/s_t\rfloor$ ([reserve submission][nav-exec]). These checks establish consistency with the supplied denominator. A valid NAV also requires that denominator to equal the authorized supply of §1.3, because an understated $s_t$ inflates an exactly computed floor. Each profile must bind that denominator to authenticated supply records independently of the value computation.

Freshness has a price. If $S$ units hold current net assets $SN^*$ while the active epoch permits subscriptions at an earlier value $\bar N$, issuing $x$ units against $x\bar N$ of principal gives

$$N_{\text{after}}=\frac{SN^*+x\bar N}{S+x},\qquad N_{\text{after}}-N^*=\frac{x(\bar N-N^*)}{S+x}.$$

When the reserve has appreciated, $\bar N<N^*$ and the subscriber dilutes existing holders by $Sx(N^*-\bar N)/(S+x)$ in aggregate—exactly the subscriber's gain. A profile therefore registers a maximum snapshot age at finalization, a challenge window before a packet becomes the active epoch, and a maximum epoch gap after which minting and redemption initiation fail closed ([reserve primitives][rp]). These controls bound the age of a valuation; market movement inside the permitted interval remains an economic risk.

Rounding is directional, always toward the reserve. For $x$ token atoms at the finalized pre-inflow value $n_t$ with issue multiplier $m_I$,

$$\text{base}=\Big\lceil\frac{x\,n_t}{u}\Big\rceil,\qquad \text{due}=\lceil\text{base}\cdot m_I\rceil,\qquad \text{fee}=\text{due}-\text{base},$$

all in valuation atoms. Redemption at the finalized pre-outflow value with multiplier $m_R$ uses floors: $\text{base}=\lfloor x n_t/u\rfloor$, $\text{out}=\lfloor\text{base}\cdot m_R\rfloor$. A666 runs $m_I=10050/10000$ and $m_R=9995/10000$; the spread is custodied outside NAV assets, so a fee leaves NAV unchanged and residual rounding accrues to the reserve ([primary-market accounting][pma]).

### 1.3 Supply perimeter, primary operations, and the cash leg

A **primary subscription** moves counted settlement value into the reserve and creates units, $v\leftarrow v+\text{base},\ s\leftarrow s+x$; a **primary redemption** reverses both. Marks, income, and expenses move $v$ alone. A **secondary exchange**—an offer-book fill, a Uniswap swap, a shielded Asset-Orchard swap—changes ownership and leaves $v$ and $s$ untouched. Primary-market evidence is therefore a before/after record of net assets and supply moving together, and a balanced swap supplies none of it.

Representations change counting without changing the count. Partition authorized supply into disjoint economic claims in the same token atoms:

$$s_{\text{native}}+s_{\text{owned}}+s_{\text{shielded}}+s_{\text{external}}+s_{\text{in-flight}}=s_{\text{authorized}}.$$

A claim occupies exactly one category at each stage of its life, with $s_{\text{owned}}$ or $s_{\text{shielded}}$ equal to zero for assets or chain profiles that do not permit movement into a given lane or pool (for example, FastPay v3 settles eligible prefunded balances under its active committee rules, and root-account launch settings restrict native Orchard deposits). Where enabled, wrapping onto a prefunded fast lane moves claims between transparent native balances and owned objects ($s_{\text{owned}}$); shielding moves claims between native balances and the applicable shielded pool ($s_{\text{shielded}}$); export moves claims from native through in-flight to external. Source escrow and the destination token it backs are one claim at its current location. Venue liquidity supplies depth and escrow supplies representation backing; neither adds reserve value because units pass through it.

The cash leg obeys the same discipline. A source-labelled receipt such as pfUSDC is a claim on USDC locked in a source-chain vault under a named route and finality rule. At a common reconciliation cut across both chains, let $W_{\text{cash}}$ be the observed source-vault balance, $S_{\text{cash}}$ total allocated Post Fiat claims (outstanding wrapped units plus NAV subscription and other ledger allocations), $D$ deposits awaiting credit, $B$ open burns awaiting Post Fiat settlement, and $R$ the source-chain releases already executed against those still-open burns, all in cash atoms:

$$W_{\text{cash}}=S_{\text{cash}}+D+B-R.$$

A deposit raises $W_{\text{cash}}$ and $D$; credit moves $D$ into $S_{\text{cash}}$; a burn moves $S_{\text{cash}}$ into $B$; source-chain release raises $R$ and lowers $W_{\text{cash}}$; and Post Fiat settlement of that release lowers both $B$ and $R$ by the same amount. A fully reconciled route has zero residual between observed vault custody and this identity, including while withdrawals are in flight ([wrapped stablecoins][wrapped]; [vault conservation][conservation]). On the Solana bridge, the upgraded vault receipt format (`PFSOLRC2`, implemented and unit-tested on `public/main`, with no live bridge deployment recorded in this commit) embeds a full 32-byte post-quantum root address directly inside the deposit instruction and receipt ([Solana bridge][solana-bridge-types]; [Solana vault][sol-vault]). Each receipt carries the source, proof, and redemption risk of its route.

### 1.4 Market price and verified NAV

Let $P_t$ be a venue price and $d_t=(P_t-\mathrm{NAV}_t)/\mathrm{NAV}_t$ its discount. A valid reserve proof says nothing about $d_t$. What connects the two objects is a channel through which divergence can be monetized: redemption at NAV makes a persistent negative $d_t$ an opportunity for anyone who can redeem, and subscription at NAV does the same for a positive one. Channel strength depends on who may use the primary market, the round-trip cost ($m_I/m_R$, bridge fees, gas), elapsed time relative to epoch freshness, and whether funded participants exist. The protocol claims something narrower than convergence: the primary channel opens at a verified value rather than an issuer's quote, and its capacity is bounded by proven backing and policy caps rather than an operator's inventory ([A666 current state][a666]).

### 1.5 Evidence, attestation, computation, verification

"Proof of reserves" bundles four steps that fail differently. Post Fiat keeps them apart.

**Reserve evidence** is what a source exposes: an on-ledger balance, a venue API, a broker response. Its honesty belongs to the source.

For a multi-fetch-quorum reserve profile, **attested observation** is a signed statement by an observer registered on chain (`nav_attestor_register`), evaluated against the profile's required passing count, tolerance band, and valuation policy. For public sources, the multi-fetch profile requires a registered minimum of attestors to pass and zero to fail; one failing verdict blocks finalization and forces supersession. Multi-fetch observers compare normalized observations off chain under a registered tolerance band and sign their verdicts, while the observation roots identify the exact evidence snapshots—necessary because live accounts drift: a study over a roughly \$275M venue vault found equity drift of 0.0005 bp across ten samples with zero identical snapshots ([proof of reserves][por]). Separately, for authenticated brokerage sources the YOLO brokerage adapter classifies both quantity and valuation as `Attested`, so their value lands in the public `attested_value` bucket and never in `cryptographically_verified_value` ([YOLO reserve profile][yolo-profile]).

**Deterministic computation** turns admitted observations into net assets under a committed policy. The SP1 reserve guest runs inside a zkVM over a bounded CBOR witness and commits a fixed 584-byte public-values record: genesis, asset, profile, valuation-policy hash, source-manifest hash, unit and scale, epoch and interval, gross assets, liabilities, verified net assets, the three trust-class buckets, source counts, and trust and disclosure roots ([public values][pv]; [reserve guest][guest]).

**Proof verification** is consensus work: verify the Groth16 proof against the program key pinned in the profile, decode the public values, and bind every field to the packet and to ledger context, rejecting on any mismatch of genesis, asset, profile, policy, manifest, unit, epoch, freshness, span, source root, or attestor root, and rejecting controlled value where the profile forbids it ([SP1 verifier][sp1v]).

Verification establishes that the stated computation ran over inputs bound to the disclosed sources and policy and produced the outputs the packet claims. It leaves open whether the sources told the truth, whether an undisclosed liability exists elsewhere, whether the custodian can deliver, and whether a court would honor the claim. The public proof-of-disclosed-leverage record on Arbitrum One shows the discipline in miniature: six legs across six verification domains reconcile exactly to public buckets, each labelled cryptographic or attested, and the record states that it proves neither total assets, total liabilities, nor solvency ([proof of leverage][pol]).

### 1.6 Private per-asset conservation and atomic exchange

Asset-Orchard extends the Orchard note to typed assets. A note commits to an asset tag, a value, an owner's diversified key, and randomness. A swap action spends two input notes and creates two outputs under a Halo2 proof whose public instance carries the anchor, two nullifiers, two randomized verification keys, two output commitments, encrypted-output hashes, the pricing binding, and the fee. For every asset $a$ in the action,

$$\sum_{\text{inputs of }a}v+\text{publicInflow}_a=\sum_{\text{outputs of }a}v+\text{publicOutflow}_a+\text{fee}_a,$$

with values range-checked and asset tags bound inside the commitments, so one asset's surplus can never pay another's deficit ([asset-orchard circuit][circuit]). Each spend publishes a nullifier derived from the nullifier key, the note's $\rho$, and its commitment; consensus rejects any nullifier already recorded. Nullifier uniqueness prevents reuse of an accepted spend; proof soundness makes the nullifier correspond to a valid note. They are different guarantees.

Atomicity belongs to the state transition. A multi-leg action applies whole—both nullifiers recorded, both commitments appended—or rejects with no value movement. In the controlled pNOK experiment of 1 August 2026, a buyer's 20 pfUSDC note and a facility's 210 pNOK note were consumed and two outputs created in one transition under a public fixed quote; no valid outcome settled one leg alone ([pNOK acceptance report][pnok-report]).

The public pool balance per asset satisfies

$$P_a'=P_a+I_a-O_a-F_a\ \ge\ 0,$$

so cumulative public outflows, including pool fees, stay within opening backing plus subsequent accounted inflows. This turnstile caps what leaves the pool. It cannot identify a counterfeit note created by a soundness failure, and a legitimate depositor whose share a counterfeit consumes before the cap binds loses that share. An underflow rejection pauses nothing and restores nothing; incident response is a governed action ([privacy overview][priv]).

Confidential notes leave much visible. Ingress reveals source, asset, amount, and output commitment; egress reveals destination, asset, and amount; timing and action counts are observable; a public fixed quote reveals the ratio; a coordinator that arranges a bilateral trade sees the orders it arranges. The pNOK run had cryptographically private note state and weak statistical cover, because every acquisition repeated 20-for-210 against the only available quote ([pNOK article][pnok-blog]). Statistical privacy is a property of the crowd, and §1.7 quantifies it.

Privacy also permits bounded evidence sharing. The local `orchard-disclose` tool writes a redacted packet for one decrypted output—chain and genesis context, commitment, nullifier, value, memo, and available finality evidence—and omits spending and viewing keys; `orchard-disclosure-verify` checks the packet hash, context, commitment inclusion, and finality fields, and rejects tampering ([disclosure specification][disclosure]; [privacy source][privacy-src]). That is inspection of a selected output. Enforcing holder eligibility across every Asset-Orchard transfer of a restricted instrument is a distinct scope with no retained implementation; §2.6 treats it as a product requirement.

Authorization boundaries differ as well. Asset-Orchard spends carry randomized RedPallas signatures over a chain-bound action digest; the batch that carries them has no account-level ML-DSA outer envelope. Separately from Asset-Orchard, Post Fiat includes a hash-based Binius post-quantum private-payment pool using ML-KEM-1024 encrypted envelopes and ML-DSA-65 spend authorization ([private payments][pq-payments]). That pool has a historical devnet-2 record (deposit, private payment, and exit at blocks 1912–1914) and carries three explicit limits on frozen `public/main`: it settles single-asset payments only (multi-asset swaps remain in Asset-Orchard), its proof system has not undergone external cryptographic review, and its execution domain is currently gated to rehearsal chain IDs with 20-byte exits rather than 32-byte post-quantum root accounts. Post-quantum signatures authorize transparent accounts and the validator votes on every block that certifies inclusion.

### 1.7 Market design for private exchange

Settlement risk and information leakage are separate costs. Atomicity removes the asynchrony that creates principal risk; confidential notes conceal positions inside the pool. Neither removes the information carried by aggregate flow, and the FX proposal's market design addresses that residual ([private FX settlement][fx]). The derivations below restate it with the assumptions in view.

**Impact is information.** In Kyle's one-period model the terminal payoff $F\sim\mathcal N(\mu,\Sigma_0)$ is independent of uninformed flow $Z\sim\mathcal N(0,\sigma_u^2)$. An informed trader who observes $F$ submits $X=\beta(F-\mu)$; a competitive market maker sees only $Y=X+Z$ and quotes its conditional expectation,

$$P(Y)=\mathbb E[F\mid Y]=\mu+\lambda Y,\qquad \lambda=\frac{\beta\Sigma_0}{\beta^2\Sigma_0+\sigma_u^2}.$$

Taking the linear rule as given, the trader maximizes $X(F-\mu)-\lambda X^2$, so $X=(F-\mu)/2\lambda$ and $\beta=1/2\lambda$. Substituting into the pricing rule gives $\beta^2\Sigma_0=\sigma_u^2$, hence

$$\beta=\frac{\sigma_u}{\sqrt{\Sigma_0}},\qquad \lambda=\frac{\sqrt{\Sigma_0}}{2\sigma_u}.$$

Size moves price because observable flow reveals information; greater value uncertainty raises impact, and more uninformed flow lowers it. Crossing orders inside a batch shrinks the flow exposed to that inference. This is a mechanism model under Gaussian flow and competitive pricing; it calibrates nothing about Post Fiat's market.

**Netting residual.** Let $n$ signed orders $X_i$ be independent with mean zero, variance $\sigma_X^2$, and $\mathbb E|X_i|=\mu_{\text{abs}}$. Gross flow $G=\sum_i|X_i|$ has mean $n\mu_{\text{abs}}$; the net $N=\sum_iX_i$ is approximately $\mathcal N(0,n\sigma_X^2)$ by the central limit theorem, with mean absolute value $\sqrt{2/\pi}\,\sigma_X\sqrt n$. Hence

$$\frac{\mathbb E|N|}{\mathbb E[G]}\approx\sqrt{\frac{2}{\pi}}\;\frac{\sigma_X}{\mu_{\text{abs}}\sqrt n}.$$

If the magnitudes $|X_i|$ have coefficient of variation one—exponentially distributed sizes, say—then $\mathrm{Var}|X_i|=\mu_{\text{abs}}^2$, so $\sigma_X^2=\mathbb E[X_i^2]=2\mu_{\text{abs}}^2$ and the ratio becomes $2/\sqrt{\pi n}$: about 36% at $n=10$, 11% at $n=100$, and 3.6% at $n=1000$. Persistently one-sided flow with buy probability $p$ leaves a floor of $|2p-1|$ at any $n$; heavy tails, unequal sizes, and a thin batch weaken the result. Netting hides composition and reveals direction.

**What the residual reveals.** With equal-variance Gaussian orders, the published net $N=X_i+R$ is a Gaussian channel with signal $\sigma^2$ and independent noise $(n-1)\sigma^2$:

$$I(X_i;N)=\tfrac12\ln\!\Big(1+\frac{1}{n-1}\Big)=\tfrac12\ln\frac{n}{n-1}\approx\frac{1}{2n}\ \text{nats},$$

about a hundredth of a nat per batch at $n=51$. With unequal variances the term is $\tfrac12\ln(1+\sigma_i^2/\sigma_R^2)$, where $\sigma_R^2$ is the rest of the batch; a participant who dominates batch variance receives little cover, which motivates size limits. The bound concerns one batch residual and one signed order. Quotes, repeated participation, timing, and an operator who sees the book are separate channels.

**Batch length.** Model per-unit cost as staleness plus residual impact, $\text{cost}(\tau)=a\sqrt\tau+b/\sqrt{\Lambda\tau}$, with arrival rate $\Lambda$. Setting the derivative to zero gives

$$\tau^*=\frac{b}{a\sqrt\Lambda},$$

where both terms equal $\sqrt{ab/\sqrt\Lambda}$. Busier venues run shorter batches with more depth ($n^*=\Lambda\tau^*$ grows like $\sqrt\Lambda$), and volatile days want shorter batches. The FX post's seven-minute illustration is a model number. The boundary between demonstrated and proposed is sharp: bilateral atomic settlement under a public, expiring, capacity-bounded fixed quote has run on the controlled devnet with mainnet USDC on the dollar leg and sandbox WNOK on the krone leg, while the shielded frequent batch auction is proposed and its first version requires the matcher to see the book for one interval ([private FX settlement][fx]; [pNOK article][pnok-blog]).

### 1.8 Validators without a subsidy

With fixed supply and fee burn, the question is why an institution operates a validator rather than using the ledger passively. For operator $i$ over an accounting period, let $C_i$ be operating cost, $K_i$ opportunity and operational-risk cost, $\Delta p_iD_i$ the reduction in the operator's own expected settlement-disruption loss attributable to participating, $O_i$ the control and assurance benefit, and $J_i$ incremental service margin or retention. The participation surplus is

$$U_i^{\text{op}}-U_i^{\text{passive}}=\Delta p_iD_i+O_i+J_i-C_i-K_i.$$

Passive exposure to the ledger's success cancels from this difference unless the operator's participation changes the outcome. Free riding is therefore the default, and the case rests on $O_i$ and $J_i$: an issuer verifying its own epochs, a custodian holding its own copy of finality, a sponsor governing the registry that admits the next sponsor. Recruitment must anticipate exits early enough to complete a safe transition.

Deterrence is separate. With no stake to slash, a coalition $C$ over an influence window $W$ is deterred when attack gains fall short of business losses, expected accountable consequences, and execution cost:

$$G_C(W)<L_C(W)+p_C(W)\,A_C(W)+E_C(W).$$

Individual break-even implies nothing about coalitions: shared funding, common vendors, or a correlated shock can align otherwise viable operators. Admission therefore carries control-group and dependency checks, and the current fleet—six Foundation-administered validators with separate keys—establishes no independent control ([Cobalt adversarial results][cobalt-adv]). Only observed business behavior can calibrate this model.

### 1.9 The chain of authority

Two thresholds govern two decisions. For a block committee of $n$ validators,

$$f=\Big\lfloor\frac{n-1}{3}\Big\rfloor,\qquad q=\Big\lfloor\frac{2n}{3}\Big\rfloor+1,\qquad 2q-n>f\ \text{ for every }n,$$

since writing $n=3k+r$ with $r\in\{0,1,2\}$ gives $2q-n\in\{k+2,k+1,k+2\}$ against $f\in\{k-1,k,k\}$. Any two $q$-sets share a correct validator. From `consensus_v2_activation_height` (block 1 on the root-key profile), consensus v2 runs an explicit prepare/precommit protocol: $q$ prepare votes form a prepare quorum certificate that each validator verifies and durably persists as its lock before signing a precommit, $q$ precommit votes for the same non-nil block form the only commit certificate, and a proposal at view $v+1$ must carry a verified timeout certificate for view $v$ aggregating prepare-QC references under a height-gated `MergeSameBlock` rule that merges identical-block QCs at top rank while rejecting conflicting blocks ([finality][fin]; [consensus v2][cv2]). Intersection is the ingredient; the signer's lock, cross-phase round floor, and pacemaker rules complete the protocol.

**Governance across profiles.** Post Fiat supports two validator-governance models. On legacy and open-validator fleets, Cobalt governs declared validator trust. A trust view lists essential subsets; a subset with size $n_S$, fault budget $t_S$, and threshold $q_S$ must satisfy

$$t_S<2q_S-n_S,\qquad 2t_S<q_S,$$

so that two threshold sets share a correct member under the subset's own budget and no threshold set is majority-Byzantine. Two views are fully linked when they share a subset whose actual faults fit its budget and which retains enough correct members to reach threshold. The devnet's graph is one six-validator subset with $t_S=1,\ q_S=5$: five-of-six ratifies, four-of-six fails ([Cobalt implementation][cobalt-impl]).

A registry transition must also pass a cross-registry check. Let $\beta$ bound the number of distinct Byzantine identities across the transition's whole influence window—a union across time that may exceed any single committee's $f$. For every covered old row $S_o$ and new row $S_n$ with key-continuous shared members $C_{on}$,

$$I_{on}=\max\big(0,\ |C_{on}|-(|S_o|-q_o)-(|S_n|-q_n)\big)>\beta.$$

Local rows are insufficient. Old $\{A,\dots,G\}$ and new $\{A,B,H,\dots,L\}$, each one subset with $n_S=7,\ q_S=5,\ t_S=2$, both pass locally, yet $I_{on}=\max(0,2-2-2)=0$: quorums $\{C,D,E,F,G\}$ and $\{H,I,J,K,L\}$ are completely disjoint, and even $\{A,B,C,D,E\}$ and $\{A,B,H,I,J\}$ share only $\{A,B\}$, which $\beta=2$ faults exhaust; the transition fails and the old registry stays active. The checker extracts the cover from the two rooted graphs, deduplicates by subset identity, bounds it by profile, and requires it to match the proposer's witness exactly, so an unfavorable row cannot be omitted ([cover extractor][cover]). Completeness covers declared threshold rows in the rooted model, short of open-network quorum enumeration.

The August 2026 campaign exercised the full path:

```mermaid
flowchart TD
    A[Admission evidence packet: supplied scores, control groups, flags] --> B[Deterministic selector: reject > hold > add-candidate]
    B --> C[Cobalt RBC → ABBA → MVBA → DABC decision under the current trust graph]
    C --> D[Distinct ML-DSA-65 authorizations from the current registry, one per support vote, at least q]
    D --> E[Consensus v2 orders the update at its activation height]
    E --> F[Execution verifies bindings and applies the registry change]
```

Each authority has a defined scope. The selector produces a candidate from supplied fields; it cannot discover concealed shared control. Cobalt ratifies a scoped trust decision; it finalizes no blocks. Current-registry signers authorize the exact payload, parent lock, sequence, slot, and expiry, and old-rule authorizations are forbidden after activation ([handoff consumer][handoff]). The committee orders; execution activates; a rejected receipt leaves the registry unchanged. The Foundation retains authority over unrelated governance scopes. No authority can retroactively alter certificate thresholds, and loss of quorum halts the chain rather than lowering $q$. At height 924 on the legacy devnet, the legitimate rotation of validator 5 carried authorizations from validators 0–4 and committed; the treated-as-stolen old key's attempt had a decision certificate and one signature and was rejected for lack of current-registry authorization ([Cobalt adversarial results][cobalt-adv]). On post-quantum root-key profile chains, Cobalt transitions are disabled and roster rotations, emergency lattice retirement, and governance batches are authorized instead by a genesis-fixed **SLH-DSA-SHA2-256s** governance council under an explicit active validator cap of **7** ([validator profile][vprofile]; [profile changes][vchanges]). The profile currently supports a fixed genesis council threshold (for example, a single bootstrap key in the `--keyed-testnet` genesis profile) with no on-chain council-rotation variant yet—a deliberate bootstrap boundary prior to multi-operator production.

**The consensus obligation, pacemaker, and formal scope.** Separate high-water marks for prepare, precommit, and timeout admit a four-validator delayed-certificate schedule: prepare $X$ at view 0 with the certificate withheld; open view 1 and prepare $Y$ with an overlapping correct signer; deliver $X$'s certificate to obtain a lower-view precommit; deliver $Y$'s newer certificate to replace the lock. The signer therefore persists its phase marks before signing and enforces a **single durable cross-phase round floor** across prepare, precommit, and timeout, rejecting any round below the highest persisted mark across restarts ([round floor][cv2-fence]; [signer regression][cv2-delayed]; [round tests][cv2-rounds]). Progress is driven by a rotating-leader pacemaker with exponential view-timeout backoff (`30 s` base view timeout doubling per failed view up to a `300 s` cap) and relayed timeout certificates ([validator loop][vloop]). A Lean 4 formal model of consensus v2 verifies single-height cross-view commit agreement under explicit hypotheses and a timeout-certificate acceptance lemma under `MergeSameBlock`; progress requires a vote-compatible quorum and timely communication, and end-to-end liveness under partial synchrony remains formally unproved ([Lean consensus v2][lean-cv2]).

### 1.10 Settlement lanes and post-quantum network discipline

Ordered BFT consensus provides total order across shared state, but routing simple owned-object payments and bilateral swaps through multi-phase block consensus adds avoidable latency. Post Fiat therefore separates owned-object settlement into two prefunded lanes anchored back to ordered consensus ([settlement lanes][lanes]; [FastPay recovery][fastpay-spec]):

- *FastPay (owned-object payments and unwraps).* Accounts wrap eligible balances into versioned owned objects. In a first client-to-committee exchange, the owner collects $q$ approval votes into an approval certificate; in a second dependent exchange, validators durably apply that certificate, so $q$ verified durable apply acknowledgements confirm that at least $q-f$ honest FastPay committee members hold the effect. When the active block committee coincides with the FastPay committee, each block validator refuses to vote for any proposal that omits a durable unanchored effect it holds locally ([omission veto][omission-veto]). Each validator bounds its local unanchored admission window to match the per-block effect cap—though local backpressure alone does not establish a committee-wide backlog bound or guarantee next-block clearance across rotations ([FastPay runtime][fastpay-node]). Expired locks never release on a local wall-clock timer; they resolve solely through ordered consensus by consuming a valid certificate or cancelling under a quorum of validator cancel attestations ([owned recovery][owned-recovery]).
- *FastSwap (atomic two-party owned-object swaps).* FastSwap runs a separate multi-phase certificate protocol ([FastSwap types][fastswap-types]; [FastSwap tests][fastswap-tests]): both owners sign a swap intent to lock both legs, and the committee collects $q$ votes across dependent prepare and decision (`Confirm` or `Cancel`) phases, settling both legs atomically under a `Confirm`-only effects quorum certificate or releasing locks via `CancelApply` without partial settlement.

Three fast-lane engineering bounds remain open before sustained high-volume use: FastPay committees stay pinned for an epoch rather than tracking mid-epoch key rotations; terminal version fences and recovery reveals carry fixed lifetime ceilings awaiting epoch pruning ([FastPay types][fastpay-types]); and signer rollback guards track consensus heights rather than lane write-ahead log entries.

**Bounding post-quantum bloat, jitter, and storage.** Multi-kilobyte post-quantum signatures and slower verification times create wire amplification, tail-latency jitter, and disk growth unless constrained directly in protocol validity rules and node architecture. Post Fiat enforces four architectural bounds (exact limits and source paths are listed in Part 3):

- *Payload and verification-unit budgets.* Protocol validity caps batch transaction payload bytes and transaction count independently of outer certificate or transport envelopes ([mempool DAG][mempool]), caps root-account control operations and per-block FastPay effects, and meters expensive stateless hash-based root/successor verifications far above active everyday lattice verifications—reserving 1,024 verification units of headroom during FastPay direct-effect admission against the genesis block verification ceiling (which defaults to 4,096 units) ([root accounts][root-accounts]; [block budget][block-budget]).
- *Compact certificates and on-demand blocks.* Root-key chains omit repeated public keys through position-indexed vote sets, avoid duplicating quorum signatures across block certificates, and propose blocks on demand when transactions or durable fast-lane effects are ready—emitting periodic empty heartbeat blocks only on a slow configurable cadence to keep liveness observable ([validator loop][vloop]).
- *Keyed Merkle storage and isolated signers.* Transactional block/metadata storage and a keyed Merkle state engine with write-ahead logging and background checkpoints (plus non-fatal synchronous fallback under read contention) scale commitment cost with modified keys rather than total account count ([keyed runtime][keyed-runtime]; [state engine][state-engine]). Validator private keys run inside a separate OS-user signer process behind a peer-UID-checked local socket with persist-before-sign guards and atomic startup verification of vote, proposal, and link keys ([validator signer][vsigner]; [signer guard][vguard]).

### 1.11 AI-assisted governance and indexing

Some inputs to public methodologies and to governance evidence are qualitative: whether a company expresses a theme, whether two filings describe one controller. Post Fiat admits machine interpretation for exactly one step—converting committed evidence into a typed, cited answer under a closed schema—and confines everything else to deterministic code. Let $E$ be the evidence packet, $P$ the prompt, $Q$ the closed schema, $M$ a pinned inference profile, and $V_Q$ the parser. The model step is $A=V_Q(M(P,E,Q))$; a deterministic selector then computes the result from policy, current state, $E$, and $A$ with no model calls. Replay means an independent operator running the same profile on the same request bytes obtains the same response bytes. It proves reproduction under a pinned profile and says nothing about semantic truth, source correctness, or performance.

The agentic-index methodology applies this to portfolios. A frozen model scores each company in a 1,000-company universe against a public rubric; scores of 70 or more qualify; for a qualifying company $i$,

$$\text{strength}_i=\frac{s_i-70}{30},\qquad \text{scale}_i=\sqrt{\text{mcap}_i}\;e^{0.03\,z_i},\qquad w_i^{\text{pre}}=0.2\,\frac{\text{strength}_i}{\sum_k\text{strength}_k}+0.8\,\frac{\text{scale}_i}{\sum_k\text{scale}_k},$$

with $z_i$ the population z-score of routed profitability, weights above 20% clipped and redistributed proportionally, and the result normalized to one trillion integer units by largest remainder with CIK tie-break. A universe with fewer than five qualifying names cannot satisfy the cap and is rejected ([agentic indexing][agentic]). These are one methodology's parameters. The blend also requires positive aggregate strength: an all-70 qualifying set has a zero denominator and needs an explicit registered rule before use. A replayed score changes no ledger state until a registered series and epoch policy accept it, and that registry is proposed.

Validator admission has the same shape. A model interprets a public admission packet into typed fields under a fixed schema; the selector orders outcomes reject > hold > add-candidate, holding on missing or conflicting evidence and rejecting established shared control; Cobalt and current-registry authorization, never the model, change validator trust ([admission policy][admission]).

The proposed methodology registry requires deletion monotonicity. For $E'\subseteq E$ obtained by deleting inputs a registered methodology requires, the authorized ledger actions satisfy $\mathcal A(E')\subseteq\mathcal A(E)$. A missing liability, failed constituent record, or absent replay receipt blocks the dependent action rather than improving a valuation, dropping a constituent, or renormalizing the survivors. The numerical result may move either way when evidence changes; the restriction governs permission to act.

### 1.12 What post-quantum cryptography covers

Launching with classical signatures writes years of vulnerable public keys into immutable history, whereas putting 30 KB stateless hash-based signatures on every transaction and consensus vote would destroy throughput. Post Fiat resolves that sizing tradeoff with a **two-tier post-quantum key hierarchy** active from genesis on the root-key profile (replacing the legacy devnet's single-scheme `ML-DSA-65` keys; exact FIPS 203/204/205 parameter sizes are tabulated in Part 3) ([root accounts][root-accounts]; [validator profile][vprofile]; [transport session][tsession]).

Each post-quantum account derives a permanent 32-byte `RootAddress` (`pf` + 64 hex characters) from the truncated `SHA3-384` digest of its domain-separated 64-byte `SLH-DSA-SHA2-256s` public key ([root address][root-addr]). Truncating to 256 bits keeps addresses and cross-chain vault receipts compact at a 128-bit classical collision margin (lower against quantum collision search, an explicit sizing tradeoff). The cold root signs rarely—appointing or replacing hot epoch-bound `ML-DSA-87` everyday keys or spending guards, with `SLH-DSA-SHAKE-256s` reserved as a hash-based successor if governance retires lattice keys. Validators follow the same split: active consensus voting uses `ML-DSA-87`, while emergency fallback voting and peer-session link identities use separate `SLH-DSA-SHA2-256s` keys authenticating ephemeral `ML-KEM-1024` + AES-256-GCM transport sessions. Under compact vote sets ($n=6$ or $n=7$, both with $q=5$), an active `ML-DSA-87` quorum carries $5\times4{,}627=23{,}135$ signature bytes per QC without repeating public keys (versus $5\times29{,}792=148{,}960$ bytes after council-authorized fallback to `SLH-DSA-SHA2-256s`). Scaling beyond the 7-validator profile cap toward larger committees (for example $n=35, q=24$, where raw `ML-DSA-87` signatures reach `111,048` bytes per QC before framing) remains an explicit qualification milestone.

The post-quantum perimeter is exact. Account authorization, validator consensus, and inter-validator transport are post-quantum from genesis on the root-key profile, and the separate single-asset private-payment pool uses hash-based Binius proofs with `ML-KEM-1024` envelopes ([private payments][pq-payments]). In contrast, **Asset-Orchard** authorization (RedPallas), its Halo2 proofs over the Pasta curves, its classical note encryption, **SP1 Groth16** reserve and bridge proofs, and external Ethereum/Solana bridge contracts remain classical. A break in classical note encryption would expose historical Asset-Orchard ciphertexts without moving value; the turnstile bounds what a soundness break can withdraw and repairs nothing.

---

## Part 2 — Business Case

### 2.1 Why enter through the buy side

Ripple pursued an internet of value through cross-border payments using XRP, positioning a public ledger against correspondent-banking messaging. Incumbents there have moved: SWIFT reports a tokenized-deposit ledger ready for initial use with 17 banks preparing live pilots, orchestrating payments while final settlement stays in existing systems ([SWIFT][swift]). Competing there means competing with the incumbent's own tokenization.

Crypto's demonstrated demand points elsewhere. Perpetual futures have become deployer-extensible infrastructure over HyperCore's margining and order-book stack ([HIP-3][hip3]); tokenized shares exist with regulated custody and institutional primary mint and redemption ([Coinbase Tokenize][coinbase]); published model portfolios rebalance directly in users' wallets, separating methodology from execution ([Bitwise ATP][bitwise]). Each is a buy-side activity—owning, valuing, hedging, rebalancing—and each recurs. Ownership creates repeated demand for what a settlement ledger can supply and a messaging network cannot: value verified at issuance, private transfer with public accounting, atomic exchange of two exposures. FX settlement shows how much settlement risk persists even among sophisticated counterparties—about \$5.2 trillion of daily obligations settle payment-versus-payment against \$1.4 trillion still settled gross and bilaterally ([BIS settlement survey][bis-settle])—though this paper treats payments as a use of the chain rather than its entry.

A private ledger with a common valuation interface serves this market because diligence becomes a sequence of object checks. A holder verifies a methodology receipt, a reserve proof, a primary-market receipt, and a swap's nullifiers and commitments, each answering one question, in place of a sequence of counterparty inquiries. Issuers gain a repeatable accounting and settlement workflow; holders gain a claim they can inspect and move without informing the market.

### 2.2 The target issuer and the adoption sequence

The proposed first customer is an issuer that already maintains a liquid, regularly marked portfolio and serves participants who can use a primary subscription and redemption channel: the sponsor of a rules-based thematic equity portfolio, or the manager of a short-duration reserve whose holdings are observable at a broker or venue. Such an issuer already produces the observations a reserve epoch needs; it wants primary flow at NAV, and its participants value confidential positions. Integration cost depends on the quality and accessibility of those existing records. What it buys is the workflow: register a profile, prove an epoch, issue and redeem against it, and let holders settle privately.

The adoption sequence begins with one reserve, one legal wrapper, one settlement route, and a small set of primary participants. The pilot must complete funded subscription, private transfer, redemption, and recovery while measuring proof cost, elapsed time, failed operations, and reconciliation effort. The second issuer reuses the profile and integrations; later assets earn their place through repeated use and shared liquidity. The A666 and pNOK records establish the primitives this sequence relies on. Customer commitments and recurring volume remain to be demonstrated, and the sequence is a proposal.

### 2.3 One holder's path

Dana subscribes to a NAVCoin whose asset is a thematic equity portfolio. Amounts and the legal arrangement are illustrative; the example assumes USDC at USD parity. Each step names its mechanism and its evidence.

*Methodology.* The sponsor publishes the universe, rubric, threshold, blend, cap, and normalization of §1.11. In the August demonstration 4,000 score responses across four themes replayed byte for byte on a second H200, and one theme was rejected because only three names cleared the threshold ([agentic indexing][agentic]). In the top-1,000 study, 2,552 of 2,552 tested artifacts replayed exactly, covering 85.38% of a 2,989-artifact corpus at the stated cutoff; nine of eleven initially unresolved outputs later matched under a stricter profile, two hit the same generation limit twice, and a separate fixed-24 batch profile produced one mismatch in 137 comparable outputs ([replay summary][replay-summary]; [runbook][runbook]). Replay is a serving discipline for one model, one runtime, and one hardware class. The on-ledger series registry is proposed.

*Custody and proof.* A broker holds the shares and a cash buffer under a regulated arrangement. Because the quantity source is a broker response, the epoch's value lands in `attested_value` ([public values][pv]). Suppose the finalized epoch shows \$10,000,000 against 10,000,000 units: NAV \$1.000000.

*Primary acquisition.* Dana deposits 1,005,000 USDC into the Ethereum-mainnet vault and receives pfUSDC once the ingress proof verifies; the recorded mainnet run completed deposit inclusion through withdrawal inclusion in 20 minutes 12 seconds ([A666 current state][a666]). She subscribes for 1,000,000 units at the pre-inflow NAV with $m_I=1.005$: \$1,000,000 enters the reserve, \$5,000 enters fee custody, supply becomes 11,000,000, and NAV stays \$1.000000. The same accounting ran on mainnet for 100.5 USDC → 100 A666 → 100 wA666, canonical and wrapped supply each rising by exactly 100,000,000 atoms. Private issue and redeem have committed on the six-validator fleet; the latest qualification passed the redemption latency gate and missed the issue gate ([A666 current state][a666]). A666 v2 with mainnet pfUSDC carries the current evidence; a651 is historical lineage, a652 controlled swap evidence only, and the Arbitrum pfUSDC route is closed to new ingress after roughly 6.4-day trustless confirmations ([assets and venues][venues]).

*Private exchange.* Dana shields her units and later exchanges 200,000 of them for a NAVCoin representing a short-duration debt reserve. Both notes are consumed and two outputs created in one transition; neither asset's $V$ or $S$ moves. The primitive is the pNOK swap: 19 controlled private jobs, exact replays rejected without effect, six validators converged ([pNOK acceptance report][pnok-report]). Statistical cover depends on how many other trades share the pool and the batch.

*Exit.* Dana redeems at $m_R=0.9995$ while the epoch is fresh and the asset unhalted. Her recovery depends on the broker's honesty, the custodian's delivery, and the legal structure holding the shares; the ledger checks issuance and redemption against the finalized, counted value. If the sponsor stops proving, minting and redemption initiation fail closed, protecting the accounting and trapping holders during distress. A separately specified emergency exit—trigger conditions, authorization path, priority, and loss allocation—is a proposed requirement before production use ([Post Fiat, Canton, and XRP][canton]).

### 2.4 From one instrument to a product line

The objects compose. A **single-stock options tracker** is a rulebook that selects and rolls call contracts on one company; the September demonstration computed targets for Micron and Nvidia from Nitro-attested Schwab observations, verified two SP1 proofs, and accepted both through isolated four-validator receipt tests over a 408-byte public interface binding program, methodology, parameters, collection, prior state, and target—with hypothetical starting cash and no options bought ([options record][options-record]). A **short-perpetual NAVCoin** would package one isolated strategy as a fungible unit, with leverage belonging to the series so that a "leverage slider" selects among series; the 90-day funding study across 47 eligible HIP-3 markets found shorts received positive net funding in 85.11% of markets with a median +2.50% of constant 1× notional, and +2.56% volume-weighted across 30 matched U.S.-listed markets against a +0.83% stock-loan rebate proxy—historical cash flow under a fixed rule that guarantees nothing ([UltraShort][ultrashort]). A **private FX pair** is two reserve-backed currency assets and one atomic swap, with the batch layer proposed. A **rules-based portfolio** is a NAVCoin whose reserve is constructed by a replayable methodology, so the replay receipt becomes one more object the reserve profile binds ([single-stock option indices][options]). The historical large-cap backtest of the fundamental discipline (10.92% CAGR against 8.98% for SPY over 1998–2026, correlation 0.949, insignificant five-factor alpha) validates the accounting route and says nothing about the live thematic blend ([agentic indexing][agentic]).

### 2.5 Revenue, costs, and participants

Native fees burn and fund no one. A NAVCoin business earns from its published terms. A666 supplies one schedule: a 50-basis-point issue spread and a 5-basis-point redemption spread, both custodied outside NAV assets ([primary-market accounting][pma]). For subscription principal $Q_I$ and redemption principal $Q_R$ in a period, gross spread before integer rounding is

$$R_{\text{spread}}=0.005\,Q_I+0.0005\,Q_R;$$

one million of subscriptions and one million of redemptions yield 5,500 in gross spread. This measures revenue at the stated policy and forecasts no volume. Against it the operator pays proof generation, observation and attestation, custody, investor servicing, compliance, infrastructure, and route costs (bridge gas and finality proofs) from revenue or separately contracted fees. Methodology sponsors earn under terms they publish, on the model in which methodology fees are separated from execution fees ([Bitwise ATP][bitwise]). Observers, collectors, and replay operators are paid for measurable service work; registration is open and independent of validator status ([proof of reserves][por]). Validators justify their cost through the incremental surplus of §1.8, so the natural candidates are the issuers, custodians, and sponsors whose products run on the ledger.

The record supplies one measured cost input: a June 2026 Asset-Orchard benchmark on a 32-vCPU host produced a swap proof in 5.780 seconds and verified it in 66 milliseconds with cached keys; the proof occupied 6,816 bytes. Cold proving-key setup took about 330 seconds. At a whole-host price of $H$ per hour, exclusive hot proving time costs approximately $0.001606H$ per proof before utilization, setup, and service overhead. This measurement covers the swap circuit; reserve proofs, attestation, custody, compliance, and bridge operations require their own quotations ([prover benchmark][prover-cost]).

The spread also gives an immediate budget test. With equal subscription and redemption principal $Q$, gross spread is $0.0055Q$. A period's all-in cost $C$ therefore requires $Q\ge C/0.0055$. Cost budgets of 5,000, 25,000, and 100,000 require roughly 0.91 million, 4.55 million, and 18.18 million of principal **on each side**. These are sensitivity cases, with cost and volume measured in the same currency and period. The pilot must replace each budget with measured costs at its tested volume. A million in and a million out support a total cost budget of 5,500; costs above that exhaust the spread.

Primary participants are the channel that connects price to NAV (§1.4). An issuer must designate participants funded to subscribe and redeem, agree their access and timing relative to epoch freshness, and accept that their round-trip cost sets the band within which $d_t$ can persist. A viable pilot shows positive contribution after these costs and repeat demand at the quoted fees.

### 2.6 Legal wrapper, eligibility, and disclosure

These are product requirements an issuer must satisfy; the paper claims no established compliance for any instrument. The legal wrapper must identify the holder's claim, custody segregation, permitted investors, redemption rights, governing jurisdiction, and insolvency priority. Operating terms must assign investor checks, sanctions screening, recordkeeping, and transfer restrictions to identifiable parties. An eligibility check at ingress alone leaves later shielded transfers unresolved; a restricted instrument needs an enforceable eligibility rule across its entire transfer path before that path may carry it. The local Orchard disclosure packet (§1.6) lets a holder show one output to an auditor or counterparty without exporting keys. Full Asset-Orchard eligibility enforcement and a governed disclosure-policy layer are designs without a live consumer, and Cobalt's present authority is confined to validator trust. Signed legal documents create the off-chain obligations; ledger receipts supply evidence of the corresponding recorded actions.

### 2.7 Why a dedicated ledger

The strongest alternative is an existing chain with custody integrations, NAV-gated contracts, privacy infrastructure, and established liquidity. Post Fiat must justify the consensus, governance, and integration dependencies it adds.

| Issuer decision | Post Fiat | Existing-chain alternative | Evidence needed to choose |
|---|---|---|---|
| Where valuation constrains issuance | Registered profiles and finalized epochs are ledger validity rules; the Ethereum contracts enforce compact PFTL outputs without reinterpreting NAV ([assets and venues][venues]). | Issuer contracts with oracle integrations enforce a NAV policy. | Integration and assurance cost across several series. |
| How private trades settle | Asset-Orchard checks both legs and per-asset conservation in one transition. | A compatible private execution layer can supply an equivalent atomic boundary. | Transaction coverage, disclosure needs, attainable liquidity. |
| How users enter and exit | A666: recorded primary path, 20 m 12 s Ethereum-mainnet round trip, Ethereum representation. | Tokenization platforms with established custody and primary channels. | Full-cycle cost, latency, capacity, recovery under actual terms. |
| Who maintains the rules | Cobalt ratifies validator trust on open-validator profiles; root-key chains use a genesis-fixed SLH-DSA council; two-tier post-quantum authorization and `ML-KEM-1024` transport run from genesis on the root-key profile, with FastPay and FastSwap owned lanes implemented and tested at `999cfb821` (deployment status tracked separately). | Host-chain classical consensus, contract governance, and separate L2/sequencer layers. | Independent operation, council rotation, and reviewed update procedures. |

Post Fiat's intended advantage is reuse: one reserve interface, one supply discipline, one private settlement model, and one governance path across many issuers. That advantage becomes commercial when the second and third products cost less to integrate and operate than separate deployments elsewhere. The record establishes the building blocks; comparative integration cost and customer demand remain open measurements.

### 2.8 Risks that define the claim

A NAVCoin's risks are the definition of the financial claim. *Source*: a broker or venue can misreport; the trust-class buckets show which values rest on attestation. *Issuer*: proving can stop, and the asset fails closed; undisclosed liabilities escape every proof. *Execution*: a strategy can be liquidated, gapped, or mis-marked; funding can turn negative; a primary order can fail its freshness check and refund. *Legal*: an on-ledger redemption right differs from a court judgment, and the wrapper decides recovery. *Cryptographic*: Asset-Orchard, SP1 Groth16 proofs, and external bridge contracts remain classical. Asset-Orchard's public turnstile bounds withdrawals from an asset's shielded pool; an unsound SP1 reserve proof instead affects accepted NAV and primary issuance (bounded only by profile caps and route settlement cash, not the Orchard turnstile); a bridge-proof failure is bounded only by per-route contract limits where configured (for example, A666 enforces a 250,000-unit per-export-packet cap and a 2,000,000-unit net wrapped cap, bounding packet size and outstanding exposure rather than cumulative losses across releases or other routes); and the separate post-quantum single-asset payment pool is unaudited and rehearsal-gated. *Governance*: fail-closed rejection preserves a captured or deadlocked registry as faithfully as a good one, one organization administers today's fleet, and the root-key profile's genesis-fixed SLH-DSA council cannot yet rotate itself on chain. *Fast lanes & consensus*: FastPay committees are pinned per epoch, terminal fence (`65,536`) and reveal (`4,096`) bounds require epoch pruning before sustained high-volume use, and while consensus v2 agreement and timeout-certificate view change are modeled in Lean 4, end-to-end liveness under partial synchrony remains formally unproved. The market prices what it can see, and the protocol's work is to make these visible.

---

## Part 3 — Implementation Details

Each row states a claim at the scope its evidence supports. "Proof" names the kind of evidence: a derivation under assumptions, inspectable source with retained tests, a cryptographic verifier, a Lean 4 formal model, or a project-authored execution or replay record under named conditions. Source references pin `postfiatl1v2` at `999cfb821` and `postfiatorg.github.io` at `f930703e`. No row certifies production readiness: the fleet remains Foundation-administered, A666 and pNOK ran on the legacy devnet, live network deployments are tracked separately in fleet status records, and the batch matcher, index registry, council rotation, FastPay fence pruning, and emergency exit remain proposed.

| Claim | Proof | Codebase reference |
|---|---|---|
| Floating-NAV assets carry explicit proof profiles, reserve epochs, supply bounds, and freshness rules enforced at submission, finalization, mint, and redeem. | Inspectable source and retained execution tests. The lifecycle test uses a placeholder profile; it establishes state-machine behavior only. | [market_nav_asset_types.rs][types]; [nft_escrow_asset_execution.rs][nav-exec] |
| A reserve packet is rejected unless `verified_net_assets × u ≥ supply × nav_per_unit`; the provider-neutral profile also requires the exact conservative floor. | Validity rule in the `NavReserveSubmit` arm; derivation in §1.2. Denominator authenticity is a separate obligation. | [nft_escrow_asset_execution.rs][nav-exec] |
| Primary subscription raises reserve principal and valid supply together; redemption lowers both; spreads are custodied outside NAV assets. | Canonical accounting document; private primary transitions credit or debit `settlement_reserve_atoms`, `authorized_valid_supply_atoms`, and `non_nav_spread_atoms` in one transition. | [primary-market-accounting.md][pma]; [nav_vault_asset_execution.rs][vault] |
| A secondary exchange changes ownership and leaves reserves and economic supply unchanged. | Accounting model; retained tests cover mint, offer-book trade, and redeem separately. Swap validity is a distinct obligation. | [market_nav_execution_tests.rs][mn-tests]; [primary-market-accounting.md][pma] |
| SP1 reserve verification binds disclosed inputs, policy, freshness, and outputs, and separates cryptographic, attested, and controlled value. | Groth16 verifier against a profile-pinned program key; fixed 584-byte public-values ABI. Establishes computation and bindings; undisclosed liabilities and custody solvency lie outside it. | [nav_sp1_verifier.rs][sp1v]; [nav_reserve_public_values.rs][pv]; [reserve-proof-guest main.rs][guest] |
| Brokerage-sourced observations are classified attested, never cryptographic; public-source observations are compared under tolerance. | Adapter design with golden commitment vectors; observation and valuation code; drift study over a live venue vault (0.0005 bp, zero identical snapshots). | [yolo-options-reserve-profile.md][yolo-profile]; [hyperliquid.py][hl-py]; [basis_policy.py][basis-py]; [navcoin-proof-of-reserves.md][por] |
| Source-labelled cash receipts have explicit route, finality, allocation, and egress boundaries with SP1 ingress/egress programs and 32-byte post-quantum Solana vault receipts (`PFSOLRC2`). | Inspectable execution code, conservation checker, Solana vault program, and zkVM guests. Ethereum mainnet and legacy Solana USDC funded devnet-2 trials; the Arbitrum route is deprecated; `PFSOLRC2` 32-byte root receipts are implemented and unit-tested on `public/main`, with no live bridge deployment recorded in this commit. | [pfusdc-ingress main.rs][ingress]; [pfusdc-egress main.rs][egress]; [vault_bridge_conservation.rs][conservation]; [solana_bridge.rs][solana-bridge-types]; [pfusdc-vault][sol-vault]; [nav_vault_asset_execution.rs][vault] |
| A wrapped NAVCoin represents the same economic supply; the controller mints only against an accepted PFTL receipt under route and packet caps. | Inspectable Solidity. The 100.5 USDC → 100 A666 → 100 wA666 Ethereum-mainnet / Post Fiat devnet-2 run is a dated project record. | [PFTLUniswapPrimaryMarketV2.sol][solidity]; [A666 current state][a666] |
| Asset-Orchard proves per-asset value conservation and spend authorization for two-leg swaps; nullifier, anchor, statement, and authorization are separate checks. | Inspectable circuit and retained tests under a local Halo2 profile. Security requires Halo2 soundness and correct custom constraints. | [asset_orchard.rs][ao]; [asset_orchard_circuit.rs][circuit]; [asset_orchard_circuit_tests.rs][ao-tests] |
| A controlled private currency swap settled both legs atomically under a public fixed quote (20 pfUSDC for 210 pNOK; ten acquisitions, nine inverse swaps; 18 of 18 checks) and recovered from validator, prover, and wallet-proxy restarts with duplicates rejected. | Project-authored acceptance and recovery reports (`retry_count: 2`, supply unchanged). Sandbox WNOK, operator-controlled checkpoint, pre-arranged rate; no price discovery or independent audit. | [pnok acceptance report.json][pnok-report]; [pnok recovery-faults report.json][pnok-recovery]; [shielded_batch_actions.rs][sba] |
| Private primary issue and redemption are explicit transitions bound to the finalized NAV packet and its freshness limit. | Inspectable transition functions; A666 record of committed transitions with a qualification that passed the redeem latency gate and missed the issue gate. | [nav_vault_asset_execution.rs][vault]; [A666 current state][a666] |
| Cached-key swap proving took 5.780 s and verification 66 ms on a 32-vCPU host, with a 6,816-byte proof. | Project benchmark; about 330 s of cold proving-key setup. A swap-circuit measurement, excluding other proofs and operating services. | [zk-prover-k15-circuit-optimization.md][prover-cost] |
| A holder can produce and a recipient verify a redacted disclosure packet for one Orchard output without key export. | Inspectable local tooling. Per-output scope; eligibility enforcement across Asset-Orchard transfers has no retained implementation. | [disclosure.md][disclosure]; [privacy.rs][privacy-src] |
| Cobalt ratifies scoped validator-trust updates; a live update requires a decision certificate plus distinct current-registry ML-DSA authorizations bound to payload, parent lock, sequence, slot, and expiry. | Inspectable consumer source and retained handoff tests; RBC/ABBA/MVBA/DABC construction and signing. Block finality is separate. | [cobalt_handoff.rs][handoff]; [rbc_abba_mvba.rs][rbc]; [dabc_registry.rs][dabc] |
| Trust graphs are rooted objects; the safety cover is extracted from the graphs, deduplicated, bounded by profile, and required to match the witness. | Inspectable extractor and graph source; bounded input model and supplied fault budget are essential assumptions (§1.9). | [cobalt_cover_extractor.rs][cover]; [trust_graph_governance.rs][tg] |
| Old/new transition obligations—local rows, budget binding, cover bound, key-continuity intersection, conflict rules—are executable checks with fixtures. | Project fixture report (May 2026): one rotation accepted, seven invalid fixtures rejected for named reasons. Controlled checker. | [cobalt-transition-safety-proof.md][tsp]; [proof report][tsp-report] |
| Admission selection checks supplied evidence, holds on missing or conflicting fields, and rejects established shared control, with rejection outranking hold. | Inspectable selector and retained tests. Independent exposure, control, and evidence truth are upstream obligations. | [validator_admission_policy.rs][admission] |
| Production and two independent oracles agreed on 10,240 generated trust-graph cases; 108 Byzantine cases and 442,368 searched schedules produced zero conflicting roots, false accepts, or false halts. | Project-authored summaries (E1, E2), bounded to the generated corpus and the six-validator graph. | [e1 summary.json][e1]; [e2 summary.json][e2] |
| Tampered history and forged catch-up were rejected (24 and 18 cases); six interrupted recoveries restored byte-identical history; rollback and return committed at 922/923; a legitimate rotation committed at 924 and a stolen-key attempt was rejected. | Project-authored summaries (E3, E5). Six Foundation-administered validators; the independent-operator gate (E6) remains open. | [e3 summary.json][e3]; [e5 verifier.json][e5]; [e6 decision.json][e6] |
| Consensus v2 persists prepare, precommit, and timeout marks, a lock, and a high QC before signing, enforces one cross-phase round floor, applies height-gated `MergeSameBlock` timeout QCs, runs a 30 s→300 s exponential pacemaker, and commits only on a non-nil precommit QC. | Inspectable signer, durable store, production-path delayed-certificate regression, and Lean 4 formal model (proving single-height cross-view commit agreement under explicit hypotheses and a timeout-certificate acceptance lemma; end-to-end liveness remains formally unproved). | [consensus_v2.rs][cv2]; [consensus_v2_store.rs][cv2-store]; [round floor][cv2-fence]; [signer regression][cv2-delayed]; [round tests][cv2-rounds]; [validator_loop.rs][vloop]; [Lean consensus-v2][lean-cv2] |
| FastPay owned-object payment lane: approval-certificate collection plus durable application acknowledgements, mandatory local-effect block anchoring with omission veto, 64-effect local admission backpressure, and consume-or-cancel consensus recovery. | Inspectable recovery types, execution, local backpressure, omission veto, and multi-validator tests on `public/main`. Current bounds: epoch-pinned committees, 65,536 terminal fence / 4,096 reveal ceilings pending pruning, and consensus-height rollback guards. | [settlement-lanes.md][lanes]; [fastpay-payment-recovery-v1.md][fastpay-spec]; [fastpay_recovery_types.rs][fastpay-types]; [block_replay_wallet.rs][omission-veto]; [fastpay_recovery_node.rs][fastpay-node]; [owned_transfer_recovery.rs][owned-recovery] |
| FastSwap atomic two-party owned-object swap lane: dual-owner signed swap intents with dependent prepare and decision (`Confirm` or `Cancel`) phases, settling atomically under a `Confirm`-only effects quorum certificate or releasing locks via `CancelApply`. | Inspectable FastSwap types, service logic, and multi-validator integration tests on `public/main` (distinct protocol from FastPay; live activation tracked separately in fleet status records). | [settlement-lanes.md][lanes]; [fastswap_types.rs][fastswap-types]; [fastswap_local_six.rs][fastswap-tests] |
| Bloat, jitter, and storage discipline: 1 MiB batch payload / 1,024-tx cap, `ROOT_VERIFY_FEE = 128` verification units for `SLH-DSA` root/successor vs `1` for active `ML-DSA-87` (direct-capacity check reserves `1,024` verification units against the genesis ceiling, default `4,096`), 4 root controls/batch (`64` pending), 16 FastPay inputs/transfer, 64 FastPay effects/block, compact position-indexed vote sets, on-demand + configurable heartbeat blocks (300 s default), keyed Merkle ledger (`redb` + `state_engine`), and OS-isolated two-user validator signers. | Inspectable mempool, budget, storage runtime, state engine, signer guard, and retained unit/multi-process tests on `public/main` (`999cfb821`); operational testnet deployments are tracked separately in fleet status records. | [mempool_dag lib.rs][mempool]; [root_accounts.rs][root-accounts]; [account_block_budget.rs][block-budget]; [keyed_ledger/runtime.rs][keyed-runtime]; [state_engine/store.rs][state-engine]; [validator_signer.rs][vsigner]; [validator_signer_guard.rs][vguard] |
| Two-tier post-quantum key hierarchy (`SLH-DSA-SHA2-256s` root/fallback/link/council, `ML-DSA-87` everyday & active votes, `SLH-DSA-SHAKE-256s` successor, 32-byte `SHA3-384` `RootAddress`, `ML-KEM-1024` + AES-256-GCM transport, 7-validator profile cap) plus separate hash-based Binius single-asset private-payment pool (`PFSH03`, `ML-DSA-65` spend auth). | Inspectable provider source, NIST vector tests, validator profile, retirement tests, and transport session on `public/main` (`q=5` active ML-DSA-87 QC = 23,135 sig bytes; 5 SLH fallback sigs = 148,960 B). Asset-Orchard and SP1 Groth16 remain classical; `PFSH03` ran on legacy `devnet-2` (blocks 1912–1914) and is unaudited and rehearsal-domain gated with 20-byte exits on `public/main`. | [crypto_provider lib.rs][crypto]; [root_accounts.rs][root-accounts]; [address.rs][root-addr]; [validator_profile.rs][vprofile]; [changes.rs][vchanges]; [transport_session.rs][tsession]; [private-payments.md][pq-payments] |
| Option-target calculation and verification bind methodology, parameters, attested collection, and prior state over a 408-byte ABI; two targets (MU, NVDA) were accepted through isolated four-validator receipt tests. A target receipt grants no trading, reserve, or issuance authority. | Deterministic calculator, SP1 guest, registered verifier, and tests for malformed proofs and duplicate registrations; dated record with hypothetical \$100,000 per tracker and no brokerage orders. | [yolo_target.rs][yolo-target]; [yolo-target-guest main.rs][yolo-guest]; [yolo_target_verifier.rs][yolo-verifier]; [yolo_target_public_values.rs][yolo-pv]; [yolo_target_execution_tests.rs][yolo-tests]; [demo-record.json][options-record] |
| 2,552 of 2,552 tested index score artifacts replayed byte for byte on a second H200 (85.38% of a 2,989-artifact corpus); another batch profile produced one mismatch. Model classification feeds deterministic construction (threshold 70, 20/80 blend, 20% cap, largest remainder), and an infeasible universe is rejected. | Project-authored replay summary under pinned profiles; public evidence-builder script and original/replay comparison files. Reproduction only; the PFTL series registry is proposed. | [replay summary][replay-summary]; [determinism runbook][runbook]; [build_agentic_index_evidence.py][evidence-script]; [agentic-indexing.md][agentic] |
| A disclosed-leverage statement over six legs is verifiable from public Arbitrum state with a standard-library script. | Cryptographic verifier on Arbitrum One plus a public checker of buckets, policy hash, and program key. Hidden-witness reproduction and liability completeness are separate claims. | [verify_proof_of_leverage.py][pol-script]; [proof-of-leverage.md][pol] |

### Post-quantum cryptographic parameter schedule (`999cfb821`)

| Role | Standard / Scheme | Public key | Signature / CT | Purpose & cadence |
|---|---|---:|---:|---|
| Account root identity | `SLH-DSA-SHA2-256s` (FIPS 205) | 64 B | 29,792 B | Cold root; derives 32-byte `RootAddress`; appoints/replaces everyday keys & spending guards |
| Account everyday key | `ML-DSA-87` (FIPS 204) | 2,592 B | 4,627 B | Hot epoch-bound key; signs transfers, swaps, and fast-lane orders |
| Account successor fallback | `SLH-DSA-SHAKE-256s` (FIPS 205) | 64 B | 29,792 B | Hash-based fallback if governance retires lattice everyday keys |
| Validator active votes | `ML-DSA-87` (FIPS 204) | 2,592 B | 4,627 B | Active-regime consensus v2 proposals, prepare/precommit/timeout QCs, FastPay committee |
| Validator emergency fallback | `SLH-DSA-SHA2-256s` (FIPS 205) | 64 B | 29,792 B | Consensus vote signing after council-authorized lattice retirement |
| Validator link identity | `SLH-DSA-SHA2-256s` (FIPS 205) | 64 B | 29,792 B | Peer-session identity authentication (independent from vote and fallback keys) |
| Validator peer transport | `ML-KEM-1024` (FIPS 203) + AES-256-GCM | 1,568 B | 1,568 B ct | Ephemeral post-quantum peer key exchange authenticated by SLH-DSA link keys |

---

## References

All Post Fiat source files, documents, and records cited above resolve to `postfiatorg/postfiatl1v2` at frozen `public/main` commit `999cfb8218d44376be2cfd4036a4b66e70db5f46` or `postfiatorg/postfiatorg.github.io` at commit `f930703e32433a9eb9d74708c2423ebde17832b4`, through the inline links.

**External primary sources.** SWIFT, "Swift's blockchain ledger ready for use; 17 banks set to pioneer tokenised cross-border payments," 9 July 2026 ([swift.com][swift]). Hyperliquid, "HIP-3: Builder-Deployed Perpetuals" ([hyperliquid.gitbook.io][hip3]). Coinbase, "Tokenize" ([coinbase.com/tokenize][coinbase]). Bitwise, "Bitwise Launches Automated Token Portfolios (ATPs) Powered by Coinbase and Glider," 25 August 2026 ([bitwiseinvestments.com][bitwise]). Bank for International Settlements, "Uncovering FX settlement risk: new measures from the 2025 BIS Triennial Survey" ([bis.org][bis-settle]).

**Standards and prior work.** NIST, FIPS 203: Module-Lattice-Based Key-Encapsulation Mechanism Standard (2024); FIPS 204: Module-Lattice-Based Digital Signature Standard (2024), https://csrc.nist.gov/pubs/fips/204/final; FIPS 205: Stateless Hash-Based Digital Signature Standard (2024). Miguel Castro and Barbara Liskov, "Practical Byzantine Fault Tolerance," *OSDI* (1999). Maofan Yin, Dahlia Malkhi, Michael K. Reiter, Guy Golan Gueta, and Ittai Abraham, "HotStuff: BFT Consensus with Linearity and Responsiveness," *PODC* (2019). Mathieu Baudet, George Danezis, and Alberto Sonnino, "FastPay: High-Performance Byzantine Fault Tolerant Settlement," *ACM AFT* (2020). Ethan MacBrough, "Cobalt: BFT Governance in Open Networks," arXiv:1802.07240 (2018), https://arxiv.org/abs/1802.07240. Sean Bowe, Jack Grigg, and Daira Hopwood, "Halo: Recursive Proof Composition without a Trusted Setup," IACR ePrint 2019/1021 (2019). Zcash Improvement Proposal 224, "Orchard Shielded Protocol," https://zips.z.cash/zip-0224. Benjamin E. Diamond and Jim Posen, "Succinct Arguments over Towers of Binary Fields" (Binius), IACR ePrint 2023/1784 (2023). Succinct Labs, "SP1 zkVM." Albert S. Kyle, "Continuous Auctions and Insider Trading," *Econometrica* 53(6), 1985. Eric Budish, Peter Cramton, and John Shim, "The High-Frequency Trading Arms Race: Frequent Batch Auctions as a Market Design Response," *Quarterly Journal of Economics* 130(4), 2015.

[pma]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/docs/navcoins/primary-market-accounting.md
[nav-exec]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/execution/src/nft_escrow_asset_execution.rs
[rp]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/docs/navcoins/reserve-primitives.md
[wrapped]: https://github.com/postfiatorg/postfiatorg.github.io/blob/f930703e32433a9eb9d74708c2423ebde17832b4/content/research/trustless-wrapped-stablecoins.md
[a666]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/docs/status/A666-PFUSDC-PRIVATE-SWAP-CURRENT-STATE-20260730.md
[por]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/docs/business/navcoin-proof-of-reserves.md
[yolo-profile]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/docs/navcoins/yolo-options-reserve-profile.md
[pv]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/types/src/nav_reserve_public_values.rs
[guest]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/tools/nav-reserve-proof/programs/reserve-proof-guest/src/main.rs
[sp1v]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/execution/src/nav_sp1_verifier.rs
[pol]: https://github.com/postfiatorg/postfiatorg.github.io/blob/f930703e32433a9eb9d74708c2423ebde17832b4/content/blog/proof-of-leverage.md
[pol-script]: https://github.com/postfiatorg/postfiatorg.github.io/blob/f930703e32433a9eb9d74708c2423ebde17832b4/scripts/verify_proof_of_leverage.py
[circuit]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/privacy_orchard/src/asset_orchard_circuit.rs
[ao]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/privacy_orchard/src/asset_orchard.rs
[ao-tests]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/privacy_orchard/src/asset_orchard_circuit_tests.rs
[pnok-report]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/deployments/pnok-private-fix-20260801/acceptance/public/report.json
[pnok-recovery]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/deployments/pnok-private-fix-20260801/recovery-faults/report.json
[pnok-blog]: https://github.com/postfiatorg/postfiatorg.github.io/blob/f930703e32433a9eb9d74708c2423ebde17832b4/content/blog/private-fx-executed-pnok.md
[sba]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/node/src/shielded_batch_actions.rs
[priv]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/docs/privacy/overview.md
[privacy-src]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/node/src/privacy.rs
[fx]: https://github.com/postfiatorg/postfiatorg.github.io/blob/f930703e32433a9eb9d74708c2423ebde17832b4/content/blog/private-fx-settlement.md
[cobalt-adv]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/docs/governance/cobalt-adversarial-verification-results.md
[fin]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/docs/architecture/finality.md
[cv2]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/ordering_fast/src/consensus_v2.rs
[cv2-store]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/node/src/consensus_v2_store.rs
[cv2-fence]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/ordering_fast/src/consensus_v2.rs
[cv2-delayed]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/node/src/consensus_v2_delayed_certificate_tests.rs
[cv2-rounds]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/ordering_fast/src/consensus_v2/tests/round_monotonicity.rs
[cobalt-impl]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/docs/governance/cobalt-implementation.md
[cover]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/consensus_cobalt/src/cobalt_cover_extractor.rs
[tg]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/consensus_cobalt/src/trust_graph_governance.rs
[handoff]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/node/src/cobalt_handoff.rs
[rbc]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/consensus_cobalt/src/rbc_abba_mvba.rs
[dabc]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/consensus_cobalt/src/dabc_registry.rs
[admission]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/consensus_cobalt/src/validator_admission_policy.rs
[tsp]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/docs/governance/cobalt-transition-safety-proof.md
[tsp-report]: https://github.com/postfiatorg/postfiatorg.github.io/blob/f930703e32433a9eb9d74708c2423ebde17832b4/static/benchmarks/cobalt-devnet-evidence-20260609/postfiatl1v2/reports/cobalt-transition-safety-proof/20260529T081141Z/cobalt-transition-safety-proof-report.json
[e1]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/benchmarks/cobalt-adversarial-verification/e1/clean-rerun/summary.json
[e2]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/benchmarks/cobalt-adversarial-verification/e2/clean-rerun/summary.json
[e3]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/benchmarks/cobalt-adversarial-verification/e3/clean-rerun/summary.json
[e5]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/benchmarks/cobalt-adversarial-verification/e5/verifier.json
[e6]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/benchmarks/cobalt-adversarial-verification/e6/decision.json
[agentic]: https://github.com/postfiatorg/postfiatorg.github.io/blob/f930703e32433a9eb9d74708c2423ebde17832b4/content/blog/agentic-indexing.md
[evidence-script]: https://github.com/postfiatorg/postfiatorg.github.io/blob/f930703e32433a9eb9d74708c2423ebde17832b4/scripts/build_agentic_index_evidence.py
[replay-summary]: https://github.com/postfiatorg/postfiatorg.github.io/blob/f930703e32433a9eb9d74708c2423ebde17832b4/static/benchmarks/qwen38-top1000-byte-replay-20260817-summary.json
[runbook]: https://github.com/postfiatorg/postfiatorg.github.io/blob/f930703e32433a9eb9d74708c2423ebde17832b4/content/research/qwen-3-8-determinism-runbook.md
[options-record]: https://github.com/postfiatorg/postfiatorg.github.io/blob/f930703e32433a9eb9d74708c2423ebde17832b4/static/research/options-tee-indices/demo-record.json
[options]: https://github.com/postfiatorg/postfiatorg.github.io/blob/f930703e32433a9eb9d74708c2423ebde17832b4/content/blog/trustless-single-stock-option-indices.md
[ultrashort]: https://github.com/postfiatorg/postfiatorg.github.io/blob/f930703e32433a9eb9d74708c2423ebde17832b4/content/blog/trustless-ultrashort-tokens.md
[canton]: https://github.com/postfiatorg/postfiatorg.github.io/blob/f930703e32433a9eb9d74708c2423ebde17832b4/content/blog/postfiat-canton-xrp.md
[venues]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/docs/navcoins/assets-and-venues.md
[crypto]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/crypto_provider/src/lib.rs
[types]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/types/src/market_nav_asset_types.rs
[vault]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/execution/src/nav_vault_asset_execution.rs
[mn-tests]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/execution/src/market_nav_execution_tests.rs
[hl-py]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/python/postfiat_rpc/hyperliquid.py
[basis-py]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/python/postfiat_rpc/basis_policy.py
[ingress]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/programs/pfusdc-ingress/src/main.rs
[egress]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/programs/pfusdc-egress/src/main.rs
[solidity]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/ethereum-contracts/src/PFTLUniswapPrimaryMarketV2.sol
[yolo-target]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/tools/nav-reserve-proof/crates/reserve-proof-types/src/yolo_target.rs
[yolo-guest]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/tools/nav-reserve-proof/programs/yolo-target-guest/src/main.rs
[yolo-verifier]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/execution/src/yolo_target_verifier.rs
[yolo-pv]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/types/src/yolo_target_public_values.rs
[yolo-tests]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/execution/src/yolo_target_execution_tests.rs
[swift]: https://www.swift.com/news-events/press-releases/swifts-blockchain-ledger-ready-use-17-banks-set-pioneer-tokenised-cross-border-payments-trusted-global-infrastructure
[hip3]: https://hyperliquid.gitbook.io/hyperliquid-docs/hyperliquid-improvement-proposals-hips/hip-3-builder-deployed-perpetuals
[coinbase]: https://www.coinbase.com/tokenize
[bitwise]: https://bitwiseinvestments.com/newsroom/bitwise-launches-automated-token-portfolios-atps-powered-by-coinbase-and-glider
[bis-settle]: https://www.bis.org/publications/uncovering-fx-settlement-risk-new-measures-2025-bis-triennial-survey

[disclosure]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/docs/privacy/disclosure.md
[prover-cost]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/docs/status/zk-prover-k15-circuit-optimization.md
[conservation]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/node/src/vault_bridge_conservation.rs
[solana-bridge-types]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/types/src/solana_bridge.rs
[sol-vault]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/solana/pfusdc-vault/src/lib.rs
[pq-payments]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/docs/quantum/private-payments.md
[vprofile]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/types/src/validator_profile.rs
[vchanges]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/types/src/validator_profile/changes.rs
[vloop]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/node/src/validator_loop.rs
[lean-cv2]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/formal/lean/consensus-v2/README.md
[lanes]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/docs/architecture/settlement-lanes.md
[fastpay-spec]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/docs/specs/fastpay-payment-recovery-v1.md
[fastpay-types]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/types/src/fastpay_recovery_types.rs
[omission-veto]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/node/src/block_replay_wallet.rs
[fastpay-node]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/node/src/fastpay_recovery_node.rs
[fastswap-types]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/types/src/fastswap_types.rs
[fastswap-tests]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/node/tests/fastswap_local_six.rs
[owned-recovery]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/execution/src/owned_transfer_recovery.rs
[mempool]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/mempool_dag/src/lib.rs
[root-accounts]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/types/src/root_accounts.rs
[root-addr]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/types/src/root_accounts/address.rs
[block-budget]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/node/src/account_block_budget.rs
[keyed-runtime]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/node/src/keyed_ledger/runtime.rs
[state-engine]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/state_engine/src/store.rs
[vsigner]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/node/src/validator_signer.rs
[vguard]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/node/src/validator_signer_guard.rs
[tsession]: https://github.com/postfiatorg/postfiatl1v2/blob/999cfb8218d44376be2cfd4036a4b66e70db5f46/crates/node/src/transport_session.rs
