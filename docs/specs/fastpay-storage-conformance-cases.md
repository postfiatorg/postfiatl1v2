# FastPay storage conformance cases

Use these cases alongside the [storage specification and its byte contract](fastpay-storage-performance-v1.md#commitment-format). The cutover and restore cases require a future validator implementation. The Python vector below runs on its own.

## Rechecking a spent input at the switch

Confirm a transfer in block 100, then spend the recipient's output before the switch. Construct the new view once from the certified parent and once from a shadow following certified blocks. Both conversions must retain the same certificate and original guard. The balances and coin versions must remain those of the parent.

During conversion verify the historical certificate against its original domain, committee keys, policy, quorum and verification height. Check the direct proof at its signed validity start and the ordered proof at its expiry. Calling the payment execution path against the converted parent would reject the already-spent input or repeat an economic effect. The source has separate functions for proof verification and execution. [Transfer proof verification](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c/crates/execution/src/owned_transfer_recovery.rs#L426-L475), [unwrap proof verification](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c/crates/execution/src/owned_transfer_recovery.rs#L477-L526), [transfer execution](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c/crates/execution/src/owned_transfer_recovery.rs#L561-L594), [unwrap execution](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c/crates/execution/src/owned_transfer_recovery.rs#L629-L667)

## Restoring a base after its block was discarded

Prune through certified block 120 and advance to 150. Keep `fastpay-base-proof-120.json` and its raw hash in the checkpoint. Include a validator rotation before 120 and a separate rotation activating at 120. Restore from the trusted genesis registry and the certified transition evidence with neither the source database nor the discarded prefix. Check which committee signs 120 and which signs 121. The first of the 30 suffix blocks must name block 120 as its parent. Repeat at P = T = 120 with zero suffix blocks and one keyed descriptor. Both the base and the durable tip must match the proof block. Rebuild 120, replay to 150 and compare the result with the independently certified tip. Prune again and repeat. Removing the base proof must prevent publication even if both chunk lists still match the publisher's signature. [Current checkpoint fields](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c/crates/node/src/node_types.rs#L1518-L1540), [boundary verification](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c/crates/node/src/batch_snapshot.rs#L1609-L1722)

Also restore P = 0 from trusted genesis and a pre-H base with a post-H tip. Exercise an empty keyed boundary with its zero root, explicit empty inline vectors and no chunk files. Reject a missing transition, a rotation signed only by the incoming keys, a substituted proof, a nonempty inline list in either ledger, a wrong chunk schema and a declared length one byte above each file limit. Withhold publication on each failure. Exercise a caller-pinned base independently of the rotation-chain case. On v2 reveal admission fill all 4,096 slots, replay a valid duplicate and then an invalid certificate for that same order. Hiding one row at its lock must produce a storage error before the capacity decision.

## Complete cancellation root

As an encoding check, take a cancelled ordered transfer with the V1 schema, epoch 1, registry root consisting of 48 bytes of 0x22, and lock ID consisting of 48 bytes of 0x11. It advances the single input `coin` from 7 to 8 at height 100. The fence value occupies 364 bytes. Its **individual leaf** is `0388e36afbef8d09f8c7be64b40ff7fae4df7d1c114a1f3d65d078ac05c459cd8d2e1bfe9271c28c8fb9e7733771151c`. A populated state also includes the spent guard and count. The full cancellation fixture has three records and a 577-byte checkpoint stream. The code also checks its full subtree root. Both roots below refer to the precise key and value encodings in the normative spec.

Reproduce the leaf and root with Python’s standard library.

```python
from hashlib import sha3_384

def u64(n):
    return n.to_bytes(8, "big")

def text(s):
    raw = s.encode("utf-8")
    return u64(len(raw)) + raw

def tagged(tag, data):
    return sha3_384(bytes([tag]) + data).digest()

key = b"fastpay_fence/" + bytes.fromhex("11" * 48)
value = (b"postfiat.fastpay.version-fence.state.v1\0"
         + text("postfiat-fastpay-version-fence-v1")
         + bytes([1, 2]) + u64(1) + text("22" * 48) + text("11" * 48)
         + u64(1) + text("coin") + u64(7) + bytes([2]) + u64(100)
         + u64(1) + text("coin") + u64(8))
print(len(value), tagged(0, tagged(3, key) + tagged(2, value)).hex())

def leaf(k, v):
    return tagged(0, tagged(3, k) + tagged(2, v))

def branch(left, right):
    return tagged(1, left + right)

# The three paths start with 0, 1110 and 1111 respectively.
fence = leaf(key, value)
spent = leaf(b"fastpay_spent/" + text("coin") + u64(7), bytes.fromhex("11" * 48))
count = leaf(b"fastpay_count", u64(1))
zero = bytes(48)
root = branch(fence, branch(zero, branch(zero, branch(spent, count))))
assert root.hex() == (
    "c32bc7220317d21cb5974d306e2ca7fc8f5d7fa2f59bb2ea"
    "769492995659471e0ceb201f6419b9e200acd74d058f630a"
)
```
