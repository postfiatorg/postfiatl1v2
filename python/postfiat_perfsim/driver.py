"""The load: closed loops, as network-benchmark-v1 Section 6 defines them.

A sender sends its next transaction only when the last one is confirmed or
refused. Each sender has its own account and talks straight to one validator's
RPC; sender `i` uses validator `i mod n`.
"""

from __future__ import annotations

import threading
import time
from typing import Any, Callable

from .senders import TxType
from .txkit import Sender, SendRecord, now_ms


def run_closed_loop(tx_type: TxType, senders: list[Sender], *, step: str,
                    transactions: int | None = None, max_seconds: float | None = None,
                    stop_when: Callable[[], bool] | None = None,
                    on_record: Callable[[SendRecord], None] | None = None) -> dict[str, Any]:
    """Run until `transactions` are sent, `stop_when()` is true or `max_seconds` pass."""

    if transactions is None and stop_when is None and max_seconds is None:
        raise ValueError("a step needs a transaction count, a stop condition or a time limit")
    lock = threading.Lock()
    state = {"claimed": 0}
    records: list[SendRecord] = []
    stop = threading.Event()
    started_ms = now_ms()
    deadline = None if max_seconds is None else time.monotonic() + max_seconds
    per_sender_count = [0] * len(senders)

    def claim() -> bool:
        with lock:
            if stop.is_set():
                return False
            if transactions is not None and state["claimed"] >= transactions:
                return False
            state["claimed"] += 1
            return True

    def work(index: int) -> None:
        sender = senders[index]
        while claim():
            payload = tx_type.payload(index, sender, per_sender_count[index])
            record = sender.send(tx_type.key, tx_type.family, payload, step=step)
            per_sender_count[index] += 1
            with lock:
                records.append(record)
            if on_record is not None:
                on_record(record)
            if record.code == "local_sign_failed":
                return

    threads = [threading.Thread(target=work, args=(index,), daemon=True)
               for index in range(len(senders))]
    for thread in threads:
        thread.start()
    try:
        while any(thread.is_alive() for thread in threads):
            if (deadline is not None and time.monotonic() >= deadline) or (
                    stop_when is not None and stop_when()):
                stop.set()
            time.sleep(0.25)
    except BaseException:
        # An interrupt of the run: no sender starts another transaction.
        stop.set()
        raise
    for thread in threads:
        thread.join()
    return {"step": step, "type": tx_type.key, "senders": len(senders),
            "started_unix_ms": started_ms, "ended_unix_ms": now_ms(), "records": records,
            "stopped_early": stop.is_set()}
