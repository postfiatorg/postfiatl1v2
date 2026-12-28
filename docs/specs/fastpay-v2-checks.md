# FastPay: programs that check the numbers

This page belongs to the [FastPay specification](fastpay-v2.md).

**Counting votes, receipts and End words (FPAY-9, FPAY-28).** The program goes through every case for six validators with one faulty. It is an illustration, not a proof for other sizes.

```python
from itertools import combinations

V, q = range(6), 5
for bad in V:
    honest = set(V) - {bad}
    # an honest validator votes once: can two orders both reach q?
    for x in range(6):
        for chosen in combinations(honest, x):
            votes_x = len(chosen) + 1            # the faulty one votes for both
            votes_y = len(honest) - len(chosen) + 1
            assert not (votes_x >= q and votes_y >= q)
    # receipts and End words always share three honest validators
    for receipts in combinations(V, q):
        for ends in combinations(V, q):
            assert len(set(receipts) & set(ends) & honest) >= 3
```

**Sizes, load limit and length of a closing (Appendix A, FPAY-13, FPAY-27).**

```python
from math import ceil

def order(coins, outputs, credited=0, memos=0, memo_bytes=0, chain_id=18):
    chain = 1 + chain_id + 48 + 4
    return (chain + 32 + 8 + 8 + 1 + 1 + 40*coins + 1 + 40*outputs
            + 40*credited + 8 + 1 + 6*memos + memo_bytes)

def certificate(order_bytes, q=5, owner=4627):
    return order_bytes + owner + 8 + 48 + 1 + q * (1 + 4627)

def units(order_bytes, coins, q=5, owner=4627):
    slh = 128 if owner == 29792 else 0
    return 25 + ceil(certificate(order_bytes, q, owner) / 512) + 16*q + coins + slh

payment, exit_, largest = order(1, 2), order(1, 0, credited=1), order(64, 8, memos=4, memo_bytes=512)
assert (payment, certificate(payment), units(payment, 1)) == (251, 28075, 161)
assert (certificate(payment, owner=29792), units(payment, 1, owner=29792)) == (53240, 338)
assert 30 * 338 > 0.88 * 71 * 161                              # units that fill a block
assert 32 + 8 + 32 + 8 + 8 == 88                               # a coin in the ledger
assert (exit_, certificate(exit_), units(exit_, 1)) == (211, 28035, 161)
assert (largest, certificate(largest), units(largest, 64)) == (3547, 31371, 231)
assert certificate(order(64, 8, memos=4, memo_bytes=512, chain_id=64)) == 31417
assert certificate(order(64, 8, memos=4, memo_bytes=512, chain_id=64), owner=29792) == 56582
by_bytes, by_work = 2_000_000 // 56582, 4096 // (5 + 128)
assert (by_bytes, by_work, 10 * min(by_bytes, by_work)) == (35, 30, 300)
assert 2_000_000 // 28075 == 71 and 71 * 6 <= 4096
assert (ceil(300 / 71), 5 * ceil(300 / 71), 5 * ceil(300 / 30)) == (5, 25, 50)   # blocks of a closing
```
