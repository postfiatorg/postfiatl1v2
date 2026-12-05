"""The load: closed loops, as network-benchmark-v1 Section 6 defines them.

A sender sends its next transaction only when the last one is confirmed or
refused. Each sender has its own account and talks straight to one validator's
RPC; sender `i` uses validator `i mod n`.

Every send the load claims is accounted for: it ends in exactly one record,
whoever ends it. A sender that breaks off with an exception cannot shorten the
workload without a trace: its claim gets a record that says so, and the error
reaches the run.
"""

from __future__ import annotations

import threading
import time
from typing import Any, Callable

from .senders import TxType
from .txkit import SendRecord, now_ms

# What a sender that breaks off leaves behind: no transaction is known to have
# been sent for its claim, so its record is one that was not sent.


class LoadError(RuntimeError):
    """A sender could not do its work. Every claim it had is recorded; the
    records that exist were handed to `on_record` before this is raised."""

    def __init__(self, errors: list[dict[str, Any]], claimed: int, recorded: int) -> None:
        first = errors[0]
        super().__init__(f"{first['sender']} failed in step {first['step']}: "
                         f"{first['error']}" + (f" (and {len(errors) - 1} more)" if len(errors) > 1 else ""))
        self.errors = errors
        self.claimed = claimed
        self.recorded = recorded


def run_closed_loop(tx_type: TxType, senders: list[Any], *, step: str,
                    transactions: int | None = None, max_seconds: float | None = None,
                    stop_when: Callable[[], bool] | None = None, blocks: int | None = None,
                    on_record: Callable[[SendRecord], None] | None = None) -> dict[str, Any]:
    """Run until `transactions` are sent, `stop_when()` is true or `max_seconds` pass.

    The step is `complete` when its workload was done as the template asks:
    every one of `transactions` has a record; or the stop condition ended it
    (its block target was reached); or, for a step with only a time limit, the
    time limit ended it. A sender that gives up (it could not sign) before the
    workload is done leaves the step incomplete. `stop_reason` says which of
    these ended the step.
    """

    if transactions is None and stop_when is None and max_seconds is None:
        raise ValueError("a step needs a transaction count, a stop condition or a time limit")
    lock = threading.Lock()
    state = {"claimed": 0}
    records: list[SendRecord] = []
    errors: list[dict[str, Any]] = []
    stop = threading.Event()
    cause = {"reason": None}
    started_ms = now_ms()
    deadline = None if max_seconds is None else time.monotonic() + max_seconds
    per_sender_count = [0] * len(senders)

    def give_up(reason: str) -> None:
        with lock:
            if not stop.is_set():
                cause["reason"] = reason
            stop.set()

    def work(index: int) -> None:
        sender = senders[index]
        while True:
            with lock:
                if stop.is_set() or (transactions is not None and state["claimed"] >= transactions):
                    return
                state["claimed"] += 1
            first_try = now_ms()
            try:
                payload = tx_type.payload(index, sender, per_sender_count[index])
                record = sender.send(tx_type.key, tx_type.family, payload, step=step)
                per_sender_count[index] += 1
            except BaseException as error:  # noqa: BLE001 - the claim keeps its record
                message = f"{type(error).__name__}: {error}"[:300]
                with lock:
                    errors.append({"sender": getattr(getattr(sender, "wallet", None), "address", None)
                                   or getattr(sender, "name", None) or f"sender {index}",
                                   "step": step, "error": message})
                # No transaction was started for this claim, as far as is
                # known: it is one that was not sent, and it is counted.
                record = SendRecord(
                    tx_type=tx_type.key, sender=errors[-1]["sender"],
                    endpoint=getattr(sender, "endpoint", None), first_try_unix_ms=first_try,
                    status="not_sent", code=f"worker_error:{type(error).__name__}", step=step,
                    ended_unix_ms=now_ms(), elapsed_ms=now_ms() - first_try, detail=message)
                give_up("worker_error")
            with lock:
                records.append(record)
            if on_record is not None:
                on_record(record)
            if record.code == "local_sign_failed":
                return   # the sender cannot sign: it starts no further transaction

    threads = [threading.Thread(target=work, args=(index,), daemon=True)
               for index in range(len(senders))]
    for thread in threads:
        thread.start()
    try:
        while any(thread.is_alive() for thread in threads):
            if deadline is not None and time.monotonic() >= deadline:
                give_up("time_limit")
            elif stop_when is not None and stop_when():
                give_up("block_target")
            time.sleep(0.25)
    except BaseException:
        # An interrupt of the run: no sender starts another transaction.
        give_up("interrupted")
        raise
    for thread in threads:
        thread.join()
    reason = cause["reason"] or "senders_stopped"
    if errors:
        raise LoadError(errors, state["claimed"], len(records))
    if transactions is not None:
        complete = state["claimed"] == transactions
    elif stop_when is not None:
        complete = reason == "block_target"
    else:
        complete = reason == "time_limit"
    return {"step": step, "type": tx_type.key, "senders": len(senders),
            "started_unix_ms": started_ms, "ended_unix_ms": now_ms(), "records": records,
            "stopped_early": not complete,
            "workload": {"target": {"transactions": transactions, "blocks": blocks,
                                    "max_seconds": max_seconds},
                         "claimed": state["claimed"], "recorded": len(records),
                         "complete": complete, "stop_reason": reason, "worker_errors": 0}}
