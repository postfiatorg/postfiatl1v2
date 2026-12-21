# Payment copies over the validator session: safety note

Status: proposed. Nothing here is on by default. It is change A1 of the
[payment performance plan](../status/payment-performance-plan-20261217.md), a
safety change under rule 3 of that plan, and it merges only with the founder's
word.

## 1. What changes

Today a validator that admits a payment sends a copy to every other validator.
Each copy opens a new connection and carries its own signature made with the
sender's link key (`send_validator_loop_message` in
`crates/node/src/validator_loop.rs`). On a chain with registered validator
profiles that key is SLH-DSA-SHA2-256s. One signature is 29,792 bytes and
takes about 0.6 s of processor. On 25 validators that is 24 such signatures
for one payment.

This note covers two settings. Each is off unless it is set.

| Setting | Effect when set |
|---|---|
| `POSTFIAT_VALIDATOR_TX_SHARE_ACCEPT=session` | This validator takes a payment copy that a peer sends on a v2 validator session. It changes nothing about how this validator sends. |
| `POSTFIAT_VALIDATOR_TX_SHARE=session` | A payment copy goes to each peer over an encrypted validator session that stays open. The copy carries no link-key signature. No connection is opened per copy. A validator that sends this way also accepts this way. |

Unset, or set to any other value, a validator sends and receives exactly as
the program before this change. Installing the program switches nothing on.

**What still differs from that program with every setting unset.** None of it
is on the wire or in what a validator accepts:

- With `POSTFIAT_VALIDATOR_SEND_TIMERS=1`, which is itself off by default,
  the `forward_send_timings` event has five more fields: `path`, `attempt`,
  `queue_wait_ms`, `gate_wait_ms` and `total_ms`.
- A queued transaction copy carries the time it was queued, in memory. A
  queued timeout message does not; its time is taken when its sending
  thread takes it from the queue.
- The session pool counts sessions for copies apart from the others. With no
  such session the count is zero and the pool keeps 128 sessions as before.
- The code that exchanges one request on a session now says why it failed.
  The error text that callers see is the same.

Tests that hold "unset means unchanged":
`default_options_send_the_same_signed_envelope_as_before` and
`workers_with_both_settings_unset_send_the_frozen_signed_envelope` compare
what is sent with an envelope frozen from the code before this change.
`a_v1_session_or_a_validator_without_the_setting_takes_no_copy` and
`a_peer_that_closes_session_copies_gets_one_signed_copy_and_is_remembered`
show that a validator with nothing set closes a session that carries a copy
and sends no answer, which is what the program before this change does
(`handle_transport_validator_connection` returns
`unexpected validator vote session request`).

Nothing in consensus changes. Quorum sizes, the two approval rounds, vote
signing, block contents and the admission checks are untouched. Timeout votes
and batch pulls keep their link-key signature.

The same move was made for the attendance relay in pull request #677. This
change follows its session code and its rule that a session message must not
also carry a signature. It differs in one point: #677 accepts relays on a
session as soon as the program is installed, and this change does not accept
copies until a setting says so.

## 2. What proves the sender of a session message

**Set-up.** A session starts with a hello and a reply
(`crates/node/src/transport_session.rs`, `initiate` and `accept`).

- The side that dials makes a fresh ML-KEM-1024 key pair and sends the public
  half in the hello. The side that answers uses it to make a shared secret
  and sends back the ciphertext in the reply.
- Each of the two messages is signed. With hello `v2` the signature is made
  with the key that signs the validator's votes, ML-DSA-87. With hello `v1`
  it is made with the SLH-DSA link key. **Only a `v2` session carries a
  copy.**
- Each side checks the other's signature against the key registered for that
  validator at the next block. A name that is not a member of the current
  validator set has no such key, so its hello is refused.
- The signed bytes name the sender, the receiver, the topology and the chain.
  The reply also names the hello it answers.

**Each message.** Both sides derive two AES-256-GCM keys from the shared
secret, one per direction, with HKDF-SHA384 salted by the reply's identifier.
Every message is sealed with the key of its direction and a counter that
starts at zero and rises by one. The seal adds a 16-byte tag.

**Each request, again.** For every request on a session the receiver looks
the peer up again and compares it with what the session pinned at set-up.

**What this establishes, exactly.** At the time a request is handled, and
twice for that request (steps 8 and 9 below), the receiver reads its genesis
and governance journal, takes the validator set for the next block, and
checks that the session peer is a member of it with the same vote scheme and
key that signed the hello. If not, the request is refused and the session
closes. This holds for every request on a session, of every kind.

**What it does not establish.**

- *Not a view under a store lease.* Requests for votes and batches take the
  store's writer lease before they are checked. Validator-loop messages,
  payment copies among them, do not (`skip_upfront_store_lease`,
  `transport_runtime.rs:2423`). The two lookups for a copy are two plain
  reads of the store.
- *Not after recovery of an interrupted commit.* For a vote request the
  receiver first finishes any block commit that was interrupted, and the
  second lookup comes after that. For a validator-loop message it uses the
  cached identity and skips that recovery (`transport_runtime.rs:2517`).
  So for a copy the second lookup repeats the first a moment later; it does
  not see a commit that recovery would have applied.
- *Not at admission time.* The copy is queued when its request is answered.
  The admission thread takes it from the queue later. Membership is
  established when the request is handled, not when the payment is
  admitted. A validator removed between the two has had a copy queued that
  it was entitled to send when it sent it.

**The signed path has the same three properties.** A signed copy is checked
in `handle_validator_loop_line` by `validate_transport_envelope_auth`
(`transport_protocol.rs:723`), which calls `profile_link_key`
(`transport_protocol.rs:84`): the same store reads, the same validator
set for the next block, once, at request time, with no lease and no
recovery, and before the same queue and the same later admission. So on
when and how membership is established, the session path is no weaker than
the signed path. It looks twice where the signed path looks once. It differs
in what it compares: the vote key pinned at set-up, where the signed path
verifies a link-key signature made for that copy.

### The path of one session copy, from socket to admission

Every line below is code that existed before this change, except the three
marked **new**. Line numbers are those of this branch.

| # | Where | What it does |
|---|---|---|
| 1 | `transport_runtime.rs:2556` `handle_transport_validator_connection` | One thread per connection. Reads one frame at a time, bounded by the frame limit. |
| 2 | `transport_runtime.rs:2783` → `transport_session.rs:329` `accept` | The first frame is the hello. `accept` checks it and makes the session. |
| 3 | `transport_session.rs:71` `Version::verify` → `transport_protocol.rs:473` `validate_session_auth` | The hello's signer must be the frame's sender. Its key and scheme must equal the registered ones. The signature must verify. |
| 4 | `transport_protocol.rs:393` `profile_session_key` | **The registration lookup.** Reads genesis and the governance journal, takes the validator set at the next block (`epoch_at(journal, tip + 1)`, height from `next_identity_height` at `:375`), and returns the vote scheme and key of that member. A name that is not a member is an error: `validator session signer is not an epoch member`. |
| 5 | `transport_session.rs:241` `Session::new` | Derives the two keys. Pins the identity checked in step 3 as `link`: scheme and key. |
| 6 | `transport_runtime.rs:2696` → `transport_session.rs:301` `Session::open` | Every later frame is opened with the incoming key and the next counter. A wrong tag, a changed byte, a frame out of order or a frame from another session fails here, and the connection closes. |
| 7 | `transport_runtime.rs:2704` | **New.** A payment copy is let through only if the session is `v2` (`Session::is_v2`, `transport_session.rs:269`) and this validator accepts copies (`session_copies_accepted`, `validator_loop.rs:546`). Otherwise the connection closes with no answer, as before this change. |
| 8 | `transport_runtime.rs:2402` `transport_request_store_and_status`, checks at `:2470` and `:2550` | **The registration check on every request.** Calls `Session::check_peer` twice: before the request is handled, and again after any interrupted block commit has been recovered. |
| 9 | `transport_session.rs:278` `Session::check_peer` → `:45` `Version::identity` → `profile_session_key` (step 4) | Looks the peer up again at the current next block. If it is no longer a member, or its scheme or key differs from the pinned one, the request is refused (`peer link changed since session establishment`) and the session closes. |
| 10 | `transport_runtime.rs:3151` → `validator_loop.rs:1002` `handle_validator_loop_line` | Topology, topic, receiver and sender-in-topology checks, and the body against the frame's hash. Unchanged. |
| 11 | `validator_loop.rs:1045` → `send_path.rs:387` `check_session_copy` | **New.** In place of the signature check: must be a transaction copy, this validator must accept copies, the copy must carry no signature, and its sender must be the session peer of steps 3 and 9. Then `check_session_copy_size` (`send_path.rs:426`). |
| 12 | `validator_loop.rs:1117` | The copy is put in the sender's queue: at most 16 per sender. Unchanged. |
| 13 | `validator_loop.rs:1640` `run_shared_entry_admission` → `:1422` `admit_shared_entries` | The admission thread takes copies by turns between senders. Unchanged. |
| 14 | `mempool_proposals.rs:142` `submit_signed_transfer_json_to_mempool` → `:281` `admit_signed_transfer_to_mempool` | The admission checks of section 4, with the owner's signature. Unchanged. |

Tests of steps 4, 6, 7, 8 and 9, each against a running validator:

- `a_removed_validators_open_session_can_no_longer_deliver_a_copy`: a copy
  is taken, the validator is removed, the next copy on the same session is
  refused, the session closes, and a new hello is refused.
- `a_session_opened_under_a_replaced_key_can_no_longer_deliver_a_copy`: a
  copy is taken, the validator's vote key is replaced, the next copy on the
  same session is refused, the session closes, and a new hello signed with
  the old key is refused.
- `an_out_of_order_session_frame_is_refused`.
- `a_v1_session_or_a_validator_without_the_setting_takes_no_copy`.
- `a_peer_outside_the_validator_set_cannot_inject_a_copy`: a hello signed
  with a key that is not registered, a name that is not a validator, a copy
  with no session, and a copy under another validator's name.

In these tests the removal and the key change are written into the
receiver's governance journal directly, as the transport's own session tests
do. They are not made by a block that carries a governance transaction.
Section 8 lists this.

**What a receiver can conclude** about a copy that arrives on a session:

- It was sealed by the holder of the session keys. Only two parties hold
  them: the receiver itself, and the party that proved, at set-up, that it
  holds the registered key of the named validator: with hello `v2`, the
  only kind that carries a copy, its vote key.
- Both lookups made when this request was handled found that identity, the
  same scheme and key, in the receiver's roster for the next block. This
  says what the receiver's store showed at those two moments. It is not a
  statement about any later moment.
- The copy was not changed on the way, and it is the next message of this
  session, in order.

**What a receiver cannot conclude:**

- It cannot prove to a third party that the peer sent the copy. The tag is
  made with a key both ends hold. The link-key signature of today can be
  shown to others. Nothing uses that today: the receiver checks the
  signature and drops it.
- It cannot conclude that the payment is valid. That is what the admission
  checks in section 4 are for.

## 3. Replay

**Inside one session.** The counter is not sent; each side keeps its own. A
frame captured and sent again arrives when the receiver's counter has moved
on, so the tag does not verify. The receiver closes the connection. Nothing
is taken from the frame.

**Across sessions.** Each session has its own keys. They come from a secret
made with a key pair that the dialling side created for that session alone
and never sent. A captured hello can be sent again, and the receiver will
answer it. Unless ML-KEM-1024 is broken, the attacker cannot read the
answer's secret, so it cannot seal
anything. A frame captured from the old session does not verify under the
new session's keys. The receiver closes the connection.

Test for both, and for a frame with a bad tag:
`a_replayed_or_altered_session_frame_is_refused`.

**For comparison, today.** A signed copy has no counter and no time in it.
Anyone who captured one can send it again at any time, and its signature
verifies.

**Why a repeat is harmless in any case.** A copy that arrives twice is
admitted once. The receiver skips a payment whose identifier is already
waiting, and the admission checks refuse a payment whose sequence number is
already used. The session code relies on this: a request sent on a session
that the peer had already closed is sent once more on a fresh session. Test:
`a_session_that_drops_mid_send_is_retried_and_the_copy_is_admitted_once`.

## 4. The receiver runs the same admission checks

A copy that passes section 2 is put in the same queue as today, and the same
thread admits it with the same calls. This change does not touch that code.
For a plain payment `admit_signed_transfer_to_mempool` checks that:

- the payment is well formed and no larger than 131,072 bytes;
- it names this chain, this genesis and this protocol version;
- the sender's pending limits are not exceeded;
- the same payment is not already waiting, and the sender has no other
  payment waiting with the same sequence number;
- the cheap checks pass on the ledger as it will be after the payments
  already waiting;
- a trial run of the payment is accepted. This is where **the owner's
  signature on the payment is verified**, with the balance, the fee and the
  sequence number;
- the state does not grow past its limit, and the payments already waiting
  still run with this one in front of them.

The other kinds of transaction go through their own unchanged calls, listed
in `admit_shared_entries`.

Test: `a_session_copy_is_admitted_by_the_receiver_without_a_link_signature`
sends a good payment and one with a changed owner signature on the same
session. The receiver keeps the first and refuses the second.

**What an acknowledgement means.** The receiver answers a copy at step 12,
when it is in the queue. The `admitted` count in that answer means "queued".
It does not mean the payment is in the receiver's mempool; admission happens
after the answer. This is the same on the signed path.

**Sizes.** A frame on a profile chain is at most 134,217,728 bytes. On the
signed path that covers the whole line, with the signature object of
59,848 bytes. A session copy is accepted only up to the size at which
the same copy with that signature object would still fit one frame
(`check_session_copy_size`). So the two paths take the same largest copy:
measured, a body of 134,157,357 bytes is taken on both and one byte more is
refused on both
(`the_largest_copy_on_the_signed_path_is_the_largest_on_a_session`). The
sender cuts copies at 2,000,000 bytes and 256 entries, and each payment is at
most 131,072 bytes, on both paths.

## 5. Sending: outcomes, tries, the deadline and the fallback

**One deadline per copy.** A copy has one deadline: the loop's round timeout
(15 s by default) from the moment its sending thread takes it from the
queue. If the thread is pausing after an earlier failed copy to the same
peer, that pause comes out of this copy's time, the copy does not wait for
it past its deadline, and a copy whose deadline has come is given up before
it is serialised. Every session exchange, every pause between tries, the wait at the
fallback gate, the signature, the dial and the read of the signed fallback
get what is left of it. One session exchange has a budget of at most 5 s.
The budget, like the deadline, bounds the socket steps: dial, write and
read. It is not a promise of when the exchange returns. Taking the session
pool's lock and the computation of the handshake are not interrupted, so an
exchange can return after its budget and after the copy's deadline. When
the deadline has passed the copy is dropped, as a failed copy is dropped
today; the loop's existing repeats still apply (to the proposer at half the
view timeout, to everyone when the view times out, to the new proposer when
the height changes). With timers on, `forward_send_timings` reports
`queue_wait_ms`, `gate_wait_ms`, `total_ms` and the number of the try.

**Outcomes of one session exchange** (`SessionSendError`):

| Outcome | Meaning | Tried again? | For the state machine |
|---|---|---|---|
| ack | The peer queued the copy. | done | Answered |
| `Unreachable` | No connection could be opened. | yes | NoAnswer |
| `Failed` | A timeout, or a local error, before an answer. | yes | NoAnswer |
| `NotTaken` | The peer took the connection and closed it with no answer, at set-up or after the copy, or answered the hello with a plain refusal. | yes | NotTaken |
| `Busy` | The peer answered on the session with a refusal whose `error` field names a busy store. The field is read whole, not from the shortened text kept for the log. | yes | Answered |
| `Refused` | The peer answered on the session with any other refusal. | no | Answered |
| `Protocol` | The peer answered with something that is neither an ack for this copy nor a refusal. | no, and logged as `tx_share_protocol_error` | Answered |

A copy is tried on a session at most three times, and fewer when its
deadline is seen to pass first.

**The fallback state machine.** Each sending thread keeps one state per peer,
in memory. This is the whole table; `SessionShareState::record` and `route`
in `crates/node/src/validator_loop/send_path.rs` implement it line for line,
and `the_fallback_state_machine_follows_its_table` asserts every line.

| State | Event | Next state |
|---|---|---|
| Session(0) | exchange: Answered | Session(0) |
| Session(0) | exchange: NoAnswer | Session(0) |
| Session(0) | exchange: NotTaken | Session(1) |
| Session(1) | exchange: Answered | Session(0) |
| Session(1) | exchange: NoAnswer | Session(0) |
| Session(1) | exchange: NotTaken | Signed(now + 10 min), logged as `tx_share_session_unsupported` |
| Signed(t) | next copy, before t | Signed(t); the copy goes the signed way |
| Signed(t) | next copy, at or after t | Session(0); the copy goes on a session |
| Signed(t) | result of a signed copy, any | Signed(t) |
| any | the process starts again | Session(0) |

The number in Session is how many exchanges in a row, up to now, ended
NotTaken. "In a row" is literal: any other outcome in between starts the
count again. The count carries from one copy to the next. One exchange that
finds a kept session closed and sends again on a fresh one counts once.

**Why this shape.** The sender cannot ask a peer what it supports: the hello
has a fixed set of fields that older programs reject if one is added. A peer
without the accept setting, and a program from before this change, both
close the connection with no answer. A peer that is down cannot be connected
to. So NotTaken twice in a row is the sign of a peer that does not take
copies, and nothing else moves the state toward signing.

**Fallback signing calls are made one at a time.** Only a peer in the Signed state gets a
signed copy. All such signatures on one validator pass one gate, one at a
time (`FallbackTurn`). A copy does not wait at the gate past its deadline.
The deadline is checked when the turn is granted, again when the signing
code is entered, and once more after the key lookup, as the last operation
before the signing call. The guarantee is exactly this: **signing is refused
when the final check before the signing call observes an expired
deadline.** The check and the call are two operations. This note makes no
claim about the moment the signature work begins after a check that passed;
with a signer process, that process decides it. A signing call that was
made is not interrupted, and no bound is given on when it ends.
So if every peer were in the Signed state at once, the validator makes one
slow signature at a time. With 24 such peers and the default 15 s deadline
the later copies may be dropped at the gate, unsigned and unsent. This is the
case of the send setting switched on before the peers accept. Delivery in
that case is not promised; section 9 gives the order that avoids it.

**Cases.**

- *No session open.* The sender opens one: one connection, one hello signed
  with ML-DSA-87. A session is replaced after one hour or 4,096 requests.
- *The send setting with a v1 hello, or on a chain with no registered
  profiles.* The validator loop does not start. The same holds for the
  accept setting. With v1 each set-up costs two SLH-DSA signatures.
- *A session that drops.* The copy is sent again on a fresh session and is
  admitted once. No signature.
- *A peer that is down or slow, while its state is Session.* Up to three
  tries while the copy's budget lasts, no signature, then the copy is
  dropped. A peer whose
  state is already Signed is different: the copy is signed first and
  connected after, as today, so a signature is made even if the peer has
  since become unreachable. That lasts until the ten minutes end.
- *A peer without the accept setting, or on an older program.* One signed
  copy for that peer, then signed copies for ten minutes, then the session is
  tried again.

Tests: `a_session_that_drops_mid_send_is_retried_and_the_copy_is_admitted_once`,
`a_peer_that_closes_session_copies_gets_one_signed_copy_and_is_remembered`
(which also restarts the sender and lets the peer recover),
`a_peer_that_is_down_costs_no_link_signature`,
`fallback_signatures_are_made_one_at_a_time`,
`answers_to_a_session_copy_are_an_ack_a_refusal_or_a_protocol_error`,
`a_copy_with_a_deadline_gives_each_step_what_is_left_of_it`, and the network
test `payments_reach_a_block_with_old_and_new_validators_in_one_network`.

## 6. Copies and the approval rounds: what is separate and what is shared

**Separate.**

- Copies to a peer use a session of their own, apart from the round's
  session and the relay's: the pool keeps sessions by purpose, and a copy
  asks only for the one kept for copies.
- Sessions for copies have 64 places of their own in the session pool
  (`SHARE_SESSION_POOL_LIMIT`). The 128 places for rounds and relays are
  counted without them. A copy session over the limit is closed after its
  exchange and opened again for the next copy. Test:
  `copy_sessions_do_not_take_pool_places_from_rounds`.
- Copies to one peer are sent one at a time by that peer's own thread.

**Shared, and so not isolated.**

- The session pool is one map behind one lock. The lock is held to take a
  session out and to put it back, not during an exchange.
- On the receiving validator a copy takes one request place of the ordinary
  kind while it is handled, the same kind a signed copy and a vote request
  take. There are 16 such places in all, and a cap per address. Timeout
  votes and batch pulls have reserved places; copies and vote requests do
  not.
- Each request on a session reads the store twice for step 8.
- The processor.

So this note does not claim that copies cannot delay an approval round. It
claims two narrower things. On the sender, a copy delivered on a session
takes no link-key signature. If all 24 copies of a payment on 25 validators
go on sessions, that is about 14 processor-seconds of signing no longer
taken from the machine that runs the round; each copy that goes the signed
fallback way still costs its signature. On the receiver, one SLH-DSA signature verification is removed per
copy. The receiver's total cost per copy is not established: a session copy
adds a second registration lookup and the opening of a sealed frame, and
neither was measured against the verification it replaces. What bounds the
load a sender can put on a receiver is unchanged: one request at a time per
connection, the caps on places and connections per address, 256 entries per
copy, 16 copies waiting per sender.

Not measured: the time a copy or a vote request waits for a request place on
a busy receiver. The rig shows it as `answer_ms`.

## 7. What a dishonest validator gains

One validator that is controlled by an attacker can do the following with
this path. Each is compared with today.

- **Send any payment copies it likes.** Same as today. The receiver runs the
  admission checks either way.
- **Send copies under another validator's name.** No. Step 11.
- **Send timeout votes or batch pulls without a signature.** No. Step 11.
- **Send copies to a validator that has not opted in.** No. Step 7.
- **Send copies fast, to load a peer.** It can today: a signed copy has no
  counter, so one signature can be sent again without end. The limits are
  the receiver's and are unchanged.
- **Make an honest validator sign.** A peer can close session copies and so
  be put in the Signed state. The honest sender then signs one copy at a
  time for that peer. Today it signs for every peer, every time.
- **Hold a sender's thread.** A peer can accept a copy and never answer. The
  socket steps of each try have a budget of 5 s, and the sender makes no
  further try, pause or signature once the copy's deadline has been seen to
  pass. Only copies to that peer wait. Time a copy spends in that peer's
  queue is not part of its deadline: the deadline starts when the sending
  thread takes the copy (section 5), so a copy does not expire in the
  queue.
- **Hold one more open connection.** Yes, one.

An attacker on the network who is not a validator can delay or cut
connections, as today. For a copy carried in a sealed session frame, and
unless ML-KEM-1024, AES-256-GCM or the hello's signature scheme is broken,
it cannot read the copy, cannot change it or replay it without the receiver
refusing the frame, and cannot open a session of its own. This holds only for copies in sealed frames. A copy sent by the
signed fallback travels as a signed copy does today: over plain TCP, where
it can be read, and with today's replay behaviour, where a captured signed
copy can be sent again and is admitted at most once. By cutting connections
the attacker could put a peer in the Signed state, which costs the sender
signatures, one at a time, and moves that peer's copies to that exposure.

What is given up is the signed proof, to others, that a validator sent a
copy. Nothing reads it.

## 8. What could not be established

1. **Measured on one machine only.** A local run on 25 validators gave 2.48 s
   for a payment against 3.03 s, and 9.5 s for five at once against 23.3 s.
   Nothing was run with distance between validators.
2. **No old program was run.** A validator with every setting unset stands
   in for it. Its listener takes the same branch the old program takes, but
   no old binary ran beside a new one.
3. **Removal and key change by a real governance block.** The tests write
   the change into the journal. The lookup they exercise is the one a
   committed block feeds, but no test here commits such a block and then
   sends a copy.
4. **Validators that sign through a signer socket** were not tested on this
   path.
5. **The receiver's total cost per session copy**, under load or not. Only
   the removal of one signature verification per copy is established.
6. **Timeout votes and batch pulls** still sign with the link key.
7. **A wrong judgement of a peer** lasts ten minutes and costs signatures,
   one at a time, for that peer.
8. **A validator that receives a copy sometimes sends it on to every
    peer.** Seen in some test runs. From reading the loop: a received
    payment is marked before it is admitted, and the mark is dropped if the
    loop makes a pass between the two. This was so before this change and is
    not changed here.
9. **That copies never delay an approval round.** Section 6 says what is
    shared. No test here loads a receiver with copies and times its votes.

## 9. Rollout and rollback

**Rollout**, in this order:

1. Install the program on every validator. Nothing changes on the wire or
   in what a validator accepts (section 1).
2. Check that every validator runs hello `v2`.
3. Set `POSTFIAT_VALIDATOR_TX_SHARE_ACCEPT=session` on every validator and
   restart each. Each now takes session copies. None sends them.
4. Set `POSTFIAT_VALIDATOR_TX_SHARE=session` on one validator and restart
   it. Its event log must show no `tx_share_session_unsupported`. Then the
   others, one at a time.
**Do not do step 4 before step 3 is complete.** A validator that sends on
sessions to peers that do not accept, or to peers still on the old program,
makes the signing calls for them one at a time. Each call is refused if its
copy's deadline is seen to have passed first; a call that was made can end
after that deadline. With more than a few such peers a later copy can reach
its deadline while it waits at the gate, and is then dropped. Delivery of copies during a premature
rollout is not promised. The payment itself stays in the mempool of the
validator that admitted it; the loop's existing repeats, and a block that
carries it, are what then bring it to the others.

**Rollback**, in the reverse order:

1. Unset `POSTFIAT_VALIDATOR_TX_SHARE` on every validator and restart each.
   All send signed copies again. Validators that still send on sessions keep
   working, because every validator still accepts.
2. Unset `POSTFIAT_VALIDATOR_TX_SHARE_ACCEPT` and restart. Do this only when
   no validator sends on sessions. A validator that still does will see the
   peer close its copies, move it to the Signed state after two exchanges,
   and send it signed copies.
3. The previous program can be installed at any point. To a sender it looks
   the same as a validator with nothing set.

## 10. How to measure it

On the rig, same machines, in the order old, new, old:

1. Every process: `POSTFIAT_VALIDATOR_SEND_TIMERS=1` and
   `POSTFIAT_VALIDATOR_SESSION_HELLO=v2`. Run the payment series.
2. Add `POSTFIAT_VALIDATOR_TX_SHARE=session` to every validator (it implies
   accepting). Restart. Run the series.
3. Remove it. Restart. Run the series.
Read from each validator's loop event log:

- `forward_send_timings`: `path` is `signed`, `session` or
  `signed_fallback`; `total_ms`, `queue_wait_ms`, `gate_wait_ms`, `attempt`.
- `tx_share_session_unsupported` and `tx_share_protocol_error`: on a network
  that was rolled out in order there should be none.
- The count of `forward_received` per payment, for item 8 of section 8.
