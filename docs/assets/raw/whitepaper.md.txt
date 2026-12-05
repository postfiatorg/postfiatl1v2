# Post Fiat: A Buy-Side Internet of Value

### NAVCoins, verified value, and private exchange of economic exposure on an authority-validated ledger

---

## Abstract

Investors need to know what backs a financial claim, how many claims share that backing, and how they can trade without exposing their positions. Fund administration supplies valuations and ownership records; a shared ledger can make their reconciliation continuous and independently checkable. Confidential settlement lets that shared accounting coexist with private holdings.

Post Fiat treats these questions as one design problem. Its instrument is the NAVCoin: a floating-value unit whose reserve valuation, valid supply, methodology, custody perimeter, primary-market operations, and settlement representation can each be inspected on their own. For a NAVCoin with a registered reserve-proof profile, validators check the evidence that profile requires. The funded primary route prices subscriptions and redemptions against a finalized NAV. Asset-Orchard settles a two-asset swap atomically and publishes per-asset pool balances. The chain inherits the XRP category—known validators, deterministic finality, a fixed-supply native asset, fee burn, no validator subsidy—and changes three things. In Cobalt mode, the ledger records validator-trust changes ratified under the current registry. Accounts and validators sign with ML-DSA from genesis; the Orchard pools remain classical, alongside a separate post-quantum single-asset private-payment pool. Settlement can run through Asset-Orchard, a typed-asset extension of Zcash Orchard.

The project records an A666 primary-market transaction spanning the controlled Post Fiat devnet and Ethereum mainnet, a bilateral pNOK swap on the devnet, byte-exact index replays on two GPUs, and a governance campaign that included a live validator-key rotation. Several requirements remain proposals: a shielded batch matcher, an on-ledger index registry, an emergency redemption path, and independently operated validators. Part 1 explains the mechanisms and their limits, Part 2 the issuer's decision, and Part 3 maps each claim to its proof and source.

### How to read this paper

Issuers and investment professionals may begin with Part 2 and return to Part 1 for the mechanism behind each step. Protocol reviewers should read Part 1 in order and check Part 3 against the pinned sources. Two words carry precise meaning throughout. *Demonstrated* means a retained record exists at the cited commit, produced by the project under named conditions. *Proposed* means a specified requirement with no retained execution. Neither word means independently audited, and one organization administers the current validator fleet. Several project shorthand names recur in the records: **PFTL** is Post Fiat Layer 1; **A666** (with predecessor **a651**) is the six-leg reserve NAVCoin lineage; **pNOK** is the sandbox Norwegian krone swap asset; **YOLO** is the single-stock options-tracker profile; and **E1–E6** are the six Cobalt adversarial-verification experiments.

---

## Part 1 — Theory

### 1.1 The financial object

A NAVCoin is a settlement representation of an asset defined by a methodology and held inside a custody perimeter. Those four nouns govern the paper, because conflating them produces most of the overclaims in this field.

- The **asset** is the economic exposure a unit represents: a pro-rata share of a reserve portfolio, an index, an options program, a currency claim.
- The **methodology** is the rule set that decides what the reserve holds and how each holding is valued.
- The **custody perimeter** is where the backing sits and who can move it: a broker, a venue vault, a source-chain contract.
- The **settlement representation** is what a holder owns and transfers: a transparent balance, a shielded note, or a wrapped token on another chain.

The reserve proof commits to the disclosed source records and their evidence classes. Issuers set their instruments' economic terms and bear the obligations in their legal wrappers. Other liabilities and legal recovery require separate diligence.

Native PFT and NAVCoins serve different purposes. Native PFT has a fixed genesis issuance. Native transaction fees burn, and validators earn no protocol subsidy. Each NAVCoin's bound profile and issuance rules define what the ledger checks.

### 1.2 NAV as net marked assets per valid unit

Fix an instance and a valuation unit (USD at six or eight decimals). The valuation model applies policy marks and haircuts to disclosed positions. The provider-neutral proof checks the admitted source observations and their aggregate net assets. At epoch $t$ the valuation model scores holdings $j$ with quantities $q_j$, marks $p_j$, and policy haircuts $h_j\in[0,1]$, together with disclosed liabilities $L_t$:

$$V_t=\sum_j h_j\,q_j\,p_j - L_t,\qquad \mathrm{NAV}_t=\frac{V_t}{S_t}\quad(S_t>0),$$

where $S_t$ is the **valid global economic supply**: every claim on this reserve across every representation, counted once. With no units outstanding, NAV per unit is undefined. A666 used a finalized reserve proof to open its first issue on Post Fiat: 31,386.197455 units against \$31,386.19745591 of verified net assets—an opening NAV of \$1.000000 with \$0.00000091 of rounding overcollateral. The ownerless Ethereum migration contract held the wrapped opening supply and released units only against burns of legacy a651 ([primary-market accounting][pma]).

Consensus computes in integers. Let $v_t$ be net assets in valuation atoms, $s_t$ supply in token atoms, $u=10^d$ token atoms per whole unit, and $n_t$ the stored valuation atoms per whole unit. Reserve submission enforces

$$v_t\,u\ \ge\ s_t\,n_t,$$

and the provider-neutral SP1 profile additionally requires the conservative floor $n_t=\lfloor v_t u/s_t\rfloor$ when declared supply $s_t$ is nonzero ([reserve submission][nav-exec]). A NAV per unit is economically valid when the denominator counts every outstanding claim on the reserve once.

Freshness has a price. If $S$ units hold current net assets $SN^*$ while the active epoch permits subscriptions at an earlier value $\bar N$, issuing $x$ units against $x\bar N$ of principal gives

$$N_{\text{after}}=\frac{SN^*+x\bar N}{S+x},\qquad N_{\text{after}}-N^*=\frac{x(\bar N-N^*)}{S+x}.$$

When the reserve has appreciated, $\bar N<N^*$ and the subscriber dilutes existing holders by $Sx(N^*-\bar N)/(S+x)$ in aggregate—exactly the subscriber's gain before fees and rounding. The profile can limit how old observations may be at submission, how soon and how long after submission a packet may be finalized, and how long after finalization new NAV-priced requests may use that epoch ([reserve primitives][rp]). These windows count ledger blocks, so on an idle chain they do not measure elapsed time; market movement inside the permitted interval remains an economic risk.

Let $k$ be the number of settlement atoms per valuation atom and let $y = x\,n_t\,k/u$ be the unrounded cash principal in settlement atoms (for example, $k=1/100$ when NAV is quoted in hundred-millionths of a dollar and the cash token is counted in millionths). For $x$ token atoms at finalized pre-inflow value $n_t$ with issue multiplier $m_I$ and redemption multiplier $m_R$, subscriptions round $y$ up and then round the amount due up:

$$\text{base}=\lceil y\rceil,\qquad \text{due}=\lceil\text{base}\cdot m_I\rceil,\qquad \text{fee}=\text{due}-\text{base}.$$

Redemptions round $y$ down once the vault-safety rule is active ($\text{base}=\lfloor y\rfloor$) and up under the earlier rule ($\text{base}=\lceil y\rceil$). Both redemption rules round the final payout down: $\text{out}=\lfloor\text{base}\cdot m_R\rfloor$. A666 set its subscription multiplier at 1.005 and its redemption multiplier at 0.9995. Its accounts separate spread from reserve principal ([primary-market accounting][pma]).

### 1.3 Supply perimeter, primary operations, and the cash leg

On the funded primary route, subscriptions increase reserve principal and supply together. Redemptions consume settlement principal and retire units. A general redemption request records a claim for later settlement. Marks, income, and expenses move $v$ alone. A **secondary exchange**—an offer-book fill, a Uniswap swap, a shielded Asset-Orchard swap—changes ownership and leaves $v$ and $s$ untouched. Primary-market evidence is therefore a before/after record of net assets and supply moving together, and a balanced swap supplies none of it.

Representations change counting without changing the count. Partition authorized supply into disjoint economic claims in the same token atoms:

$$s_{\text{native}}+s_{\text{shielded}}+s_{\text{external}}+s_{\text{in-flight}}=s_{\text{authorized}}.$$

A claim occupies exactly one category at each stage of its life. Export moves it from native through in-flight to external; shielding moves it between native and shielded. Source escrow and the destination token it backs are one claim at its current location. Finalization records the packet's declared supply. The ledger checks local custody against the current supply record, which funded primary transactions update. Cross-chain reconciliation counts each outstanding claim and pending movement once. Venue liquidity supplies depth and escrow supplies representation backing; neither adds reserve value because units pass through it.

The cash leg obeys the same discipline. A source-labelled receipt such as pfUSDC is a claim on USDC locked in a source-chain vault under a named route and finality rule. At a common reconciliation point, let $W_{\text{cash}}$ be the source-vault balance, $S_{\text{cash}}$ the sum of outstanding wrapped units, NAV subscription allocations and other allocated claims, and $D$ deposits awaiting credit. Let $B$ be burns awaiting settlement and $R$ the source-chain releases already made against those burns. All five amounts are in cash atoms:

$$W_{\text{cash}}=S_{\text{cash}}+D+B-R.$$

A fully reconciled route has zero difference between the observed vault balance and the balance this equation predicts, including while a withdrawal is in flight ([wrapped stablecoins][wrapped]). The funded subscription counts a finalized receipt allocation once. The cash asset's own reserve packet can also count eligible finalized deposits awaiting a claim. Each receipt carries the source and redemption risk of its route.

### 1.4 Market price and verified NAV

Let $P_t$ be a venue price and $d_t=(P_t-\mathrm{NAV}_t)/\mathrm{NAV}_t$ its spread to NAV. A valid reserve proof says nothing about $d_t$. What connects the two objects is a channel through which divergence can be monetized: a discount can support redemption and a premium can support subscription when the difference covers the participant's costs. Channel strength depends on who may use the primary market, the round-trip cost ($m_I/m_R$, bridge fees, gas), elapsed time relative to epoch freshness, and whether funded participants exist. The protocol claims something narrower than convergence: the A666 route quotes the finalized NAV and applies its policy caps. A funded redemption also requires enough settlement cash in the route ([A666 current state][a666]).

### 1.5 Evidence, attestation, computation, verification

"Proof of reserves" bundles four steps that fail differently. Post Fiat keeps them apart.

**Reserve evidence** is what a source exposes: an on-ledger balance, a venue API, a broker response. Its honesty belongs to the source.

**Attested observation** is a signed statement by an identified party that it observed particular evidence at a particular time. For public sources, the multi-fetch profile requires a registered minimum of attestors to pass and zero to fail; one failing verdict blocks finalization and forces supersession. Multi-fetch observers compare normalized observations off chain and sign their verdicts. The observation roots identify the evidence, because live accounts drift: a study over a roughly \$275M venue vault found equity drift of 0.0005 bp across ten samples with zero identical snapshots ([proof of reserves][por]). The options reserve adapter classifies both the broker's quantity and valuation evidence as attested, so their value lands in the public `attested_value` bucket and never in `cryptographically_verified_value` ([YOLO reserve profile][yolo-profile]).

**Deterministic computation** turns admitted observations into net assets under a committed policy. The SP1 reserve guest runs inside a zkVM over a bounded CBOR witness and commits a fixed 584-byte public-values record: genesis, asset, profile, valuation-policy hash, source-manifest hash, unit and scale, epoch and interval, gross assets, liabilities, verified net assets, the three trust-class buckets (cryptographic, attested, and self-asserted controlled value), source counts, and trust and disclosure roots ([public values][pv]; [reserve guest][guest]).

**Proof verification** is consensus work. For the provider-neutral profile, validators verify the proof against its registered program key, check the totals, match the chain, asset, profile, policy, manifest, unit and epoch, and enforce observation timing and source restrictions. They also match the proof's net assets and the required source and valuation-trust commitments, rejecting self-asserted controlled value where forbidden ([SP1 verifier][sp1v]).

Verification establishes that the stated computation ran over inputs bound to the disclosed sources and policy and produced the outputs the packet claims. It leaves open whether the sources told the truth, whether an undisclosed liability exists elsewhere, whether the custodian can deliver, and whether a court would honor the claim. The public proof-of-disclosed-leverage record on Arbitrum One shows the discipline in miniature: six legs across six verification domains reconcile exactly to public buckets, each labelled cryptographic or attested, and the record states that it proves neither total assets, total liabilities, nor solvency ([proof of leverage][pol]).

### 1.6 Private per-asset conservation and atomic exchange

Asset-Orchard extends the Orchard note to typed assets. A note commits to an asset tag, a value, an owner's diversified key, and randomness. A swap action spends two input notes and creates two outputs under a Halo2 proof whose public instance carries the anchor, two nullifiers, two randomized verification keys, two output commitments, encrypted-output hashes, the pricing binding, and the fee. The swap publishes its input and output note commitments, the asset tags and the quoted ratio. The proof checks the two legs and per-asset conservation. Validators separately check each RedPallas spend signature. For every asset $a$ in the action,

$$\sum_{\text{inputs of }a}v+\text{publicInflow}_a=\sum_{\text{outputs of }a}v+\text{publicOutflow}_a+\text{fee}_a,$$

with values range-checked and asset tags bound inside the commitments, so one asset's surplus can never pay another's deficit ([asset-orchard circuit][circuit]). Each spend publishes a nullifier derived from the pool domain, the nullifier key, note randomness ($\rho$ and $\psi$), and its commitment; consensus rejects any nullifier already recorded. Nullifier uniqueness prevents reuse of an accepted spend; proof soundness makes the nullifier correspond to a valid note. They are different guarantees.

Atomicity belongs to the state transition. A multi-leg action applies whole—both nullifiers recorded, both commitments appended—or rejects with no value movement. In the controlled pNOK (sandbox Norwegian krone) experiment of 1 August 2026, a buyer's 20 pfUSDC note and a facility's 210 pNOK note were consumed and two outputs created in one transition under a public fixed quote; no valid outcome settled one leg alone ([pNOK acceptance report][pnok-report]).

The public pool balance per asset satisfies

$$P_a'=P_a+I_a-O_a-F_a\ \ge\ 0,$$

so cumulative public outflows, including pool fees, stay within opening backing plus subsequent accounted inflows; private primary operations debit and credit the same per-asset pool balances. This public-balance cap (a turnstile on cumulative withdrawals) limits what can leave the pool. It cannot identify a counterfeit note created by a soundness failure, and a legitimate depositor whose share a counterfeit consumes before the cap binds loses that share. An underflow rejection pauses nothing and restores nothing; incident response is a governed action ([privacy overview][priv]).

Confidential notes leave much visible. A typed deposit publishes the source, asset, amount, note commitment and public recipient-address data used to check that commitment. The holder's spending and viewing keys remain private. A typed swap identifies its input and output note commitments and publishes the pair and price ratio. Egress publishes destination, asset and amount. Timing and trade counts remain visible, and a bilateral coordinator sees the orders it arranges. Amounts stay encrypted inside the notes, while public input commitments make swap lineage linkable. The August swaps used the same two amounts and a single public quote. Section 1.7 models the information in aggregate order flow ([pNOK article][pnok-blog]).

Privacy also permits bounded evidence sharing. A holder can disclose one value-only Orchard output without exporting a spending or viewing key. The verifier checks the packet checksum and local chain context. Optional finality evidence links the commitment and accepted receipt to local history. The holder supplies the disclosed value and memo ([disclosure specification][disclosure]; [disclosure implementation][orchard-policy]). That is inspection of a selected output. Enforcing holder eligibility across every Asset-Orchard transfer of a restricted instrument is a distinct scope with no retained implementation; §2.6 treats it as a product requirement.

Authorization boundaries differ as well. Asset-Orchard spends carry randomized RedPallas signatures over a chain-bound action digest; the batch that carries them has no account-level ML-DSA outer envelope. A separate post-quantum single-asset payment pool authorizes each input note with ML-DSA. ML-DSA authorizes transparent accounts and the validator signatures on the block that certifies inclusion.

### 1.7 Market design for private exchange

Settlement risk and information leakage are separate costs. Atomicity removes the asynchrony that creates principal risk; confidential notes conceal positions inside the pool. Neither removes the information carried by aggregate flow, and the FX proposal's market design addresses that residual ([private FX settlement][fx]). The derivations below restate it with the assumptions in view.

**Impact is information.** In Kyle's one-period model the terminal payoff $F\sim\mathcal N(\mu,\Sigma_0)$ is independent of uninformed flow $Z\sim\mathcal N(0,\sigma_u^2)$. An informed trader who observes $F$ submits $X=\beta(F-\mu)$; a competitive market maker sees only $Y=X+Z$ and quotes its conditional expectation,

$$P(Y)=\mathbb E[F\mid Y]=\mu+\lambda Y,\qquad \lambda=\frac{\beta\Sigma_0}{\beta^2\Sigma_0+\sigma_u^2}.$$

Taking the linear rule as given, the trader maximizes $X(F-\mu)-\lambda X^2$, so $X=(F-\mu)/2\lambda$ and $\beta=1/2\lambda$. Substituting into the pricing rule gives $\beta^2\Sigma_0=\sigma_u^2$, hence

$$\beta=\frac{\sigma_u}{\sqrt{\Sigma_0}},\qquad \lambda=\frac{\sqrt{\Sigma_0}}{2\sigma_u}.$$

Size moves price because observable flow reveals information; greater value uncertainty raises impact, and more uninformed flow lowers it. Crossing orders inside a batch shrinks the flow exposed to that inference. This is a mechanism model under Gaussian flow and competitive pricing; it calibrates nothing about Post Fiat's market.

**Netting residual.** Let $n$ signed orders $X_i$ be independent with mean zero, variance $\sigma_X^2$, and $\mathbb E|X_i|=\mu_{\text{abs}}$. Gross flow $G=\sum_i|X_i|$ has mean $n\mu_{\text{abs}}$; the net $N=\sum_iX_i$ is approximately $\mathcal N(0,n\sigma_X^2)$ by the central limit theorem, with mean absolute value $\sqrt{2/\pi}\,\sigma_X\sqrt n$. Hence

$$\frac{\mathbb E|N|}{\mathbb E[G]}\approx\sqrt{\frac{2}{\pi}}\;\frac{\sigma_X}{\mu_{\text{abs}}\sqrt n}.$$

If the magnitudes $|X_i|$ have coefficient of variation one—exponentially distributed sizes, say—then $\mathrm{Var}|X_i|=\mu_{\text{abs}}^2$, so $\sigma_X^2=\mathbb E[X_i^2]=2\mu_{\text{abs}}^2$ and the ratio becomes $2/\sqrt{\pi n}$: about 36% at $n=10$, 11% at $n=100$, and 3.6% at $n=1000$. For persistently one-sided flow with buy probability $p$ and equal mean buy and sell sizes, the absolute expected imbalance is a fraction $|2p-1|$ of expected gross volume. Expected absolute net volume is at least that large. Individual batches can deviate from this expectation. Unequal mean buy and sell sizes change the imbalance calculation, and heavy tails can make the normal approximation inaccurate. Netting hides composition and reveals direction.

**What the residual reveals.** With equal-variance Gaussian orders, the published net $N=X_i+R$ is a Gaussian channel with signal $\sigma^2$ and independent noise $(n-1)\sigma^2$:

$$I(X_i;N)=\tfrac12\ln\!\Big(1+\frac{1}{n-1}\Big)=\tfrac12\ln\frac{n}{n-1}\approx\frac{1}{2n}\ \text{nats},$$

about a hundredth of a nat per batch at $n=51$. With unequal variances the term is $\tfrac12\ln(1+\sigma_i^2/\sigma_R^2)$, where $\sigma_R^2$ is the rest of the batch; a participant who dominates batch variance receives little cover, which motivates size limits. The bound concerns one batch residual and one signed order. Quotes, repeated participation, timing, and an operator who sees the book are separate channels.

**Batch length.** Model per-unit cost as staleness plus residual impact, $\text{cost}(\tau)=a\sqrt\tau+b/\sqrt{\Lambda\tau}$, with arrival rate $\Lambda$. Setting the derivative to zero gives

$$\tau^*=\frac{b}{a\sqrt\Lambda},$$

where both terms equal $\sqrt{ab/\sqrt\Lambda}$. Busier venues run shorter batches with more depth ($n^*=\Lambda\tau^*$ grows like $\sqrt\Lambda$). At fixed impact cost, a higher staleness cost favors a shorter interval. The FX post's seven-minute illustration is a model number. The boundary between demonstrated and proposed is sharp: bilateral atomic settlement under a public, expiring, capacity-bounded fixed quote has run on the controlled devnet with mainnet USDC on the dollar leg and sandbox WNOK on the krone leg, while the shielded frequent batch auction is proposed and its first version requires the matcher to see the book for one interval ([private FX settlement][fx]; [pNOK article][pnok-blog]).

### 1.8 Validators without a subsidy

With fixed supply and fee burn, the question is why an institution operates a validator rather than using the ledger passively. For operator $i$ over an accounting period, let $C_i$ be operating cost, $K_i$ opportunity and operational-risk cost, $\Delta p_iD_i$ the reduction in the operator's own expected settlement-disruption loss attributable to participating, $O_i$ the control and assurance benefit, and $J_i$ incremental service margin or retention. The participation surplus is

$$U_i^{\text{op}}-U_i^{\text{passive}}=\Delta p_iD_i+O_i+J_i-C_i-K_i.$$

Passive exposure to the ledger's success cancels from this difference unless the operator's participation changes the outcome. An operator has an incentive to participate when its own avoided disruption losses, control benefits and service margin together cover the cost. Examples include an issuer verifying its own epochs, a custodian holding its own copy of finality, and a sponsor governing the registry that admits the next sponsor. Recruitment must anticipate exits early enough to complete a safe transition.

Deterrence is separate. With no stake to slash, a coalition $C$ over an influence window $W$ is deterred when attack gains fall short of business losses, expected accountable consequences, and execution cost:

$$G_C(W)<L_C(W)+p_C(W)\,A_C(W)+E_C(W).$$

Individual break-even implies nothing about coalitions: shared funding, common vendors, or a correlated shock can align otherwise viable operators. Admission therefore carries control-group and dependency checks, and the current fleet—six Foundation-administered validators with separate keys—establishes no independent control ([Cobalt adversarial results][cobalt-adv]). Only observed business behavior can calibrate this model.

### 1.9 The chain of authority

Two thresholds govern two decisions. For a block committee of $n$ validators,

$$f=\Big\lfloor\frac{n-1}{3}\Big\rfloor,\qquad q=\Big\lfloor\frac{2n}{3}\Big\rfloor+1,\qquad 2q-n>f\ \text{ for every }n\ge 1,$$

since writing $n=3k+r$ with $r\in\{0,1,2\}$ gives $2q-n\in\{k+2,k+1,k+2\}$ against $f\in\{k-1,k,k\}$. Under at most $f$ faulty identities, any two $q$-sets share a correct validator. Consensus v2 is an explicit prepare/precommit protocol. A quorum of prepare votes forms a prepare certificate. A signer records its durable lock when it authorizes precommit. A quorum of precommits naming the same block authorizes its commitment. A later-view proposal identifies the previous view's timeout certificate and references its highest reported prepare certificate, if one exists ([finality][fin]; [consensus v2][cv2]). Intersection is the ingredient; the signer's lock and phase rules complete the safety argument, and the end of this section states their cross-phase rule.

Cobalt governs declared validator trust. It uses reliable broadcast, asynchronous binary and multivalued Byzantine agreement, and democratic atomic broadcast to order accepted governance changes. A trust view lists essential subsets; a subset with size $n_S$, fault budget $t_S$, and threshold $q_S$ must satisfy

$$t_S<2q_S-n_S,\qquad 2t_S<q_S,$$

so that two threshold sets share a correct member under the subset's own budget and no threshold set is majority-Byzantine. Two views are fully linked when they share a subset whose actual faults fit its budget and which retains enough correct members to reach threshold. The devnet's graph is one six-validator subset with $t_S=1,\ q_S=5$: five-of-six ratifies, four-of-six fails ([Cobalt implementation][cobalt-impl]).

A registry transition must also pass a cross-registry check. Let $\beta$ bound the number of distinct Byzantine identities across the transition's whole influence window—a union across time that may exceed any single committee's $f$. For every covered old row $S_o$ and new row $S_n$ with key-continuous shared members $C_{on}$,

$$I_{on}=\max\big(0,\ |C_{on}|-(|S_o|-q_o)-(|S_n|-q_n)\big)>\beta.$$

Local rows are insufficient. Old $\{A,\dots,G\}$ and new $\{A,B,H,\dots,L\}$, each one subset with $n_S=7,\ q_S=5,\ t_S=2$, both pass locally, yet $I_{on}=\max(0,2-2-2)=0$: quorums $\{C,D,E,F,G\}$ and $\{H,I,J,K,L\}$ are disjoint, and even $\{A,B,C,D,E\}$ and $\{A,B,H,I,J\}$ share only $\{A,B\}$, which $\beta=2$ faults exhaust; the transition fails and the old registry stays active. The checker extracts the cover from the two rooted graphs, deduplicates by subset identity, bounds it by profile, and requires it to match the proposer's witness exactly, so an unfavorable row cannot be omitted ([cover extractor][cover]). Completeness covers declared threshold rows in the rooted model, short of open-network quorum enumeration.

The selector produces an admission candidate. The August record starts at ratification and documents authorization, ordering and execution of a validator-key rotation.

```mermaid
flowchart TD
    A[Admission evidence packet: supplied scores, control groups, flags] --> B[Deterministic selector: reject > hold > add-candidate]
    B -->|proposed input| C[Cobalt RBC → ABBA → MVBA → DABC decision under the current trust graph]
    C --> D[Distinct current-registry ML-DSA-65 authorizations, one per support vote, at least q]
    D --> E[Consensus v2 orders the update at its activation height]
    E --> F[Execution verifies bindings and applies the registry change]
```

Each authority has a defined scope. The selector produces a candidate from supplied fields; it cannot discover concealed shared control. Cobalt ratifies a scoped trust decision; it finalizes no blocks. Current-registry signers authorize the exact payload, parent lock, sequence, slot, and expiry, and old-rule authorizations are forbidden after activation ([handoff consumer][handoff]). The committee orders; execution activates; a rejected receipt leaves the registry unchanged. The Foundation retains authority over unrelated governance scopes. No authority can retroactively alter certificate thresholds, and loss of quorum halts the chain rather than lowering $q$. At height 924, the legitimate rotation of validator 5 carried authorizations from validators 0–4 and committed; the simulated stolen-key attempt was rejected for lack of current-registry authorization ([Cobalt adversarial results][cobalt-adv]).

**The consensus obligation, stated exactly.** Before signing, the validator persists its phase marks and enforces a common round floor derived from them ([round floor][cv2-fence]). A regression exercises delayed certificates and restarts, and bounded tests cover every phase pairing across four- and six-member committees ([signer regression][cv2-delayed]; [round tests][cv2-rounds]). No exploit is claimed. Progress is a separate obligation. The formal result shows when one validator can vote for the reproposal. Network progress also depends on certificate propagation and enough time to complete a round.

### 1.10 AI-assisted governance and indexing

Some inputs to public methodologies and to governance evidence are qualitative: whether a company expresses a theme, whether two filings describe one controller. Post Fiat admits machine interpretation for exactly one step—converting committed evidence into a typed, cited answer under a closed schema—and confines everything else to deterministic code. Let $E$ be the evidence packet, $P$ the prompt, $Q$ the closed schema, $M$ a pinned inference profile, and $V_Q$ the parser. The model step is $A=V_Q(M(P,E,Q))$; a deterministic selector then computes the result from policy, current state, $E$, and $A$ with no model calls. Replay means an independent operator running the same profile on the same request bytes obtains the same response bytes. It proves reproduction under a pinned profile and says nothing about semantic truth, source correctness, or performance.

The agentic-index methodology applies this to portfolios. A frozen model scores each company in a 1,000-company universe against a public rubric; scores of 70 or more qualify; for a qualifying company $i$,

$$\text{strength}_i=\frac{s_i-70}{30},\qquad \text{scale}_i=\sqrt{\text{mcap}_i}\;e^{0.03\,z_i},\qquad w_i^{\text{pre}}=0.2\,\frac{\text{strength}_i}{\sum_k\text{strength}_k}+0.8\,\frac{\text{scale}_i}{\sum_k\text{scale}_k},$$

with $z_i$ the population z-score of routed profitability across the 981 issuers with routed profitability, weights above 20% clipped and redistributed proportionally, and the result normalized to one trillion integer units by largest remainder with CIK tie-break. A universe with fewer than five qualifying names cannot satisfy the cap and is rejected ([agentic indexing][agentic]). These are one methodology's parameters. The blend also requires positive aggregate strength: an all-70 qualifying set has a zero denominator and needs an explicit registered rule before use. A replayed score changes no ledger state until a registered series and epoch policy accept it, and that registry is proposed.

Validator admission has the same shape. The reference admission policy requires a model classification among the submitted fields. The selector applies the policy's rejection and hold rules, ordering outcomes reject > hold > add-candidate. Cobalt-mode validator-trust changes require ratification and current-registry signatures ([admission policy][admission]).

The proposed methodology registry requires deletion monotonicity. For $E'\subseteq E$ obtained by deleting inputs a registered methodology requires, the authorized ledger actions satisfy $\mathcal A(E')\subseteq\mathcal A(E)$. A missing liability, failed constituent record, or absent replay receipt blocks the dependent action rather than improving a valuation, dropping a constituent, or renormalizing the survivors. The numerical result may move either way when evidence changes; the restriction governs permission to act.

### 1.11 What ML-DSA covers

The controlled devnet launched with ML-DSA-65 for accounts and validators: 1,952-byte public keys, 3,309-byte signatures, deterministic verification, and domain-separated contexts for transactions, block certificates, bridge witnesses, and admission receipts ([crypto provider][crypto]). The successor design selects ML-DSA-87 as its default (2,592-byte public keys and 4,627-byte signatures) and SLH-DSA as a second family for accounts ([signature decision log][sig-plan]). The provider implements two SLH-DSA candidates for offline evaluation. Launching with post-quantum account and validator authorization avoids a migration in which years of public keys already sit on a permanent ledger. At 35 validators, 24 signatures occupy 79,416 bytes under ML-DSA-65 and 111,048 under ML-DSA-87. Two sets of 24 double those signature bytes before keys, identifiers and framing.

Asset-Orchard uses RedPallas authorization, Halo2 proofs over the Pasta curves and classical note encryption. The separate private-payment pool uses hash-based Binius proofs, ML-KEM-1024 for its encrypted envelopes and ML-DSA-65 for spend authorization ([private payments][pq-payments]). The NAV reserve and Ethereum bridge paths discussed here use Groth16 proofs. A break in note encryption would expose historical ciphertexts without moving value; the turnstile bounds what a soundness break can withdraw and repairs nothing.

---

## Part 2 — Business Case

### 2.1 Why enter through the buy side

XRP pursued an internet of value through payments, positioning a public ledger against correspondent-banking messaging. Incumbents there have moved: SWIFT reports a tokenized-deposit ledger ready for initial use with 17 banks preparing live pilots, orchestrating payments while final settlement stays in existing systems ([SWIFT][swift]). Competing there means competing with the incumbent's own tokenization.

Crypto's demonstrated demand points elsewhere. Perpetual futures have become deployer-extensible infrastructure on HyperCore, with independent margining and order books per deployer DEX ([HIP-3][hip3]); tokenized shares exist with regulated custody and institutional primary mint and redemption ([Coinbase Tokenize][coinbase]); published model portfolios rebalance directly in users' wallets, separating methodology from execution ([Bitwise ATP][bitwise]). Each is a buy-side activity—owning, valuing, hedging, rebalancing—and each recurs. Ownership creates repeated demand for what a settlement ledger can supply and a messaging network cannot: value verified at issuance, private transfer with public accounting, atomic exchange of two exposures. FX settlement shows how much settlement risk persists even among sophisticated counterparties—about \$5.2 trillion of daily obligations settle payment-versus-payment against \$1.4 trillion still settled gross and bilaterally ([BIS settlement survey][bis-settle])—though this paper treats payments as a use of the chain rather than its entry.

A private ledger with a common valuation interface serves this market because diligence becomes a sequence of object checks. A holder can inspect the research methodology receipt, the public reserve proof and its reported totals, and the primary and swap records. Access to the underlying brokerage records depends on the issuer's disclosures. The proposed series registry would give a methodology receipt an on-ledger role. Issuers gain a repeatable accounting and settlement workflow; holders can exchange assets atomically while the ledger records the note commitments and quoted ratio.

### 2.2 The target issuer and the adoption sequence

The proposed first customer is an issuer that already maintains a liquid, regularly marked portfolio and serves participants who can use a primary subscription and redemption channel: the sponsor of a rules-based thematic equity portfolio, or the manager of a short-duration reserve whose holdings are observable at a broker or venue. Such an issuer already produces the observations a reserve epoch needs; it wants primary flow at NAV, and its participants value confidential positions. Integration cost depends on the quality and accessibility of those existing records. What it buys is the workflow: register a profile, prove an epoch, issue and redeem against it, and let holders settle privately.

The adoption sequence begins with one reserve, one legal wrapper, one settlement route, and a small set of primary participants. The pilot must complete funded subscription, private transfer, redemption, and recovery while measuring proof cost, elapsed time, failed operations, and reconciliation effort. The second issuer reuses the profile and integrations; later assets earn their place through repeated use and shared liquidity. The A666 primary-market run and the pNOK private swap demonstrate two steps of the proposed pilot. Customer commitments and recurring volume remain to be demonstrated, and the sequence is a proposal.

### 2.3 One holder's path

Dana subscribes to a NAVCoin whose asset is a thematic equity portfolio. Amounts and the legal arrangement are illustrative; the example assumes USDC at USD parity and fixed marks. Each step names its mechanism and its evidence.

*Methodology.* The sponsor publishes the universe, rubric, threshold, blend, cap, and normalization of §1.10. In the August demonstration 4,000 score responses across four themes replayed byte for byte on a second NVIDIA H200 GPU, and one theme was rejected because only three names cleared the threshold ([agentic indexing][agentic]). In the top-1,000 study, 2,552 of 2,552 tested artifacts replayed exactly, covering 85.38% of a 2,989-artifact corpus at the stated cutoff; nine of eleven initially unresolved outputs later matched under a stricter profile, two hit the same generation limit twice, and a separate fixed-24 batch profile produced one mismatch in 137 comparable outputs ([replay summary][replay-summary]; [runbook][runbook]). Replay is a serving discipline for one model, one runtime, and one hardware class. The on-ledger series registry is proposed.

*Custody and proof.* A broker holds the shares and a cash buffer under a regulated arrangement. In this example, the profile treats both the broker's position report and its valuation as attested. The proof reports the net value from that source in the attested bucket ([public values][pv]). Suppose the finalized epoch shows \$10,000,000 against 10,000,000 units: NAV \$1.000000.

*Primary acquisition.* In this example Dana deposits 1,005,000 USDC into the Ethereum vault. Her pfUSDC becomes spendable after Post Fiat verifies the deposit evidence, finalizes the deposit and credits the claim. She subscribes for 1,000,000 units at the pre-inflow NAV with $m_I=1.005$: \$1,000,000 enters the reserve, \$5,000 enters fee custody, supply becomes 11,000,000, and NAV stays \$1.000000. In July, a 1 USDC bridge round trip took 20 minutes 12 seconds. In a separate purchase, 100.5 USDC bought 100 A666 on the Post Fiat devnet. The buyer received 100 wA666 on Ethereum 42.2 minutes after deposit confirmation, against a 25-minute target ([A666 current state][a666]; [A666 mainnet deployment][a666-deploy]).

*Private exchange.* Dana shields her units and later exchanges 200,000 of them for a NAVCoin representing a short-duration debt reserve. Both notes are consumed and two outputs created in one transition; neither asset's $V$ or $S$ moves. The pNOK trial demonstrated two-leg settlement at a fixed quote using USDC and a sandbox krone asset, with 19 controlled private fills, exact replays rejected without effect, and six validators converged ([pNOK acceptance report][pnok-report]).

*Exit.* Dana requests redemption against a fresh epoch. Completion depends on route liquidity and the instrument's settlement terms. Her recovery depends on the broker's honesty, the custodian's delivery, and the legal structure holding the shares; the ledger checks issuance and redemption against the finalized, counted value. Once the configured epoch gap expires, the ledger refuses new NAV-priced mints and redemption requests. Holders then depend on the issuer's liquidity and the recovery rights in the legal wrapper. A separately specified emergency exit—trigger conditions, authorization path, priority, and loss allocation—is a proposed requirement before production use ([Post Fiat, Canton, and XRP][canton]).

### 2.4 From one instrument to a product line

The objects compose. A **single-stock options tracker** is a rulebook that selects and rolls call contracts on one company. In September, the project calculated Micron and Nvidia options targets from Nitro-attested Schwab observations and verified two SP1 proofs. Isolated four-validator tests accepted both target receipts against a 408-byte public interface. The study used hypothetical starting cash and placed no options orders. Those receipts confer no trading or issuance authority ([options record][options-record]). A **short-perpetual NAVCoin** would package one isolated strategy as a fungible unit, with leverage belonging to the series so that a "leverage slider" selects among series; the 90-day funding study across 47 eligible HIP-3 markets found shorts received positive net funding in 85.11% of markets with a median +2.50% of constant 1× notional, and +2.56% volume-weighted across 30 matched U.S.-listed markets against a +0.83% stock-loan rebate proxy—historical cash flow under a fixed rule that guarantees nothing ([UltraShort][ultrashort]). A **private FX pair** is two reserve-backed currency assets and one atomic swap, with the batch layer proposed. A **rules-based portfolio** is a proposed NAVCoin whose reserve is constructed by a replayable methodology, binding the replay receipt into its reserve profile ([single-stock option indices][options]). The historical backtest tested the revenue-based portfolio and its rules for using cash flow or net income (10.92% CAGR against 8.98% for SPY over 1998–2026, correlation 0.949, insignificant five-factor alpha). The thematic blend uses a different weighting rule ([agentic indexing][agentic]).

### 2.5 Revenue, costs, and participants

The ledger burns native protocol transaction fees. Issuers earn revenue under their instruments' published terms. A666 supplies one schedule: a 50-basis-point issue spread and a 5-basis-point redemption spread, both custodied outside NAV assets ([primary-market accounting][pma]). For subscription principal $Q_I$ and redemption principal $Q_R$ in a period, gross spread before integer rounding is

$$R_{\text{spread}}=0.005\,Q_I+0.0005\,Q_R;$$

one million of subscriptions and one million of redemptions yield 5,500 in gross spread. This measures revenue at the stated policy and forecasts no volume. Against it the operator pays proof generation, observation and attestation, custody, investor servicing, compliance, infrastructure, and route costs (bridge gas and finality proofs) from revenue or separately contracted fees. Methodology sponsors earn under terms they publish, on the model in which methodology fees are separated from execution fees ([Bitwise ATP][bitwise]). Reserve attestors can register on the ledger independently of validator status. Fees for observation, collection and replay belong in the issuer's operating budget ([proof of reserves][por]). Validators justify their cost through the incremental surplus of §1.8, so the natural candidates are the issuers, custodians, and sponsors whose products run on the ledger.

The record supplies one measured cost input: a June 2026 Asset-Orchard benchmark on a 32-vCPU host produced a swap proof in 5.780 seconds and verified it in 66 milliseconds with cached keys; the proof occupied 6,816 bytes. Cold proving-key setup took about 330 seconds. At a whole-host price of $H$ per hour, exclusive hot proving time costs approximately $0.001606H$ per proof before utilization, setup, and service overhead. The June measurement prices proving time for that circuit revision. Reserve proofs, attestation, custody, compliance and bridge operations require separate quotations ([prover benchmark][prover-cost]).

The spread also gives an immediate budget test. With equal subscription and redemption principal $Q$, gross spread is $0.0055Q$. A period's all-in cost $C$ therefore requires $Q\ge C/0.0055$. Cost budgets of 5,000, 25,000, and 100,000 require roughly 0.91 million, 4.55 million, and 18.18 million of principal **on each side**. These are sensitivity cases, with cost and volume measured in the same currency and period. The pilot must replace each budget with measured costs at its tested volume. A million in and a million out support a total cost budget of 5,500; costs above that exhaust the spread.

Primary participants are the channel that connects price to NAV (§1.4). An issuer must designate participants funded to subscribe and redeem, agree their access and timing relative to epoch freshness, and accept that their round-trip cost sets the band within which $d_t$ can persist. A viable pilot shows positive contribution after these costs and repeat demand at the quoted fees.

### 2.6 Legal wrapper, eligibility, and disclosure

These are product requirements an issuer must satisfy; the paper claims no established compliance for any instrument. The legal wrapper must identify the holder's claim, custody segregation, permitted investors, redemption rights, governing jurisdiction, and insolvency priority. Operating terms must assign investor checks, sanctions screening, recordkeeping, and transfer restrictions to identifiable parties. An eligibility check at ingress alone leaves later shielded transfers unresolved. The disclosure tool covers value-only Orchard outputs. Asset-Orchard enforces its configured disclosure rules at egress. A restricted instrument needs enforceable holder eligibility throughout its transfer path. Cobalt's authority covers validator trust. Signed legal documents create the off-chain obligations; ledger receipts supply evidence of the corresponding recorded actions.

### 2.7 Why a dedicated ledger

The strongest alternative is an existing chain with custody integrations, NAV-gated contracts, privacy infrastructure, and established liquidity. Post Fiat must justify the consensus, governance, and integration dependencies it adds.

| Issuer decision | Post Fiat | Existing-chain alternative | Evidence needed to choose |
|---|---|---|---|
| Where valuation constrains issuance | Bound profiles and finalized epochs govern ledger checks while the binding holds; Ethereum contracts enforce accepted PFTL receipts without reinterpreting NAV ([assets and venues][venues]). | Issuer contracts with oracle integrations enforce a NAV policy. | Integration and assurance cost across several series. |
| How private trades settle | Asset-Orchard checks both legs and per-asset conservation in one transition. | A compatible private execution layer can supply an equivalent atomic boundary. | Transaction coverage, disclosure needs, attainable liquidity. |
| How users enter and exit | The July records show a 1 USDC bridge round trip in 20 minutes 12 seconds and a separate A666 purchase and wrapped delivery in 42.2 minutes against a 25-minute target. | Tokenization platforms with established custody and primary channels. | Full-cycle cost, latency, capacity, recovery under actual terms. |
| Who maintains the rules | The admission selector evaluates submitted evidence. Cobalt-mode ratification and registry signatures govern a trust change. ML-DSA authorization runs from genesis. | Host-chain consensus and contract governance. | Independent operation and reviewed update procedures. |

Post Fiat's intended advantage is reuse: one reserve interface, one supply discipline, one private settlement model, and one governance path across many issuers. That advantage becomes commercial when the second and third products cost less to integrate and operate than separate deployments elsewhere. The record establishes the building blocks; comparative integration cost and customer demand remain open measurements.

### 2.8 Risks that define the claim

A NAVCoin's risks are the definition of the financial claim. *Source*: a broker or venue can misreport; the trust-class buckets show which values rest on attestation. *Issuer and supply*: the issuer controls the asset's choice of reserve profile. The general reserve proof verifies net assets. Reconciling the outstanding claims on those assets requires supply records across the participating chains. For vault-backed cash receipts, the reserve packet must count at least the units already issued. It can count additional units only up to the amount of eligible deposits already finalized and still unclaimed. A lapse in reserve updates can close the primary NAV channel, and undisclosed liabilities remain outside the proof. *Execution*: a strategy can be liquidated, gapped, or mis-marked; funding can turn negative; a rejected order can end before publication. An export already debited on Post Fiat has a separate cancellation and refund process. *Legal*: an on-ledger redemption right differs from a court judgment, and the wrapper decides recovery. *Cryptographic*: Asset-Orchard relies on classical cryptography. Its public balance limits total withdrawals, while each holder also depends on proof soundness. The separate post-quantum payment pool handles one asset per payment. The project records no external audit of its verifier. *Governance*: fail-closed rejection preserves a captured or deadlocked registry as faithfully as a good one, and one organization administers today's fleet. *Consensus*: the cross-phase fence of §1.9 is enforced and regression-tested; progress remains a separate obligation.

*Deployment status.* The Foundation operates the Post Fiat devnet. Design work has moved to a successor devnet with a clean genesis. In November, A666's primary NAV channel was stale, and public Orchard submission was off at the November 23 observation ([NAVCoin status][navcoins-index]; [network status][net-status]). The December 4 handoff records activation of the deposit check at 2263 and the revised swap and private-withdrawal circuits at 2264. It records their exercise in rehearsal only ([December Orchard handoff][orchard-handoff]). The records cited here leave activation of the broader governance quorum and vault-safety package unconfirmed. The market prices what it can see, and the protocol's work is to make these boundaries checkable.

---

## Part 3 — Implementation Details

Each row states a claim at the scope its evidence supports. "Proof" names the kind of evidence: a derivation under assumptions, inspectable source with retained tests, a cryptographic verifier, or a project-authored execution or replay record under named conditions. Source references pin `postfiatl1v2` at `cd480946` (preserving `bbb291ce` for the signing-fence origin) and `postfiatorg.github.io` at `f930703e`. The records below identify each test network, external chain or research environment. The batch matcher, index registry and emergency NAV exit remain proposals.

| Claim | Proof | Codebase reference |
|---|---|---|
| Floating-NAV assets support registered proof profiles, reserve epochs, supply records, and block-counted freshness rules checked under the asset's bound profile; the issuer controls the asset's choice of reserve profile. | Inspectable source and retained execution tests. The lifecycle test uses a free-text label rather than a registered proof profile; it establishes state-machine behavior only. | [market_nav_asset_types.rs][types]; [nft_escrow_asset_execution.rs][nav-exec] |
| A reserve packet is rejected unless `verified_net_assets × u ≥ supply × nav_per_unit`; the provider-neutral profile also requires the exact conservative floor when declared supply is nonzero. | Validity rule in the `NavReserveSubmit` arm; derivation in §1.2. Finalization records declared supply and funded primary transactions update the current supply record; the general reserve proof does not authenticate circulating supply. | [nft_escrow_asset_execution.rs][nav-exec] |
| On the funded primary route, subscriptions increase reserve principal and supply together, redemptions consume settlement principal and retire units, and spreads are custodied outside NAV assets; a general redemption request records a claim for later settlement. | The funded route converts valuation scale to settlement scale before rounding and records principal, supply and spread in one transition. Redemption base rounding depends on whether the vault-safety rule is active. | [primary-market-accounting.md][pma]; [nav_vault_asset_execution.rs][vault] |
| A secondary exchange changes ownership and leaves reserves and economic supply unchanged. | Accounting model; retained tests cover mint, offer-book trade, and redeem separately. Swap validity is a distinct obligation. | [market_nav_execution_tests.rs][mn-tests]; [primary-market-accounting.md][pma] |
| For the provider-neutral profile, validators verify the Groth16 proof against its registered program key, check internal totals, match chain, asset, profile, policy, manifest, unit and epoch, enforce observation timing and source restrictions, and match net assets and required source and valuation-trust commitments. | Fixed 584-byte public-values ABI (no circulating-supply field). Establishes computation and bound fields; manifest and disclosure roots commit to records without publishing their contents or establishing legal custody. | [nav_sp1_verifier.rs][sp1v]; [nav_reserve_public_values.rs][pv]; [reserve-proof-guest main.rs][guest] |
| The options reserve adapter classifies both the broker's quantity and valuation evidence as attested; multi-fetch observers compare normalized observations off chain and sign pass/fail verdicts whose observation roots identify the evidence. | Adapter design with golden commitment vectors; observation and valuation code; drift JSON over a live venue vault (0.0005 bp across ten samples, zero identical consecutive roots). | [yolo-options-reserve-profile.md][yolo-profile]; [hyperliquid.py][hl-py]; [basis_policy.py][basis-py]; [navcoin-proof-of-reserves.md][por] |
| Source-labelled cash receipts have explicit route, finality, allocation, and egress boundaries. | Ethereum-mainnet and Solana-mainnet USDC each funded source-labelled devnet receipts. The Ethereum route has SP1 ingress and egress programs. The Solana route has its own deposit and withdrawal rules. Arbitrum was retired for new deposits. | [pfusdc-ingress main.rs][ingress]; [pfusdc-egress main.rs][egress]; [solana_bridge.rs][solana-bridge]; [nav_vault_asset_execution.rs][vault]; [network-status.md][net-status] |
| A wrapped NAVCoin represents the same economic supply; the controller mints only against an accepted PFTL receipt under route and packet caps. | Inspectable Solidity (`cancelExpiredPacket` consumes replay identifiers and emits an event; source refund is a separate Post Fiat step). The 100.5 USDC → 100 A666 (devnet) → 100 wA666 (Ethereum mainnet) run took 42.2 minutes from deposit confirmation to wrapped mint, against a 25-minute target. | [PFTLUniswapPrimaryMarketV2.sol][solidity]; [A666 mainnet deployment][a666-deploy]; [A666 current state][a666] |
| Asset-Orchard swaps publish input and output note commitments, asset tags, and the quoted ratio. The proof checks the two legs and per-asset conservation. Validators separately check each RedPallas spend signature. | Inspectable circuit and retained tests under a local Halo2 profile. The December 4 handoff records activation of the deposit check at 2263 and the revised swap and private-withdrawal circuits at 2264, exercised in rehearsal only. Security requires Halo2 soundness and correct custom constraints. | [asset_orchard.rs][ao]; [asset_orchard_circuit.rs][circuit]; [asset_orchard_circuit_tests.rs][ao-tests]; [December Orchard handoff][orchard-handoff] |
| A controlled private currency swap settled both legs atomically under a public fixed quote (20 pfUSDC for 210 pNOK; ten acquisitions, nine inverse swaps; 18 of 18 checks) and recovered from validator, prover, and wallet-proxy restarts with duplicates rejected. | Project-authored acceptance and recovery reports (`retry_count: 2`, supply unchanged). Sandbox WNOK, operator-controlled checkpoint, pre-arranged rate; no price discovery or independent audit. | [pnok acceptance report.json][pnok-report]; [pnok recovery-faults report.json][pnok-recovery]; [shielded_batch_actions.rs][sba] |
| Private primary issue and redemption are explicit transitions bound to the finalized NAV packet and its freshness limit. | Inspectable transition functions; A666 record of committed transitions. Four private cycles completed. Redemption met its latency target, issuance missed its target, and the fifth cycle stopped before submission against the 100-block route pricing bound (distinct from the separately documented 128-block NAV profile gap). | [nav_vault_asset_execution.rs][vault]; [A666 current state][a666]; [NAVCoin status][navcoins-index]; [core_chain.rs][core-chain] |
| Cached-key swap proving took 5.780 s and verification 66 ms on a 32-vCPU host, with a 6,816-byte proof. | The June 2026 benchmark measured the earlier circuit, including about 330 seconds for cold proving-key setup. Excludes other proofs and operating services. | [zk-prover-k15-circuit-optimization.md][prover-cost] |
| A holder can produce and a recipient verify a redacted disclosure packet for one value-only Orchard output without key export. Optional finality evidence links the commitment and accepted receipt to local history; the holder supplies the disclosed value and memo. | Private egress can satisfy the governed disclosure policy. The disclosed egress path refuses withdrawals for assets subject to that policy (ungoverned on the recorded devnet read). Transfer-level eligibility enforcement has no retained implementation. | [disclosure.md][disclosure]; [orchard_policy_actions.rs][orchard-policy]; [orchard-ingress-binding-v1-activation.md][orchard-ingress] |
| Cobalt ratifies scoped validator-trust updates; a live update requires a decision certificate plus distinct current-registry ML-DSA-65 authorizations bound to payload, parent lock, sequence, slot, and expiry. | Inspectable consumer source and retained handoff tests; RBC/ABBA/MVBA/DABC construction and signing. Block finality is separate. | [cobalt_handoff.rs][handoff]; [rbc_abba_mvba.rs][rbc]; [dabc_registry.rs][dabc] |
| Trust graphs are rooted objects; the safety cover is extracted from the graphs, deduplicated, bounded by profile, and required to match the witness. | Inspectable extractor and graph source; bounded input model and supplied fault budget are essential assumptions (§1.9). | [cobalt_cover_extractor.rs][cover]; [trust_graph_governance.rs][tg] |
| Old/new transition obligations—local rows, budget binding, cover bound, key-continuity intersection, conflict rules—are executable checks with fixtures. | Project fixture report (May 2026): one rotation accepted, seven invalid fixtures rejected for named reasons. Controlled checker. | [cobalt-transition-safety-proof.md][tsp]; [proof report][tsp-report] |
| The reference admission policy requires a model classification among submitted fields; the selector applies the policy's rejection and hold rules, with rejection outranking hold. | Inspectable selector and retained tests. Independent exposure, control, and evidence truth are upstream obligations. | [validator_admission_policy.rs][admission] |
| Production and two independent oracles agreed on 10,240 generated trust-graph cases; 108 Byzantine cases and 442,368 searched schedules produced zero conflicting roots, false accepts, or false halts. | Project-authored summaries of Cobalt adversarial-verification experiments E1 and E2, bounded to the generated corpus and the six-validator graph. | [e1 summary.json][e1]; [e2 summary.json][e2] |
| Tampered history and forged catch-up were rejected (24 and 18 cases); six interrupted recoveries restored byte-identical history; rollback and return committed at 922/923; a legitimate rotation committed at 924 and the simulated stolen-key attempt was rejected. | Project-authored summaries of Cobalt experiments E3 and E5. Six Foundation-administered validators; the independent-operator gate (experiment E6) remains open. | [e3 summary.json][e3]; [e5 verifier.json][e5]; [e6 decision.json][e6] |
| Consensus v2 derives one signing floor from the durable prepare, precommit and timeout marks. A quorum of precommits naming the same block authorizes its commitment. | Inspectable signer and durable store; a production-path regression exercises delayed certificates and restarts. Devnet block records still carry a prepare QC, signed proposal, and legacy `BlockCertificate` alongside the precommit QC. The formal view-change result is conditional on a sufficiently high reported lock; network progress is separate. | [consensus_v2.rs][cv2]; [consensus_v2_store.rs][cv2-store]; [round floor][cv2-fence]; [signer regression][cv2-delayed]; [round tests][cv2-rounds] |
| Devnet accounts and validators use ML-DSA-65 in domain-separated contexts. The successor design selects ML-DSA-87 as its default and SLH-DSA as a second family for accounts; the provider tests ML-DSA-87 and two offline SLH-DSA candidates against published NIST vectors. | Inspectable provider source, signature decision log, and retained tests (including ML-DSA differential reference-verifier tests). Asset-Orchard and value-only Orchard remain classical; the separate private-payment pool (PFSH03, activated at devnet block 1910 and exercised at 1912–1914) uses Binius proofs, ML-KEM-1024 envelopes, and ML-DSA-65 spend authorization. | [crypto_provider lib.rs][crypto]; [signature tests.rs][sig-tests]; [signature-sprint-plan.md][sig-plan]; [private-payments.md][pq-payments] |
| Option-target calculation and verification bind methodology, parameters, attested collection, and prior state over a 408-byte ABI; two targets (MU, NVDA) were accepted through isolated four-validator receipt tests. A target receipt grants no trading, reserve, or issuance authority. | Deterministic calculator, SP1 guest, registered verifier, and tests for malformed proofs and duplicate registrations; dated record with hypothetical \$100,000 per tracker and no brokerage orders. | [yolo_target.rs][yolo-target]; [yolo-target-guest main.rs][yolo-guest]; [yolo_target_verifier.rs][yolo-verifier]; [yolo_target_public_values.rs][yolo-pv]; [yolo_target_execution_tests.rs][yolo-tests]; [demo-record.json][options-record] |
| 2,552 of 2,552 tested index score artifacts replayed byte for byte on a second H200 (85.38% of a 2,989-artifact corpus); another batch profile produced one mismatch. Model classification feeds deterministic construction (threshold 70, 20/80 blend, 20% cap, largest remainder), and an infeasible universe is rejected. | Project-authored replay summary under pinned profiles; public evidence-builder script and original/replay comparison files. Reproduction only; the PFTL series registry is proposed. | [replay summary][replay-summary]; [determinism runbook][runbook]; [build_agentic_index_evidence.py][evidence-script]; [agentic-indexing.md][agentic] |
| A disclosed-leverage statement over six legs is verifiable from public Arbitrum state with a standard-library script. | Cryptographic verifier on Arbitrum One plus a public checker of buckets, policy hash, and program key. Hidden-witness reproduction and liability completeness are separate claims. | [verify_proof_of_leverage.py][pol-script]; [proof-of-leverage.md][pol] |

---

## References

The implementation links pin the L1 source at `cd480946c` (preserving `bbb291ce` for the historical signing-fence origin). The research archive is pinned at `f930703e`. Each dated run identifies its own environment and revision where recorded.

**External primary sources.** SWIFT, "Swift's blockchain ledger ready for use; 17 banks set to pioneer tokenised cross-border payments," 9 July 2026 ([swift.com][swift]). Hyperliquid, "HIP-3: Builder-Deployed Perpetuals" ([hyperliquid.gitbook.io][hip3]). Coinbase, "Tokenize" ([coinbase.com/tokenize][coinbase]). Bitwise, "Bitwise Launches Automated Token Portfolios (ATPs) Powered by Coinbase and Glider," 25 August 2026 ([bitwiseinvestments.com][bitwise]). Bank for International Settlements, "Uncovering FX settlement risk: new measures from the 2025 BIS Triennial Survey" ([bis.org][bis-settle]).

**Standards and prior work.** Ethan MacBrough, "Cobalt: BFT Governance in Open Networks," arXiv:1802.07240 (2018), https://arxiv.org/abs/1802.07240. NIST, FIPS 204: Module-Lattice-Based Digital Signature Standard (2024), https://csrc.nist.gov/pubs/fips/204/final. Zcash Improvement Proposal 224, "Orchard Shielded Protocol," https://zips.z.cash/zip-0224. Albert S. Kyle, "Continuous Auctions and Insider Trading," *Econometrica* 53(6), 1985. Eric Budish, Peter Cramton, and John Shim, "The High-Frequency Trading Arms Race: Frequent Batch Auctions as a Market Design Response," *Quarterly Journal of Economics* 130(4), 2015.

[pma]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/docs/navcoins/primary-market-accounting.md
[nav-exec]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/execution/src/nft_escrow_asset_execution.rs
[rp]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/docs/navcoins/reserve-primitives.md
[wrapped]: https://github.com/postfiatorg/postfiatorg.github.io/blob/f930703e32433a9eb9d74708c2423ebde17832b4/content/research/trustless-wrapped-stablecoins.md
[a666]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/docs/status/A666-PFUSDC-PRIVATE-SWAP-CURRENT-STATE-20260730.md
[a666-deploy]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/docs/status/A666-MAINNET-DEPLOYMENT-20260727.md
[por]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/docs/business/navcoin-proof-of-reserves.md
[yolo-profile]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/docs/navcoins/yolo-options-reserve-profile.md
[pv]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/types/src/nav_reserve_public_values.rs
[guest]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/tools/nav-reserve-proof/programs/reserve-proof-guest/src/main.rs
[sp1v]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/execution/src/nav_sp1_verifier.rs
[pol]: https://github.com/postfiatorg/postfiatorg.github.io/blob/f930703e32433a9eb9d74708c2423ebde17832b4/content/blog/proof-of-leverage.md
[pol-script]: https://github.com/postfiatorg/postfiatorg.github.io/blob/f930703e32433a9eb9d74708c2423ebde17832b4/scripts/verify_proof_of_leverage.py
[circuit]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit.rs
[ao]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs
[ao-tests]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit_tests.rs
[pnok-report]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/deployments/pnok-private-fix-20260801/acceptance/public/report.json
[pnok-recovery]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/deployments/pnok-private-fix-20260801/recovery-faults/report.json
[pnok-blog]: https://github.com/postfiatorg/postfiatorg.github.io/blob/f930703e32433a9eb9d74708c2423ebde17832b4/content/blog/private-fx-executed-pnok.md
[sba]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/shielded_batch_actions.rs
[priv]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/docs/privacy/overview.md
[orchard-policy]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_policy_actions.rs
[orchard-handoff]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/docs/handoffs/2026-12-04___claude__orchard_fixes_in_force_on_the_live_chain_and_validators_on_train_a_r10.md
[orchard-ingress]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/docs/runbooks/orchard-ingress-binding-v1-activation.md
[sig-plan]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/docs/status/signature-sprint-plan.md
[pq-payments]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/docs/quantum/private-payments.md
[navcoins-index]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/docs/navcoins/index.md
[core-chain]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/types/src/core_chain.rs
[fx]: https://github.com/postfiatorg/postfiatorg.github.io/blob/f930703e32433a9eb9d74708c2423ebde17832b4/content/blog/private-fx-settlement.md
[cobalt-adv]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/docs/governance/cobalt-adversarial-verification-results.md
[fin]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/docs/architecture/finality.md
[cv2]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/ordering_fast/src/consensus_v2.rs
[cv2-store]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/consensus_v2_store.rs
[cv2-fence]: https://github.com/postfiatorg/postfiatl1v2/blob/bbb291ce761673fc8df6aee874308dec0cff6da6/crates/ordering_fast/src/consensus_v2.rs
[cv2-delayed]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/consensus_v2_delayed_certificate_tests.rs
[cv2-rounds]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/ordering_fast/src/consensus_v2/tests/round_monotonicity.rs
[cobalt-impl]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/docs/governance/cobalt-implementation.md
[cover]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/consensus_cobalt/src/cobalt_cover_extractor.rs
[tg]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/consensus_cobalt/src/trust_graph_governance.rs
[handoff]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/cobalt_handoff.rs
[rbc]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/consensus_cobalt/src/rbc_abba_mvba.rs
[dabc]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/consensus_cobalt/src/dabc_registry.rs
[admission]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/consensus_cobalt/src/validator_admission_policy.rs
[tsp]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/docs/governance/cobalt-transition-safety-proof.md
[tsp-report]: https://github.com/postfiatorg/postfiatorg.github.io/blob/f930703e32433a9eb9d74708c2423ebde17832b4/static/benchmarks/cobalt-devnet-evidence-20260609/postfiatl1v2/reports/cobalt-transition-safety-proof/20260529T081141Z/cobalt-transition-safety-proof-report.json
[e1]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/benchmarks/cobalt-adversarial-verification/e1/clean-rerun/summary.json
[e2]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/benchmarks/cobalt-adversarial-verification/e2/clean-rerun/summary.json
[e3]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/benchmarks/cobalt-adversarial-verification/e3/clean-rerun/summary.json
[e5]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/benchmarks/cobalt-adversarial-verification/e5/verifier.json
[e6]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/benchmarks/cobalt-adversarial-verification/e6/decision.json
[agentic]: https://github.com/postfiatorg/postfiatorg.github.io/blob/f930703e32433a9eb9d74708c2423ebde17832b4/content/blog/agentic-indexing.md
[evidence-script]: https://github.com/postfiatorg/postfiatorg.github.io/blob/f930703e32433a9eb9d74708c2423ebde17832b4/scripts/build_agentic_index_evidence.py
[replay-summary]: https://github.com/postfiatorg/postfiatorg.github.io/blob/f930703e32433a9eb9d74708c2423ebde17832b4/static/benchmarks/qwen38-top1000-byte-replay-20260817-summary.json
[runbook]: https://github.com/postfiatorg/postfiatorg.github.io/blob/f930703e32433a9eb9d74708c2423ebde17832b4/content/research/qwen-3-8-determinism-runbook.md
[options-record]: https://github.com/postfiatorg/postfiatorg.github.io/blob/f930703e32433a9eb9d74708c2423ebde17832b4/static/research/options-tee-indices/demo-record.json
[options]: https://github.com/postfiatorg/postfiatorg.github.io/blob/f930703e32433a9eb9d74708c2423ebde17832b4/content/blog/trustless-single-stock-option-indices.md
[ultrashort]: https://github.com/postfiatorg/postfiatorg.github.io/blob/f930703e32433a9eb9d74708c2423ebde17832b4/content/blog/trustless-ultrashort-tokens.md
[canton]: https://github.com/postfiatorg/postfiatorg.github.io/blob/f930703e32433a9eb9d74708c2423ebde17832b4/content/blog/postfiat-canton-xrp.md
[venues]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/docs/navcoins/assets-and-venues.md
[crypto]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/crypto_provider/src/lib.rs
[sig-tests]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/crypto_provider/src/signature/tests.rs
[types]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/types/src/market_nav_asset_types.rs
[vault]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/execution/src/nav_vault_asset_execution.rs
[mn-tests]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/execution/src/market_nav_execution_tests.rs
[hl-py]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/python/postfiat_rpc/hyperliquid.py
[basis-py]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/python/postfiat_rpc/basis_policy.py
[ingress]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/programs/pfusdc-ingress/src/main.rs
[egress]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/programs/pfusdc-egress/src/main.rs
[solana-bridge]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/execution/src/solana_bridge.rs
[net-status]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/docs/status/network-status.md
[solidity]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/ethereum-contracts/src/PFTLUniswapPrimaryMarketV2.sol
[yolo-target]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/tools/nav-reserve-proof/crates/reserve-proof-types/src/yolo_target.rs
[yolo-guest]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/tools/nav-reserve-proof/programs/yolo-target-guest/src/main.rs
[yolo-verifier]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/execution/src/yolo_target_verifier.rs
[yolo-pv]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/types/src/yolo_target_public_values.rs
[yolo-tests]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/execution/src/yolo_target_execution_tests.rs
[swift]: https://www.swift.com/news-events/press-releases/swifts-blockchain-ledger-ready-use-17-banks-set-pioneer-tokenised-cross-border-payments-trusted-global-infrastructure
[hip3]: https://hyperliquid.gitbook.io/hyperliquid-docs/hyperliquid-improvement-proposals-hips/hip-3-builder-deployed-perpetuals
[coinbase]: https://www.coinbase.com/tokenize
[bitwise]: https://bitwiseinvestments.com/newsroom/bitwise-launches-automated-token-portfolios-atps-powered-by-coinbase-and-glider
[bis-settle]: https://www.bis.org/publications/uncovering-fx-settlement-risk-new-measures-2025-bis-triennial-survey

[disclosure]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/docs/privacy/disclosure.md
[prover-cost]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/docs/status/zk-prover-k15-circuit-optimization.md
