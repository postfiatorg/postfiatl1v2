# Governance Session 1 — Mechanical Description

> **Status:** Technical record of what was run on 29 November 2026. Descriptions and diagrams only.

## 1. Components

| Component | What it is |
| --- | --- |
| Hive Chat | Public chat on Task Node. Each message is a signed Nostr kind-1 event in channel `tasknode-hive-v1`. |
| Task Node server | Fly app `tasknodeofficial-dev`. Holds the run and turn records in Postgres (`hive_governance_runs`, `hive_governance_run_turns`, `hive_governance_run_events`). |
| Worker | Process `worker:hive`. Every 15 seconds it rents, monitors and releases machines through the Vast.ai API. |
| GPU machine | A Vast.ai instance with 4 NVIDIA B200 GPUs, image `nvidia/cuda@sha256:d266e59b88c295bc5fa0e4cef9064eaff84939381b09e2c3d76a5532a303e42d`. Two per session. |
| Engine | DeepInfer prebuilt `inferencekey/deepinfer-sm100-cu132` at `6c4ae0ee7c49502a09241faf4abbc515ce4fe17a`, run by `run_questions.py` from `CorbanuCore/corbanu-index-operator` at `e871ca6ddd5e39acde01e76c085f5b87a65b0f51`. |
| Model | `deepseek-ai/DeepSeek-V4.1-Flash-1017` at revision `1bae0e1088993b9b82de08f59de5be5a34e42170`. 476 GB on disk. One full copy per GPU ("rank"). |
| Host driver | `gov_driver.py`, a Python loop on each machine that fetches turns from Task Node and uploads results. |
| IPFS pinner | Pins JSON to IPFS through Pinata. Files are served at `https://ipfs-testnet.postfiat.org/ipfs/<cid>`. |

```mermaid
flowchart LR
  U["Founder account<br/>signed chat message"] --> HC["Hive Chat<br/>(Nostr events)"]
  HC --> TN["Task Node server<br/>Postgres"]
  TN <--> W["Worker<br/>15 s tick"]
  W <--> V["Vast.ai API"]
  V --> MA["Machine A<br/>4 x B200"]
  V --> MB["Machine B<br/>4 x B200"]
  MA <-->|"HTTPS + bearer token"| TN
  MB <-->|"HTTPS + bearer token"| TN
  TN --> IP["IPFS (Pinata)"]
  TN --> HC
```

## 2. Session identifiers

| Field | Value |
| --- | --- |
| Run id | `govrun-20261129-4f9eb784` |
| Machine A | Vast machine `158440`, host `654869`, instance `63182809`, role `primary` |
| Machine B | Vast machine `146037`, host `515909`, instance `63182812`, role `replay` |
| Combined price | $79.48 per hour |
| Created | 2026-11-29 14:31:38 UTC |
| Released | 2026-11-29 16:09:03 UTC (97.4 minutes) |
| Turns | 13 |
| Brief | Question text of run `govrun-20261129-a8704f2e`, 15,349 characters, pinned as `QmYSusiSUrbqxj9qSLVHshCabAnHRyjDwdBZKGH2iz5rAE` |

## 3. Machine start-up

Each machine runs one start-up script. Steps, in order:

1. Install `python3`, `python3.12-venv`, `zstd`, `libdw-dev`, `libnuma-dev`, `git`, `ninja-build`, `curl`.
2. Fetch the runner repository at the pinned commit and copy its payload into `/workspace/trial/`.
3. Record GPU names, UUIDs, memory and driver version (`nvidia-smi`) to `evidence/gpus.csv`.
4. Write `host-identity.json` (role, hostname, machine id, instance id, GPU UUIDs, deadline) and `lease.json` (deadline).
5. Download the model and the engine prebuilt. Verify integrity (`model-integrity.json`, `prebuilt-integrity.json`).
6. Install the engine into a virtual environment. Unpack the JIT cache `jit-cache-4xb200-ep4.tar.zst`.
7. Apply the runtime patch to DeepInfer (`patch_runtime.py`).
8. Change one line of `run_questions.py`: question length limit 20,000 → 200,000 characters. Record the patched file hash: `c69c8524f424b36f135702b97897912f965b3dae12f91ff0f6bd63c5fae62c1a`.
9. Start the engine: `run_questions.py --round boot-smoke --mode canary --copies 1`. It loads the model on all 4 GPUs (about 146–152 GB of memory per GPU), runs a canary round, then waits on the folder `commands/`.
10. Start the host driver.

Engine environment:

```text
DEEPINFER_ACCELERATOR=nvidia
DEEPINFER_BATCH_INVARIANT=1
DEEPINFER_ENABLE_MTP_VARLEN=0
DEEPINFER_USE_NEXTN_DECODE=0
DEEPINFER_OVERRIDE_NUM_EXTRA_EXPERTS=0
DEEPINFER_EXPERT_REARRANGEMENT_STEP_INTERVAL=0
DEEPINFER_ENGRAM_LOCAL=1
DEEPINFER_NCCL_NVLS_ENABLE=0
DEEPINFER_YOCO_PREFILL_TRUNCATION_MODE=off
RANK=0 WORLD_SIZE=1
```

## 4. Run states

```mermaid
stateDiagram-v2
  [*] --> requested
  requested --> renting: worker rents machine A
  renting --> rented: worker rents machine B
  rented --> loading: host reports booting / downloading / loading
  loading --> running: a turn is pending and the engine is loaded
  loading --> ready: both hosts report ready, no pending turn
  ready --> running: new turn queued
  running --> ready: turn finished, no pending turn
  running --> running: turn finished, another pending
  ready --> stopping: stop requested, deadline passed, or a host is missing for 3 ticks
  running --> stopping: stop requested or host error
  stopping --> releasing: worker destroys instances
  releasing --> released: Vast lists 0 instances for the run
  released --> [*]
```

- Deadline: set at creation. Moved to `max(current, now + 60 minutes)` each time a turn is queued or finishes.
- Stop sources: `POST /runs/:id/stop`, the chat message `@governance stop`, deadline, host `error` event, host missing for 3 consecutive worker ticks.

## 5. One turn

```mermaid
sequenceDiagram
  participant F as Founder
  participant C as Hive Chat
  participant S as Task Node
  participant I as IPFS
  participant A as Machine A (4 ranks)
  participant B as Machine B (4 ranks)
  F->>C: signed message containing "@governance"
  C->>S: POST /api/hive/group/messages
  S->>S: check sender is the founder account
  S->>S: build prompt (section 6)
  S->>I: pin turn packet
  S->>S: insert turn row, status = pending
  A->>S: GET /runs/:id/packet (every 3 s)
  B->>S: GET /runs/:id/packet (every 3 s)
  S-->>A: turns[] with the pending prompt
  S-->>B: turns[] with the pending prompt
  A->>A: write commands/<turn_id>.json, each rank generates
  B->>B: write commands/<turn_id>.json, each rank generates
  A->>S: POST /receipts, one request per rank (4)
  B->>S: POST /receipts, one request per rank (4)
  S->>S: merge receipts, verify all 8 (section 8)
  S->>I: pin verified bundle
  S->>C: post the answer as a reply to the founder's message
  S->>S: turn status = verified, run state = ready
```

## 6. Prompt construction

The prompt for a turn is one string, built in this order:

| Order | Part | Limit |
| --- | --- | --- |
| 1 | Fixed instruction header (7 lines) | — |
| 2 | Brief: title, IPFS CID, full text | 60,000 characters |
| 3 | Chain snapshot: chain id, finalized block height, validator count, NAVCoin profile count, Task Node counts | — |
| 4 | Earlier turns of this run that are verified: question and answer, newest kept first | 40,000 characters total; 4,000 per question; 8,000 per answer |
| 5 | Last 40 delivered chat messages, oldest first, excluding the bot's governance posts and the current message | 10,000 characters total; 1,200 per message |
| 6 | The new message with `@governance` removed | 18,000 characters |
| | Whole prompt | 150,000 characters |

The server stores the prompt, its SHA-256, and pins this object:

```json
{
  "schema": "postfiat.governance-turn-packet.v1",
  "run_id": "...",
  "turn_seq": 1,
  "reply_to_event_id": "<nostr event id>",
  "question_text": "...",
  "question_prompt": "<full prompt>",
  "prompt_sha256": "...",
  "brief": { "run_id": "...", "packet_cid": "...", "packet_sha256": "..." },
  "frozen_at_utc": "..."
}
```

## 7. Generation on a machine

The driver writes `commands/<turn_id>.json`:

```json
{ "round": "<turn_id>", "mode": "question", "question": "<full prompt>" }
```

Each of the 4 rank processes reads the command and runs the same request independently:

```json
{
  "model": "deepseek-ai/DeepSeek-V4.1-Flash-1017",
  "messages": [
    { "role": "system", "content": "You are a helpful assistant." },
    { "role": "user", "content": "<full prompt>" }
  ],
  "temperature": 0,
  "seed": 438916795,
  "max_tokens": 16384
}
```

Effective sampling recorded in each receipt: `temperature 1e-05`, `top_p 1`, `top_k -1`, `seq_seed 438916795`, `max_tokens 16384`, `eos_id 1`, `ignore_eos false`. Context window: 65,536 tokens.

Each rank writes `evidence/questions/<turn_id>/rank<N>.json`:

```json
{
  "schema": "postfiat.governance-question-receipt.v1",
  "question": "<full prompt>",
  "model_revision": "1bae0e10...",
  "base_native_profile_sha256": "...",
  "request": { },
  "effective_sampling": { },
  "rendered_prompt_sha256": "...",
  "input_token_ids": [ ],
  "output_token_ids": [ ],
  "output_token_ids_sha256": "...",
  "raw_output_base64": "...",
  "raw_sha256": "...",
  "reasoning": "...",
  "content": "...",
  "finish_reason": "stop",
  "execution": {
    "rank": 0,
    "elapsed_seconds": 16.55,
    "runner_sha256": "c69c8524...",
    "host": { "role": "primary", "machine_id": 158440, "instance_id": 63182809, "gpu_uuids": [ ] }
  }
}
```

The driver uploads each rank file in its own `POST /api/hive/governance/runs/:id/receipts` request, authenticated by a per-host bearer token. The server stores only the SHA-256 of each token.

## 8. Verification

The server merges uploads into `receipts_json` under keys `primary-rank0..3` and `replay-rank0..3`. When all 8 are present it checks:

| # | Check |
| --- | --- |
| 1 | 8 receipts present, each with the expected rank number |
| 2 | Model revision equals the pinned revision in every receipt |
| 3 | `input_token_ids` identical across all 8 |
| 4 | `output_token_ids` identical across all 8 |
| 5 | `rendered_prompt_sha256` identical across all 8 |
| 6 | `raw_sha256` identical across all 8 |
| 7 | 2 distinct machine ids |
| 8 | 8 distinct GPU UUIDs |
| 9 | `question` in every receipt equals the prompt stored for the turn |

```mermaid
flowchart TB
  R["8 receipts"] --> K{"Checks 1-9 pass?"}
  K -->|"yes"| E["Build log entry<br/>entry_sha256 = SHA-256(canonical JSON)"]
  E --> P["Pin bundle to IPFS"]
  P --> C["Post answer in chat"]
  C --> T["turn = verified<br/>run = ready"]
  K -->|"no"| X["turn = parity_failed<br/>post notice in chat<br/>run = ready"]
```

Only one upload request can finish a turn: the server moves the turn `pending → verifying` with a conditional update, and the request that loses does nothing.

## 9. Log entry and hash chain

```json
{
  "schema": "postfiat.governance-question-log.v1",
  "run_id": "...", "turn_id": "...",
  "model": "...", "model_revision": "...",
  "packet_sha256": "...", "prompt_sha256": "...",
  "rendered_prompt_sha256": "...",
  "output_token_ids_sha256": "...",
  "raw_output_sha256": "...",
  "reasoning_sha256": "...",
  "answer": "...",
  "distinct_machine_ids": [158440, 146037],
  "distinct_gpu_count": 8,
  "rank_output_token_hashes": { },
  "prev_entry_sha256": "<entry hash of the previous verified turn>"
}
```

The pinned bundle (`postfiat.governance-verified-bundle.v1`) contains the entry with its `entry_sha256`, the turn (id, sequence, question text, full prompt, packet CID) and all 8 receipts.

```mermaid
flowchart LR
  H0["head before session<br/>4b0494cc0e98"] --> T1["turn 1<br/>4682b7cf47ed"] --> T2["turn 2<br/>acdd8aeb89cb"] --> T3["turn 3<br/>419995a89a7a"] --> D["..."] --> T12["turn 12<br/>a371fae2ecea"] --> T13["turn 13<br/>b1839140049e"]
```

## 10. The 13 turns

| Turn | Prompt characters | Input tokens | Output tokens | Seconds, queued to verified | Output token hash | Entry hash | Previous entry hash | Bundle CID |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | 26,250 | 6,908 | 1,225 | — | `3eb4ba3e8496` | `4682b7cf47ed` | `4b0494cc0e98` | `QmSYDTpAjKmMWi1ujGoWoJq8vHmwQH7xFKTXFS2UVdYDLz` |
| 2 | 29,226 | 7,561 | 1,339 | 40 | `e678cc22b066` | `acdd8aeb89cb` | `4682b7cf47ed` | `QmaYopk6wo8Dobqp3SBHGEm4NkNthUNkbeP1F5dniwajnm` |
| 3 | 32,366 | 8,266 | 1,623 | 52 | `93627646b872` | `419995a89a7a` | `acdd8aeb89cb` | `QmdYTKhbeU5tnQwwPrqDWyWFXapjmpZrbt5d9BogB7ER44` |
| 4 | 36,027 | 9,098 | 1,532 | 32 | `597dd7beae43` | `214ed332da8a` | `419995a89a7a` | `QmaxAZeimffxxnDRWYziA68M42pw5i6Fo6Yf5MEBMsAzVQ` |
| 5 | 39,373 | 9,851 | 1,881 | 46 | `2db2354e272d` | `ab093e0cdade` | `214ed332da8a` | `QmPti9LU6vchjCXgREE3dwG6YaPoMS8C6E2CBaFocGdzKc` |
| 6 | 42,615 | 10,633 | 1,949 | 259 | `154007d652c4` | `417412e793c7` | `ab093e0cdade` | `QmTPwLNvN2ZC3nrerhRv3ptyzAZhXcF3h83xX1cdK7WBsF` |
| 7 | 46,907 | 11,626 | 2,134 | 36 | `383b654db8ca` | `ea468b1dfad1` | `417412e793c7` | `QmeVYUycWxy2DLeVkp3bAFRVxear9widMJ3N7GE8pXSs1R` |
| 8 | 50,196 | 12,381 | 1,708 | 38 | `7f3a2931cc10` | `5afba2fc5b42` | `ea468b1dfad1` | `Qmca4D5yPrySVpYCPEz9PCwyq7qSxkFXZFxcitDsC2mJEv` |
| 9 | 53,837 | 13,236 | 1,993 | 29 | `04e5f0f1b194` | `b6f63753fba1` | `5afba2fc5b42` | `QmQMr2jjM6PCfni71QQ5qhw6L9SWXooEfkKU7Gg8hdg2R9` |
| 10 | 56,119 | 13,749 | 2,382 | 32 | `3dc1f3293308` | `769c5f2889fd` | `b6f63753fba1` | `QmevQTxz5hjZa6dyK399LwXRD8Z6NKRaH2JLJfcf1TRDhx` |
| 11 | 60,053 | 14,646 | 1,253 | 33 | `e02384f4c9db` | `ef6e57edb805` | `769c5f2889fd` | `QmXPr2mWZxFtDAvaYJgMc1t8PeT35pzefKWJKVfc6n6CHY` |
| 12 | 63,060 | 15,345 | 1,242 | 23 | `f53011192d05` | `a371fae2ecea` | `ef6e57edb805` | `Qmcen8nLGqAjuWjZukqAwE72vath9z1ngwrxQHU2kkzJSx` |
| 13 | 62,575 | 15,238 | 1,343 | 25 | `4291e0536a90` | `b1839140049e` | `a371fae2ecea` | `QmRB3KSMuQ7aQ3PgjDbFx1ehHBKyq5SMm3yBRdNrDXhfjk` |

Hashes are shown as their first 12 hex characters. Turn 1 has no queued-to-verified time: the machines were already loading when it was queued. Turn 6 took 259 seconds because the first upload was refused (all 4 ranks in one request exceeded the server's 50,000-item body limit) and was resent as 4 requests.

## 11. Replay on other machines

Run after the session's machines were released.

| | Machine | Vast host | Instance | GPUs |
| --- | --- | --- | --- | --- |
| Replay 1 | `67795` | `447869` | `63196105` | 4 x B200 |
| Replay 2 | `150403` | `401572` | `63197413` | 4 x B200 |

```mermaid
flowchart TB
  B["13 pinned bundles<br/>fetched from IPFS"] --> X["Extract question_prompt<br/>from each bundle"]
  X --> C1["commands/replay-t01..t13.json<br/>on replay machine 1"]
  X --> C2["commands/replay-t01..t13.json<br/>on replay machine 2"]
  C1 --> G1["4 ranks generate each turn"]
  C2 --> G2["4 ranks generate each turn"]
  G1 --> R1["52 rank receipts"]
  G2 --> R2["52 rank receipts"]
  R1 --> M{"Compare with the published values:<br/>output_token_ids_sha256<br/>raw_sha256<br/>rendered_prompt_sha256"}
  R2 --> M
  M --> O["104 of 104 equal"]
```

Procedure:

1. Rent the machine. Run the same start-up script as section 3. The host driver's calls to Task Node return 404 and are ignored; the engine loads and waits.
2. Download the 13 bundles by CID. Take `turn.question_prompt` from each.
3. Write 13 command files named `replay-t01` … `replay-t13` into `commands/`.
4. The engine processes them in name order. Each rank writes `evidence/questions/replay-tNN/rankN.json`.
5. Copy the receipts off the machine. For each, compare the three hashes with the values in the bundle's entry.
6. Destroy the instance.

Result:

| | Receipts | Equal on all three hashes |
| --- | --- | --- |
| Session, machine A | 52 | 52 |
| Session, machine B | 52 | 52 |
| Replay 1 | 52 | 52 |
| Replay 2 | 52 | 52 |

Patched runner hash on both replay machines: `c69c8524f424b36f135702b97897912f965b3dae12f91ff0f6bd63c5fae62c1a`, equal to the session's. Full per-receipt table: `replay-report.json` (schema `postfiat.governance-replay-report.v1`) on the blog branch under `static/benchmarks/governance-session1-replay-20261129/`.

## 12. Code

| Change | Repository | Pull request |
| --- | --- | --- |
| Turns, persistent host driver, prompt builder, per-turn verification | `postfiatorg/tasknode` | #473 |
| `ready` state in the database check; repost of unposted verified turns | `postfiatorg/tasknode` | #474 |
| Proof links through `ipfs-testnet.postfiat.org` | `postfiatorg/tasknode` | #475 |
| Board bot replies only when tagged | `postfiatorg/tasknode` | #476 |
| Governance answers labelled `@governance` in chat | `postfiatorg/tasknode` | #477 |
| One rank receipt per upload request | `postfiatorg/tasknode` | #478 |

Files: `server/hive-governance-turns.js`, `server/hive-governance-host-driver.js`, `server/hive-governance-vast.js`, `server/hive-governance-vast-worker.js`, `server/hive-governance-runs-routes.js`, `server/hive-governance-mention-trigger.js`, `server/repositories/hive-governance-runs.js`, migrations `174_hive_governance_run_turns.sql` and `175_hive_governance_ready_state.sql`.
