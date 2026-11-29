# Towards Replayable Governance (Gemini Neon rewrite)

> **Status:** Candidate rewrite. Not on the site. Awaiting founder review.


Every cryptocurrency is two systems stacked on top of each other.

The first is a ledger. Validators run the same software over the same ordered transactions and reach the same result. Anyone can download the history and replay it from scratch. If your copy disagrees with the network, you can find the exact step where it broke. This is deterministic execution, and it is the only part of crypto that deserves the word "trustless."

The second is a lab corp. It sits at the center of the protocol and sets its political trajectory. It decides what gets built, which changes reach a vote, who gets funded, and what matters this quarter. It has a payroll, an office, and private chats. For all practical purposes, every decision it makes is off chain.

The ledger can be replayed. The lab corp cannot.

This post is about making the lab corp replayable. I am Post Fiat's founder. Where this post says "I", the brief and the questions are mine.

```mermaid
flowchart TB
  subgraph L2["Layer 2 · The lab corp at the center (off chain)"]
    direction LR
    A["Roadmap and priorities"] --- B["Proposal origination"] --- C["Funding and delegation"]
  end
  subgraph L1["Layer 1 · The ledger (on chain)"]
    direction LR
    D["Ordered transactions"] --- E["Validator votes"] --- F["Confirmed blocks"]
  end
  L2 -->|"writes the menu"| L1
  L2 -.->|"opaque meetings, no verifiable trace"| R2["Not replayable"]
  L1 -.->|"deterministic software, public history"| R1["Replayable by anyone"]
```

## The lab corp at the center of every protocol

Look past the marketing on any major network. At the center sits an organization steering the protocol through off-chain activity.

| Network | Lab corp / central organization | What the public record shows |
| --- | --- | --- |
| XRP Ledger | Ripple Labs | 91 of 113 protocol amendments trace directly to Ripple authorship or definition |
| Solana | Solana Foundation | Its delegation program backs 326 validators, 47% of the validator set |
| BNB Chain | Binance | The token began as the exchange's own, and the exchange launched the chain |
| Hyperliquid | Hyperliquid Labs and the Hyper Foundation | Foundation-run validators held most of the stake when a market was delisted in minutes |
| Ethereum | Consensys and the Ethereum Foundation | One company built the dominant wallet, the dominant node service, a layer-2 network, and two client implementations |

We audited the first row ourselves. In [Origination Replay](/blog/origination-replay/), we traced every XRP Ledger amendment back to its source. Four in five carry direct Ripple Labs evidence: a Ripple author, a Ripple email address, or a scope Ripple defined. Include the amendments that maintain Ripple's own software or serve its institutional business, and the share passes nine in ten. Validators do vote, and the vote is real. They just vote on a menu written inside Ripple.

The pattern holds across the market. The Solana Foundation's [delegation dashboard](https://solana.org/delegation-dashboard) shows its program backing close to half of all validators. In March 2025, Hyperliquid validators [removed a market and force-settled every position](https://blockworks.com/news/hyperliquid-decentralization-validator-put) while foundation-run validators held the majority of stake; one [account of the incident](https://rekt.news/hyperliquidate2) puts the vote at about two minutes. Binance created BNB as its own exchange token and launched BNB Chain around it. Consensys, founded by an Ethereum co-founder, built MetaMask, Infura, Linea, Besu, and Teku.

None of this is a scandal. Protocols need people, capital, and direction. Without a center, most networks stall. Ripple built the XRP Ledger's entire institutional story, and the ledger would not exist without it.

The failure is architectural, not moral. **The lab corp's reasoning is completely off the record.** When Ripple proposes an amendment, there is no public file showing what the company knew, what options it rejected, or what evidence would change its mind. The same is true when a foundation issues a grant or an exchange makes a listing call. Public forums only show debate after a proposal already exists. They never show how the center decided what to put on the menu. Stakeholders see an announcement. They cannot inspect the logic, cannot re-run it, and cannot isolate where it went wrong.

## Replayable votes vs. a replayable lab

Crypto uses the word "governance" to mean voting. Voting is only half of governance, and it is the easy half.

- **Replayable votes** tell you who voted, on what option, and how the tally came out. On serious chains, this is a solved problem. Validator votes sit on chain and anyone can recount them.
- **A replayable lab** tells you why that option was proposed in the first place. It exposes what the central organization believed, what trade-offs it weighed, and how its priorities were derived. No major protocol publishes this in a form anyone can re-run.

Put it in one sentence: **the XRP Ledger has an amendment process. Ripple does not.**

The ledger's upgrades pass through a public vote. Ripple's internal choice of what to build and propose passes through no public process at all. Every protocol in the table above shares that exact split. The industry built replayable accounting for votes and declared governance solved. Recounting votes on someone else's menu tells you nothing about the kitchen that wrote it.

That is why this post is titled *Towards* Replayable Governance. Governance is not replayable until the lab is replayable too. Post Fiat is not trying to replace on-chain voting. We are building the equivalent of making Ripple, the company, replayable—starting with the founder's own planning meetings.

### Opaque lab corp vs. replayable machine-driven process

Compare the two processes stage by stage.

| Stage | Opaque lab-corp process | Replayable machine-driven process (Post Fiat) |
| --- | --- | --- |
| **1. Inputs and context** | Private memos, internal dashboards, and group chats. Outsiders never see what leadership knew. | A written brief ("statement of the field") pinned to IPFS before the session starts. Never edited after the fact. |
| **2. Deliberation** | Closed-door meetings with unrecorded objections and invisible reversals. | Public chat dialogue. Every prompt packages the pinned brief, full prior session transcript, public chat context, and a signed, timestamped message. |
| **3. Execution and verification** | Trust the press release. No independent party can verify how the conclusion was reached. | A pinned open-weight model with fixed settings runs across 8 independent GPU copies on 2 separate hosts. Output publishes only on 8-of-8 token-for-token match. |
| **4. Output and accountability** | A polished announcement with no dissenting record and no stated failure condition. | A hash-linked closing record listing tasks, decisions, corrections to the brief, open unknowns, and an explicit falsifier. |
| **5. Testing and dissent** | Critics argue against a black box. They cannot test what leadership would have concluded under different assumptions. | Anyone can take the exact pinned brief and model, ask the unasked question, or fix a slanted brief and publish the exact difference. |
| **6. Follow-through** | Missed priorities disappear quietly into the next quarter's roadmap. | Decisions route into Task Node work items. The next session opens by putting what was actually done on the record. |

```mermaid
flowchart TB
  subgraph OP["Opaque Lab-Corp Process"]
    direction LR
    O1["Private context<br/>and group chats"] --> O2["Closed meeting<br/>(unrecorded)"]
    O2 --> O3["Public announcement<br/>(menu written)"]
    O3 --> O4["Holders see output;<br/>cannot test reasoning"]
  end
  subgraph RP["Replayable Machine-Driven Process"]
    direction LR
    R1["Pinned brief<br/>(IPFS content hash)"] --> R2["Public dialogue with<br/>pinned model (8-of-8 match)"]
    R2 --> R3["Closing record<br/>with falsifier"]
    R3 --> R4["Anyone can replay,<br/>audit, or counter-test"]
  end
```

## How Post Fiat ran a replayable lab

On 29 November 2026, Post Fiat held its first governance session in public, inside Hive Chat on Task Node. Anyone could watch every exchange arrive in real time.

The session follows a strict four-part architecture: a statement of the field, a chained dialogue, deterministic verification, and a closing decision.

**1. Statement of the field.** Before asking a single question, I uploaded a written brief covering trading, exchange listings, all ten engineering milestones, and what was going badly. The file was pinned to IPFS—a public storage network where files are fetched by their content hash, a unique fingerprint generated from the file's exact bytes. Change one letter and the hash changes. Because the brief is pinned upfront, nobody can retroactively alter what the session was told. When the dialogue uncovers an error in the brief, the original file is never edited. The correction goes into the closing record, and the next session's brief starts from it.

**2. Hash-linked dialogue.** I posted questions in public chat. Each question triggered a self-contained packet containing four inputs: the pinned brief, everything said in the session so far, the recent public chat, and my new signed, timestamped message. Every entry also carries the content hash of the entry before it, turning the session into its own tamper-evident chain.

**3. Deterministic execution and multi-host check.** Each packet was sent to an open-weight model—a model whose underlying files are public—pinned to an exact revision, with temperature set to zero and a fixed random seed. Temperature zero and a fixed seed strip away sampling randomness so the same prompt produces the exact same words every time.

We did not run the model in one place. Every packet ran simultaneously on two separate machines rented from two different owners in a GPU marketplace. Each machine held four NVIDIA B200 GPUs, and each GPU ran its own complete, independent copy of the model—eight copies in total. An answer was published to Hive Chat only if all eight copies produced the exact same output, token for token. If even one copy differed, nothing was published.

**4. The closing decision.** The final packet instructed the model to close the session and produce a structured record: core work for the week, decisions made, corrections to the brief, open unknowns, and a falsifier—a concrete condition that would prove the plan wrong.

```mermaid
flowchart TB
  B["Pinned brief<br/>(IPFS content hash)"] --> P["Packet N<br/>brief + prior transcript + public chat<br/>+ signed message + hash of Packet N-1"]
  Q["Founder message<br/>(public chat)"] --> P
  P --> M1["Host A (Owner 1)<br/>4 x B200 GPUs (4 full copies)"]
  P --> M2["Host B (Owner 2)<br/>4 x B200 GPUs (4 full copies)"]
  M1 --> G{"All 8 outputs<br/>identical token for token?"}
  M2 --> G
  G -->|"No"| X["Rejected: nothing published"]
  G -->|"Yes"| A["Published in Hive Chat<br/>packet + proof pinned to IPFS"]
  A -->|"hash links to next turn"| P
  A --> D["Final packet:<br/>closing record + falsifier"]
```

The session ran 13 questions across 97 minutes. A typical answer was verified across all eight GPUs and posted about 35 seconds after I asked. Every packet and proof is public and fetchable from any IPFS gateway by its hash, from the [first](https://ipfs-testnet.postfiat.org/ipfs/QmSYDTpAjKmMWi1ujGoWoJq8vHmwQH7xFKTXFS2UVdYDLz) (`QmSYDTpAjKmMWi1ujGoWoJq8vHmwQH7xFKTXFS2UVdYDLz`) to the [last](https://ipfs-testnet.postfiat.org/ipfs/QmRB3KSMuQ7aQ3PgjDbFx1ehHBKyq5SMm3yBRdNrDXhfjk) (`QmRB3KSMuQ7aQ3PgjDbFx1ehHBKyq5SMm3yBRdNrDXhfjk`).

### Exact replay specification and results

Each pinned proof file contains the complete prompt, including chat context, so nothing needs to be reconstructed. Reproducing the session requires four pinned parameters:

- Model: `deepseek-ai/DeepSeek-V4.1-Flash-1017`, revision `1bae0e1088993b9b82de08f59de5be5a34e42170`
- Inference engine: `inferencekey/deepinfer-sm100-cu132`, revision `6c4ae0ee7c49502a09241faf4abbc515ce4fe17a`
- Sampling controls: temperature zero, seed `438916795`
- Hardware class: four NVIDIA B200 GPUs per machine

After the live session ended, we released the two original machines and rented two completely different machines from two different owners—different from the first two hosts and from each other. We fed them only the 13 prompts extracted from the published proof files. All 104 outputs (13 questions across 4 model copies on 2 machines) matched the published hashes exactly. Every machine, GPU, and hash is listed in the [replay report](/benchmarks/governance-session1-replay-20261129/replay-report.json).

| Run | Machines | Owners | Outputs matching the published record |
| --- | --- | --- | --- |
| Live session | 2 | 2 | 104 of 104 |
| Replay afterwards | 2 different | 2 different | 104 of 104 |

Four machines owned by four separate parties have now produced the exact same words. Post Fiat did the renting for both runs. A replay run by an outside party, on machines we never touch, is the next milestone—and the specification above is everything they need to do it.

What does this cryptographic check prove? One sharp, foundational fact: **this exact packet, fed into this exact model, yields these exact words.** Nobody edited the answer afterward, and no single GPU host could slip in a forged response.

## A new governance primitive: replayable feedback as a social contract

A meeting transcript is a static record. Once the call ends, the record is dead. You can read it, quote it, and complain about it, but you cannot ask it a question.

A pinned model paired with a pinned brief is something fundamentally different. **It is a rule anyone can invoke.** Feed a question into it and it returns an answer—and it returns that exact same answer to every person who asks, every time. The founder cannot get a flattering private answer while a token holder gets another.

Feedback from a system anyone can replay is a **new governance primitive**, and it works as a social contract:

- **Before a decision,** every stakeholder knows the exact standard leadership's reasoning will face: this pinned brief, this pinned model, these exact settings.
- **After a decision,** anyone can audit the logic directly. Take the brief, ask whether the chosen action follows, and publish what the model outputs.
- **Under challenge,** any critic can ask the question leadership avoided. Because the answer comes from the same deterministic counterpart, it carries the exact same standing as any answer the founder received.

Meeting minutes, recorded calls, and forum threads cannot do this. Those are records of what happened. A pinned brief plus a pinned model is an executable rule.

Blockchains made this exact leap for money. They replaced "trust the statement the bank prints for you" with "run the rule yourself." Post Fiat is applying that same leap to the reasoning of the lab corp at the center. This is novel, and the alternative—zero inspectable reasoning from the entity steering the protocol—is far worse.

## Inside the first session: the closing record

Below is the session's closing record in full, exactly as the model wrote it and all eight GPU copies confirmed it. First, a short glossary of project terms referenced in the text:

- **The 53** are the validators on Post Fiat's older test network. **The migration** is moving them onto the new chain, which the Foundation alone runs today.
- **TVL** is total value locked: money deposited in the protocol. The **$420k** is my own.
- **The RED section** is the part of my brief that said public trading content had failed.
- **The fee change** is a pending upgrade that assumes one block per second. The chain has no clock yet.
- **The correlated-group cap** is a rule that no more than two starting validators may share an owner or a hosting provider.

> **Session closed.** Here's the record, plain English.
>
> **Core to-dos this week**
>
> *Build (engineering):*
>
> 1. **The identity tool.** Each of your 53 old-chain validators needs to prove they're the same person on the new chain — a signed note from their old key and their new key. No tool makes that note today. Nothing downstream can start without it.
> 2. **The vote collector.** Changing the validator set needs most of them to say yes. You can't collect 53 votes by hand.
> 3. **The sync fix.** A new node still can't download the chain's history to catch up. A willing operator can't start until that works.
>
> *Send (you, hours not days):*
>
> 4. **The message to the 53, by name.** What's ready, what isn't, what you need from them. Nobody has told them any of this. This is the only way they learn they're supposed to move.
> 5. **Fix the payout bug.** Someone's 1000 PFT has been frozen since the 24th. You're about to ask 53 people to trust your payout system.
> 6. **Email auditors for quotes.** Longest wait before the exchange listing, and it's just emails.
>
> *Whenever, doesn't compete:*
>
> 7. **Status notes on the old trade calls**, linked from the originals. Minutes each. Not this week's blocker.
>
> **Drop and delegate:** new chain features, the fee changes, the rest of the pipeline. Real work, doesn't move this.
>
> **Decisions recorded**
>
> - **The validator gate is a migration, not recruiting.** Your 53 existing validators are the outside validators. They have keys and machines. You don't need strangers.
> - **The chain is up. The migration isn't built.** Those are different states and only the second one unlocks anything.
> - **Content is deferred, not dropped.** It isn't the binding constraint this week.
> - **Your $420k counts as TVL.** I was wrong to say otherwise. It gets labeled founder-provided, and external TVL is zero.
> - **The fee change holds** until the block-timing question is settled. Merging a wrong assumption into consensus is expensive to unwind.
>
> **Corrections to the packet before it's pinned** *(the model means the next session's brief; this session's brief was already pinned and is not edited)*
>
> - The RED section is false. The write-ups exist on goodalexander.com. The problem is they aren't linked from the original calls.
> - The $420k is founder capital. It counts as TVL and must be labeled as such wherever it appears.
>
> **Two unknowns that could make this plan wrong**
>
> **One.** The rule caps the starting set at two validators per correlated group. If most of your 53 sit on the same hosting provider, the cap may exclude them no matter how willing they are — and the real problem becomes who qualifies, not tooling. I don't know how they're spread.
>
> **Two.** There's a $20/month credit for old-chain validators. I don't know if it's actually switched on. If it's dark, the 53 have no money reason to follow you across, and the migration stalls for a reason no code fixes.
>
> **Falsifier, on the record:** if the correlated-group cap knocks out most of the 53, this week's build is aimed at the wrong target and this decision was wrong.

Four moments from those 13 exchanges show what a replayable record exposes that a closed lab corp hides. All 13 exchanges are public, so anyone can verify my selection.

1. **The model pushed back.** I asked whether I should drop chain work entirely and focus on writing content. Its answer started with "No — not entirely," and named the chain tasks only I could execute.
2. **The model caught a contradiction in my brief.** I said in chat that I had written follow-ups to my old trade calls. It answered: "that contradicts the brief I'm working from." My own brief claimed those posts did not exist. They did—on `goodalexander.com`—just unlinked. The closing record explicitly flags that section of the brief as false.
3. **The model conceded ground, and left the receipt.** Earlier, it stated my $420k "must never appear as TVL in any external document." I pushed back: "why would founder capital not be TVL. it is literally TVL." It withdrew the restriction and attached a strict condition: count it as TVL, label it founder-provided, and report external TVL as zero. Reversals that favor a founder are exactly where skeptics should look hardest. Inside a closed company, you never know the concession happened. Here, you can read my objection, read the reversal, and judge whether it was earned.
4. **The plan named its own failure condition.** The record closes with a checkable falsifier for that exact week. Almost no lab corp publishes the condition that proves its own roadmap wrong.

## Why dialectics

The structure behind this session is twenty-four centuries old. Socrates wrote nothing down; what survived are Plato's dialogues. Each dialogue exposes reasoning step by step: a claim, an objection, a revised claim, another objection. Readers today can still pause on any line and challenge whether the next step follows.

That structured back-and-forth is a **dialectic**. Three philosophical ideas explain why it beats closed-door memos:

- **Contradiction sharpens truth.** That is the engine of Hegel's dialectic. Our brief said follow-up write-ups did not exist; I said in chat that they did. Colliding those two statements produced a sharper diagnosis than either one alone: the posts existed, nobody could find them, and the fix was adding links rather than spending a week writing.
- **Serious claims name what would refute them.** That is Karl Popper's test. A plan without a falsifier is a slogan. Our closing record puts a falsifier in print.
- **Legitimacy requires public reasons open to challenge.** That is Jürgen Habermas's case for public reason. Decisions earn standing when the arguments behind them are exposed to scrutiny by the people affected.

An opaque lab corp fails all three tests from the outside because nobody can see inside the room. This first session satisfies the first two, and lays the public record needed for the third as group participation comes online. Putting a pinned model on the other side adds a property philosophy never had before: an identical, deterministic counterpart that every stakeholder can interrogate on the exact same terms.

## An alternative to democracy and decree

Post Fiat exists to answer a concrete question: what would AI-run societies actually look like?

Our answer is not an all-knowing machine issuing orders. It is **informed dialectics between humans and language models, kept on a record anyone can replay.** We do not claim this method is guaranteed to be right. We claim it is a third path—distinct from both democracy and authoritarian decree.

- **Democracy** counts preferences. It records who voted and which side won. It does not force anyone to publish coherent reasons or answer objections.
- **Authoritarian decree** is how most crypto protocols operate in practice. The lab corp decides in private and announces in public.
- **Replayable dialectic** puts the reasoning itself on chain and lets any actor replay and stress-test it.

Governments are already bringing language models into state decisions. In September 2025, Albania appointed an AI system, [Diella](https://time.com/7324934/albania-ai-minister-diella/), to its cabinet to oversee public procurement. In April 2025, the United Arab Emirates created a [Regulatory Intelligence Office](https://en.aletihad.ae/news/uae/4569345/uae-to-become-first-country-to-utilise-ai-in-writing-laws) to use AI in drafting and amending law. The United Kingdom's ["Humphrey" tools](https://www.resultsense.com/news/2025-10-16-uk-government-ai-tool-saves-75000-days-annual-consultation-analysis/) sorted more than fifty thousand public consultation responses in about two hours. Sweden's prime minister [said he asks a chatbot](https://www.techpolicy.press/when-politicians-mistake-ai-hype-for-strategy/) for second opinions. Taiwan's [vTaiwan](https://www.peoplepowered.org/news-content/digital-participation-case-study-taiwan) process uses language models to summarize citizen deliberation.

Every one of those deployments shares the same blind spot. Citizens cannot take what the model was told, run it again, and confirm the output. The model entered the room, and the room stayed locked. Post Fiat opens the room completely: the brief, every prompt, the exact model revision, every answer, and cryptographic proof that separate machines produced the exact same words.

## Yes, prompts can be steered—and everyone can see it

Here is the sharpest attack on this design: briefs can be slanted, questions can be leading, and because the model and settings are fixed, a founder could rehearse questions privately and ask only the wording that produces a favorable answer.

That is true. Now compare what happens to manipulation in an opaque lab corp versus on a replayable record.

**Manipulation in a closed room is invisible. Manipulation on a replayable record is evidence.**

Three defenses already work on day one:

1. **The steering sits in plain sight.** The brief is pinned before the first prompt. Every message is signed, timestamped, and watched live—including turns that did not go my way. If I omit a major risk or lead the witness, the omission and the phrasing are permanently on the page.
2. **Anyone can run the counter-test.** Take the exact pinned brief, fix the slant, ask the exact question I dodged, and publish the output. Because the model and settings are frozen, any change in the answer isolates the exact effect of the missing fact.
3. **Meta-systems can be built on top.** Once the record exists as verifiable data, the network can layer defenses onto it: independent parties who score briefs for omissions, competing briefs submitted on the same decision, and validators who replay sessions as routine verification.

None of those meta-systems can exist over private Slack channels and closed boardrooms. Exposing the steering is step one. Building systems to penalize it comes next.

## "Just because it is an LLM does not mean it is better than a human"

Every proposal involving AI in governance draws this retort. It is true—and it misses the real comparison.

Nothing here claims a language model is wiser than a human being. Nor does the model rule. I make the decision, and I remain personally accountable for the result. The model's role is specific and narrow: it acts as a fixed, replayable counterpart whose reasoning sits permanently alongside my decision.

The real comparison is not "this model versus an ideal human sage." The real comparison is **replayable, transparent dialectics versus what stakeholders get today.** What stakeholders get today from centralized lab corps is nothing: a press release after the fact, with zero access to the inputs, objections, or trade-offs behind it.

Rejecting a verifiable improvement because it is not perfect on day one has a name in philosophy: the **nirvana fallacy**, or the **perfect-solution fallacy**. Everyone knows the everyday version: *"I can't stick to my full diet so I might as well eat pizza and Coca-Cola every night."*

Replayable governance is a progression and a community dialectic, not a finished system on day one. Even in its first session—one founder, one pinned brief, one model—it published what every lab corp in the table at the top withholds: its reasoning, its contradictions, its concessions, and the exact test that would prove its plan wrong.

## Statement of the field, decision, action

Reasoning that never turns into work is theater. Post Fiat's operating loop has three stages: **statement of the field, then decision, then action.**

Task Node and network task routing are where decisions become work. Hive boards hold the active list of needed deliverables. Network task routing assigns those items to contributors, who submit proof of completion that is verified before any reward is paid.

The closing record feeds that pipeline directly. Take item one from this session: **the identity tool**. It is not a vague goal. It maps straight to a routable task with a binary test for completion: an old-chain validator can sign a single note proving ownership of both their old key and their new key.

```mermaid
flowchart TB
  S["1. Statement of the field<br/>(pinned brief on IPFS)"] --> G["2. Replayable dialectic<br/>(pinned model, 8-of-8 match)"]
  G --> D["3. Decision + falsifier<br/>(closing record)"]
  D --> W["Hive boards<br/>(concrete work items)"]
  W --> T["Network task routing<br/>(assigned to contributors)"]
  T --> E["Verified evidence<br/>(reward released on proof)"]
  E --> S2["Next session opens with<br/>what actually shipped"]
  S2 --> G
```

The loop closes at the start of the next session. Either the work shipped or it did not, and that reality becomes the opening statement of the field.

**Group participation is the subsequent phase.** This first session put one founder in dialogue with one pinned model, with public chat pulled in as context. Next, validators and contributors enter the packet directly: their objections arrive as their own signed messages, and the pinned model has to answer them on the same record.

## Scope

This first session has clear boundaries today:

- Only the founder can submit direct questions today; group participation is the next phase.
- The founder wrote the brief. It is pinned and public, and it remains one person's account.
- One model was used. Exact replay requires the same model revision, the same inference engine revision, the same settings, and the same GPU class; other hardware can yield different outputs.
- The multi-host check proves that this packet and model produced these exact words. It does not prove the brief was fair or the reasoning sound—those remain human judgments.
- Proofs are pinned to IPFS today. Anchoring each hash directly on the Post Fiat chain comes next.
- Converting closing-record items into routed tasks on Task Node is done by hand today.

## The first step toward a replayable lab

Every major cryptocurrency mastered replayable ledgers and left its central lab corp in the dark. Votes became verifiable; the reasoning that writes the ballot stayed private.

Post Fiat's first governance session put that reasoning on a deterministic, hash-linked record: concrete priorities, documented decisions, corrections to its own brief, and a checkable falsifier. Four machines owned by four separate operators reproduced all 104 outputs word for word.

Whether the reasoning is right is now something any stakeholder can audit, challenge, and re-run. That is the first step from replayable votes toward a replayable lab.