"""The performance simulator (docs/specs/performance-simulator-v1.md).

No test here needs a chain or a remote machine. The checks are tested through
`metrics.evaluate`, the function a run uses to compute them from what it
collected: each test changes one raw record and asserts which check fails.
Clean-up is tested by running `Run.execute` over real processes and killing the
command. Every command MACHINES mode sends is checked through a recording
runner; MACHINES mode itself was never run against real machines.

The second review of the pull request (rv-521-2) found tests that passed while
the thing they stood for was broken: a step with its records gone, a log with
no block events, one result file given twice as two references, a plan that did
not match what a run sends. Each of those now has a test that changes the one
thing and asserts what must follow.
"""

from __future__ import annotations

import copy
import datetime as dt
import json
import os
import re
import shlex
import shutil
import signal
import subprocess
import sys
import textwrap
import time
import types
from pathlib import Path

import pytest

from postfiat_perfsim import SCHEMA_INVENTORY, SCHEMA_RESULT, SCHEMA_TEMPLATE, metrics, report
from postfiat_perfsim import chain as chain_module
from postfiat_perfsim import runner as runner_module
# Only names the first version had are imported here: a test of something the
# second review added imports what it needs itself, so that the whole file can
# also be run against the old code, where each such test then fails on its own.
from postfiat_perfsim.chain import (Chain, ChainError, NodeSettings, SAMPLER_SH, PORT_RANGE,
                                    reserve_base_port, sha256_file)
from postfiat_perfsim.cli import main as cli_main
from postfiat_perfsim.driver import run_closed_loop
from postfiat_perfsim.hosts import (HostError, InventoryError, LocalHost, host_from_state,
                                    known_hosts_text, parse_facts, parse_inventory,
                                    preflight_problems, ssh_hosts)
from postfiat_perfsim.runner import (DEFAULT_TEMPLATE, TEMPLATE_DIR, IdentityError, Run,
                                     TemplateError, base_label, check_mode, identity_problems,
                                     load_template, m2_withheld_reason, per_sender_budget,
                                     sequence_cross_check, service_limit_seconds, stop_run,
                                     validate_template)
from postfiat_perfsim.senders import (ALL_KEYS, MEASURED_KEYS, STUBS, NavReserveProof,
                                      OrderBookSwap, Transfer, make_type)
from postfiat_perfsim.stats import (linear_slope, long_run_check, mann_kendall_rising_p,
                                    nearest_rank, relative_spread_pct, summarize, theil_sen_slope)
from postfiat_perfsim.txkit import Binaries, Sender, SendError, SendRecord, Wallet, refusal_code
from postfiat_rpc.client import RpcError

ROOT = Path(__file__).resolve().parents[2]


# -- statistics -------------------------------------------------------------

def test_nearest_rank_is_the_method_of_the_benchmark_plan():
    values = [15, 20, 35, 40, 50]
    assert [nearest_rank(values, p) for p in (5, 30, 40, 50, 95, 100)] == [15, 20, 20, 35, 50, 50]
    assert nearest_rank([], 50) is None
    with pytest.raises(ValueError):
        nearest_rank(values, 0)


def test_summarize_gives_no_percentile_of_too_few_values():
    ten = summarize([float(v) for v in range(1, 11)])
    assert ten["median"] == 5.0 and ten["max"] == 10.0 and ten["count"] == 10
    assert ten["p95"] is None and ten["p99"] is None and ten["too_few_for"] == ["p95", "p99"]
    fifty = summarize([float(v) for v in range(1, 51)])
    assert fifty["p95"] == 48.0 and fifty["p99"] is None and fifty["too_few_for"] == ["p99"]
    many = summarize([float(v) for v in range(1, 201)])
    assert many["p95"] == 190.0 and many["p99"] == 198.0 and many["too_few_for"] == []
    assert summarize([])["median"] is None and summarize([])["count"] == 0


def test_summarize_gives_the_two_quartiles():
    """The lower quartile is what tells a whole run that got slower from one
    that happens to be slower at its median (compare's gross rule)."""
    ten = summarize([float(v) for v in range(1, 11)])
    assert (ten["q1"], ten["median"], ten["q3"]) == (3.0, 5.0, 8.0)
    assert summarize([])["q1"] is None


def test_slopes_and_trend_test():
    assert linear_slope([1, 2, 3, 4], [10, 12, 14, 16]) == pytest.approx(2.0)
    assert linear_slope([2, 2, 2], [1, 2, 3]) is None
    assert theil_sen_slope([1, 2, 3, 4, 5], [10, 12, 14, 16, 1000]) == pytest.approx(2.0)
    assert mann_kendall_rising_p(list(range(20))) < 0.001
    assert mann_kendall_rising_p(list(range(20, 0, -1))) > 0.99
    assert mann_kendall_rising_p([1, 2, 3]) is None
    assert relative_spread_pct([100.0, 110.0]) == 10.0 and relative_spread_pct([5.0]) is None


HEIGHTS = list(range(1, 601))


HEIGHTS = list(range(1, 601))


def test_long_run_holds_when_flat_and_ignores_one_slow_block():
    flat = [300.0 + (h % 7) for h in HEIGHTS]
    out = long_run_check(HEIGHTS, flat)
    assert out["verdict"] == "holds" and abs(out["rise_pct"]) < 2 and out["rises_by"] == []
    flat[590] = 30_000.0
    assert long_run_check(HEIGHTS, flat)["verdict"] == "holds"


def test_long_run_rises_on_a_step():
    out = long_run_check(HEIGHTS, [300.0 + h for h in HEIGHTS])
    assert out["verdict"] == "rises" and "step" in out["rises_by"] and out["rise_pct"] > 20


def test_long_run_limit_is_a_rate_so_a_slow_steady_rise_is_caught():
    """19 % over 600 blocks stays under the 20 % step limit. As a rate it is
    about 32 % per 1,000 blocks, and the trend test says `rises`."""

    values = [800.0 * (1 + 0.19 * h / 600) + (h % 5) for h in HEIGHTS]
    out = long_run_check(HEIGHTS, values)
    assert out["rise_pct"] < 20
    assert out["verdict"] == "rises" and out["rises_by"] == ["trend"]
    assert 25 < out["trend_pct_per_1000_blocks"] < 40 and out["trend_p"] < 0.01
    # The same rate over a run three times as long trips both tests.
    long_heights = list(range(1, 1801))
    longer = long_run_check(long_heights, [800.0 * (1 + 0.19 * h / 600) for h in long_heights])
    assert set(longer["rises_by"]) == {"step", "trend"}
    # A small rise, even a certain one, is under the rate limit.
    slight = long_run_check(HEIGHTS, [800.0 * (1 + 0.03 * h / 600) for h in HEIGHTS])
    assert slight["verdict"] == "holds" and slight["trend_p"] < 0.01


def test_long_run_needs_enough_blocks():
    out = long_run_check(HEIGHTS[:50], [300.0 + 10 * h for h in HEIGHTS[:50]], min_blocks=200)
    assert out["verdict"] == "too_few_blocks" and out["rise_pct"] is not None

# -- a small run, as raw records, for metrics.evaluate ------------------------

def block_event(height, unix_ms, round_ms=300, transactions=1, view=0, apply_ms=20.0):
    return {"schema": "postfiat-validator-loop-event-v1", "event": "block", "height": height,
            "unix_ms": unix_ms, "view": view, "transactions": transactions, "round_ms": round_ms,
            "round_timings_ms": {"local_apply_ms": apply_ms, "proposal_ms": 30.0}}


VOTE_FORMAT = "postfiat-consensus-vote-v2"       # the schema a vote carries in a block's quorum certificates


def stored(height, receipts, votes=(3, 3, 3), pad=0, algorithm="ML-DSA-65"):
    record = {
        "header": {"height": height, "receipt_count": len(receipts), "proposer": "validator-0",
                   "view": 0,
                   "certificate": {"votes": [{"v": "x" * 10, "algorithm_id": algorithm}] * votes[0]},
                   "consensus_v2_commit": {
                       "schema": "postfiat-consensus-commit-v2",
                       "prepare_qc": {"votes": [
                           {"v": "x" * 10, "algorithm_id": algorithm, "schema": VOTE_FORMAT}] * votes[1]},
                       "precommit_qc": {"votes": [
                           {"v": "x" * 10, "algorithm_id": algorithm, "schema": VOTE_FORMAT}] * votes[2]}},
                   "pad": "p" * pad},
        "receipt_ids": list(receipts)}
    return metrics.block_facts(record)


def sample(unix_ms, node_rss=100_000, rpc_rss=20_000, ticks=0, data_kb=1_000, node_up=True,
           rpc_up=True, node_hwm=None, rpc_hwm=None):
    def service(up, rss, hwm):
        return ({"up": True, "rss_kb": rss, "hwm_kb": hwm or rss, "threads": 12,
                 "cpu_ticks": ticks, "fds": 9} if up else {"up": False})
    return {"unix_ms": unix_ms, "clk_tck": 100, "data_kb": data_kb,
            "node": service(node_up, node_rss, node_hwm), "rpc": service(rpc_up, rpc_rss, rpc_hwm)}


SENDER = "pf" + "1" * 40


def workload(target, claimed, recorded, *, complete=True, stop_reason="transactions_sent"):
    """What the driver wrote down while a step ran: what was asked, what was
    claimed by a sender, what was recorded, and how the step ended."""
    return {"target": target, "claimed": claimed, "recorded": recorded, "complete": complete,
            "stop_reason": stop_reason, "worker_errors": 0}


def cross_check(step, confirmed, before, after):
    """The sequence cross-check of a step as a run writes it. `confirmed` is
    the count for one sender. The old code, which knew only the step's total,
    gets its own form of the same check: so that a test of something else runs
    against it and fails on that, not on the fixture."""
    try:
        return sequence_cross_check(step, [{"sender": SENDER, "confirmed": confirmed}], before, after)
    except TypeError:                                   # the first version: one total for the step
        return sequence_cross_check(step, confirmed, before, after)


def small_run(blocks=6, senders=1, long_run=False):
    """A run of one step: one transaction per block, one block per second from
    t = 10 s, two validators taking turns. Every check passes on it."""

    names = ["validator-0", "validator-1"]
    events = {name: [{"event": "started"}] for name in names}
    facts, records = [], []
    for index in range(blocks):
        height, moment = index + 1, 10_000 + index * 1_000
        events[names[height % 2]].append(block_event(height, moment))
        tx_id = f"tx{height:04d}"
        facts.append(stored(height, [tx_id]))
        records.append({"step": "s", "status": "confirmed", "tx_id": tx_id, "height": height,
                        "sender": SENDER, "first_try_unix_ms": moment - 900,
                        "submit_unix_ms": moment - 850,
                        "confirmed_unix_ms": moment + 100, "ended_unix_ms": moment + 100,
                        "elapsed_ms": 1_000, "refusals": []})
    end_ms = 10_000 + blocks * 1_000
    # Generate continuous samples (every 5 s, ending at end_ms) so longer synthetic
    # runs do not have a multi-minute sampling hole.
    sample_times = sorted({*range(9_000, end_ms, 5_000), end_ms})
    span = max(1, end_ms - 9_000)
    return dict(
        validator_names=names,
        steps_raw=[{"step": "s", "type": "transfer", "load": "L0", "senders": senders,
                    "benchmark_id": "T1", "note": "n", "long_run": long_run,
                    "started_unix_ms": 9_000, "ended_unix_ms": end_ms, "stopped_early": False,
                    "workload": workload({"transactions": blocks}, blocks, blocks)}],
        tx_records=records, loop_events=events, block_facts_list=facts,
        samples={name: [sample(t,
                               ticks=int(round(100 * blocks * (t - 9_000) / span)),
                               data_kb=1_000 + int(round(400 * blocks * (t - 9_000) / span)))
                        for t in sample_times]
                 for name in names},
        end_state={"height": blocks, "heights": [blocks, blocks], "heights_equal": True,
                   "state_roots_equal": True, "distinct_state_roots": 1, "state_root": "r"},
        alive={name: {"node": True, "rpc": True} for name in names},
        sequence_check=[cross_check("s", blocks, [0], [blocks])],
        type_checks=[], rules={}, expected_loop_starts=1)


def failed_checks(inputs):
    return [check["id"] for check in metrics.evaluate(**inputs)["checks"] if not check["pass"]]


def detail(inputs, check_id):
    return next(c for c in metrics.evaluate(**inputs)["checks"] if c["id"] == check_id)["detail"]


def test_the_small_run_passes_every_check_and_its_numbers_are_right():
    out = metrics.evaluate(**small_run())
    assert [c["id"] for c in out["checks"]] == ["C1", "C2", "C3", "C4", "C5", "C8", "C9", "I1"]
    assert all(c["pass"] for c in out["checks"])
    step = out["steps"][0]
    assert step["transactions"]["confirmed"] == 6 and step["transactions"]["unconfirmed"] == 0
    assert step["time_to_confirm_s"]["median"] == 1.0
    assert step["time_to_confirm_s"]["q1"] == 1.0 and step["time_to_confirm_s"]["q3"] == 1.0
    assert step["time_until_final_s"]["median"] == 0.9 and step["answer_return_s"]["median"] == 0.1
    assert step["client_before_submit_s"]["median"] == 0.05
    assert step["blocks"]["count"] == 6 and step["blocks"]["gap_s"]["median"] == 1.0
    assert step["throughput_tps"] == pytest.approx(6 / 7.0, abs=1e-3)
    assert step["bound_by"] == "height" and step["workload"]["complete"] is True
    validator = out["validators"][0]
    assert validator["cpu_s_per_block"]["node"] == pytest.approx(1.0)
    assert validator["data_dir_kb"]["growth_per_block"] == 400.0
    assert validator["cpu_window"]["node"]["blocks"] == 6     # the blocks of the samples' own window
    assert out["memory_per_validator_mb"]["median"] == pytest.approx(120_000 / 1024, abs=0.1)
    assert validator["memory_peak_kb"]["both_at_one_sample"] == 120_000


# C1 ----------------------------------------------------------------------------

def test_c1_fails_on_a_gap_of_a_view_timeout_plus_a_round_timeout():
    inputs = small_run()
    for name in inputs["loop_events"]:
        for event in inputs["loop_events"][name]:
            if event.get("event") == "block" and event["height"] >= 4:
                event["unix_ms"] += 45_000
    inputs["steps_raw"][0]["ended_unix_ms"] += 45_000
    for name in inputs["validator_names"]:                 # the samplers ran on
        for t in range(21_000, 62_000, 5_000):
            inputs["samples"][name].append(sample(t, ticks=600, data_kb=3_400))
    assert failed_checks(inputs) == ["C1"]
    assert detail(inputs, "C1")["violations"][0]["height"] == 4
    # The same gap for a block made at view 1 is inside 30 s + 60 s + 15 s.
    for name in inputs["loop_events"]:
        for event in inputs["loop_events"][name]:
            if event.get("height") == 4:
                event["view"] = 1
    assert failed_checks(inputs) == []


def test_c1_fails_when_the_chain_stops_for_good_inside_a_step():
    inputs = small_run()
    inputs["steps_raw"][0]["ended_unix_ms"] += 60_000    # no block for the last minute
    assert "C1" in failed_checks(inputs)
    assert detail(inputs, "C1")["violations"][0]["no_block_until_the_step_ended"] is True


def test_c1_fails_when_a_step_waits_for_its_first_block():
    """Review rv-521-2, finding 6: a 62-second wait from the start of a step to
    its first block gave no violation, because the gap that led to that block
    began before the step (its block 1 came at t = 1 s, the step began at 2 s
    and its first block at 64 s)."""

    inputs = small_run(blocks=2)
    for name in inputs["loop_events"]:
        for event in inputs["loop_events"][name]:
            if event.get("event") == "block":
                event["unix_ms"] = 1_000 if event["height"] == 1 else 64_000
    # Block 1 is a set-up block before the step; the step's one transaction is in block 2.
    inputs["tx_records"][0]["step"] = "setup"
    inputs["steps_raw"][0].update(started_unix_ms=2_000, ended_unix_ms=65_000)
    inputs["steps_raw"][0]["workload"] = workload({"transactions": 1}, 1, 1)
    for name in inputs["validator_names"]:
        inputs["samples"][name] = [sample(t, ticks=int(200 * (t - 1_000) / 64_000))
                                   for t in range(1_000, 66_000, 5_000)]
    assert failed_checks(inputs) == ["C1"]
    assert detail(inputs, "C1")["violations"] == [
        {"step": "s", "gap_ms": 62_000, "view": 0, "allowed_ms": 45_000,
         "no_block_at_the_start_of_the_step": True}]


def test_c1_expects_no_block_in_a_step_where_nothing_was_submitted():
    """A sender that cannot sign submits nothing, so no block is due: that step
    fails C5 and C8, and C1 says nothing about it."""

    inputs = abandon(small_run(blocks=20), range(20), code="local_sign_failed")
    for record in inputs["tx_records"]:
        record["status"] = "not_sent"
    inputs["steps_raw"][0]["ended_unix_ms"] += 120_000
    assert "C1" not in failed_checks(inputs)
    assert {"C5", "C8"} <= set(failed_checks(inputs))


# C2 ----------------------------------------------------------------------------

def test_c2_fails_when_a_confirmed_transaction_is_in_another_block_than_the_driver_was_told():
    inputs = small_run()
    inputs["tx_records"][2]["height"] = 5
    assert failed_checks(inputs) == ["C2"]
    assert detail(inputs, "C2")["confirmed_at_another_height"] == ["tx0003"]


def test_c2_fails_when_a_confirmed_transaction_is_not_on_the_chain_or_is_there_twice():
    missing = small_run()
    missing["block_facts_list"][1] = stored(2, ["something-else"])
    assert failed_checks(missing) == ["C2"]
    assert detail(missing, "C2")["confirmed_but_not_on_chain"] == ["tx0002"]
    twice = small_run()
    twice["block_facts_list"][4] = stored(5, ["tx0005", "tx0001"])
    assert failed_checks(twice) == ["C2"]
    assert detail(twice, "C2")["confirmed_twice"] == ["tx0001"]
    no_id = small_run()
    no_id["tx_records"][0]["tx_id"] = None
    assert failed_checks(no_id) == ["C2"]


def test_c2_fails_when_the_chain_holds_more_of_a_sender_than_the_driver_saw():
    inputs = small_run()
    inputs["sequence_check"] = [sequence_cross_check("s", 6, [0], [7])]
    assert failed_checks(inputs) == ["C2"]
    assert detail(inputs, "C2")["on_chain_but_unseen_by_the_driver"] == 1


def test_c2_fails_when_a_senders_sequence_could_not_be_read():
    """An unread sender is not skipped: the cross-check did not happen for it."""

    check = sequence_cross_check("s", [{"sender": "a", "confirmed": 6}, {"sender": "b", "confirmed": 3}],
                                 [0, None], [6, 3])
    assert check["unread"] == 1
    inputs = small_run()
    inputs["sequence_check"] = [check]
    assert failed_checks(inputs) == ["C2"]


def test_c2_fails_when_one_sender_is_a_transaction_short_however_the_sum_turns_out():
    """Review rv-521-2, finding 6: the sequence advances were summed over the
    senders, so a sender that was a transaction short passed behind another that
    was one ahead. Each sender is checked on its own."""

    balanced = sequence_cross_check("s", [{"sender": "a", "confirmed": 5}, {"sender": "b", "confirmed": 5}],
                                    [0, 0], [4, 6])          # the sum is right; a is one short
    assert balanced["sequence_advance_on_chain"] == 10 == balanced["confirmed_by_driver"]
    assert [row["sender"] for row in balanced["senders_out_of_step"]] == ["a", "b"]
    inputs = small_run()
    inputs["sequence_check"] = [balanced]
    assert failed_checks(inputs) == ["C2"]
    assert [row["sender"] for row in detail(inputs, "C2")["senders_out_of_step"]] == ["a", "b"]
    short = sequence_cross_check("s", [{"sender": "a", "confirmed": 6}], [0], [5])
    assert short["missing_on_chain"] == 1
    inputs = small_run()
    inputs["sequence_check"] = [short]
    assert failed_checks(inputs) == ["C2"]


def test_c2_fails_when_the_driver_counts_one_transaction_twice():
    """Review rv-521-2, finding 6: seven confirmed driver records over six
    distinct receipts, one record repeated, passed every check."""

    inputs = small_run()
    inputs["tx_records"].append({**inputs["tx_records"][0], "elapsed_ms": 1_100})
    inputs["sequence_check"] = [cross_check("s", 7, [0], [6])]
    inputs["steps_raw"][0]["workload"] = workload({"transactions": 7}, 7, 7)
    assert failed_checks(inputs) == ["C2"]
    assert detail(inputs, "C2")["confirmed_twice_by_the_driver"] == ["tx0001"]


# C3, C4 --------------------------------------------------------------------------

def test_c3_fails_on_two_state_roots_or_two_heights():
    roots = small_run()
    roots["end_state"].update(state_roots_equal=False, distinct_state_roots=2)
    assert failed_checks(roots) == ["C3"]
    heights = small_run()
    heights["end_state"].update(heights_equal=False, heights=[6, 5])
    assert failed_checks(heights) == ["C3"]


def test_c3_does_not_call_one_state_of_equal_heights_with_no_state_root():
    """Review rv-521-2, finding 6: every validator at one height and no root at
    all was `state_roots_equal`. Fed through the function the run uses."""

    from postfiat_perfsim.runner import end_state_of

    good = end_state_of([{"block_height": 7, "state_root": "r"}, {"block_height": 7, "state_root": "r"}])
    assert good["state_roots_equal"] is True and good["state_root"] == "r"
    for states in ([{"block_height": 7, "state_root": None}, {"block_height": 7}],
                   [{"block_height": 7}, {"block_height": 7, "state_root": "r"}],
                   [{"block_height": 7, "state_root": "r"}, {"block_height": 7, "state_root": "r"},
                    {"block_height": 7}],
                   [{"block_height": 7, "state_root": ""}, {"block_height": 7, "state_root": ""}],
                   []):
        state = end_state_of(states)
        assert state["state_roots_equal"] is False and state["state_root"] is None, states
    inputs = small_run()
    inputs["end_state"] = end_state_of([{"block_height": 6, "state_root": None}, {"block_height": 6}])
    assert failed_checks(inputs) == ["C3"]


def test_c4_fails_when_either_service_was_found_down_or_started_again():
    rpc_down = small_run()
    rpc_down["samples"]["validator-1"].insert(1, sample(12_000, rpc_up=False))
    assert failed_checks(rpc_down) == ["C4"]
    assert "the RPC service" in detail(rpc_down, "C4")["stopped_or_restarted"][0]["why"][0]
    node_down = small_run()
    node_down["samples"]["validator-0"].insert(1, sample(12_000, node_up=False))
    assert failed_checks(node_down) == ["C4"]
    not_alive = small_run()
    not_alive["alive"]["validator-0"]["rpc"] = False
    assert failed_checks(not_alive) == ["C4"]
    restarted = small_run()
    restarted["loop_events"]["validator-1"].insert(3, {"event": "started"})
    assert failed_checks(restarted) == ["C4"]
    # A run that moved to the transactional store starts each loop twice by design.
    assert failed_checks({**restarted, "expected_loop_starts": 2}) == []


# C5, C8: transactions that did not confirm --------------------------------------

def abandon(inputs, indexes, code="rpc_fee_quote_failed", elapsed=180_000):
    """Mark records as abandoned. They stay records: a sender gave each one up
    after sending it, so the claim keeps its record and the count is whole."""
    for index in indexes:
        record = inputs["tx_records"][index]
        record.update(status="abandoned", code=code, tx_id=None, height=None,
                      confirmed_unix_ms=None, elapsed_ms=elapsed,
                      ended_unix_ms=record["first_try_unix_ms"] + elapsed,
                      refusals=[{"code": code}])
    confirmed = sum(1 for r in inputs["tx_records"] if r["status"] == "confirmed")
    # What landed on the chain is what was confirmed: an abandoned one never did.
    inputs["sequence_check"] = [cross_check("s", confirmed, [0], [confirmed])]
    kept = {r["tx_id"] for r in inputs["tx_records"] if r["status"] == "confirmed"}
    inputs["block_facts_list"] = [
        stored(f["height"], [t for t in f["receipt_ids"] if t in kept] or [f"setup{f['height']}"])
        for f in inputs["block_facts_list"]]
    return inputs


def test_c8_fails_when_transactions_are_abandoned_and_they_enter_the_percentiles():
    """Review finding B3: 19 of 20 abandoned on a refusal by the RPC passed every
    check, with a time to confirm of count 1."""

    inputs = abandon(small_run(blocks=20), range(1, 20))
    assert failed_checks(inputs) == ["C8"]
    step = metrics.evaluate(**inputs)["steps"][0]
    assert step["transactions"]["abandoned"] == 19 and step["transactions"]["unconfirmed_pct"] == 95.0
    assert step["transactions"]["unconfirmed_by_code"] == {"rpc_fee_quote_failed": 19}
    assert step["time_to_confirm_s"]["count"] == 20           # every transaction sent
    assert step["time_to_confirm_s"]["median"] == 180.0       # the give-up time, not 1 s
    assert step["time_to_confirm_includes_unconfirmed"] == 19
    assert step["time_to_confirm_confirmed_only_s"]["count"] == 1
    over = detail(inputs, "C8")["steps_over_the_limit"][0]
    assert (over["unconfirmed"], over["attempted"], over["limit_pct"]) == (19, 20, 0.0)


def test_c8_allows_none_under_one_sender_and_one_percent_under_many():
    one_sender = abandon(small_run(blocks=200), [7])
    assert failed_checks(one_sender) == ["C8"]
    many = abandon(small_run(blocks=200, senders=20), [7, 9])       # 1 %
    assert failed_checks(many) == []
    too_many = abandon(small_run(blocks=200, senders=20), [7, 9, 11])   # 1.5 %
    assert failed_checks(too_many) == ["C8"]
    stricter = abandon(small_run(blocks=200, senders=20), [7])
    stricter["rules"] = {"max_unconfirmed_pct": 0.0}
    assert failed_checks(stricter) == ["C8"]


def test_c8_counts_refused_and_unsent_transactions_too():
    for status in ("refused", "not_sent"):
        inputs = abandon(small_run(), [2])
        inputs["tx_records"][2]["status"] = status
        assert failed_checks(inputs) == ["C8"], status
        assert metrics.evaluate(**inputs)["steps"][0]["transactions"][status] == 1


def test_c5_fails_when_a_step_confirmed_nothing():
    inputs = abandon(small_run(), range(6))
    assert set(failed_checks(inputs)) == {"C5", "C8"}


def test_c5_fails_when_the_records_of_a_step_go_missing_after_it_ran():
    """Review rv-521-2, blocker 2: 15 of the 16 records of a step taken away,
    with everything else made to agree, and every run check passed. A step is
    complete only while every send its driver claimed still has its record."""

    inputs = small_run(blocks=16)
    inputs["tx_records"] = inputs["tx_records"][:1]
    # The chain and the sequence are made to agree with one transaction, as they
    # would be if 15 sends had never been recorded.
    inputs["block_facts_list"] = [inputs["block_facts_list"][0]] + [
        stored(height, [f"setup{height}"]) for height in range(2, 7)]
    inputs["sequence_check"] = [cross_check("s", 1, [0], [1])]
    inputs["end_state"].update(height=6, heights=[6, 6])
    assert failed_checks(inputs) == ["C5"]
    step = metrics.evaluate(**inputs)["steps"][0]
    assert step["transactions"]["attempted"] == 1 and step["workload"]["complete"] is False
    assert (step["workload"]["claimed"], step["workload"]["recorded"]) == (16, 1)
    assert "15 of its 16 claimed sends left no record" in step["workload"]["why"]
    assert detail(inputs, "C5")["steps"][0]["complete"] is False


def test_c5_fails_when_a_fixed_count_was_not_all_claimed():
    inputs = small_run(blocks=16)
    inputs["steps_raw"][0]["workload"] = workload({"transactions": 16}, 12, 12)
    assert failed_checks(inputs) == ["C5"]
    assert "16 transactions were asked for, 12 were claimed" in \
        metrics.evaluate(**inputs)["steps"][0]["workload"]["why"]


def test_c5_fails_when_a_block_or_time_step_ended_before_its_target():
    """Review rv-521-2, blocker 2: a step limited by time needs its own rule for
    having been done. It is done when its block target or its time limit ended
    it, and not when its senders simply stopped."""

    for target, reason in (({"blocks": 24, "max_seconds": 300}, "time_limit"),
                           ({"max_seconds": 60}, "senders_stopped"),
                           ({"transactions": 16, "max_seconds": 300}, "senders_stopped"),
                           ({"blocks": 24}, "senders_stopped")):
        inputs = small_run()
        inputs["steps_raw"][0]["workload"] = workload(target, 6, 6, complete=False, stop_reason=reason)
        assert failed_checks(inputs) == ["C5"], (target, reason)
    for target, reason in (({"blocks": 24, "max_seconds": 300}, "block_target"),
                           ({"max_seconds": 60}, "time_limit")):
        inputs = small_run()
        inputs["steps_raw"][0]["workload"] = workload(target, 6, 6, complete=True, stop_reason=reason)
        assert failed_checks(inputs) == [], (target, reason)


def test_c5_does_not_pass_a_step_whose_workload_is_not_on_record():
    """A result of the first version says nowhere how much work a step was
    asked for. That is not known to be complete, and is not passed."""

    inputs = small_run()
    del inputs["steps_raw"][0]["workload"]
    assert failed_checks(inputs) == ["C5"]




# C6: the long run ---------------------------------------------------------------

def long_inputs(round_ms=lambda h: 800, apply_ms=lambda h: 80.0, gap_ms=lambda h: 1_000,
                blocks=600):
    inputs = small_run(blocks=blocks, long_run=True)
    moment = 10_000
    for height in range(1, blocks + 1):
        moment += gap_ms(height)
        for name in inputs["loop_events"]:
            for event in inputs["loop_events"][name]:
                if event.get("event") == "block" and event["height"] == height:
                    event.update(unix_ms=moment, round_ms=round_ms(height))
                    event["round_timings_ms"]["local_apply_ms"] = apply_ms(height)
        record = inputs["tx_records"][height - 1]
        record.update(first_try_unix_ms=moment - 900, submit_unix_ms=moment - 850,
                      confirmed_unix_ms=moment + 100, ended_unix_ms=moment + 100)
    inputs["steps_raw"][0]["ended_unix_ms"] = moment + 1_000
    for name in inputs["samples"]:
        inputs["samples"][name] = [sample(10_000 + i * 10_000, data_kb=1_000 + i * 4_000)
                                   for i in range((moment - 10_000) // 10_000 + 2)]
    return inputs


def test_c6_passes_on_a_flat_long_run_and_says_what_it_does_not_cover():
    inputs = long_inputs()
    assert failed_checks(inputs) == []
    long_run = metrics.evaluate(**inputs)["long_run"]
    assert long_run["verdict"] == "holds" and long_run["rising"] == []
    assert "fast-payment state" in long_run["scope_note"]
    assert "fast-payment state" in detail(inputs, "C6")["scope_note"]
    growth = long_run["data_folder_growth"]
    assert growth["first_quarter_kb_per_block"] == pytest.approx(400.0, rel=0.1)
    assert growth["last_quarter_kb_per_block"] == pytest.approx(400.0, rel=0.1)


def test_c6_fails_when_only_the_apply_time_rises():
    """Review finding B4: apply time triples (80 to 240 ms) inside an 836 ms
    round. The round moves by under 20 %; the apply series must decide."""

    def apply_ms(height):
        return 80.0 if height < 300 else 240.0

    inputs = long_inputs(round_ms=lambda h: 756 + apply_ms(h), apply_ms=apply_ms)
    long_run = metrics.evaluate(**inputs)["long_run"]
    assert long_run["make_block"]["rise_pct"] < 20
    assert long_run["apply"]["verdict"] == "rises"
    assert long_run["verdict"] == "rises" and "apply" in long_run["rising"]
    assert failed_checks(inputs) == ["C6"]


def test_c6_fails_when_only_the_gap_between_blocks_rises():
    """Time lost to failed rounds is in no block's own round time; it is in the gap."""

    inputs = long_inputs(gap_ms=lambda h: 1_000 if h < 300 else 1_600)
    long_run = metrics.evaluate(**inputs)["long_run"]
    assert long_run["make_block"]["verdict"] == "holds" and long_run["rising"] == ["gap"]
    assert failed_checks(inputs) == ["C6"]


def test_c6_fails_on_a_slow_steady_rise_and_on_more_failed_proposals():
    steady = long_inputs(round_ms=lambda h: 800 * (1 + 0.19 * h / 600))
    assert failed_checks(steady) == ["C6"]
    assert metrics.evaluate(**steady)["long_run"]["make_block"]["rises_by"] == ["trend"]
    failing = long_inputs()
    end = failing["steps_raw"][0]["ended_unix_ms"]
    failing["loop_events"]["validator-0"] += [
        {"event": "proposal_failed", "unix_ms": end - 5_000 - i, "height": 590, "round_ms": 15_000}
        for i in range(4)]
    out = metrics.evaluate(**failing)
    assert out["long_run"]["failed_proposals"] == {"first_half": 0, "second_half": 4,
                                                   "max_more_in_second_half": 2}
    assert out["long_run"]["rising"] == ["failed_proposals"]
    assert [c["id"] for c in out["checks"] if not c["pass"]] == ["C6"]
    assert out["steps"][0]["blocks"]["failed_proposals"] == 4 and out["failed_proposals"] == 4


def test_c6_fails_on_too_few_blocks():
    inputs = long_inputs(blocks=60)
    assert failed_checks(inputs) == ["C6"]
    assert detail(inputs, "C6")["verdict"] == "too_few_blocks"



# C7, C9 --------------------------------------------------------------------------

def test_round_phases_give_the_median_of_each_phase_window_by_window(tmp_path):
    """Spec open item O18: check C6 tests the time to make a block as one number, so a rise in one
    phase of the round is invisible to it. In two 1,800-block diagnostics of 5 December the outbox
    resume went from about 55 ms to about 150 ms at block 1,200 while the other phases stayed. This
    is the reading that found it."""
    from postfiat_perfsim import phases      # imported here, so that the other tests run on a checkout without it

    run = tmp_path / "run"
    for name, extra in (("validator-0", 0.0), ("validator-1", 100.0)):
        folder = run / "validators" / name
        folder.mkdir(parents=True)
        lines = [{"event": "started", "node_id": name, "unix_ms": 0},      # no round: not counted
                 "{not json"]                                                # a damaged line: not counted
        for height in range(1, 41):
            lines.append({"event": "block", "node_id": name, "height": height, "round_ms": 700.0 + extra,
                          "round_timings_ms": {"proposal_ms": 70.0, "certified_sends_ms": None,
                                               "outbox_resume_ms": 50.0 if height <= 20 else 150.0}})
        (folder / "loop-events.jsonl").write_text("".join(
            line + "\n" if isinstance(line, str) else json.dumps(line) + "\n" for line in lines))
    table = phases.phase_windows(run, blocks=20)
    assert (table["rounds"], table["phases"]) == (80, ["outbox_resume_ms", "proposal_ms"])
    assert [(w["from_height"], w["to_height"], w["rounds"]) for w in table["windows"]] == [
        (1, 10, 20), (11, 20, 20), (21, 30, 20), (31, 40, 20)]
    assert [w["median_ms"]["outbox_resume_ms"] for w in table["windows"]] == [50.0, 50.0, 150.0, 150.0]
    assert all(set(w["median_ms"]) == {"round_ms", "outbox_resume_ms", "proposal_ms"} for w in table["windows"])
    assert table["windows"][0]["median_ms"]["round_ms"] == 750.0
    # Rounds outside a range of heights are left out first, so that two runs can be put side by side.
    side = phases.phase_windows(run, blocks=20, first_height=11, last_height=30)
    assert (side["rounds"], [w["from_height"] for w in side["windows"]]) == (40, [11, 21])
    assert phases.phase_windows(run, blocks=200)["windows"] == []            # no window is complete
    text = phases.render_phase_windows(table)
    assert "outbox_resume" in text and "150.0" in text

    # The command reads a run folder and writes the tables of several runs into one file.
    tool = Path(__file__).resolve().parents[2] / "benchmarks/performance-simulator/tools/round-phases"
    out = tmp_path / "phases.json"
    env = {**os.environ, "PYTHONDONTWRITEBYTECODE": "1"}
    done = subprocess.run([sys.executable, str(tool), str(run), str(run), "--blocks", "20", "--from-height", "11",
                           "--to-height", "30", "--json", str(out)], capture_output=True, text=True, env=env)
    assert done.returncode == 0, done.stderr
    assert done.stdout.count("outbox_resume") == 2
    document = json.loads(out.read_text())
    assert document["schema"] == "postfiat-performance-simulator-round-phases-tables-v1"
    assert document["made_by"].endswith("--blocks 20 --from-height 11 --to-height 30")
    assert [r["rounds"] for r in document["runs"]] == [40, 40] and document["runs"][0]["run_id"] == "run"
    assert subprocess.run([sys.executable, str(tool), str(run), "--blocks", "0"], capture_output=True).returncode == 2


def test_c7_carries_a_types_own_check():
    inputs = small_run()
    inputs["type_checks"] = [{"check": "s: the resting offer was filled", "pass": False,
                              "resting_offer_filled": 7000, "expected_filled": 6000}]
    assert failed_checks(inputs) == ["C7"]


def test_c9_fails_when_records_are_missing():
    """Review finding S3: with no event log, block times are simply empty and
    the other checks pass."""

    no_events = small_run()
    no_events["loop_events"]["validator-1"] = []
    assert "C9" in failed_checks(no_events)
    no_samples = small_run()
    no_samples["samples"]["validator-0"] = []
    assert failed_checks(no_samples) == ["C9"]
    assert detail(no_samples, "C9")["incomplete"] == [
        {"validator": "validator-0", "missing": ["the resource samples"]}]
    short = small_run()
    short["block_facts_list"] = short["block_facts_list"][:-1]
    assert "C9" in failed_checks(short)
    no_end = small_run()
    no_end["end_state"] = {}
    assert {"C3", "C9"} <= set(failed_checks(no_end))


def test_c9_fails_when_the_block_events_are_gone_but_the_logs_are_not_empty():
    """Review rv-521-2, finding 6: with every block event removed and each log
    keeping only its start event, six transfers passed every check, with zero
    observations behind the time until final. A log that is not empty is not a
    log that covers the run."""

    inputs = small_run()
    for name in inputs["loop_events"]:
        inputs["loop_events"][name] = [{"event": "started"}]
    assert failed_checks(inputs) == ["C9"]
    assert detail(inputs, "C9")["incomplete"] == [
        {"blocks_without_a_block_event": 6, "first_height": 1, "last_height": 6}]
    assert metrics.evaluate(**inputs)["steps"][0]["time_until_final_s"]["count"] == 0


def test_c9_fails_when_an_event_log_is_cut_short_or_lacks_its_start_event():
    cut = small_run()
    cut["loop_events"]["validator-1"] = [e for e in cut["loop_events"]["validator-1"]
                                         if e.get("height") != 5]       # block 5 is validator-1's
    assert failed_checks(cut) == ["C9"]
    assert detail(cut, "C9")["incomplete"] == [
        {"blocks_without_a_block_event": 1, "first_height": 5, "last_height": 5}]
    no_start = small_run()
    no_start["loop_events"]["validator-0"] = [e for e in no_start["loop_events"]["validator-0"]
                                              if e.get("event") != "started"]
    assert failed_checks(no_start) == ["C9"]
    assert detail(no_start, "C9")["incomplete"] == [
        {"validator": "validator-0", "missing": ["the block loop's start event"]}]


def test_c9_fails_when_the_samples_do_not_cover_the_time_the_steps_ran():
    """Review rv-521-2, finding 6: C9 looked for lists that were not empty, not
    for samples over the whole run."""

    def sampled(blocks, times):
        inputs = small_run(blocks=blocks)
        for name in inputs["validator_names"]:
            inputs["samples"][name] = [sample(t, ticks=index, data_kb=1_000 + index)
                                       for index, t in enumerate(times)]
        return inputs

    every_second = list(range(9_000, 31_000, 1_000))
    assert failed_checks(sampled(20, every_second)) == []
    # The sampler of validator-1 began eight seconds late.
    late = sampled(20, every_second)
    late["samples"]["validator-1"] = [s for s in late["samples"]["validator-1"] if s["unix_ms"] >= 17_000]
    assert failed_checks(late) == ["C9"]
    assert detail(late, "C9")["incomplete"] == [
        {"validator": "validator-1", "problem": "the samples begin after the first step started",
         "late_by_ms": 8_000}]
    # It ended eighteen seconds before the last step ended.
    early = sampled(20, every_second)
    early["samples"]["validator-1"] = [s for s in early["samples"]["validator-1"] if s["unix_ms"] <= 12_000]
    assert failed_checks(early) == ["C9"]
    assert detail(early, "C9")["incomplete"][0]["early_by_ms"] == 18_000
    # A hole of forty seconds between two samples.
    holed = sampled(120, every_second + [30_000 + 40_000 + i * 1_000 for i in range(81)])
    assert failed_checks(holed) == ["C9"]
    assert detail(holed, "C9")["incomplete"][0]["largest_gap_ms"] == 40_000


# other numbers --------------------------------------------------------------------

def test_block_size_is_taken_at_the_fewest_votes():
    """Review finding S1: a block's size depends on how many votes each vote set
    kept; only blocks with the fewest votes repeat between runs."""

    inputs = small_run()
    inputs["block_facts_list"][1] = stored(2, ["tx0002"], votes=(4, 4, 4))
    inputs["block_facts_list"][3] = stored(4, ["tx0004"], votes=(3, 4, 3))
    blocks = metrics.evaluate(**inputs)["steps"][0]["blocks"]
    quorum_size = stored(1, ["tx0001"])["record_bytes"]
    assert blocks["one_transaction_fewest_votes_record_bytes"] == quorum_size
    assert blocks["fewest_votes"] == {"certificate": 3, "prepare": 3, "precommit": 3}
    assert blocks["record_bytes"]["max"] > quorum_size
    assert stored(2, ["a"], votes=(4, 4, 4))["votes_total"] == 12


def test_block_sizes_are_listed_by_the_votes_each_block_kept():
    """Review rv-521-2, finding 3: each run chose its own smallest block, and
    two such blocks are not the same block when they kept different votes. A
    result lists its one-transaction blocks by their vote tuple."""

    inputs = small_run()
    inputs["block_facts_list"][1] = stored(2, ["tx0002"], votes=(3, 3, 4), pad=5_000)
    table = metrics.evaluate(**inputs)["steps"][0]["blocks"]["one_transaction_record_bytes_by_votes"]
    assert [(entry["votes"], entry["blocks"]) for entry in table] == [([3, 3, 3], 5), ([3, 3, 4], 1)]
    assert table[0]["median_bytes"] == table[0]["min_bytes"] == table[0]["max_bytes"] == \
        stored(1, ["tx0001"])["record_bytes"]
    assert table[1]["median_bytes"] == stored(2, ["tx0002"], votes=(3, 3, 4), pad=5_000)["record_bytes"]


def test_memory_peak_uses_the_high_water_mark_of_both_services():
    inputs = small_run()
    inputs["samples"]["validator-0"] = [sample(9_000, node_rss=100_000, rpc_rss=20_000),
                                        sample(16_000, node_rss=90_000, rpc_rss=25_000,
                                               node_hwm=180_000, rpc_hwm=70_000)]
    peak = metrics.evaluate(**inputs)["validators"][0]["memory_peak_kb"]
    assert peak["node"] == 180_000 and peak["rpc"] == 70_000 and peak["both"] == 250_000
    assert peak["node_sampled"] == 100_000 and peak["rpc_sampled"] == 25_000
    # `both` adds two peaks taken at different moments; this is both at one sample.
    assert peak["both_at_one_sample"] == 120_000


def test_cpu_and_data_rates_are_divided_by_the_blocks_of_their_own_window():
    """Review rv-521-2, finding 9: a validator's samples spanned 860 blocks while
    the divisor was the 867 blocks of the whole run."""

    inputs = small_run(blocks=10)
    for name in inputs["validator_names"]:
        # sampled from half a second after block 2 until half a second after block 8
        inputs["samples"][name] = [sample(12_500, ticks=1_000, data_kb=10_000),
                                   sample(18_500, ticks=3_000, data_kb=14_000)]
    validator = metrics.evaluate(**inputs)["validators"][0]
    assert validator["cpu_window"]["node"]["blocks"] == 6         # blocks 3 to 8, six of the ten
    assert validator["cpu_s_per_block"]["node"] == pytest.approx(20 / 6, abs=1e-4)   # 2 000 ticks = 20 s
    assert validator["data_dir_kb"]["window"]["blocks"] == 6
    assert validator["data_dir_kb"]["growth_per_block"] == pytest.approx(4_000 / 6, abs=0.01)


def test_data_growth_by_quarter_divides_by_the_blocks_between_its_own_samples():
    """Review rv-521-2, finding 9: the quarter's growth was divided by a whole
    quarter's blocks, though its samples cover a few blocks fewer."""

    heights = list(range(1, 101))
    moment = {height: 10_000 + height * 1_000 for height in heights}
    blocks = {height: {"unix_ms": moment[height], "round_ms": 5.0, "transactions": 1}
              for height in heights}
    # One sample a second from half a second after block 15 on, a kilobyte more each time.
    series = [{"unix_ms": 25_500 + index * 1_000, "data_kb": 1_000 + index} for index in range(71)]
    growth = metrics.data_growth_by_quarter(heights, blocks, {"v": series}, sorted(moment.values()))
    # First quarter: samples from 25.5 s to 34.5 s, ten of them, 9 KB apart in all; blocks 16 to 24
    # lie between the first and the last. One kilobyte per sample is one kilobyte per block.
    # (Divided by the quarter's 25 blocks, as before, it came out as 0.36.)
    assert growth["first_quarter_kb_per_block"] == 1.0
    # Last quarter: samples from 84.5 s to 95.5 s, 11 KB apart; blocks 75 to 85.
    assert growth["last_quarter_kb_per_block"] == 1.0


def test_m2_is_withheld_when_clocks_are_not_known_to_agree():
    reason = m2_withheld_reason([
        {"host": "validator-0", "start": {"offset_ms": 3.0, "uncertainty_ms": 10.0},
         "end": {"offset_ms": 4.0, "uncertainty_ms": 12.0}},
        {"host": "validator-1", "start": {"offset_ms": -30.0, "uncertainty_ms": 40.0},
         "end": {"offset_ms": 2.0, "uncertainty_ms": 5.0}}])
    assert "validator-1" in reason and "70.0 ms" in reason
    assert m2_withheld_reason([{"host": "v", "start": {"offset_ms": 5.0, "uncertainty_ms": 20.0},
                                "end": {"offset_ms": -5.0, "uncertainty_ms": 20.0}}]) is None
    assert "could not be read" in m2_withheld_reason(
        [{"host": "v", "start": {"offset_ms": None}, "end": {"offset_ms": 1.0}}])
    step = metrics.evaluate(**{**small_run(), "m2_withheld": reason})["steps"][0]
    assert step["time_until_final_s"]["median"] is None
    assert step["time_until_final_s"]["withheld"] == reason
    assert step["time_to_confirm_s"]["median"] == 1.0     # one clock only: still given


def test_validator_times_are_put_on_the_clients_clock():
    """Review rv-521-2, finding 8: step windows, gaps, C1, C6 and the disk
    windows met the wall times of different machines. Each validator's times are
    first brought to the client's clock from the two readings of the run."""

    reading = {"start": {"offset_ms": 200.0, "uncertainty_ms": 5.0, "client_unix_ms": 1_000},
               "end": {"offset_ms": 400.0, "uncertainty_ms": 5.0, "client_unix_ms": 101_000}}
    assert metrics.to_client_time(1_200, reading) == 1_000        # at the first reading: 200 ms ahead
    assert metrics.to_client_time(101_400, reading) == 101_000    # at the last: 400 ms ahead
    assert metrics.to_client_time(51_300, reading) == 51_000      # half way: 300 ms ahead
    assert metrics.to_client_time(5, None) == 5
    # After the correction a time may still be off by the reading's uncertainty and by the whole
    # distance the offset moved: it need not have moved in a straight line.
    assert metrics.clock_bound_ms(reading) == 205.0
    assert metrics.clock_bound_ms({"start": {"offset_ms": None}, "end": {}}) is None


def clock_reading(offset, moved=0.0, client_start=9_000, client_end=700_000):
    return {"start": {"offset_ms": offset, "uncertainty_ms": 10.0, "client_unix_ms": client_start},
            "end": {"offset_ms": offset + moved, "uncertainty_ms": 10.0, "client_unix_ms": client_end}}


def test_a_validator_whose_clock_runs_ahead_is_corrected_and_the_checks_pass():
    raw = long_inputs()
    for event in raw["loop_events"]["validator-0"]:
        if "unix_ms" in event:
            event["unix_ms"] += 10_000                     # its clock is 10 s ahead of the client's
    for row in raw["samples"]["validator-0"]:
        row["unix_ms"] += 10_000
    clocks = {"validator-0": clock_reading(10_000.0), "validator-1": clock_reading(0.0)}
    out = metrics.evaluate(**raw, clocks=clocks)
    assert failed_checks({**raw, "clocks": clocks}) == []
    assert out["clock_error_ms_at_most"] == 10.0
    assert out["steps"][0]["blocks"]["gap_s"]["clock_error_ms_at_most"] == 20.0


def test_checks_that_rest_on_two_machines_clocks_are_undecidable_when_they_moved():
    """A verdict that needs the clocks is `undecidable`, never passed on a
    guess: C6's gap when the offset moved by more than a tenth of the gap, C1
    and C6 when a reading is missing. What one machine measures alone is still
    decided."""

    raw = long_inputs()
    for event in raw["loop_events"]["validator-0"]:
        if "unix_ms" in event:
            event["unix_ms"] += 10_000
    for row in raw["samples"]["validator-0"]:
        row["unix_ms"] += 10_000
    moved = {"validator-0": clock_reading(10_000.0, moved=400.0), "validator-1": clock_reading(0.0)}
    out = metrics.evaluate(**raw, clocks=moved)
    long_run = out["long_run"]
    assert long_run["gap"]["verdict"] == "undecidable" and long_run["verdict"] == "undecidable"
    assert "gap between blocks" in long_run["gap"]["undecidable_because"]
    assert long_run["make_block"]["verdict"] == long_run["apply"]["verdict"] == "holds"
    c6 = next(c for c in out["checks"] if c["id"] == "C6")
    assert (c6["pass"], c6["undecidable"]) == (False, True)
    # Gaps of a second against limits of 45 s: a few hundred milliseconds cannot turn them.
    assert [c["id"] for c in out["checks"] if not c["pass"]] == ["C6"]

    unknown = {"validator-0": clock_reading(10_000.0),
               "validator-1": {"start": {"offset_ms": None}, "end": {"offset_ms": 0.0}}}
    out = metrics.evaluate(**raw, clocks=unknown)
    failed = [c for c in out["checks"] if not c["pass"]]
    assert {c["id"] for c in failed if c.get("undecidable")} == {"C1", "C6"}
    assert out["clock_error_ms_at_most"] is None
    assert out["long_run"]["data_folder_growth"]["withheld"]
    assert out["long_run"]["make_block"]["verdict"] == "holds"
    # The run says so too: neither passed nor failed, and a gate gets a third exit code.
    from postfiat_perfsim.runner import end_state_of  # noqa: F401 - the old code has that name only from here on
    result = {"pass": False, "error": None, "interrupted": None, "checks": out["checks"]}
    outcome, undecidable = Run.outcome_of(result)
    assert (outcome, undecidable) == ("NOT DECIDED", ["C1", "C6"])


def test_the_long_run_series_gives_null_where_no_apply_time_was_reported():
    """Review rv-521-2, finding 6: a missing apply time came out as 0 in the
    series a KPI view reads."""
    inputs = long_inputs()
    first = next(e for e in inputs["loop_events"]["validator-0"] if e.get("event") == "block")
    del first["round_timings_ms"]["local_apply_ms"]
    series = metrics.evaluate(**inputs)["long_run"]["series"]
    assert series["apply_ms"][series["height"].index(first["height"])] is None
    assert 0 not in series["apply_ms"]


def test_budgets_say_which_load_they_were_read_under_and_never_gate():
    steps = [{"type": "transfer", "load": "L0", "time_to_confirm_s": {"p95": 1.0},
              "blocks": {"make_block_s": {"p95": 0.4},
                         "one_transaction_fewest_votes_record_bytes": 300_000}}]
    budgets = {b["id"]: b for b in metrics.budget_table(steps, 16)}
    assert budgets["B1"]["measured_under"] == "L0" and "NOT under L1" in budgets["B1"]["note"]
    steps.append({"type": "transfer", "load": "L1", "time_to_confirm_s": {"p95": 7.5},
                  "blocks": {"make_block_s": {"p95": 1.6}}})
    budgets = {b["id"]: b for b in metrics.budget_table(steps, 16)}
    assert budgets["B1"]["measured"] == 7.5 and budgets["B1"]["measured_under"] == "L1"
    assert budgets["B1"]["holds"] is False and budgets["B2"]["holds"] is False
    assert budgets["B3"]["measured"] == 300_000 and budgets["B4"]["measured"] is None
    assert not any(b["gating"] for b in budgets.values())


def test_the_signature_scheme_is_read_from_the_votes_and_not_assumed():
    """Review rv-521-2, finding 7: the scheme and the edition were two literals,
    so a new signature type would have been reported under the old name."""
    from postfiat_perfsim.runner import chain_formats

    def blocks(algorithm, count=3):
        return [stored(height, ["t"], algorithm=algorithm) for height in range(1, count + 1)]

    old = chain_formats(blocks("ML-DSA-65"))
    assert (old["signature_scheme"], old["benchmark_edition"], old["vote_format"]) == (
        "ML-DSA-65", 1, VOTE_FORMAT)
    assert old["commit_format"] == "postfiat-consensus-commit-v2"
    assert old["vote_schemas"] == {VOTE_FORMAT: 18}           # six votes a block, three blocks
    # A vote of a quorum certificate names its algorithm inside its signature: that is read too.
    facts = stored(1, ["t"], algorithm="ML-DSA-87")
    certificate = facts["signature_algorithms"]
    assert certificate == {"ML-DSA-87": 9}
    new = chain_formats(blocks("ML-DSA-87"))
    assert (new["signature_scheme"], new["benchmark_edition"]) == ("ML-DSA-87", 2)
    mixed = chain_formats(blocks("ML-DSA-65", 2) + blocks("ML-DSA-87", 1))
    # Every block holds nine votes, and each vote names its algorithm.
    assert mixed["signature_scheme"] == "mixed: ML-DSA-65 (18), ML-DSA-87 (9)"
    assert mixed["signature_algorithms"] == {"ML-DSA-65": 18, "ML-DSA-87": 9}
    assert mixed["benchmark_edition"] is None
    assert chain_formats([])["signature_scheme"] is None
    unknown = chain_formats(blocks("SLH-DSA-SHA2-128s"))
    assert unknown["signature_scheme"] == "SLH-DSA-SHA2-128s" and unknown["benchmark_edition"] is None



# -- the result file: summary, comparison, reading it back -----------------------

TYPES = {
    "transfer": {"benchmark_id": "T1", "status": "measured", "note": "n"},
    "nav_reserve_submit": {"benchmark_id": "T5", "status": "measured_without_proof_check", "note": "n"},
    "fast_payment": {"benchmark_id": "T2", "status": "stubbed", "reason": "needs a committee"},
}


def series(median, count=50, **changes):
    """A summary of `count` observations around `median`: half of them a fifth
    below it, half a fifth above, a tail to twice the median."""
    out = {"count": count, "min": round(median * 0.5, 3), "q1": round(median * 0.8, 3),
           "median": median, "q3": round(median * 1.2, 3),
           "p95": round(median * 1.5, 3) if count >= 40 else None, "p99": None,
           "max": round(median * 2.0, 3), "mean": median,
           "too_few_for": ["p99"] if count >= 40 else ["p95", "p99"]}
    out.update(changes)
    return out


def one_tx(votes, blocks, size):
    return {"votes": list(votes), "blocks": blocks, "median_bytes": size,
            "min_bytes": size, "max_bytes": size}


def build_of(node_sha="sha-old", sdk_sha="sdk-old", revision="abc12345", commit="abc12345ffff"):
    """What a result records about its build once `--build` has proven both binaries."""
    return {"commit": commit, "commit_dirty": False, "branch": "b",
            "node_binary_sha256": node_sha, "sdk_binary_sha256": sdk_sha,
            "binary_reported_revision": revision, "build_profile": "release",
            "identity_ok": True, "identity_problems": [], "mismatch_allowed": False,
            "build_record": {"schema": "postfiat-performance-simulator-build-record-v1",
                             "commit": commit, "commit_dirty": False,
                             "checkout_changed_during_the_build": False,
                             "node_binary_sha256": node_sha, "sdk_binary_sha256": sdk_sha},
            "binaries": {
                "node": {"path": "n", "sha256": node_sha, "reported_revision": revision,
                         "reported_profile": "release", "verified": True, "how": "the build record"},
                "sdk": {"path": "s", "sha256": sdk_sha, "reported_revision": None,
                        "verified": True, "how": "the build record"}}}


def _fixture_validators(count: int, mem_mb: float = 120.0, *, mode: str = "local") -> list[dict]:
    both_kb = int(round(mem_mb * 1024))
    rpc_kb = int(round(both_kb * 0.2))
    node_kb = both_kb - rpc_kb
    return [
        {
            "name": f"validator-{i}",
            "samples": 20,
            "memory_peak_kb": {
                "node": node_kb, "rpc": rpc_kb, "both": both_kb,
                "both_at_one_sample": both_kb - 1024,
                "node_sampled": node_kb, "rpc_sampled": rpc_kb,
            },
            "threads_peak": {"node": 12, "rpc": 8},
            "open_files_peak": {"node": 20, "rpc": 10},
            "cpu_s_per_block": {"node": 0.25, "rpc": 0.05},
            "cpu_window": {"node": {"from_unix_ms": 0, "to_unix_ms": 1000, "blocks": 50},
                           "rpc": {"from_unix_ms": 0, "to_unix_ms": 1000, "blocks": 50}},
            "data_dir_kb": {"first": 1000, "last": 35000, "growth_per_block": 680.0,
                            "window": {"from_unix_ms": 0, "to_unix_ms": 1000, "blocks": 50}},
            "node_down_samples": 0, "rpc_down_samples": 0,
            "node_unknown_samples": 0, "rpc_unknown_samples": 0,
            "loop_starts": 1,
            "machine": {"cpu_model": "cpu", "vcpus": 32,
                        "machine_id_sha256": f"m{i}" if mode == "machines" else "m1"},
        }
        for i in range(count)
    ]


def _fixture_checks(steps: list[dict], *, extra: list[dict] | None = None) -> list[dict]:
    c5_steps = [{"step": s["name"], "confirmed": s["transactions"]["confirmed"],
                 "attempted": s["transactions"]["attempted"],
                 "complete": (s.get("workload") or {}).get("complete", True)}
                for s in steps if isinstance(s, dict) and isinstance(s.get("transactions"), dict)]
    checks = [
        {"id": "C1", "rule": "no stop", "pass": True, "detail": {}},
        {"id": "C2", "rule": "nothing lost, nothing twice", "pass": True, "detail": {}},
        {"id": "C3", "rule": "one state", "pass": True, "detail": {}},
        {"id": "C4", "rule": "no crash", "pass": True, "detail": {}},
        {"id": "C5", "rule": "every step ran its whole workload and confirmed transactions",
         "pass": True, "detail": {"steps": c5_steps}},
        {"id": "C8", "rule": "transactions are answered", "pass": True, "detail": {}},
        {"id": "C9", "rule": "the records are complete and cover the run", "pass": True, "detail": {}},
        {"id": "I1", "rule": "informative", "pass": True, "detail": {}},
    ]
    if extra:
        checks.extend(extra)
    return checks


def result_fixture(**changes):
    run_id = changes.get("run_id", "r1")
    mode = changes.get("mode", "local")
    step = {
        "name": "transfer-L0", "type": "transfer", "benchmark_id": "T1", "load": "L0",
        "senders": 1, "started_unix_ms": 0, "ended_unix_ms": 1000, "bound_by": "height",
        "throughput_tps": 5.0,
        "transactions": {"attempted": 50, "confirmed": 50, "refused": 0, "abandoned": 0,
                         "not_sent": 0, "unconfirmed": 0, "unconfirmed_pct": 0.0,
                         "unconfirmed_limit_pct": 0.0},
        "workload": workload({"transactions": 50}, 50, 50),
        "time_to_confirm_s": series(1.0), "time_until_final_s": series(0.9),
        "blocks": {"count": 50, "gap_s": series(0.5), "make_block_s": series(0.3),
                   "one_transaction_fewest_votes_record_bytes": 100_000,
                   "one_transaction_record_bytes_by_votes": [one_tx((3, 3, 3), 45, 100_000),
                                                             one_tx((3, 3, 4), 5, 111_000)]},
    }
    raw_validators = changes.get("validators")
    val_count = (len(raw_validators) if isinstance(raw_validators, list) and raw_validators
                 else (changes.get("chain") or {}).get("validators", 6))
    default_validators = _fixture_validators(val_count, 120.0, mode=mode)
    if isinstance(raw_validators, list) and raw_validators:
        merged_vals = []
        for idx, item in enumerate(raw_validators):
            base_v = copy.deepcopy(default_validators[idx])
            base_v.update(item)
            merged_vals.append(base_v)
        validators = merged_vals
    else:
        validators = default_validators
    steps = changes.get("steps", [step])
    template_steps = [{"name": s["name"], **({"transactions": s["workload"]["target"]["transactions"]}
                                             if isinstance(s.get("workload"), dict)
                                             and isinstance((s["workload"].get("target") or {}).get("transactions"), int)
                                             else {})}
                      for s in steps if isinstance(s, dict) and s.get("name")] or [
        {"name": "transfer-L0", "transactions": 50}
    ]
    chain_base = {
        "chain_id": f"postfiat-perfsim-{run_id}",
        "genesis_hash": f"genesis-{run_id}",
        "validators": val_count, "signature_scheme": "ML-DSA-65",
        "vote_format": "postfiat-consensus-vote-v2", "benchmark_edition": 1,
    }
    if isinstance(changes.get("chain"), dict):
        chain_base.update(changes["chain"])
    result = {
        "schema": SCHEMA_RESULT, "run_id": run_id, "label": base_label(mode, val_count), "mode": mode,
        "counted": False, "rehearsal": True, "rehearsal_reason": mode, "error": None,
        "interrupted": None, "pass": True, "outcome": "PASS", "undecidable": [],
        "started_utc": f"2026-12-05T00:00:00Z-{run_id}", "ended_utc": f"2026-12-05T00:01:00Z-{run_id}",
        "duration_s": 1.0,
        "build": build_of(),
        "template": {"name": "local-6", "sha256": "t1",
                     "content": {"steps": template_steps}},
        "chain": chain_base,
        "client": {"cpu_model": "cpu", "vcpus": 32, "memory_kb": 1024, "machine_id_sha256": "m1"},
        "clocks": {"limit_ms": 50.0, "validators": [], "m2_withheld": None, "error_ms_at_most": 0.0},
        "clean_up": {"problems": [], "hosts_not_cleaned": []},
        "steps": steps, "transaction_types": copy.deepcopy(TYPES),
        "validators": validators,
        "memory_per_validator_mb": {"count": val_count, "min": 120.0, "q1": 120.0, "median": 120.0,
                                    "q3": 120.0, "p95": None, "p99": None, "max": 120.0, "mean": 120.0,
                                    "too_few_for": ["p95", "p99"]},
        "long_run": None, "checks": _fixture_checks(steps),
        "chain_end": {"failed_proposals": 0, "view_changes": 0},
        "budgets_proposed": [], "settings_changed_from_defaults": [], "not_measured": [],
    }
    for k, v in changes.items():
        if k in ("validators", "chain"):
            continue
        result[k] = v
    if "validators" in changes and changes["validators"] == []:
        result["validators"] = []
    return result


def new_build(run_id="r2", **changes):
    """A run of another binary than `result_fixture()`."""

    result = result_fixture(run_id=run_id, **changes)
    result["build"] = build_of("sha-new", "sdk-new", "def56789", "def56789abc")
    return result


def scaled(result, factor):
    """The same run with every time `factor` times as long."""
    for step in result["steps"]:
        for key in ("time_to_confirm_s", "time_until_final_s"):
            for field in ("min", "q1", "median", "q3", "p95", "max", "mean"):
                if step[key].get(field) is not None:
                    step[key][field] = round(step[key][field] * factor, 3)
        for key in ("gap_s", "make_block_s"):
            for field in ("min", "q1", "median", "q3", "p95", "max", "mean"):
                if step["blocks"][key].get(field) is not None:
                    step["blocks"][key][field] = round(step["blocks"][key][field] * factor, 3)
        step["throughput_tps"] = round(step["throughput_tps"] / factor, 3)
    return result


def row(out, text):
    return next(r for r in out["rows"] if text in r["number"])


def two_references():
    return [result_fixture(run_id="o1"), scaled(result_fixture(run_id="o2"), 1.04)]   # 4 % apart


def test_compare_a_chain_three_times_slower_fails():
    """Review finding B1: with one run on each side this was PASS."""
    out = report.compare(scaled(new_build(), 3.0), result_fixture())
    assert out["verdict"] == "FAIL" and out["exit_code"] == 1 and out["pass"] is False
    median = row(out, "time to confirm, median")
    assert median["verdict"] == "worse" and median["decides"] is True
    assert "twice as slow as the slowest earlier run" in median["evidence"]
    # Sixteen observations are enough to see a chain three times slower; five are not: their
    # median is one or two observations, and between runs of one code it moves as far.
    def of_count(run_id, count, median):
        return result_fixture(run_id=run_id, steps=[
            {**result_fixture()["steps"][0], "time_to_confirm_s": series(median, count=count)}])

    sixteen = report.compare(of_count("n", 16, 3.0), [of_count("o1", 16, 1.0)])
    assert sixteen["verdict"] == "FAIL"
    assert row(sixteen, "time to confirm, median")["decides"] is True
    five = report.compare(of_count("n", 5, 3.0), [of_count("o1", 5, 1.0), of_count("o2", 5, 1.0)])
    small = row(five, "time to confirm, median")
    assert (small["change_pct"], small["verdict"], small["decides"]) == (200.0, "not decided", False)
    assert "never judged: it rests on 5 observations" in small["reason"]
    assert five["verdict"] == "NOT DECIDED"
    assert row(out, "time to confirm, p95")["verdict"] == "worse"
    assert row(out, "transactions per second")["verdict"] == "worse"       # a rate too
    assert row(out, "time to make a block, median")["verdict"] == "worse"


def test_compare_with_one_reference_is_never_a_pass_and_fails_only_on_a_gross_change():
    """One run on each side: the spread of a time is unknown. A time 30 % or
    90 % worse is not a failure, and the comparison is not a pass either."""

    for factor in (1.0, 1.3, 1.9):
        out = report.compare(scaled(new_build(), factor), result_fixture())
        assert out["verdict"] == "NOT DECIDED" and out["exit_code"] == 3 and out["pass"] is False
        median = row(out, "time to confirm, median")
        assert median["verdict"] == "not decided" and median["decides"] is False
        assert "one earlier run" in median["reason"]
        assert "NOT DECIDED (not enough evidence)" in report.headline(out)
        assert "This is not a pass" in report.headline(out)
        assert "NOT DECIDED" in report.render_compare(out)
    # What needs no spread is judged all the same.
    assert row(out, "votes 3/3/3")["verdict"] == "same"
    assert row(out, "memory per validator")["verdict"] == "same"


def test_compare_judges_a_time_by_the_measured_spread_once_there_is_enough_evidence():
    old = two_references()                                   # 4 % apart on every number
    same = report.compare(scaled(new_build(), 1.05), old)
    assert same["verdict"] == "PASS" and same["exit_code"] == 0
    assert same["times_judged_against_a_measured_spread"] is True
    assert same["tolerances"]["reference_spread_pct"] == pytest.approx(4.0 / 1.128, abs=0.01)
    median = row(same, "time to confirm, median")
    assert (median["decides"], median["observations"], median["spread_pct"]) == (True, 50, 4.0)
    # The limit is four times the spread of one run; the range of two runs is 1.128 of that.
    assert median["limit_pct"] == pytest.approx(4 * 4.0 / 1.128, abs=0.02)      # 14.18 %
    slower = report.compare(scaled(new_build(), 1.3), old)
    assert slower["verdict"] == "FAIL"
    assert row(slower, "time to confirm, median")["verdict"] == "worse"
    assert slower["regressions"][0]["number"].endswith("time to confirm, median s")
    # Earlier runs 10 % apart: a limit of 35 %, and 30 % is inside it.
    apart = [result_fixture(run_id="o1"), scaled(result_fixture(run_id="o2"), 1.1)]
    inside = report.compare(scaled(new_build(), 1.3), apart)
    assert row(inside, "time to confirm, median")["limit_pct"] == pytest.approx(35.48, abs=0.02)
    assert inside["verdict"] == "PASS"
    assert report.compare(scaled(new_build(), 1.5), apart)["verdict"] == "FAIL"
    # 25 % apart: the limit would be 89 %, and a limit that wide sees nothing. That is not
    # enough evidence, and it is called so; only a gross change is a regression there.
    too_noisy = [result_fixture(run_id="o1"), scaled(result_fixture(run_id="o2"), 1.25)]
    undecided = report.compare(scaled(new_build(), 1.3), too_noisy)
    assert undecided["verdict"] == "NOT DECIDED" and undecided["regressions"] == []
    assert undecided["not_enough_evidence_by_kind"] == {"earlier runs too far apart": undecided["not_decided"]}
    assert "too far apart" in report.headline(undecided)
    assert report.compare(scaled(new_build(), 3.0), too_noisy)["verdict"] == "FAIL"
    faster = report.compare(scaled(new_build(), 0.5), old)
    assert faster["verdict"] == "PASS" and row(faster, "transactions per second")["verdict"] == "better"


def test_two_earlier_runs_that_agree_on_one_number_by_chance_do_not_judge_it():
    """Review rv-521-2, finding 3: calibrate from the reference side. On a machine
    whose runs swing, two earlier runs land close together on some numbers by
    chance. Their spread is read over all their numbers, and a number's own
    spread is never taken as less than that."""

    def noisy(run_id, factor):
        out = scaled(result_fixture(run_id=run_id), factor)
        step = out["steps"][0]
        step["blocks"]["make_block_s"] = series(0.3, count=50)      # the same in both: 0 % apart
        step["blocks"]["gap_s"] = series(0.5, count=50)             # 0.6 s and 0.5 s: 18 % apart
        return out

    old = [noisy("o1", 1.0), noisy("o2", 1.2)]                     # 20 % apart on the time to confirm
    third = noisy("n", 1.2)
    third["steps"][0]["blocks"]["make_block_s"] = series(0.4, count=50)   # 33 % slower than both
    out = report.compare(third, old)
    make_block = row(out, "make a block, median")
    assert (make_block["spread_pct"], make_block["change_pct"]) == (0.0, 33.33)
    assert make_block["verdict"] == "not decided" and out["verdict"] == "NOT DECIDED"
    assert make_block["noise_pct"] > 15 and make_block["limit_pct"] > 60
    # On a machine whose runs agree, the same 33 % is a regression.
    quiet = [result_fixture(run_id="o1"), scaled(result_fixture(run_id="o2"), 1.02)]
    third = new_build()
    third["steps"][0]["blocks"]["make_block_s"] = series(0.4, count=50)
    out = report.compare(third, quiet)
    assert row(out, "make a block, median")["verdict"] == "worse" and out["verdict"] == "FAIL"


def test_the_new_run_cannot_widen_the_limit_it_is_judged_by():
    """Review rv-521-2, finding 3: the candidate's own spread widened its
    acceptance limit. The limit comes from the earlier runs alone."""

    new_runs = [scaled(new_build("n1"), 1.3), scaled(new_build("n2"), 1.9)]   # 37.5 % apart
    out = report.compare(new_runs, two_references())                           # 4 % apart
    median = row(out, "time to confirm, median")
    assert median["limit_pct"] == pytest.approx(14.18, abs=0.02)
    assert median["verdict"] == "worse" and out["verdict"] == "FAIL"


def test_compare_does_not_fail_a_run_of_unchanged_code_on_a_step_too_short_to_judge():
    """The third smoke run of rv-521-2, on the same binary as its two
    references, was called slower on four numbers that rest on 4 to 16
    observations. A number that rests on so few is not judged: the answer is
    that there is not enough evidence, and never a regression."""

    def smoke(run_id, gap, round_ms, confirm, count=5):
        out = result_fixture(run_id=run_id)
        step = out["steps"][0]
        step["time_to_confirm_s"] = series(confirm, count=count)
        step["time_until_final_s"] = series(confirm - 0.1, count=count)
        step["blocks"].update(count=count, gap_s=series(gap, count=count - 1),
                              make_block_s=series(round_ms, count=count))
        return out

    def many(run_id, confirm):
        """A step of sixteen transactions, as `transfer-many` in the smoke template."""
        out = result_fixture(run_id=run_id)
        out["steps"][0]["time_to_confirm_s"] = series(confirm, count=16)
        out["steps"][0]["throughput_tps"] = round(16 / confirm / 10, 3)
        return out

    # The first step of three real runs of one binary (the second review's): 4 to 5 observations.
    old = [smoke("run1", 0.711, 0.467, 0.807), smoke("run2", 0.710, 0.443, 0.780)]
    out = report.compare(smoke("run3", 0.790, 0.415, 0.804), old)
    assert (out["verdict"], out["exit_code"], out["regressions"]) == ("NOT DECIDED", 3, [])
    gap = row(out, "gap between blocks, median")
    assert (gap["old"], gap["new"], gap["change_pct"]) == (0.710, 0.790, 11.27)
    assert gap["verdict"] == "not decided" and "never judged: it rests on 4 observations" in gap["reason"]
    assert out["not_enough_evidence_by_kind"] == {"fewer than ten observations": out["not_decided"]}
    assert "are never judged (fewer than 10 observations)" in report.headline(out)
    # The six-transaction swap step of three real runs of one binary on 5 December: 1.415 s, 1.072 s
    # and 2.672 s. Twice as slow as one reference on the same code: still not a regression.
    out = report.compare(smoke("run3", 0.92, 0.558, 2.672, count=6),
                         [smoke("run1", 0.706, 0.468, 1.415, count=6), smoke("run2", 1.025, 0.534, 1.072, count=6)])
    assert out["verdict"] == "NOT DECIDED" and out["regressions"] == []
    # Sixteen observations: a tenth slower than the references is not judged either, three times
    # slower is a gross change, and references far apart make no verdict.
    references = [many("run1", 1.689), many("run2", 1.643)]
    out = report.compare(many("run3", 1.816), references)
    confirm = row(out, "time to confirm, median")
    assert (confirm["change_pct"], confirm["verdict"]) == (10.53, "not decided")
    assert "too few observations for a small change" in confirm["reason"]
    assert out["not_enough_evidence_by_kind"] == {"too few observations": out["not_decided"]}
    assert "1 rests on fewer than 40 observations" in report.headline(out)
    out = report.compare(many("run3x3", 5.448), references)
    confirm = row(out, "time to confirm, median")
    assert (confirm["verdict"], confirm["decides"]) == ("worse", True)
    assert row(out, "transactions per second")["verdict"] == "worse"
    assert out["verdict"] == "FAIL"
    out = report.compare(many("run3", 1.6), [many("run1", 1.2), many("run2", 1.8)])
    confirm = row(out, "time to confirm, median")
    assert confirm["spread_pct"] == 50.0 and confirm["verdict"] == "not decided"
    assert "differ by 50.0 %" in confirm["reason"] and out["verdict"] == "NOT DECIDED"
    # The rate rests on the step's 50 confirmations and is beyond a limit of 50 % as well.
    assert out["not_enough_evidence_by_kind"] == {"too few observations": 1, "earlier runs too far apart": 1}


def test_compare_sizes_at_one_vote_tuple_that_every_run_has():
    """Review rv-521-2, finding 3: each run chose its own smallest block. The
    third smoke run's had one more precommit vote than its references', and its
    11 % more bytes were called a performance regression."""

    old = [result_fixture(run_id="o1"), result_fixture(run_id="o2")]
    for run in old:
        run["steps"][0]["blocks"]["one_transaction_record_bytes_by_votes"] = [
            one_tx((3, 3, 3), 8, 105_409), one_tx((3, 3, 4), 1, 117_012)]
    third = new_build()
    third["steps"][0]["blocks"].update(
        one_transaction_fewest_votes_record_bytes=117_012,
        one_transaction_record_bytes_by_votes=[one_tx((3, 3, 4), 3, 117_012)])
    out = report.compare(third, old)
    assert out["verdict"] == "PASS" and out["regressions"] == []
    size = row(out, "votes 3/3/4")
    assert (size["old"], size["new"], size["verdict"], size["decides"]) == (117_012, 117_012, "same", True)

    bigger = new_build()
    bigger["steps"][0]["blocks"]["one_transaction_record_bytes_by_votes"] = [one_tx((3, 3, 4), 3, 118_707)]
    out = report.compare(bigger, old)
    assert row(out, "votes 3/3/4")["change_pct"] == 1.45 and out["verdict"] == "FAIL"
    barely = new_build()
    barely["steps"][0]["blocks"]["one_transaction_record_bytes_by_votes"] = [one_tx((3, 3, 4), 3, 118_067)]
    assert report.compare(barely, old)["verdict"] == "PASS"
    # No tuple in common: the blocks are not the same block, and that is no pass and no regression.
    other = new_build()
    other["steps"][0]["blocks"]["one_transaction_record_bytes_by_votes"] = [one_tx((4, 4, 4), 3, 130_000)]
    out = report.compare(other, old)
    assert out["verdict"] == "NOT DECIDED"
    assert "no vote tuple is common to every run" in row(out, "vote tuple every run has")["reason"]
    assert row(out, "vote tuples (listed)")["new"] == "4/4/4 x 3"
    # A result missing its vote-tuple table is refused strictly (never PASS).
    legacy = result_fixture(run_id="o3")
    del legacy["steps"][0]["blocks"]["one_transaction_record_bytes_by_votes"]
    out = report.compare(new_build(), [result_fixture(run_id="o1"), legacy])
    assert out["verdict"] == "NOT COMPARABLE" and out["exit_code"] == 4


def test_the_size_of_a_step_of_several_senders_is_listed_so_that_pass_stays_reachable():
    """Reading the spec against its own rule on 5 December: PASS needs every number judged, and the
    size of a step of several senders was "not decided" whenever one run had no one-transaction
    block there, which is the usual case (one run of five had one). So no template with such a step
    could ever compare PASS, whatever its transaction counts. The block comes by chance; the size
    is judged when every run has one and listed only when not."""

    def several(run, table):
        run["steps"][0]["senders"] = 20
        run["steps"][0]["blocks"]["one_transaction_record_bytes_by_votes"] = table
        return run

    full = [one_tx((3, 3, 3), 45, 100_000), one_tx((3, 3, 4), 5, 111_000)]
    old = [several(result_fixture(run_id="o1"), full), several(result_fixture(run_id="o2"), full)]
    # Every run has such a block: the size is judged, and nothing else is amiss, so the verdict is PASS.
    out = report.compare(several(new_build(), full), old)
    assert (out["verdict"], out["rows_judged"], out["rows_listed"], out["not_decided"]) == ("PASS", 14, 2, 0)
    # The new run made 50 blocks in this step and none with one transaction: listed, still PASS.
    out = report.compare(several(new_build(), []), old)
    size = row(out, "vote tuple every run has")
    assert (out["verdict"], size["verdict"], size["decides"]) == ("PASS", "info", False)
    assert "the new run made no one-transaction block in this step (50 blocks)" in size["reason"]
    assert (out["rows_judged"], out["rows_listed"], out["not_decided"]) == (13, 3, 0)
    assert out["not_enough_evidence_by_kind"] == {}
    # One earlier run lacks it: the same.
    one_old = [old[0], several(result_fixture(run_id="o3"), [])]
    out = report.compare(several(new_build(), full), one_old)
    assert (out["verdict"], row(out, "vote tuple every run has")["verdict"]) == ("PASS", "info")
    # A step of one sender makes such a block with every transaction: there its absence is not decided.
    single = new_build()
    single["steps"][0]["blocks"]["one_transaction_record_bytes_by_votes"] = []
    out = report.compare(single, [result_fixture(run_id="p1"), result_fixture(run_id="p2")])
    assert (out["verdict"], row(out, "vote tuple every run has")["verdict"]) == ("NOT DECIDED", "not decided")
    assert out["not_enough_evidence_by_kind"] == {report.WHY_SIZE: 1}
    # A new run that made no block at all in a step of several senders lost data: that fails.
    nothing = several(new_build(), [])
    nothing["steps"][0]["blocks"]["count"] = 0
    out = report.compare(nothing, old)
    assert (out["verdict"], row(out, "vote tuple every run has")["verdict"]) == ("FAIL", "missing")


def test_the_headline_counts_the_numbers_it_judged_and_names_what_it_could_not_judge():
    """Found on 5 December, reading a committed comparison against its own
    headline: of two runs of one binary it said "38 numbers that could be
    judged"; 19 were judged and 19 rows were only listed or not measured. The
    size of a step whose one-transaction block not every run had fell into
    "(other)"."""

    old = [result_fixture(run_id="o1"), result_fixture(run_id="o2")]
    new = new_build()
    new["steps"][0]["blocks"]["one_transaction_record_bytes_by_votes"] = [one_tx((4, 4, 4), 3, 130_000)]
    out = report.compare(new, old)
    assert (out["verdict"], out["regressions"]) == ("NOT DECIDED", [])
    assert (out["rows_judged"], out["rows_listed"], out["not_decided"]) == (13, 2, 1)
    assert out["rows_judged"] + out["rows_listed"] + out["not_decided"] == len(out["rows"])
    assert out["not_enough_evidence_by_kind"] == {report.WHY_SIZE: 1}
    assert report.headline(out) == (
        "NOT DECIDED (not enough evidence): no regression in the 13 numbers judged "
        "(2 rows are listed only or not measured), and 1 could not be judged: "
        "1 is the size of a block that not every run has. This is not a pass, and not a regression.")

    # The workload of a step with no fixed count, as the long run, is listed, not judged.
    by_blocks = copy.deepcopy(old + [new])
    for run in by_blocks:
        run["steps"][0]["workload"]["target"] = {"blocks": 600}
    out = report.compare(by_blocks[2], by_blocks[:2])
    assert (out["rows_judged"], out["rows_listed"], out["not_decided"]) == (12, 3, 1)
    assert "(3 rows are listed only or not measured)" in report.headline(out)

    # A number the new run withheld, and one withheld in an earlier run, are each named.
    withheld = new_build()
    withheld["steps"][0]["time_to_confirm_s"] = {"withheld": "clock error too large", "count": 0, "median": None}
    one_old = copy.deepcopy(old)
    one_old[1]["steps"][0]["time_until_final_s"] = {"withheld": "clock error too large", "count": 0, "median": None}
    out = report.compare(withheld, one_old)
    assert out["verdict"] == "NOT DECIDED"
    assert out["not_enough_evidence_by_kind"] == {report.WHY_WITHHELD: 2, report.WHY_ABSENT: 2}
    assert ("and 4 could not be judged: 2 are absent from an earlier run; "
            "2 are withheld in the new run for a stated reason.") in report.headline(out)

    # A pass counts the same way.
    same = new_build()
    same["steps"][0]["blocks"]["one_transaction_record_bytes_by_votes"] = [one_tx((3, 3, 3), 45, 100_000)]
    out = report.compare(same, old)
    assert (out["verdict"], out["rows_judged"], out["rows_listed"], out["not_decided"]) == ("PASS", 14, 2, 0)
    assert report.headline(out) == "PASS: every number judged, times against the measured spread"


def test_compare_fails_when_the_new_run_lacks_a_number_or_a_step():
    """Review finding S2: a run with its sizes and five steps missing was PASS."""

    old = two_references()
    no_size = new_build()
    no_size["steps"][0]["blocks"].update(count=0, one_transaction_record_bytes_by_votes=[])
    out = report.compare(no_size, old)
    assert out["verdict"] == "FAIL" and row(out, "vote tuple every run has")["verdict"] == "missing"
    # A step of several senders holds a one-transaction block by chance: run 4 of 5 December had
    # one in the step of twenty senders and runs 1, 2, 3 and 5 none, on one binary. A new run
    # without one is not judged there, and the comparison is not a failure for it.
    with_one = result_fixture(run_id="o4")
    with_one["steps"][0]["blocks"]["one_transaction_record_bytes_by_votes"] = [one_tx((5, 5, 5), 1, 165_761)]
    also = result_fixture(run_id="o5")
    also["steps"][0]["blocks"]["one_transaction_record_bytes_by_votes"] = [one_tx((5, 5, 5), 1, 165_761)]
    none = new_build("n")
    none["steps"][0]["blocks"].update(count=47, one_transaction_record_bytes_by_votes=[])
    out = report.compare(none, [with_one, also])
    size = row(out, "vote tuple every run has")
    assert (size["verdict"], size["decides"], out["verdict"]) == ("not decided", False, "NOT DECIDED")
    assert "made no one-transaction block in this step (47 blocks)" in size["reason"]
    # The other way round, earlier runs without such a block and a new run with one: not judged either.
    without = result_fixture(run_id="o1")
    without["steps"][0]["blocks"].update(count=47, one_transaction_record_bytes_by_votes=[])
    other = result_fixture(run_id="o2")
    other["steps"][0]["blocks"].update(count=47, one_transaction_record_bytes_by_votes=[])
    out = report.compare(with_one, [without, other])
    assert out["verdict"] == "NOT DECIDED"
    assert "2 of the runs made no one-transaction block in this step" in row(out, "vote tuple every run has")["reason"]
    # A one-sender step of the same binary still has its block in every run, and is judged.
    assert report.compare(new_build("n"), old)["verdict"] == "PASS"
    assert report.compare(new_build(memory_per_validator_mb={}), old)["verdict"] == "FAIL"
    no_time = new_build()
    no_time["steps"][0]["time_to_confirm_s"]["median"] = None
    assert report.compare(no_time, old)["verdict"] == "FAIL"
    out = report.compare(new_build(steps=[]), old)
    assert out["verdict"] == "FAIL" and row(out, "the whole step")["verdict"] == "missing"
    # A percentile neither side has because count < 40 (too few values) is not a missing regression,
    # while stripping p95 at count >= 40 is refused by strict validation.
    few_old = [result_fixture(run_id="f1"), result_fixture(run_id="f2")]
    few_new = new_build("fn")
    for run in [*few_old, few_new]:
        run["steps"][0]["time_to_confirm_s"] = series(1.0, count=30)
    out = report.compare(few_new, few_old)
    assert row(out, "time to confirm, p95")["verdict"] == "not measured"
    assert out["verdict"] == "NOT DECIDED"
    # A number the new run withheld (its clocks were not trusted) is not judged, not missing.
    withheld = new_build()
    withheld["steps"][0]["time_until_final_s"] = {
        **series(0.0, count=0), "median": None, "min": None, "withheld": "the clocks"}
    out = report.compare(withheld, old)
    assert row(out, "time until final, median")["verdict"] == "not decided"
    assert out["verdict"] == "NOT DECIDED"


def test_compare_never_passes_on_a_reference_that_lacks_a_number():
    """Review rv-521-2, finding 3 & rv-521-4, item 1: a damaged reference lacking
    a median is refused strictly (NOT COMPARABLE), and a legitimately withheld
    reference gives NOT DECIDED—never PASS."""

    old_missing = result_fixture(run_id="o2")
    old_missing["steps"][0]["time_to_confirm_s"]["median"] = None
    out = report.compare(new_build(), [result_fixture(run_id="o1"), old_missing])
    assert out["verdict"] == "NOT COMPARABLE" and out["exit_code"] == 4
    old_withheld = result_fixture(run_id="o3")
    old_withheld["steps"][0]["time_until_final_s"] = {
        **series(0.0, count=0), "median": None, "min": None, "withheld": "the clocks"}
    out_w = report.compare(new_build(), [result_fixture(run_id="o1"), old_withheld])
    assert out_w["verdict"] == "NOT DECIDED" and out_w["exit_code"] == 3
    assert row(out_w, "time until final, median")["verdict"] == "not decided"


def test_compare_refuses_one_result_given_twice_as_two_references():
    """Review rv-521-2, finding 3: the identical old file counted as two
    independent measurements, and gave PASS and a measured spread."""

    old = result_fixture()
    out = report.compare(new_build(), [old, copy.deepcopy(old)])
    assert out["verdict"] == "NOT COMPARABLE" and out["exit_code"] == 4
    assert "given twice" in out["not_comparable_because"][0]
    assert out["times_judged_against_a_measured_spread"] is False
    assert report.compare([new_build("n1"), new_build("n1")], old)["verdict"] == "NOT COMPARABLE"


def test_compare_refuses_runs_that_cannot_be_compared():
    old = result_fixture()
    for change in ({"mode": "machines"}, {"template": {"name": "x", "sha256": "t2"}},
                   {"chain": {"validators": 25}},
                   {"client": {"cpu_model": "other", "vcpus": 32, "machine_id_sha256": "m1"}},
                   {"client": {"cpu_model": "cpu", "vcpus": 32, "machine_id_sha256": "m2"}}):
        out = report.compare(new_build(**change), old)
        assert out["verdict"] == "NOT COMPARABLE" and out["exit_code"] == 4, change
    # A failed or interrupted old run is no reference.
    for change in ({"pass": False, "checks": [{"id": "C6", "rule": "slow", "pass": False}]},
                   {"interrupted": "SIGTERM"}):
        out = report.compare(new_build(), result_fixture(**change))
        assert out["verdict"] == "NOT COMPARABLE" and "no reference" in out["not_comparable_because"][0]
    # A run whose binaries were not proven to be its checkout's build has no known source.
    stale = new_build()
    stale["build"]["identity_ok"] = False
    assert report.compare(stale, old)["verdict"] == "NOT COMPARABLE"
    # A result that never said so (an older simulator: a dirty flag, another revision, no flag) is no proof.
    legacy = result_fixture(run_id="o1")
    legacy["build"].pop("identity_ok")
    legacy["build"].update(commit_dirty=True, binary_reported_revision="different")
    second = result_fixture(run_id="o2")
    second["build"].pop("identity_ok")
    second["build"].update(commit_dirty=True, binary_reported_revision="different")
    out = report.compare(new_build(), [legacy, second])
    assert out["verdict"] == "NOT COMPARABLE"
    assert "does not say that both its binaries are proven" in out["not_comparable_because"][0]
    unproven_sdk = result_fixture()
    unproven_sdk["build"]["binaries"]["sdk"]["verified"] = False
    assert report.compare(new_build(), unproven_sdk)["verdict"] == "NOT COMPARABLE"
    # Repeats must be repeats of one pair of binaries.
    mixed = report.compare(new_build(), [result_fixture(), new_build(run_id="o2")])
    assert "not all made with the same two binaries" in mixed["not_comparable_because"][0]
    # A reference that lacks a step cannot stand for the comparison; a new run that lacks one fails.
    reference_without = result_fixture(run_id="o2", steps=[])
    assert report.compare(new_build(), [old, reference_without])["verdict"] == "NOT COMPARABLE"
    # A new run that failed a check fails the comparison.
    out = report.compare(new_build(**{"pass": False}), two_references())
    assert out["verdict"] == "FAIL" and "did not pass" in report.headline(out)


def test_compare_in_machines_mode_needs_the_same_machines():
    def machines(ids):
        return [{"name": f"validator-{i}", "machine": {"machine_id_sha256": m, "cpu_model": "c",
                                                       "vcpus": 2}} for i, m in enumerate(ids)]
    old = [result_fixture(run_id=f"o{i}", mode="machines", validators=machines(["a", "b"]))
           for i in (1, 2)]
    same = report.compare(new_build(mode="machines", validators=machines(["a", "b"])), old)
    assert same["verdict"] == "PASS"
    other = report.compare(new_build(mode="machines", validators=machines(["a", "z"])), old)
    assert other["verdict"] == "NOT COMPARABLE" and "same machines" in other["not_comparable_because"][0]


def test_compare_failed_proposals_and_unconfirmed_transactions_decide_when_they_appear():
    old = two_references()
    out = report.compare(new_build(chain_end={"failed_proposals": 3, "view_changes": 0}), old)
    assert out["verdict"] == "FAIL" and row(out, "failed proposals")["verdict"] == "worse"
    out = report.compare(new_build(chain_end={"failed_proposals": 0, "view_changes": 1}), old)
    assert out["verdict"] == "FAIL" and row(out, "view changes")["verdict"] == "worse"
    # Transaction completion is judged too: none not confirmed before, two now.
    unconfirmed = new_build()
    unconfirmed["steps"][0]["transactions"].update(confirmed=48, abandoned=2, unconfirmed=2,
                                                   unconfirmed_pct=4.0)
    out = report.compare(unconfirmed, old)
    assert out["verdict"] == "FAIL"
    assert row(out, "transactions not confirmed")["verdict"] == "worse"


def test_compare_fails_when_the_new_run_did_not_send_the_workload():
    """Review rv-521-2, blocker 2: one transaction sent where fifty were asked
    for compared as the fastest of runs. A step with a fixed count must have
    sent it in every run."""

    short = new_build()
    step = short["steps"][0]
    step["transactions"].update(attempted=1, confirmed=1)
    step["workload"] = workload({"transactions": 50}, 1, 1, complete=False, stop_reason="senders_stopped")
    out = report.compare(short, two_references())
    assert out["verdict"] == "FAIL"
    work = row(out, "transactions sent (the workload)")
    assert (work["verdict"], work["old"], work["new"]) == ("different workload", 50, 1)
    assert out["verdict"] == "FAIL" and "a different workload" in report.headline(out)
    # A step with no fixed count (it ends at a block count) is listed, not judged.
    def block_step_run(run_id, count, *, new_bin=False):
        r = new_build(run_id) if new_bin else result_fixture(run_id=run_id)
        r["template"]["content"]["steps"] = [{"name": "transfer-L0", "blocks": 24}]
        r["steps"][0]["transactions"].update(attempted=count, confirmed=count)
        r["steps"][0]["workload"] = workload({"blocks": 24}, count, count)
        return r

    out = report.compare(block_step_run("nb", 25, new_bin=True),
                         [block_step_run("o1", 27), block_step_run("o2", 27)])
    assert row(out, "transactions sent (the workload)")["verdict"] == "info"


def test_compare_says_when_both_sides_ran_the_same_binary_and_carries_the_headlines():
    out = report.compare(result_fixture(run_id="r2"), result_fixture())
    assert out["same_binary"] is True
    text = report.render_compare(out)
    assert "Both sides ran the same binary" in text
    assert "Not the 25-machine baseline" in text                 # the label
    assert "2 of 3 transaction types measured" in text           # the stubs, in the headline
    assert "1 stubbed: fast_payment" in text and "nav_reserve_submit without proof check" in text
    assert report.compare(new_build(), result_fixture())["same_binary"] is False
    # The signature scheme is read from each run's blocks, not assumed to be the old one.
    new_scheme = new_build(chain={"validators": 6, "signature_scheme": "ML-DSA-87"})
    out = report.compare(new_scheme, result_fixture())
    assert (out["new_signature_scheme"], out["old_signature_scheme"]) == ("ML-DSA-87", "ML-DSA-65")
    assert "new ML-DSA-87, old ML-DSA-65" in report.render_compare(out)


def test_an_inconsistent_result_file_is_refused_when_it_is_read_back():
    """Review rv-521-2, blocker 2: counts changed in a copy of a real result,
    its pass flag left as it was, compared as NOT DECIDED with no regression,
    and against two references even as PASS."""

    assert report.result_problems(result_fixture()) == []
    counts = result_fixture()
    counts["steps"][0]["transactions"].update(confirmed=1, abandoned=49, unconfirmed=49,
                                              unconfirmed_pct=98.0)
    assert any("over its limit" in problem for problem in report.result_problems(counts))
    truncated = result_fixture()
    step = truncated["steps"][0]
    step["transactions"].update(attempted=1, confirmed=1)
    step["workload"] = workload({"transactions": 50}, 1, 1, complete=False, stop_reason="senders_stopped")
    problems = report.result_problems(truncated)
    assert any("50 transactions are asked for; this passing run sent 1" in p for p in problems)
    assert any("workload is not complete" in p for p in problems)
    sums = result_fixture()
    sums["steps"][0]["transactions"].update(refused=1)          # 50 confirmed + 1 refused = 51?
    assert any("is not 50 confirmed plus" in p for p in report.result_problems(sums))
    assert report.result_problems(result_fixture(
        **{"pass": False, "checks": [{"id": "C1", "rule": "no stop", "pass": True}]}))
    assert any("says PASS while check C5 failed" in p for p in report.result_problems(
        result_fixture(checks=[{"id": "C5", "rule": "x", "pass": False}])))
    # A run that was compared is held to its comparison: its outcome is the stricter of the two.
    compared = result_fixture(comparison={"verdict": "FAIL", "reference_run_ids": ["o1"], "headline": "x"})
    assert any("give FAIL" in p for p in report.result_problems(compared))
    assert report.result_problems({**compared, "outcome": "FAIL"}) == []
    held = result_fixture(outcome="NOT DECIDED", comparison={
        "verdict": "NOT DECIDED", "reference_run_ids": ["o1", "o2"], "headline": "x"})
    assert report.result_problems(held) == []            # a passing run whose comparison is not decided
    assert report.result_problems(result_fixture(outcome="NOT DECIDED", comparison={
        "verdict": "NOT COMPARABLE", "reference_run_ids": [], "headline": "x"})) == []
    # A run that failed a check and still carries a comparison is FAIL, as the stricter of the two.
    failed_checks_list = copy.deepcopy(result_fixture()["checks"])
    for c in failed_checks_list:
        if c["id"] == "C5":
            c["pass"] = False
    failed_run = result_fixture(**{"pass": False, "outcome": "FAIL"}, checks=failed_checks_list,
                                comparison=held["comparison"])
    assert report.result_problems(failed_run) == []
    assert any("give FAIL" in p for p in report.result_problems({**failed_run, "outcome": "NOT DECIDED"}))
    missing_ids = result_fixture(outcome="NOT DECIDED", comparison={
        "verdict": "NOT DECIDED", "headline": "x"})
    assert any("does not record reference_run_ids" in p for p in report.result_problems(missing_ids))
    assert report.result_problems({"schema": SCHEMA_RESULT}) and report.result_problems("x")


def test_compare_exit_codes_through_the_command(tmp_path, capsys):
    paths = {}
    for name, result in (("old1", result_fixture(run_id="o1")),
                         ("old2", scaled(result_fixture(run_id="o2"), 1.02)),
                         ("same", new_build()), ("slow", scaled(new_build(), 3.0))):
        paths[name] = tmp_path / f"{name}.json"
        paths[name].write_text(json.dumps(result))
    run = lambda *args: cli_main(["compare", *map(str, args)])   # noqa: E731
    assert run(paths["same"], paths["old1"]) == 3                                   # not enough evidence
    assert run(paths["same"], paths["old1"], "--old-repeat", paths["old2"]) == 0    # pass
    assert run(paths["slow"], paths["old1"]) == 1                                   # regression
    bad = tmp_path / "failed.json"
    bad_checks = copy.deepcopy(result_fixture()["checks"])
    bad_checks.append({"id": "C6", "rule": "slow", "pass": False})
    bad.write_text(json.dumps(result_fixture(
        **{"pass": False, "outcome": "FAIL", "checks": bad_checks})))
    assert run(paths["same"], bad) == 4                                             # not comparable
    twice = tmp_path / "twice.json"
    assert run(paths["same"], paths["old1"], "--old-repeat", paths["old1"]) == 4    # one file twice
    # A file that disagrees with itself is no result: refused before any number is read.
    tampered = tmp_path / "tampered.json"
    tampered.write_text(json.dumps(counts_of(result_fixture())))
    assert run(paths["same"], tampered) == 2
    assert "not a consistent result file" in capsys.readouterr().err


def counts_of(result):
    result["steps"][0]["transactions"].update(confirmed=1, abandoned=15, unconfirmed=15,
                                              unconfirmed_pct=30.0)
    return result


def test_run_against_writes_the_comparison_into_the_result_file(tmp_path, monkeypatch):
    """Review rv-521-2, finding 3: `run --against` wrote the ordinary result
    first and only printed the comparison, so a dashboard reading `result.json`
    .pass` could miss a failing comparison."""

    from postfiat_perfsim import cli as cli_module

    seen = {}

    class StubRun:
        run_dir = tmp_path

        def __init__(self, **kwargs):
            seen["binaries"] = kwargs["node_bin"], kwargs["sdk_bin"]

        def execute(self):
            return copy.deepcopy(seen["result"])

        def record_comparison(self, out):
            seen["recorded"] = out

    monkeypatch.setattr(cli_module, "Run", StubRun)
    (tmp_path / "bin").mkdir()
    shutil.copy2("/bin/true", tmp_path / "bin" / "postfiat-node")
    shutil.copy2("/bin/true", tmp_path / "bin" / "postfiat-rpc-sdk")
    old = tmp_path / "old.json"
    old.write_text(json.dumps(result_fixture()))
    command = ["run", "--template", "local-4-smoke", "--bin", str(tmp_path / "bin" / "postfiat-node"),
               "--sdk-bin", str(tmp_path / "bin" / "postfiat-rpc-sdk"), "--out", str(tmp_path),
               "--against", str(old)]
    seen["result"] = scaled(new_build("after"), 3.0)
    monkeypatch.setattr("sys.stdout", open(os.devnull, "w"))
    assert cli_main(command) == 1                         # a regression: the comparison's exit code
    assert seen["recorded"]["verdict"] == "FAIL" and seen["recorded"]["old"] == ["r1"]
    seen["result"] = new_build("after")
    assert cli_main(command) == 3                         # one reference: not enough evidence
    assert seen["recorded"]["verdict"] == "NOT DECIDED"
    del seen["recorded"]
    seen["result"] = new_build("after", **{"pass": False, "outcome": "FAIL", "error": "boom"})
    assert cli_main(command) == 1                         # the run failed: nothing is compared
    assert "recorded" not in seen
    seen["result"] = new_build("after", **{"pass": False, "outcome": "NOT DECIDED", "undecidable": ["C6"]})
    assert cli_main(command) == 3                         # a check could not be decided
    # A reference that is not a consistent result stops the run before it starts.
    seen["result"] = new_build("after")
    bad = tmp_path / "bad.json"
    bad.write_text(json.dumps(counts_of(result_fixture())))
    seen.pop("binaries")
    assert cli_main([*command[:-1], str(bad)]) == 2
    assert "binaries" not in seen


def test_record_comparison_rewrites_the_result_the_summary_and_the_manifest(tmp_path):
    """What `run --against` leaves in the run folder: the comparison's verdict
    and the ids of the runs it was compared with, inside `result.json` itself."""
    run = fake_run(tmp_path, lambda _run: None)
    run.execute()
    after = new_build("after")
    run.record_comparison(report.compare(scaled(after, 3.0), result_fixture()))
    result = json.loads((run.run_dir / "result.json").read_text())
    comparison = result["comparison"]
    assert (comparison["verdict"], comparison["exit_code"], comparison["reference_run_ids"]) == (
        "FAIL", 1, ["r1"])
    assert comparison["regressions"] and "regression" in comparison["headline"]
    assert result["outcome"] == "FAIL"                 # the run itself failed too: no block was made
    assert json.loads((run.run_dir / "comparison.json").read_text())["verdict"] == "FAIL"
    summary = (run.run_dir / "summary.md").read_text()
    assert "Comparison with 1 earlier run(s) (r1): **FAIL**" in summary
    assert "| transfer-L0: time to confirm, median s | 1 | 3 | 200 | 10 | worse |" in summary
    manifest = json.loads((run.run_dir / "manifest.json").read_text())
    assert manifest["comparison"]["verdict"] == "FAIL" and "rows" not in manifest["comparison"]
    assert manifest["outcome"] == "FAIL"


def test_summary_headline_carries_label_types_identity_and_too_few():
    text = report.render_summary(result_fixture())
    assert "**LOCAL run: 6 validators" in text and "Not the 25-machine baseline" in text
    assert "- Result: **PASS** (the run's own checks: PASS)" in text
    assert "- 2 of 3 transaction types measured (1 stubbed: fast_payment; nav_reserve_submit without proof check)" in text
    assert "binary revision `abc12345`, sha256 `sha-old`" in text
    assert "both binaries named by the build record" in text
    assert "signatures: ML-DSA-65 (read from the blocks' votes; benchmark edition 1)" in text
    assert "| 1 / 1.5 / too few / 2 s |" in text
    assert "| 50 sent |" in text
    assert "not capacity" in text and "the sender's pace" in text
    assert "not a simultaneous peak" in text
    stale = result_fixture()
    stale["build"].update(identity_ok=False, identity_problems=["the binary was built from x"])
    assert ("**THE BINARY IS NOT SHOWN TO BE THE CHECKOUT'S BUILD** (the binary was built from x)"
            in report.render_summary(stale))
    stopped = report.render_summary(result_fixture(interrupted="SIGTERM", **{"pass": False}))
    assert "- Result: **INTERRUPTED**" in stopped
    undecided = report.render_summary(result_fixture(**{
        "pass": False, "outcome": "NOT DECIDED", "undecidable": ["C1"],
        "checks": [{"id": "C1", "rule": "no stop", "pass": False, "undecidable": True,
                    "reason": "the clocks"}]}))
    assert ("- Result: **NOT DECIDED** (the run's own checks: FAIL) (undecidable, neither passed nor "
            "failed: C1)") in undecided
    assert "| C1 | no stop | undecidable |" in undecided
    # A result of the first version that was compared is held to its comparison.
    assert report.outcome_of({"pass": True, "comparison": {"verdict": "NOT DECIDED"}}) == "NOT DECIDED"
    assert report.outcome_of({"pass": True, "comparison": {"verdict": "FAIL"}}) == "FAIL"
    assert report.outcome_of({"pass": True}) == "PASS" and report.outcome_of({"pass": False}) == "FAIL"


def test_summary_shows_the_comparison_that_was_recorded_with_the_run():
    out = report.compare(scaled(new_build("r2"), 3.0), result_fixture())
    result = result_fixture(run_id="r2", outcome="FAIL", comparison={
        "verdict": "FAIL", "reference_run_ids": ["r1"], "headline": report.headline(out), "rows": out["rows"]})
    text = report.render_summary(result)
    assert "- Result: **FAIL** (the run's own checks: PASS)" in text
    assert "Comparison with 1 earlier run(s) (r1): **FAIL**" in text
    assert "## Comparison, number by number" in text

# -- templates and the mode guard ---------------------------------------------

def test_the_shipped_templates_are_valid():
    names = {path.stem for path in TEMPLATE_DIR.glob("*.json")}
    assert names == {"default-25", "validators-20", "validators-30", "local-6", "local-4-smoke",
                     "local-4-json-control"}
    sizes = {name: load_template(name)["validators"] for name in names}
    assert (sizes["default-25"], sizes["validators-20"], sizes["validators-30"],
            sizes["local-6"]) == (25, 20, 30, 6)
    steps = {step["name"]: step for step in load_template("default-25")["steps"]}
    assert (steps["transfer-L0"]["senders"], steps["transfer-L0"]["transactions"]) == (1, 50)
    assert (steps["transfer-L1"]["senders"], steps["transfer-L1"]["transactions"]) == (20, 1000)
    assert steps["nav-L0"]["transactions"] == 10
    assert steps["long-run"]["long_run"] is True and steps["long-run"]["max_seconds"] == 3600
    for size in (20, 30):
        assert load_template(f"validators-{size}")["steps"] == load_template("default-25")["steps"]


def test_the_smoke_template_has_no_long_run_check():
    """Review finding S8: a C6 over two medians of six blocks failed from noise."""

    smoke = load_template("local-4-smoke")
    assert not any(step.get("long_run") for step in smoke["steps"]) and "long_run" not in smoke
    control = load_template("local-4-json-control")
    assert control["node"]["storage"] == "json"
    assert next(s for s in control["steps"] if s.get("long_run"))["blocks"] >= 200


def test_a_bare_run_does_not_start_25_validators_on_this_machine():
    """Review finding S12."""

    assert DEFAULT_TEMPLATE == {"local": "local-6", "machines": "default-25"}
    assert load_template(DEFAULT_TEMPLATE["local"])["validators"] == 6
    with pytest.raises(TemplateError, match="meant for MACHINES mode"):
        check_mode(load_template("default-25"), "local", None)
    with pytest.raises(TemplateError, match="meant for LOCAL mode"):
        check_mode(load_template("local-6"), "machines", None)
    check_mode(load_template("default-25"), "local", None, force=True)
    check_mode(load_template("local-6"), "local", None)
    with pytest.raises(TemplateError):
        Run(template=load_template("default-25"), mode="local", validators=None,
            node_bin=Path("/bin/true"), sdk_bin=Path("/bin/true"), out_root=Path("/tmp"))
    # Through the command: refused before any binary is looked for or anything starts.
    assert cli_main(["run", "--template", "default-25", "--bin", "/bin/true",
                     "--sdk-bin", "/bin/true", "--out", "/tmp/never-made"]) == 2


def template(**changes):
    base = {"schema": SCHEMA_TEMPLATE, "name": "t", "validators": 4, "intended_mode": "local",
            "steps": [{"name": "a", "type": "transfer", "senders": 1, "transactions": 2}]}
    base.update(changes)
    return base


def test_template_rules():
    validate_template(template())
    bad = [
        template(schema="other"), template(validators=3), template(steps=[]), template(extra=1),
        template(intended_mode="laptop"), template(long_run={"nonsense": 1}),
        template(steps=[{"name": "a", "type": "transfer", "senders": 0, "transactions": 2}]),
        template(steps=[{"name": "a", "type": "transfer", "senders": 1}]),
        template(steps=[{"name": "a", "type": "nonsense", "senders": 1, "transactions": 1}]),
        template(steps=[{"name": "a", "type": "transfer", "senders": 1, "transactions": 1}] * 2),
        template(steps=[{"name": n, "type": "transfer", "senders": 1, "blocks": 9, "long_run": True}
                        for n in ("a", "b")]),
    ]
    for item in bad:
        with pytest.raises(TemplateError):
            validate_template(item)
    for key in STUBS:
        with pytest.raises(TemplateError, match="no sender yet"):
            validate_template(template(steps=[
                {"name": "a", "type": key, "senders": 1, "transactions": 1}]))


def test_budgets_for_senders_and_the_service_limit():
    assert per_sender_budget({"senders": 20, "transactions": 1000}) == 55
    assert per_sender_budget({"senders": 4, "blocks": 600}) == 650
    assert per_sender_budget({"senders": 20, "max_seconds": 3600}) == 14450
    assert service_limit_seconds(load_template("default-25")) == 900 + 600 + 900 + 600 + 900 + 3600 + 1800
    assert service_limit_seconds(template(node={"max_run_seconds": 77})) == 77



def test_a_bare_run_takes_the_local_template_and_the_run_holds_its_own_ports(tmp_path, monkeypatch):
    """Review rv-521-2 (tests that overstate their coverage): the template a
    bare `run` selects was never captured, and the port test compared an import
    with itself."""

    from postfiat_perfsim import cli as cli_module

    seen = {}

    class Captured(Exception):
        pass

    def capture(**kwargs):
        seen.update(kwargs)
        raise Captured()

    monkeypatch.setattr(cli_module, "Run", capture)
    (tmp_path / "bin").mkdir()
    shutil.copy2("/bin/true", tmp_path / "bin" / "postfiat-node")
    shutil.copy2("/bin/true", tmp_path / "bin" / "postfiat-rpc-sdk")
    for mode, template in (("local", "local-6"), ("machines", "default-25")):
        extra = ["--inventory", str(write_inventory(tmp_path))] if mode == "machines" else []
        with pytest.raises(Captured):
            cli_main(["run", "--mode", mode, "--bin", str(tmp_path / "bin" / "postfiat-node"),
                      "--sdk-bin", str(tmp_path / "bin" / "postfiat-rpc-sdk"), *extra])
        assert seen["template"]["name"] == template and seen["mode"] == mode, mode

    # A LOCAL run reserves a port range when its chain is made, and holds it until it ends.
    node, sdk = fake_build(tmp_path / "binaries")
    runs = [make_run(tmp_path / f"run{index}") for index in (1, 2)]
    for run in runs:
        run.establish_identity()
        run.claim_run_dir()
    chains = [run.make_chain(run.make_hosts()) for run in runs]
    try:
        bases = [chain.p2p_base_port for chain in chains]
        assert bases[0] != bases[1]
        assert all(PORT_RANGE[0] <= base and base + 1000 + 4 < 32768 for base in bases)
        for chain, run in zip(chains, runs):
            assert chain.rpc_port(3) == chain.p2p_base_port + 1003
            assert run.run_dir.name.endswith("-local-4-abc12345")
    finally:
        for run in runs:
            run._ports.release()
    assert runs[0].run_dir != runs[1].run_dir            # two runs, two folders


def write_inventory(folder):
    path = folder / "hosts.json"
    path.write_text(json.dumps(inventory(25)))
    return path


# -- the binaries' identity and the label ----------------------------------------

def fake_build(folder, *, commit="abc12345ffff", **record_changes):
    """Two stand-in binaries (both `sleep`) and the record that `--build` leaves
    beside them: the checkout it built from and the two files' SHA-256."""
    folder.mkdir(parents=True, exist_ok=True)
    shutil.copy2("/bin/sleep", folder / "postfiat-node")
    shutil.copy2("/bin/sleep", folder / "postfiat-rpc-sdk")
    record = {"schema": "postfiat-performance-simulator-build-record-v1", "commit": commit,
              "commit_dirty": False, "branch": "b",
              "checkout_changed_during_the_build": False,
              "node_binary_sha256": sha256_file(folder / "postfiat-node"),
              "sdk_binary_sha256": sha256_file(folder / "postfiat-rpc-sdk"), "built_unix_ms": 1}
    record.update(record_changes)
    (folder / "postfiat-perfsim-build.json").write_text(json.dumps(record))
    return folder / "postfiat-node", folder / "postfiat-rpc-sdk"


def make_run(tmp_path, *, revision=None, commit="abc12345ffff", dirty=False, record=True, **kwargs):
    """A LOCAL run over the stand-in binaries. `revision` is what the node says
    it was built from, `commit` what the checkout is at."""
    binaries = tmp_path / "binaries"
    node, sdk = fake_build(binaries, **{"commit": commit, **kwargs.pop("record_changes", {})})
    if not record:
        (binaries / "postfiat-perfsim-build.json").unlink()
    return Run(template=load_template("local-4-smoke"), mode="local", validators=None,
               node_bin=node, sdk_bin=sdk, out_root=tmp_path,
               identity_probe=lambda _bin: {"revision": revision or commit[:8], "profile": "release"},
               build_info=lambda: {"commit": commit, "commit_dirty": dirty, "branch": "b"},
               log=lambda _message: None, **kwargs)


def test_identity_problems_name_a_stale_binary_and_a_dirty_checkout():
    """Review finding B2."""

    clean = {"commit": "c075082f146d", "commit_dirty": False}
    assert identity_problems(clean, "c075082f") == []
    assert identity_problems(clean, "a1ceaabb") == [
        "the binary was built from a1ceaabb, the checkout is at c075082f1"]
    assert identity_problems({**clean, "commit_dirty": True}, "c075082f") == [
        "the checkout has uncommitted changes to tracked files"]
    assert "no revision" in identity_problems(clean, None)[0]
    assert "no git commit" in identity_problems({"commit": None, "commit_dirty": False}, "abc")[0]


def test_a_run_is_named_after_the_binary_and_refuses_a_binary_that_is_not_the_checkouts(tmp_path):
    good = make_run(tmp_path)
    good.establish_identity()
    good.claim_run_dir()
    assert good.run_id.endswith("-local-4-abc12345") and good.identity["identity_ok"] is True
    assert good.owns_dir is True and good.run_dir.is_dir()
    assert good.identity["binaries"]["node"]["verified"] is True
    assert good.identity["binaries"]["sdk"]["verified"] is True
    assert good.identity["build_record"]["commit"] == "abc12345ffff"
    assert good.build["node_binary_sha256"] == good.identity["binaries"]["node"]["sha256"]
    stale = make_run(tmp_path, revision="0ld0ld00")
    with pytest.raises(IdentityError, match="built from 0ld0ld00"):
        stale.establish_identity()
    assert stale.run_id.endswith("-0ld0ld00")           # named after what would have run
    assert stale.owns_dir is False                      # and it owns no folder yet
    dirty = make_run(tmp_path, dirty=True)
    with pytest.raises(IdentityError, match="uncommitted changes"):
        dirty.establish_identity()
    allowed = make_run(tmp_path, revision="0ld0ld00", allow_mismatch=True)
    allowed.establish_identity()
    assert allowed.label.startswith("THE BINARY IS NOT THE CHECKOUT'S BUILD (the binary was built from 0ld0ld00")
    assert "LOCAL run: 4 validators" in allowed.label
    assert allowed.identity["identity_ok"] is False and allowed.identity["mismatch_allowed"] is True


def test_a_refused_run_starts_nothing_and_still_writes_a_result_that_says_why(tmp_path):
    run = make_run(tmp_path, revision="0ld0ld00")
    result = run.execute()
    assert result["pass"] is False and result["outcome"] == "FAIL" and "IdentityError" in result["error"]
    assert result["build"]["identity_ok"] is False
    assert result["build"]["binary_reported_revision"] == "0ld0ld00"
    assert json.loads((run.run_dir / "result.json").read_text())["label"].startswith("THE BINARY IS NOT")
    assert not (run.run_dir / "hosts").exists() and not (run.run_dir / "run-state.json").exists()
    assert sorted(path.name for path in run.run_dir.iterdir()) == [
        "manifest.json", "result.json", "summary.md", "tx.jsonl"]


def test_the_sdk_must_be_proven_by_a_build_record(tmp_path):
    """Review rv-521-2, finding 7: the node reports the revision it was built
    from, but the SDK, which signs the asset and offer transactions, reports
    nothing, and its hash was recorded without a word about where it came from.
    Only the record `--build` writes proves it; binaries built by hand need
    --allow-mismatch, and their results cannot be compared."""

    hand_built = make_run(tmp_path, record=False)
    with pytest.raises(IdentityError, match="no build record"):
        hand_built.establish_identity()
    assert hand_built.identity["identity_problems"] == [
        "the binaries have no build record beside them (they were built by hand, or by an older "
        "simulator), so the SDK cannot be shown to be the checkout's build: it reports no revision "
        "of its own"]
    assert hand_built.identity["binaries"]["sdk"]["verified"] is False
    allowed = make_run(tmp_path / "allowed", record=False, allow_mismatch=True)
    allowed.establish_identity()
    assert allowed.identity["identity_ok"] is False and allowed.identity["mismatch_allowed"] is True


def test_a_binary_built_again_by_something_else_is_not_the_one_the_record_names(tmp_path):
    run = make_run(tmp_path, record_changes={"sdk_binary_sha256": "0" * 64})
    with pytest.raises(IdentityError, match="sdk binary at .* is not the one the build record names"):
        run.establish_identity()
    assert run.identity["binaries"]["sdk"]["verified"] is False


def test_binaries_built_from_a_modified_checkout_are_refused_after_the_checkout_is_restored(tmp_path):
    """Review rv-521-2, finding 7: the revision is the commit baked into the node
    at build time. A binary built from a modified checkout of that commit passed
    as soon as the checkout was clean again."""

    modified = make_run(tmp_path, record_changes={"commit_dirty": True})
    assert modified.build["commit_dirty"] is False and modified.build["commit"].startswith("abc12345")
    with pytest.raises(IdentityError, match="built from a checkout with uncommitted changes"):
        modified.establish_identity()
    moving = make_run(tmp_path / "moving", record_changes={"checkout_changed_during_the_build": True})
    with pytest.raises(IdentityError, match="checkout changed while the binaries were being built"):
        moving.establish_identity()
    # Built before the last commit: the node's revision need not have changed (it is eight characters).
    earlier = make_run(tmp_path / "earlier", record_changes={"commit": "00000000ffff"})
    with pytest.raises(IdentityError, match="the binaries were built from 00000000"):
        earlier.establish_identity()


def test_build_writes_down_what_it_built_and_a_later_run_reads_it(tmp_path, monkeypatch):
    from postfiat_perfsim.runner import build_binaries, read_build_record, record_problems

    calls = []
    monkeypatch.setattr(runner_module, "subprocess", types.SimpleNamespace(
        run=lambda argv, **_kwargs: calls.append(argv) or types.SimpleNamespace(returncode=0)))
    answers = [{"commit": "abc12345ffff", "commit_dirty": False, "branch": "b"}] * 2
    monkeypatch.setattr(runner_module, "git_build_info", lambda: answers.pop(0))
    node, sdk = fake_build(tmp_path)
    monkeypatch.setattr(runner_module, "default_binary", lambda name: tmp_path / name)
    record = build_binaries()
    assert calls[0][:5] == ["cargo", "build", "--locked", "--release", "-p"]
    assert read_build_record(node) == record
    assert (record["commit"], record["commit_dirty"], record["checkout_changed_during_the_build"]) == (
        "abc12345ffff", False, False)
    assert record["sdk_binary_sha256"] == sha256_file(sdk)
    binaries = {"node": {"path": str(node), "sha256": record["node_binary_sha256"]},
                "sdk": {"path": str(sdk), "sha256": record["sdk_binary_sha256"]}}
    build = {"commit": "abc12345ffff", "commit_dirty": False}
    assert record_problems(build, binaries, record) == []
    assert record_problems(build, binaries, None) == [
        "the binaries have no build record beside them (they were built by hand, or by an older "
        "simulator), so the SDK cannot be shown to be the checkout's build: it reports no revision "
        "of its own"]
    assert record_problems({**build, "commit": "ffffffffff"}, binaries, record) == [
        "the binaries were built from abc12345f, the checkout is at fffffffff"]
    # The run then finds the record beside the binaries and verifies both of them.
    run = Run(template=load_template("local-4-smoke"), mode="local", validators=None,
              node_bin=node, sdk_bin=sdk, out_root=tmp_path / "runs",
              identity_probe=lambda _bin: {"revision": "abc12345", "profile": "release"},
              build_info=lambda: build, log=lambda _message: None)
    run.establish_identity()
    assert run.identity["identity_ok"] is True


def test_label_is_added_to_and_never_replaces_the_fixed_line(tmp_path):
    """Review finding S10."""

    run = make_run(tmp_path, label="signature type X, try 2")
    run.establish_identity()
    assert run.label.startswith("LOCAL run: 4 validators as processes on one machine. Not the 25-machine baseline")
    assert run.label.endswith("signature type X, try 2")
    assert "REHEARSAL" in base_label("machines", 25) and "Not a counted benchmark result" in base_label("machines", 25)


def test_types_table_marks_the_nav_proof_as_measured_without_its_proof_check(tmp_path):
    run = make_run(tmp_path)
    run.steps = [{"type": "transfer"}, {"type": "nav_reserve_submit"}]
    types = run.types_table()
    assert types["transfer"]["status"] == "measured"
    assert types["nav_reserve_submit"]["status"] == "measured_without_proof_check"
    assert types["order_book_swap"]["status"] == "not_in_template"
    assert types["private_payment"]["status"] == "stubbed"
    line = report.types_headline(types)
    assert line.startswith("2 of 8 transaction types measured (5 stubbed:")
    assert "nav_reserve_submit without proof check" in line and "not in this template: order_book_swap" in line


# -- a whole run over real processes: clean-up on every way out -------------------

class FakeChain(Chain):
    """The real `Chain` with the node replaced by `sleep`: real hosts, real
    detached processes under `timeout`, real stop, collect and state file."""

    def create_genesis(self):
        (self.genesis_dir / "validator-0").mkdir(parents=True)
        for name in ("snapshot.tar.gz", "topology.json", "validator-0/validator_keys.json",
                     "faucet_key.json"):
            (self.genesis_dir / name).write_text("{}")
        (self.genesis_dir / "sampler.sh").write_text(SAMPLER_SH)

    def prepare_script(self, index, binary_sha256):
        return f"mkdir -p {self.data_dir(self.hosts[index])}/validator-loop"

    def node_argv(self, index):
        # A service with a child of its own, as the RPC service has.
        return ["sh", "-c", "sleep 600 & wait"]

    def rpc_argv(self, index):
        return ["sleep", "600"]

    def node_env(self, index):
        return {}

    def _wait_ready(self, ready_timeout_s):
        for host in self.hosts:
            Path(self.data_dir(host), "validator-loop", "events.jsonl").write_text(
                json.dumps({"event": "started"}) + "\n")

    def _open_endpoints(self, **_kwargs):
        self._endpoints = ["127.0.0.1:1"] * self.count


class FakeRun(Run):
    def end_state(self):
        return {"height": 0, "heights": [0] * self.validators, "heights_equal": True,
                "state_roots_equal": True, "distinct_state_roots": 1, "state_root": "r"}

    def read_blocks(self, tip, **_kwargs):
        pass


def fake_chain(run, hosts):
    return FakeChain(hosts=hosts, node_bin=Path("/bin/sleep"), run_dir=run.run_dir,
                     chain_id="fake", settings=NodeSettings(sample_interval_s=0.2),
                     p2p_base_port=1, rpc_base_port=2, service_limit_s=300)


def fake_run(tmp_path, steps_runner):
    node, sdk = fake_build(tmp_path / "binaries")
    return FakeRun(template=load_template("local-4-smoke"), mode="local", validators=None,
                   node_bin=node, sdk_bin=sdk, out_root=tmp_path,
                   identity_probe=lambda _bin: {"revision": "abc12345", "profile": "release"},
                   build_info=lambda: {"commit": "abc12345ffff", "commit_dirty": False, "branch": "b"},
                   log=lambda _message: None, chain_factory=fake_chain, steps_runner=steps_runner)


def processes_of(folder) -> list[str]:
    """Every live process of the services a run started under `folder`: the
    members of the session of each pid file the run wrote."""

    found = []
    for pid_file in Path(folder).rglob("*.pid"):
        session = pid_file.read_text().strip()
        if session.isdigit():
            out = subprocess.run(["ps", "-o", "pid=,args=", "-s", session], capture_output=True,
                                 text=True).stdout
            found += [line.strip() for line in out.splitlines() if line.strip()]
    return found


def test_a_run_that_ends_normally_stops_everything_and_deletes_its_keys(tmp_path):
    seen = {}

    def steps(run):
        seen["running"] = len(processes_of(run.run_dir / "hosts"))
        run.chain.start_samplers()
        time.sleep(0.6)

    run = fake_run(tmp_path, steps)
    result = run.execute()
    assert seen["running"] >= 8                            # 4 validators, 2 services each
    assert processes_of(run.run_dir) == []
    assert result["error"] is None and result["interrupted"] is None
    assert result["clean_up"] == {"problems": [], "hosts_not_cleaned": []}
    assert result["build"]["binary_reported_revision"] == "abc12345"
    assert result["build"]["binaries"]["sdk"]["sha256"] == result["build"]["sdk_binary_sha256"]
    assert result["chain"]["service_limit_s"] == 300
    assert all(v["samples"] > 0 for v in result["validators"])
    # The fake chain made no block, so the run cannot pass; what matters here is the record.
    assert result["pass"] is False and result["outcome"] == "FAIL"
    assert (run.run_dir / "run-state.json").is_file() and (run.run_dir / "summary.md").is_file()
    assert not (run.run_dir / "genesis" / "faucet_key.json").exists()
    assert not (run.run_dir / "genesis" / "validator-0" / "validator_keys.json").exists()
    assert not list(run.run_dir.rglob("validator_keys.json"))
    # Every service it started was stopped, so nothing is left to stop from the folder.
    state = json.loads((run.run_dir / "run-state.json").read_text())
    assert state["schema"] == "postfiat-performance-simulator-run-state-v3"
    assert all(entry["services"] == [] for entry in state["hosts"])


def test_a_run_that_fails_in_a_step_stops_everything_and_writes_the_error(tmp_path):
    def steps(run):
        raise RuntimeError("the sender broke")

    run = fake_run(tmp_path, steps)
    result = run.execute()
    assert processes_of(run.run_dir) == []
    assert result["error"] == "RuntimeError: the sender broke" and result["pass"] is False
    assert json.loads((run.run_dir / "result.json").read_text())["error"] == result["error"]
    assert result["outcome"] == "FAIL"


class FakeClock:
    """A clock that stands still, or moves when told to."""

    def __init__(self, moments):
        self.moments = list(moments)

    def now(self, _tz=None):
        return self.moments.pop(0) if len(self.moments) > 1 else self.moments[0]

    fromtimestamp = staticmethod(dt.datetime.fromtimestamp)


def test_two_runs_of_one_second_never_share_a_folder(tmp_path, monkeypatch):
    """Review rv-521-2, blocker 1 (its local half): two runs begun in the same
    UTC second had one name. The second could not make the folder, and its error
    handler wrote its result into the first run's folder and deleted that run's
    signing files. A run owns a folder only once it has made it, and a second
    run of the same second takes the next second's name."""

    first_second = dt.datetime(2026, 12, 5, 0, 0, 0, tzinfo=dt.timezone.utc)
    next_second = first_second + dt.timedelta(seconds=1)
    clock = FakeClock([first_second] * 4 + [next_second])
    monkeypatch.setattr(runner_module, "dt", types.SimpleNamespace(datetime=clock, timezone=dt.timezone))
    monkeypatch.setattr(runner_module, "wait_for_next_second", lambda: None, raising=False)

    first = make_run(tmp_path)
    first.establish_identity()
    if hasattr(first, "claim_run_dir"):                   # the folder is made by the run itself
        first.claim_run_dir()
    else:
        first.run_dir.mkdir()
    assert first.run_id == "20261205T000000Z-local-4-abc12345"
    # What a running run keeps in its folder while it works.
    (first.run_dir / "genesis").mkdir()
    (first.run_dir / "genesis" / "faucet_key.json").write_text("the first run's key")
    (first.run_dir / "client" / "wallets").mkdir(parents=True)
    (first.run_dir / "client" / "wallets" / "w.seed").write_text("the first run's seed")
    (first.run_dir / "result.json").write_text("the first run's result")
    (first.run_dir / "summary.md").write_text("the first run's summary")

    second = make_run(tmp_path, dirty=True)               # refused before it starts anything
    result = second.execute()
    assert "IdentityError" in result["error"] and result["outcome"] == "FAIL"
    assert second.run_dir != first.run_dir
    assert second.run_id == "20261205T000001Z-local-4-abc12345"
    assert json.loads((second.run_dir / "result.json").read_text())["run_id"] == second.run_id
    # The first run's folder is as it was.
    assert (first.run_dir / "result.json").read_text() == "the first run's result"
    assert (first.run_dir / "summary.md").read_text() == "the first run's summary"
    assert (first.run_dir / "genesis" / "faucet_key.json").read_text() == "the first run's key"
    assert (first.run_dir / "client" / "wallets" / "w.seed").read_text() == "the first run's seed"
    assert sorted(path.name for path in first.run_dir.iterdir()) == [
        "client", "genesis", "result.json", "summary.md"]


KILL_DRIVER = textwrap.dedent("""
    import sys, time
    sys.path.insert(0, {tests!r}); sys.path.insert(0, {python!r})
    from pathlib import Path
    import test_performance_simulator as t

    def steps(run):
        run.chain.start_samplers()
        run.steps.append({{"step": "s", "type": "transfer", "senders": 1, "started_unix_ms": 1,
                          "ended_unix_ms": 2, "long_run": False}})
        Path({out!r}, "READY").write_text(str(run.run_dir))
        time.sleep(600)

    result = t.fake_run(Path({out!r}), steps).execute()
    sys.exit(130 if result.get("interrupted") else 0)
""")


@pytest.mark.parametrize("signal_number", [signal.SIGTERM, signal.SIGINT, signal.SIGHUP])
def test_killing_the_command_stops_every_process_and_leaves_an_interrupted_result(
        tmp_path, signal_number):
    """Review finding B5: SIGTERM left every validator running and no result;
    Ctrl-C left no result. The command is started for real and killed."""

    driver = tmp_path / "driver.py"
    driver.write_text(KILL_DRIVER.format(tests=str(Path(__file__).parent),
                                         python=str(ROOT / "python"), out=str(tmp_path)))
    command = subprocess.Popen([sys.executable, str(driver)], start_new_session=True)
    try:
        ready = tmp_path / "READY"
        deadline = time.monotonic() + 60
        while not ready.exists() and time.monotonic() < deadline:
            time.sleep(0.1)
        run_dir = Path(ready.read_text())
        before = processes_of(run_dir / "hosts")
        assert len(before) >= 12, before                  # node, its child, rpc, sampler per validator
        os.kill(command.pid, signal_number)
        assert command.wait(timeout=120) == 130
    finally:
        if command.poll() is None:
            command.kill()
    assert processes_of(run_dir) == []
    result = json.loads((run_dir / "result.json").read_text())
    assert result["interrupted"] == signal.Signals(signal_number).name
    assert result["pass"] is False and result["outcome"] == "INTERRUPTED"
    assert "interrupted by" in result["error"]
    assert [s["name"] for s in result["steps"]] == ["s"]          # what had been done is recorded
    assert result["clean_up"]["hosts_not_cleaned"] == []
    assert "INTERRUPTED" in (run_dir / "summary.md").read_text()
    state = json.loads((run_dir / "run-state.json").read_text())
    assert all(entry["services"] == [] for entry in state["hosts"])   # nothing left to stop


def test_stop_ends_a_run_from_its_folder_alone_after_a_kill_9(tmp_path):
    """kill -9 cannot be handled. The services outlive the command; `stop RUN`
    ends them, and each also runs under `timeout` so it ends by itself."""

    driver = tmp_path / "driver.py"
    driver.write_text(KILL_DRIVER.format(tests=str(Path(__file__).parent),
                                         python=str(ROOT / "python"), out=str(tmp_path)))
    command = subprocess.Popen([sys.executable, str(driver)], start_new_session=True)
    ready = tmp_path / "READY"
    deadline = time.monotonic() + 60
    while not ready.exists() and time.monotonic() < deadline:
        time.sleep(0.1)
    run_dir = Path(ready.read_text())
    os.kill(command.pid, signal.SIGKILL)
    command.wait(timeout=30)
    left = processes_of(run_dir / "hosts")
    assert len(left) >= 12
    assert any("timeout -k 30 300" in line for line in left)       # the bound that needs nobody
    # The state file, written as the run went, names every service the dead command left.
    state = json.loads((run_dir / "run-state.json").read_text())
    assert [entry["services"] for entry in state["hosts"]] == [["node", "rpc", "sampler"]] * 4
    assert all(entry["created"] for entry in state["hosts"])
    assert cli_main(["stop", str(run_dir)]) == 0
    assert processes_of(run_dir) == []



# -- hosts, the inventory and MACHINES mode's commands --------------------------

class Recorder:
    """Stands in for `subprocess.run`: records every command, runs none. A host
    whose address is in `dead` never answers."""

    def __init__(self, stdout="", returncode=0, dead=()):
        self.commands = []
        self.stdout = stdout
        self.returncode = returncode
        self.dead = set(dead)

    def __call__(self, argv, *, timeout, input_text=None):
        self.commands.append(list(argv))
        if any(address in " ".join(argv) for address in self.dead):
            raise subprocess.TimeoutExpired(argv, timeout)
        return subprocess.CompletedProcess(argv, self.returncode, self.stdout, "boom")


KEY = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIExampleKey"
ADDRESSES = [f"203.0.113.{10 + index}" for index in range(25)]


def inventory(count=3, **top):
    hosts = [{"name": f"m{i}", "address": ADDRESSES[i], "host_key": f"{KEY}{i}",
              "provider": "p", "place": "fra", "cpu_class": "shared", "vcpus": 2, "memory_gb": 4}
             for i in range(count)]
    return {"schema": SCHEMA_INVENTORY, "hosts": hosts, **top}


def test_inventory_takes_the_first_n_hosts_in_order():
    parsed = parse_inventory(inventory(5, ssh={"user": "bench", "port": 2222}))
    assert [h["name"] for h in parsed.first(3)] == ["m0", "m1", "m2"]
    assert parsed.remote_dir == "/var/tmp/postfiat-perfsim"
    with pytest.raises(InventoryError, match="5 hosts"):
        parsed.first(6)


def test_inventory_rules():
    one = {"name": "a", "address": "1.1.1.1", "host_key": KEY}
    bad = [
        {"schema": "x", "hosts": []}, inventory(0), inventory(2, extra=1),
        inventory(2, ssh={"password": "x"}), inventory(2, remote_dir="/"),
        inventory(2, remote_dir="relative"),
        inventory(2, ssh={"options": ["StrictHostKeyChecking=no"]}),
        inventory(2, ssh={"options": ["UserKnownHostsFile=/dev/null"]}),
        {"schema": SCHEMA_INVENTORY, "hosts": [one, one]},
        {"schema": SCHEMA_INVENTORY, "hosts": [one, {**one, "name": "b", "address": "1.1.1.2"}]},
        {"schema": SCHEMA_INVENTORY, "hosts": [{**one, "name": "a; rm -rf /"}]},
        {"schema": SCHEMA_INVENTORY, "hosts": [{**one, "secret": "x"}]},
        {"schema": SCHEMA_INVENTORY, "hosts": [{"name": "a", "address": "1.1.1.1"}]},
        {"schema": SCHEMA_INVENTORY, "hosts": [{**one, "host_key": "not a key"}]},
        {"schema": SCHEMA_INVENTORY, "hosts": [{**one, "host_key": "ssh-ed25519 AAA; rm -rf /"}]},
    ]
    for item in bad:
        with pytest.raises(InventoryError):
            parse_inventory(item)
    with pytest.raises(InventoryError, match="host key is listed twice"):
        parse_inventory({"schema": SCHEMA_INVENTORY,
                         "hosts": [one, {**one, "name": "b", "address": "1.1.1.2"}]})


def test_the_peer_address_is_checked_before_it_goes_into_a_shell_command():
    """Review rv-521-2, finding 5: the optional `p2p_address` went into a shell
    command on every other host as it was."""
    one = {"name": "a", "address": "1.1.1.1", "host_key": KEY}
    for peer in ("10.0.0.5", "node-1.internal", "fd00::1"):
        parse_inventory({"schema": SCHEMA_INVENTORY, "hosts": [{**one, "p2p_address": peer}]})
    for peer in ("box; rm -rf /", "127.0.0.1 22", "$(hostname)", "", "`id`", "a|b", "a&b", "-x", "[::1]"):
        with pytest.raises(InventoryError, match="`p2p_address` must be a host name or an IP address"):
            parse_inventory({"schema": SCHEMA_INVENTORY, "hosts": [{**one, "p2p_address": peer}]})


def test_the_example_inventory_in_the_repository_is_valid():
    example = ROOT / "benchmarks" / "performance-simulator" / "inventory.example.json"
    parsed = parse_inventory(json.loads(example.read_text()))
    assert len(parsed.hosts) >= 25
    # Documentation addresses only (RFC 5737): no real machine is named.
    assert all(h["address"].startswith(("192.0.2.", "198.51.100.", "203.0.113."))
               for h in parsed.hosts)


def machines_chain(count=3, runner=None, **inventory_top):
    parsed = parse_inventory(inventory(count, ssh={"user": "bench", "port": 2222,
                                                    "identity_file": "/keys/bench"},
                                       **inventory_top))
    hosts = ssh_hosts(parsed, count, "RUN", runner=runner or Recorder(),
                      known_hosts_file="/runs/RUN/known_hosts")
    chain = Chain(hosts=hosts, node_bin=Path("/build/postfiat-node"), run_dir=Path("/runs/RUN"),
                  chain_id="postfiat-perfsim-run", settings=NodeSettings(),
                  p2p_base_port=parsed.p2p_base_port, rpc_base_port=parsed.rpc_base_port,
                  service_limit_s=9300)
    return chain, hosts


def test_host_keys_are_pinned_from_the_inventory():
    """Review finding S5: `accept-new` trusted the first key seen."""

    parsed = parse_inventory(inventory(2, ssh={"port": 2222}))
    assert known_hosts_text(parsed, 2) == (
        f"[203.0.113.10]:2222 {KEY}0\n[203.0.113.11]:2222 {KEY}1\n")
    assert known_hosts_text(parse_inventory(inventory(1)), 1) == f"203.0.113.10 {KEY}0\n"
    _, hosts = machines_chain()
    argv = hosts[1].argv_for("echo 'a b' > x")
    assert argv[0] == "ssh" and argv[-2] == "bench@203.0.113.11"
    assert "StrictHostKeyChecking=yes" in argv and "StrictHostKeyChecking=accept-new" not in argv
    assert "UserKnownHostsFile=/runs/RUN/known_hosts" in argv and "BatchMode=yes" in argv
    assert argv[argv.index("-p") + 1] == "2222" and argv[argv.index("-i") + 1] == "/keys/bench"
    assert argv[-1] == "bash -c 'echo '\"'\"'a b'\"'\"' > x'"
    scp = hosts[1].scp_argv("local", "bench@203.0.113.11:/remote")
    assert scp[:3] == ["scp", "-q", "-p"] and scp[scp.index("-P") + 1] == "2222"
    assert "StrictHostKeyChecking=yes" in scp
    tunnel = hosts[1].tunnel_argv(31001, 27651)
    assert "-N" in tunnel and tunnel[tunnel.index("-L") + 1] == "127.0.0.1:31001:127.0.0.1:27651"
    assert "StrictHostKeyChecking=yes" in tunnel


def test_the_ssh_clients_trust_no_host_key_but_the_runs_pin():
    """Review rv-521-2, finding 5: ssh, scp and the forwards used strict checking
    and the run's known-hosts file, and still consulted the system's trusted
    hosts, and could have reused a connection made outside the run. The real
    ssh is asked what it will do (`ssh -G` prints its settings and connects to
    nothing)."""
    if shutil.which("ssh") is None:
        pytest.skip("no ssh client on this machine")
    _, hosts = machines_chain(2)
    argv = hosts[1].argv_for("true")
    answer = subprocess.run(["ssh", "-G", *argv[1:-1]], capture_output=True, text=True)
    assert answer.returncode == 0, answer.stderr
    settings = dict(line.split(" ", 1) for line in answer.stdout.splitlines() if " " in line)
    assert settings["stricthostkeychecking"] == "true"
    assert settings["userknownhostsfile"] == "/runs/RUN/known_hosts"      # the run's pin, and only it
    assert settings["globalknownhostsfile"] == "/dev/null"                # no system-wide trust
    assert settings.get("knownhostscommand", "none") == "none"
    assert settings["verifyhostkeydns"] == "false"
    assert settings["controlmaster"] in ("false", "no")                  # no connection made elsewhere is reused
    assert settings.get("controlpath", "none") == "none"
    assert settings["controlpersist"] in ("no", "false", "0")
    for command in (hosts[1].scp_argv("a", "b"), hosts[1].tunnel_argv(31001, 27651)):
        assert command[command.index("-F") + 1] == "/dev/null"            # no config file adds a source either
        assert "GlobalKnownHostsFile=/dev/null" in command
        assert "ControlPath=none" in command and "ControlMaster=no" in command
        assert f"UserKnownHostsFile={hosts[1].known_hosts_file}" in command
    # An inventory cannot add a source of trust or a reused connection beside the pin.
    for option in ("StrictHostKeyChecking=no", "UserKnownHostsFile=/dev/null",
                   "GlobalKnownHostsFile=/etc/ssh/ssh_known_hosts", "KnownHostsCommand=ssh-keyscan %H",
                   "HostKeyAlias=box", "VerifyHostKeyDNS=yes",
                   "ControlMaster=auto", "ControlPath=/tmp/sock", "ControlPersist=10m"):
        with pytest.raises(InventoryError, match="not allowed in `ssh.options`"):
            parse_inventory(inventory(2, ssh={"options": [option]}))
    with pytest.raises(InventoryError, match="`Name=value` strings"):
        parse_inventory(inventory(2, ssh={"options": ["BatchMode"]}))
    parse_inventory(inventory(2, ssh={"options": ["ServerAliveInterval=5", "ProxyJump=bastion"]}))


class LabHost:
    """A real sshd of this test's own, on a loopback port of this machine, with a host key
    made for the occasion: the real ssh, scp and a forward meet a real server."""

    def __init__(self, folder):
        self.folder = folder
        self.sshd = None
        self.port = None

    def start(self):
        import getpass
        if shutil.which("sshd") is None and not Path("/usr/sbin/sshd").is_file():
            pytest.skip("no sshd on this machine")
        if shutil.which("ssh-keygen") is None or shutil.which("ssh") is None:
            pytest.skip("no ssh client on this machine")
        sshd = shutil.which("sshd") or "/usr/sbin/sshd"
        folder = self.folder
        (folder / "ssh").mkdir(parents=True)
        for name, comment in (("host_key", "lab host"), ("ssh/id_lab", "lab client")):
            subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-C", comment,
                            "-f", str(folder / name)], check=True)
        self.user = getpass.getuser()
        public = (folder / "host_key.pub").read_text().split()
        self.right_pin = f"{public[0]} {public[1]}"
        self.wrong_pin = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAnotherKeyAltogether000000"
        (folder / "ssh" / "authorized_keys").write_text((folder / "ssh" / "id_lab.pub").read_text())
        self.port = chain_module.free_port(39000, 41000)
        config = folder / "sshd_config"
        config.write_text(
            f"Port {self.port}\nListenAddress 127.0.0.1\nHostKey {folder / 'host_key'}\n"
            f"PidFile {folder / 'sshd.pid'}\nAuthorizedKeysFile {folder / 'ssh' / 'authorized_keys'}\n"
            "PasswordAuthentication no\nKbdInteractiveAuthentication no\nPubkeyAuthentication yes\n"
            f"UsePAM no\nStrictModes no\nAllowUsers {self.user}\n"
            # scp speaks SFTP: every usual image has this subsystem.
            "Subsystem sftp internal-sftp\n")
        self.sshd = subprocess.Popen([sshd, "-D", "-f", str(config), "-E", str(folder / "sshd.log")])
        deadline = time.monotonic() + 15
        while time.monotonic() < deadline and chain_module.ports_free([self.port]):
            time.sleep(0.1)                        # until the port is taken: the server listens
        if self.sshd.poll() is not None or chain_module.ports_free([self.port]):
            self.stop()
            log = folder / "sshd.log"
            pytest.skip("sshd does not start for this user here: "
                        + (log.read_text()[-160:] if log.exists() else "it left at once"))

    def stop(self):
        if self.sshd is not None and self.sshd.poll() is None:
            self.sshd.terminate()
            self.sshd.wait(timeout=10)

    def host(self, pin, known_hosts_file, options=()):
        parsed = parse_inventory({"schema": SCHEMA_INVENTORY, "remote_dir": str(self.folder / "remote"),
                                  "ssh": {"user": self.user, "identity_file": str(self.folder / "ssh" / "id_lab"),
                                          "options": list(options)},
                                  "hosts": [{"name": "lab", "address": "127.0.0.1", "port": self.port,
                                             "host_key": pin}]})
        Path(known_hosts_file).parent.mkdir(parents=True, exist_ok=True)
        Path(known_hosts_file).write_text(known_hosts_text(parsed, 1))
        return ssh_hosts(parsed, 1, "RUN", known_hosts_file=str(known_hosts_file))[0]


def test_a_wrong_pin_is_refused_by_the_real_ssh_scp_and_forward(tmp_path):
    """Review rv-521-2, finding 5, asked for before a machine rehearsal: an
    incorrect inventory pin against an otherwise trusted key. A private sshd of
    this test's own is reached with the real clients, once with the right pin
    and once with a wrong one."""
    lab = LabHost(tmp_path)
    lab.start()
    try:
        runs = tmp_path / "runs"
        right = lab.host(lab.right_pin, runs / "right" / "known_hosts")
        assert right.sh("echo ran on $(id -un)").strip() == f"ran on {right.user}"
        right.put(tmp_path / "sshd_config", f"{lab.folder}/ssh/arrived")
        assert (lab.folder / "ssh" / "arrived").is_file()
        (lab.folder / "ssh" / "arrived").unlink()
        right.get(f"{lab.folder}/sshd_config", tmp_path / "fetched")
        assert (tmp_path / "fetched").is_file()
        # The same host under a wrong pin: no command runs, no file travels, no forward comes up.
        wrong = lab.host(lab.wrong_pin, runs / "wrong" / "known_hosts")
        with pytest.raises(HostError, match="(?i)host key verification failed"):
            wrong.sh(f"touch {lab.folder / 'RAN'}")
        assert not (lab.folder / "RAN").exists()
        with pytest.raises(HostError):
            wrong.put(tmp_path / "sshd_config", f"{lab.folder}/ssh/arrived")
        assert not (lab.folder / "ssh" / "arrived").exists()
        tunnel = subprocess.Popen(wrong.tunnel_argv(chain_module.free_port(31500, 32000), lab.port),
                                  stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
        try:
            _, stderr = tunnel.communicate(timeout=20)
            assert tunnel.returncode != 0 and b"Host key verification failed" in stderr
        finally:
            if tunnel.poll() is None:
                tunnel.kill()
        # What the first version still allowed: the machine's true key held in a second, system-wide
        # trusted file made the wrong pin pass. The run's pin is now the only source of trust.
        elsewhere = tmp_path / "elsewhere"
        elsewhere.mkdir()
        trusted = elsewhere / "known_hosts.right"
        trusted.parent.joinpath("runs").mkdir()
        trusted.write_text(known_hosts_text(parse_inventory(
            {"schema": SCHEMA_INVENTORY, "hosts": [{"name": "lab", "address": "127.0.0.1",
                                                    "port": lab.port, "host_key": lab.right_pin}]}), 1))
        run_file = elsewhere / "known_hosts.wrong"
        run_file.write_text(known_hosts_text(parse_inventory(
            {"schema": SCHEMA_INVENTORY, "hosts": [{"name": "lab", "address": "127.0.0.1",
                                                    "port": lab.port, "host_key": lab.wrong_pin}]}), 1))
        identity = str(lab.folder / "ssh" / "id_lab")
        base = ["-F", "/dev/null", "-o", "BatchMode=yes", "-o", "StrictHostKeyChecking=yes",
                "-o", f"UserKnownHostsFile={run_file}", "-i", identity]
        first_version = subprocess.run(
            ["ssh", *base, "-o", f"GlobalKnownHostsFile={trusted}", "-p", str(lab.port), right.target,
             f"touch {lab.folder / 'RAN_FIRST_VERSION'}"], capture_output=True, text=True, timeout=20)
        assert first_version.returncode == 0 and (lab.folder / "RAN_FIRST_VERSION").exists()
        with_trust_elsewhere = subprocess.run(
            ["ssh", *base, "-o", "GlobalKnownHostsFile=/dev/null", "-o", "ControlMaster=no", "-o",
             "ControlPath=none", "-o", "ControlPersist=no", "-p", str(lab.port), right.target,
             f"touch {lab.folder / 'RAN_NOW'}"], capture_output=True, text=True, timeout=20)
        assert with_trust_elsewhere.returncode != 0
        assert not (lab.folder / "RAN_NOW").exists()
    finally:
        lab.stop()


def fact(machine, **changes):
    base = {"machine_id_sha256": machine, "node_processes": 0, "missing_tools": "none",
            "work_dir_entries": "absent", "free_kb": 9_000_000, "ports_in_use": 0}
    base.update(changes)
    return base


def test_preflight_refuses_hosts_that_are_not_distinct_empty_reachable_and_expected():
    """Review finding S5."""

    _, hosts = machines_chain(4)
    assert preflight_problems(hosts, [fact("a"), fact("b"), fact("c"), fact("d")]) == []
    same = preflight_problems(hosts, [fact("a"), fact("b"), fact("a"), fact("d")])
    assert same == ["validator-2 and validator-0 are the same machine (machine id hash a): "
                    "one validator per machine"]
    busy = preflight_problems(hosts, [fact("a", node_processes=6), fact("b"), fact("c"), fact("d")])
    assert "6 postfiat-node process(es) already run there" in busy[0]
    assert "not reachable" in preflight_problems(hosts, [fact("a"), {}, fact("c"), fact("d")])[0]
    assert "not empty" in preflight_problems(
        hosts, [fact("a", work_dir_entries=3), fact("b"), fact("c"), fact("d")])[0]
    assert "missing tools:  timeout" in preflight_problems(
        hosts, [fact("a", missing_tools=" timeout"), fact("b"), fact("c"), fact("d")])[0]
    assert "already in use" in preflight_problems(
        hosts, [fact("a", ports_in_use=1), fact("b"), fact("c"), fact("d")])[0]
    assert "KB free" in preflight_problems(
        hosts, [fact("a", free_kb=10), fact("b"), fact("c"), fact("d")])[0]
    hosts[3].facts["expected_machine_id_sha256"] = "zzz"
    wrong = preflight_problems(hosts, [fact("a"), fact("b"), fact("c"), fact("d")])
    assert "not the machine the inventory names" in wrong[0]


def test_preflight_refuses_a_host_whose_probes_did_not_all_answer():
    """Review rv-521-2, finding 5: a fact object holding only a machine id
    passed. A probe that did not answer is not a clean answer."""

    _, hosts = machines_chain(2)
    assert preflight_problems([hosts[0]], [{"machine_id_sha256": "abc"}]) == [
        "validator-0: the preflight could not read node_processes, missing_tools, work_dir_entries, "
        "free_kb, ports_in_use (a probe that did not answer is not a clean answer)"]
    assert preflight_problems([hosts[0]], [fact("a")]) == []
    assert "could not read free_kb" in preflight_problems([hosts[0]], [fact("a", free_kb=None)])[0]
    assert "no tool there lists the listening ports" in preflight_problems(
        [hosts[0]], [fact("a", ports_in_use="unknown")])[0]
    assert "cannot be read" in preflight_problems(
        [hosts[0]], [fact("a", work_dir_entries="unreadable")])[0]
    assert "could not be counted" in preflight_problems(
        [hosts[0]], [fact("a", node_processes="unknown")])[0]


def test_preflight_script_is_read_only_and_reads_real_facts(tmp_path):
    host = LocalHost(name="v", address="127.0.0.1",
                     work_dir=str(tmp_path / "not-made-yet" / "validator-0"))
    script = host.preflight_script([1, 2])
    assert not any(word in script for word in ("rm -", "mkdir", "kill ", "tee ", ">>"))
    assert set(re.findall(r">\s*[^\s;)\"']+", script)) <= {">/dev/null", ">&1"}   # no file is written
    facts = parse_facts(host.sh(script))
    assert len(facts["machine_id_sha256"]) == 16
    assert facts["work_dir_entries"] == "absent"                    # the run's folder is not there yet
    # So free disk is read on the nearest folder above it that exists.
    assert facts["disk_probe_dir"] == str(tmp_path) and facts["free_kb"] > 0
    assert facts["missing_tools"] == "none"
    assert isinstance(facts["node_processes"], int) and facts["ports_in_use"] == 0
    assert facts["ports_tool"] in ("ss", "netstat")
    (tmp_path / "not-made-yet" / "validator-0").mkdir(parents=True)
    assert parse_facts(host.sh(script))["work_dir_entries"] == 0
    (tmp_path / "not-made-yet" / "validator-0" / "x").write_text("left over")
    assert parse_facts(host.sh(script))["work_dir_entries"] == 1


def test_chain_preflight_asks_every_host_before_anything_is_copied():
    recorder = Recorder(stdout="machine_id_sha256=same\nnode_processes=0\nwork_dir_entries=absent\n"
                               "free_kb=9000000\nports_in_use=0\nmissing_tools=none\n")
    chain, _ = machines_chain(runner=recorder)
    problems = chain.preflight(parallel=1)
    assert len(problems) == 2 and all("same machine" in p for p in problems)
    assert all(c[0] == "ssh" for c in recorder.commands) and len(recorder.commands) == 3
    assert all("machine_id_sha256" in " ".join(c) for c in recorder.commands)   # and nothing else was sent


def test_a_command_that_hangs_is_a_failed_command_not_an_escape():
    """Review finding B6: `subprocess.TimeoutExpired` left `Host.sh` even with check=False."""

    _, hosts = machines_chain(runner=Recorder(dead={ADDRESSES[0]}))
    assert hosts[0].sh("true", check=False) == ""
    with pytest.raises(HostError, match="did not finish"):
        hosts[0].sh("true")
    with pytest.raises(HostError, match="did not finish"):
        hosts[0].put(Path("a"), "b")
    assert hosts[0].get("a", Path("/tmp/perfsim-never/x"), check=False) is False
    assert hosts[0].alive("node") is False
    assert hosts[0].clock_offset_ms(tries=1)["offset_ms"] is None


def test_one_dead_machine_costs_its_own_clean_up_and_nothing_else(tmp_path):
    """Review finding B6: one hung SSH call skipped stop, collect and remove on every host."""

    recorder = Recorder(dead={ADDRESSES[1]})
    chain, hosts = machines_chain(4, runner=recorder)
    chain.created = [True] * 4
    chain.started = [["sampler", "rpc", "node"] for _ in hosts]
    chain._started = True
    report_ = chain.clean_up(tmp_path, remove_remote=True)
    assert report_["hosts_not_cleaned"] == ["validator-1"]
    assert {p["host"] for p in report_["problems"]} == {"validator-1"}
    phases = {p["phase"] for p in report_["problems"]}
    assert {"stop sampler", "stop rpc", "stop node", "kill node", "remove the run's folder"} <= phases
    for index in (0, 2, 3):
        address = f"bench@{ADDRESSES[index]}"
        mine = [" ".join(c) for c in recorder.commands if address in " ".join(c)]
        assert any("kill -TERM" in c and "node.pid" in c for c in mine)
        assert any("kill -KILL" in c and "node.pid" in c for c in mine)
        assert any(c.startswith("scp") and "loop-events.jsonl" in c for c in mine)
        assert any("rm -rf -- /var/tmp/postfiat-perfsim/RUN/validator-" in c for c in mine)
    # The KILL is followed by a check that nothing of the session is left: a host
    # where something survives it says so, and is not reported clean.
    class Survives(Recorder):
        def __call__(self, argv, *, timeout, input_text=None):
            if "kill -KILL" in " ".join(argv):
                self.commands.append(list(argv))
                return subprocess.CompletedProcess(argv, 1, "", "still running: 418 sleep 300")
            return super().__call__(argv, timeout=timeout, input_text=input_text)

    stubborn = Survives(stdout="zombie\n")
    chain, _ = machines_chain(2, runner=stubborn)
    chain.created = [True] * 2
    chain.started = [["rpc", "node"] for _ in range(2)]
    report_ = chain.clean_up(tmp_path, remove_remote=True)
    assert "still running" in report_["problems"][0]["error"]
    assert report_["hosts_not_cleaned"] == ["validator-0", "validator-1"]
    assert {p["phase"] for p in report_["problems"]} == {"kill rpc", "kill node", "remove the run's folder"}
    assert not any("rm -rf" in " ".join(c) for c in stubborn.commands)
    assert chain.created == [True, True]


def test_node_and_rpc_commands_for_a_machine():
    chain, _ = machines_chain()
    node = chain.node_argv(2)
    work = "/var/tmp/postfiat-perfsim/RUN/validator-2"
    assert node[:2] == [f"{work}/bin/postfiat-node", "transport-validator-node"]
    assert node[node.index("--data-dir") + 1] == f"{work}/data"
    assert node[node.index("--bind-host") + 1] == "0.0.0.0"
    assert node[node.index("--heartbeat-ms") + 1] == "300000"       # the node's own defaults
    assert node[node.index("--view-timeout-ms") + 1] == "30000"
    rpc = chain.rpc_argv(2)
    assert rpc[1] == "rpc-serve" and rpc[rpc.index("--port") + 1] == "27652"
    assert rpc[rpc.index("--bind-host") + 1] == "127.0.0.1"   # reached through the SSH forward only
    assert "--allow-mempool-submit-finality" in rpc
    assert chain.p2p_port(2) == 26604 and chain.rpc_port(2) == 27652
    script = chain.prepare_script(1, "ab" * 32)
    check, unpack, imported = (script.index("sha256sum -c"), script.index("tar -xzf"),
                               script.index("snapshot-import"))
    assert check < unpack < imported and "--node-id validator-1" in script
    rebuild = chain.rebuild_script(1, "t" * 96, "r" * 96)
    assert "storage-rebuild-transactional --offline-confirmed" in rebuild


def test_deploy_sends_binary_snapshot_topology_and_keys_and_no_client_secret(tmp_path):
    recorder = Recorder(stdout="vcpus=2\nmemory_kb=4000000\ncpu_model=Test CPU\nmachine_id_sha256=abcd\n")
    chain, hosts = machines_chain(runner=recorder)
    chain.run_dir = tmp_path
    chain.deploy("ab" * 32, parallel=1)
    copied = [c[-1] for c in recorder.commands if c[0] == "scp"]
    for index in range(3):
        work = f"bench@{ADDRESSES[index]}:/var/tmp/postfiat-perfsim/RUN/validator-{index}"
        assert {f"{work}/bin/postfiat-node", f"{work}/snapshot.tar.gz", f"{work}/topology.json",
                f"{work}/sampler.sh", f"{work}/validator_keys.json"} <= set(copied)
    assert hosts[0].facts["vcpus"] == 2 and hosts[0].facts["machine_id_sha256"] == "abcd"
    # The run's folder is created, not entered: one that is already there is not this run's. And it
    # is closed to other users before the key file arrives.
    first = " ".join(recorder.commands[0])
    assert "mkdir -m 0700 -- /var/tmp/postfiat-perfsim/RUN/validator-0" in first
    assert "mkdir -- /var/tmp/postfiat-perfsim/RUN/validator-0/bin" in first
    assert ".perfsim-owner" in first and ".perfsim-created-parent" in first
    assert chain.created == [True, True, True]
    assert not any("faucet" in " ".join(c) or ".seed" in " ".join(c) for c in recorder.commands)
    # A folder that is there already: the run fails, and the folder is not this run's to remove.
    taken = Recorder(returncode=1)
    chain, _ = machines_chain(2, runner=taken)
    chain.run_dir = tmp_path
    with pytest.raises(HostError, match="command failed"):
        chain.deploy("ab" * 32, parallel=1)
    assert chain.created == [False, False]


def the_plan_titles():
    chain, _ = machines_chain()
    titles = [title for title, _command in chain.plan_lines(1)]
    return titles


def test_the_plan_lists_every_command_in_the_order_a_run_sends_them():
    """Review rv-521-2, finding 10: the plan left out the readiness polls, the
    host fact and clock probes and the stop and restart at the store change, and
    put reachability after the sampler and before the forward, where a run does
    it the other way round."""
    titles = the_plan_titles()

    def position(prefix):
        return next(index for index, title in enumerate(titles) if title.startswith(prefix))

    # A run starts the services, opens its forwards, then asks each validator whether it reaches the others.
    assert position("start the RPC service") < position("forward the RPC to this machine")
    assert position("forward the RPC to this machine") < position("check that the other validators can be reached")
    assert position("check that the other validators can be reached") < position("start the sampler")
    # The store change stops both services, rebuilds, and starts them again.
    stops = [index for index, title in enumerate(titles) if title.startswith("start the validator service")]
    assert len(stops) == 2
    assert stops[0] < position("rebuild the store") < stops[1]
    assert position("stop the RPC service for the store change") < position("rebuild the store")
    assert position("poll until both ready files exist") < position("forward the RPC to this machine")
    # What a run asks of a host besides its commands.
    assert position("read the host's facts") < position("start the validator service")
    assert position("read the clock at the start") < position("start the sampler")
    assert position("start the sampler") < position("read the clock at the end")
    assert position("ask whether the RPC service is still the process") < position("read the clock at the end")
    assert position("read the clock at the end") < position("stop the sampler")
    # And how it ends: stop, fetch, remove last.
    assert position("stop the sampler") < position("stop the RPC service (") < position("fetch loop-events.jsonl")
    assert titles[-1].startswith("remove the run's folder")
    lines = dict(machines_chain()[0].plan_lines(1))
    assert "setsid nohup timeout -k 30 9300" in lines["start the validator service"]
    assert "rm -rf -- /var/tmp/postfiat-perfsim/RUN/validator-1" in lines["remove the run's folder"]


class MachineScript:
    """Stands in for ssh and scp for every host of a MACHINES run, with a small
    idea of what is on each host: which folders were made, which services run.
    Nothing is executed; every command is kept."""

    def __init__(self, count=3, preflight=()):
        self.count = count
        self.commands = []
        self.created = set()
        self.running = set()            # (address, service) that the script holds as started
        self.refuse_folder = set()      # addresses where the run's folder is there already
        self.facts = {address: f"machine-{index}" for index, address in enumerate(ADDRESSES[:count])}
        self.preflight_lines = list(preflight)
        self.tunnels = []
        self.tunnel_commands = []
        self.chains = []

    def __call__(self, argv, *, timeout, input_text=None):
        self.commands.append(list(argv))
        text = " ".join(argv)
        address = next((a for a in ADDRESSES[:self.count] if f"bench@{a}" in text), None)

        def done(code=0, out=""):
            return subprocess.CompletedProcess(argv, code, out, "refused" if code else "")

        if "machine_id_sha256=" in text:                     # the preflight
            # Answered in the style of the script sent: the first version's script
            # prints an empty value where nothing is missing, and a count for a folder
            # that is not there; a later one names both.
            if "work_dir_entries=unreadable" in text:
                out = ("missing_tools=none\nwork_dir_entries=absent\ndisk_probe_dir=/var/tmp\n"
                       "free_kb=9000000\nports_tool=ss\nports_in_use=0\n")
            else:
                out = "missing_tools=\nwork_dir_entries=0\nfree_kb=9000000\nports_in_use=0\n"
            return done(out="machine_id_sha256=" + self.facts[address] + "\nnode_processes=0\n" + out
                        + "".join(line + "\n" for line in self.preflight_lines))
        if text.startswith("scp "):
            return done()
        if "mkdir" in text and address in self.refuse_folder:
            return done(17)
        if "mkdir" in text:
            self.created.add(address)
            return done()
        if "setsid nohup" in text:
            self.running.add((address, service_named(text)))
            return done()
        if "node.ready.json" in text and "wc -l" in text:
            return done(out="2\n")
        if "if [ -f " in text and ".start" in text:         # the identity a spawn wrote
            pid = 1000 + ADDRESSES.index(address)
            tok = self.chains[-1].owner_token if self.chains else "fake"
            return done(out=f"{pid} 5000 {pid} boot-fake {tok}\n")
        if "read pid start sid" in text or "_perfsim_has_owner" in text:  # is a service still ours?
            service = service_named(text)
            state = "ours" if (address, service) in self.running else "gone"
            if "kill -TERM" in text or "kill -KILL" in text:
                self.running.discard((address, service))
            return done(out=state + "\n")
        if "date +%s%N" in text:                           # the clock probe
            return done(out=f"{time.time_ns()}\n")
        if "reach_done" in text:
            index = ADDRESSES.index(address)
            return done(out="".join(f"reach validator-{other} ok\n" for other in range(self.count)
                                    if other != index) + f"reach_done {self.count - 1}\n")
        return done()

    def open_tunnel(self, argv, *, env=None):
        """The client's end of a forward: a real process of this test's, so that ending it is real."""
        self.tunnel_commands.append(list(argv))
        process = subprocess.Popen(["sleep", "300"], start_new_session=True, env=env)
        self.tunnels.append(process)
        return process

    def sent_to(self, address):
        """Every command this script got for one host (its address as the ssh target)."""
        return [" ".join(command) for command in self.commands if f"bench@{address}" in " ".join(command)]


def service_named(script):
    for name in ("sampler", "rpc", "node"):
        if f"/{name}.pid" in script or f"/{name}.start" in script or f":{name}" in script:
            return name
    raise AssertionError("no service named in: " + script[:200])


class MachineFakeChain(Chain):
    """The real `Chain` over machines with its genesis made by hand: every other
    command is the real text, and a script answers it."""

    def create_genesis(self):
        (self.genesis_dir / "validator-0").mkdir(parents=True)
        for name in ("snapshot.tar.gz", "topology.json", "validator-0/validator_keys.json"):
            (self.genesis_dir / name).write_text("{}")
        (self.genesis_dir / "faucet_key.json").write_text(json.dumps({"address": SENDER}))
        (self.genesis_dir / "sampler.sh").write_text(SAMPLER_SH)

    def prepare_script(self, index, binary_sha256):
        return "true"


AGREED = {"block_height": 1, "block_tip_hash": "a" * 96, "state_root": "b" * 96}


class MachineRun(Run):
    """A run over `MachineFakeChain` that sends no load: its chain reports what
    it is told, and every command goes to a `MachineScript`."""

    def __init__(self, *args, **kwargs):
        super().__init__(*args, **kwargs)
        self.status_answers = [[dict(AGREED)] * self.validators,
                               [{**AGREED, "block_height": 2,
                                 "storage": {"transactional_active": True, "backend": "redb"}}]
                               * self.validators]

    def statuses(self):
        return copy.deepcopy(self.status_answers.pop(0) if len(self.status_answers) > 1
                             else self.status_answers[0])

    def one_block(self):
        pass

    def run_step(self, ctx, step):
        pass

    def end_state(self):
        return {"heights": [2] * self.validators, "heights_equal": True, "state_roots_equal": True,
                "distinct_state_roots": 1, "height": 2, "state_root": "r"}

    def read_blocks(self, tip, **_kwargs):
        pass


def machines_run(tmp_path, script, **kwargs):
    parsed = parse_inventory(inventory(script.count, ssh={"user": "bench", "port": 2222,
                                                          "identity_file": "/keys/bench"}))
    node, sdk = fake_build(tmp_path / "binaries")

    def make_chain(run, hosts):
        for host in hosts:
            host.runner = script               # every command to every host goes to the script
        chain = MachineFakeChain(hosts=hosts, node_bin=node, run_dir=run.run_dir, chain_id="fake",
                                 settings=NodeSettings(), p2p_base_port=parsed.p2p_base_port,
                                 rpc_base_port=parsed.rpc_base_port, service_limit_s=9300)
        chain.open_tunnel = script.open_tunnel
        script.chains.append(chain)
        return chain

    return MachineRun(template=load_template("validators-20"), mode="machines", validators=script.count,
                      node_bin=node, sdk_bin=sdk, out_root=tmp_path / "runs", inventory=parsed,
                      identity_probe=lambda _bin: {"revision": "abc12345", "profile": "release"},
                      build_info=lambda: {"commit": "abc12345ffff", "commit_dirty": False, "branch": "b"},
                      log=lambda _message: None, chain_factory=make_chain, **kwargs)


def test_a_refused_preflight_changes_nothing_on_any_machine(tmp_path):
    """Review rv-521-2, blocker 1: a refused preflight (the run's folder is
    already there and not empty) still went into the clean-up, which fetched
    files from that folder and deleted it: zero remote changes are allowed
    after a refused preflight."""

    script = MachineScript(preflight=["work_dir_entries=3"])
    run = machines_run(tmp_path, script)
    result = run.execute()
    assert "the machines are not fit for a run" in result["error"]
    assert "is not empty" in result["error"]
    sent = [" ".join(command) for command in script.commands]
    assert len(sent) == script.count                    # the preflight on each host, and nothing else
    assert all(command.startswith("ssh ") and "machine_id_sha256" in command for command in sent)
    assert result["clean_up"] == {"problems": [], "hosts_not_cleaned": []}
    state = json.loads((run.run_dir / "run-state.json").read_text())
    assert all(entry["created"] is False and entry["services"] == [] for entry in state["hosts"])


def test_a_run_fetches_and_removes_only_the_folders_it_made(tmp_path):
    """Review rv-521-2, blocker 1: a host on which the run made nothing must be
    left alone: not fetched from and not removed, empty folder or not."""

    script = MachineScript()
    script.refuse_folder = {ADDRESSES[1]}               # a folder is there already on validator-1
    run = machines_run(tmp_path, script)
    result = run.execute()
    assert "HostError" in result["error"] and "mkdir" in result["error"]
    assert ADDRESSES[0] in script.created and ADDRESSES[1] not in script.created
    # validator-1 got the preflight and the one attempt to create its folder, which was refused: no copy,
    # no signal, no fetch and no removal.
    stranger = script.sent_to(ADDRESSES[1])
    assert len(stranger) == 2 and all(command.startswith("ssh ") for command in stranger)
    assert sum("mkdir" in command for command in stranger) == 1
    assert not any(command.startswith("scp") or word in command for command in stranger
                   for word in ("kill -TERM", "kill -KILL", "rm -rf --", "setsid nohup timeout -k"))
    # A host whose folder the run made is fetched from and removed. (The third host's deploy is
    # cancelled when the second fails if it has not begun by then; on a loaded machine that happens,
    # and then that host is not touched at all.)
    for address in (ADDRESSES[0], ADDRESSES[2]):
        mine = script.sent_to(address)
        if address in script.created:
            assert any(command.startswith("scp") for command in mine)
            assert any("rm -rf -- " in command for command in mine)
        else:
            assert len(mine) == 1 and "machine_id_sha256" in mine[0]
    assert result["clean_up"] == {"problems": [], "hosts_not_cleaned": []}


def squeeze(commands):
    """A command that a run repeats while it waits for its answer is one line."""
    out = []
    for command in commands:
        if not out or out[-1] != command:
            out.append(command)
    return out


def normalize(argv, run_dir):
    """A command with what only the run knows (its folder, the binary's hash,
    the tip of block 1, the port of a forward) replaced by a placeholder, and
    with quoting aside: a placeholder is quoted where the value is not."""
    text = " ".join(shlex.quote(part) for part in argv).replace(str(run_dir), "runs/<run id>")
    text = re.sub(r"\b[0-9a-f]{64,96}\b", "HASH",
                  re.sub(r"127\.0\.0\.1:(?:\d{5}|<free local port>):127\.0\.0\.1", "PORT", text))
    text = re.sub(r"pid=\d+; start=\d+; sid=\d+; boot_id=[^;]+;",
                  "pid=<pid>; start=<starttime>; sid=<pid>; boot_id=<boot_id>;", text)
    text = text.replace("<sha256>", "HASH").replace("<tip hash>", "HASH").replace("<state root>", "HASH")
    return text.replace("'", "").replace('"', "")


def test_the_plan_is_what_a_run_sends_in_the_order_it_sends_it(tmp_path, monkeypatch):
    """Review rv-521-2, finding 10: `plan` was a hand-written list. It is now
    made by the builders the life cycle uses; a whole MACHINES run is driven
    past a recording script, and what the run sent to one host, in order, must
    be the plan for that host."""
    # A forward is "up" as soon as asked: the test's stand-in for ssh listens on nothing.
    monkeypatch.setattr(chain_module.socket, "create_connection",
                        lambda *_args, **_kwargs: types.SimpleNamespace(close=lambda: None))
    script = MachineScript()
    run = machines_run(tmp_path, script)
    try:
        result = run.execute()
        assert result["error"] is None, result["error"]
        chain = script.chains[0]
        recorded = [command for command in script.commands if f"bench@{ADDRESSES[1]}" in " ".join(command)]
        planned = [argv for _title, argv, repeat in chain.plan(1, sha256_file(run.node_bin))
                   if repeat != "client"]
        assert squeeze([normalize(command, run.run_dir) for command in recorded]) == \
            squeeze([normalize(command, run.run_dir) for command in planned])
        # The client-side forward command also matches what `plan` printed (with its port placeholder).
        planned_forward = next(argv for title, argv, repeat in chain.plan(1, sha256_file(run.node_bin))
                               if repeat == "client" and title.startswith("forward the RPC"))
        executed_forward = next(argv for argv in script.tunnel_commands if f"bench@{ADDRESSES[1]}" in " ".join(argv))
        assert normalize(executed_forward, run.run_dir) == normalize(planned_forward, run.run_dir)
        # The forwards the run opened on the client were closed, and nothing is left on a host.
        assert len(script.tunnels) == script.count and all(p.poll() is not None for p in script.tunnels)
        assert chain.tunnels == [] and chain.created == [False] * script.count
        assert all(chain.started[index] == [] for index in range(script.count))
        assert result["clean_up"] == {"problems": [], "hosts_not_cleaned": []}
        assert result["clocks"]["validators"][0]["start"]["offset_ms"] is not None
        assert result["clocks"]["error_ms_at_most"] is not None
    finally:
        for process in script.tunnels:
            if process.poll() is None:
                process.kill()
                process.wait()


def starttime_of(pid):
    """When a process started, read as the kernel notes it (field 22 of its stat)."""
    return int(Path(f"/proc/{pid}/stat").read_text().rsplit(") ", 1)[1].split()[19])


def test_spawn_puts_a_service_in_its_own_session_under_a_time_limit_and_stop_ends_its_children(tmp_path):
    """Real processes: the service has a child; stopping the service must end both."""

    host = LocalHost(name="v", address="127.0.0.1", work_dir=str(tmp_path))
    script = host.spawn_script("svc", ["sh", "-c", "sleep 300 & wait"], env={"K": "v w"}, max_seconds=120)
    assert "setsid nohup timeout -k 30 120 sh -c" in script and "K='v w'" in script
    host.spawn("svc", ["sh", "-c", "sleep 300 & wait"], max_seconds=120)
    time.sleep(0.5)
    assert host.alive("svc") is True
    pid = int((tmp_path / "svc.pid").read_text())
    identity = host.identity("svc") if hasattr(host, "identity") else None
    assert identity == {"pid": pid, "starttime": starttime_of(pid), "session": pid,
                        "boot_id": _rv4_boot_id(), "owner_token": host.owner_token}
    members = subprocess.run(["ps", "-o", "pid=", "-s", str(pid)], capture_output=True,
                             text=True).stdout.split()
    assert len(members) >= 3                              # timeout, sh, sleep: one session
    host.stop("svc")
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline and host.alive("svc"):
        time.sleep(0.1)
    assert subprocess.run(["ps", "-o", "pid=", "-s", str(pid)], capture_output=True,
                          text=True).stdout.strip() == ""
    assert host.alive("svc") is False
    host.stop("svc")            # stopping what is already gone is not an error
    host.stop("never-started")


def test_a_service_ends_by_itself_at_its_time_limit(tmp_path):
    host = LocalHost(name="v", address="127.0.0.1", work_dir=str(tmp_path))
    host.spawn("svc", ["sleep", "300"], max_seconds=1)
    deadline = time.monotonic() + 10
    while host.alive("svc") and time.monotonic() < deadline:
        time.sleep(0.1)
    assert host.alive("svc") is False


def test_stop_never_signals_a_pid_that_now_belongs_to_another_process(tmp_path):
    """Review rv-521-2, finding 4: the session leader's bare pid stayed on disk,
    and a later recovery could signal a pid, or a process group, since handed
    on to another process. A service's identity is its pid, its start time and
    its session; all three must still match."""

    host = LocalHost(name="v", address="127.0.0.1", work_dir=str(tmp_path))
    other = subprocess.Popen(["sleep", "500"])
    try:
        time.sleep(0.05)     # another clock tick of the kernel: another start time
        host.spawn("svc", ["sh", "-c", "sleep 300 & wait"], max_seconds=120)
        identity = {"pid": int((tmp_path / "svc.pid").read_text()), "starttime": starttime_of(
            int((tmp_path / "svc.pid").read_text()))}
        other_start = starttime_of(other.pid)
        assert other_start != identity["starttime"]
        assert host.alive("svc") is True
        host.sh(host.stop_script("svc", "TERM"))
        deadline = time.monotonic() + 10
        while host.alive("svc") and time.monotonic() < deadline:
            time.sleep(0.1)
        assert host.alive("svc") is False                    # gone
        # The pid file is made to name a process that is not the service (a reused pid).
        time.sleep(0.2)
        (tmp_path / "svc.pid").write_text(f"{other.pid}\n")
        (tmp_path / "svc.start").write_text(
            f"{other.pid} {identity['starttime']} {other.pid} {_rv4_boot_id()} {host.owner_token}\n")
        assert host.alive("svc") is False                    # not ours any more
        host.sh(host.stop_script("svc", "TERM"))
        host.sh(host.stop_script("svc", "KILL"))
        time.sleep(0.3)
        assert other.poll() is None                          # it was never signalled
    finally:
        other.kill()
        other.wait()
        (tmp_path / "svc.pid").unlink(missing_ok=True)
        (tmp_path / "svc.start").unlink(missing_ok=True)


def test_stop_says_when_a_service_survives_and_removal_says_when_a_folder_stays(tmp_path):
    """Review rv-521-2, finding 4: the stop and removal scripts ended in `true`,
    whatever happened, so a reachable host that could not clean up was
    reported clean. There was no check after KILL."""

    host = LocalHost(name="v", address="127.0.0.1", work_dir=str(tmp_path))
    host.spawn("svc", ["sh", "-c", "sleep 300 & wait"], max_seconds=120)
    service_pid = int((tmp_path / "svc.pid").read_text())
    identity = {"pid": service_pid, "starttime": starttime_of(service_pid)}
    try:
        # A host where the kill does nothing (as one that refuses a signal): that is said.
        with pytest.raises(HostError, match="still running"):
            host.sh("kill() { return 0; }; " + host.stop_script("svc", "KILL"))
        assert host.alive("svc") is True
        # A service whose identity was never recorded is not signalled on a bare pid.
        (tmp_path / "svc.start").unlink()
        with pytest.raises(HostError, match=r"command failed \(3\)"):
            host.sh(host.stop_script("svc", "TERM"))
        (tmp_path / "svc.start").write_text(
            f"{identity['pid']} {identity['starttime']} {identity['pid']} {_rv4_boot_id()} {host.owner_token}\n")
    finally:
        host.sh(host.stop_script("svc", "KILL"))
    assert host.alive("svc") is False
    # A folder that cannot be removed is said to be there, not reported gone.
    work = tmp_path / "run" / "validator-0"
    (work / "locked").mkdir(parents=True)
    (work / "locked" / "file").write_text("held")
    (work / "locked").chmod(0o500)
    remote = LocalHost(name="validator-0", address=ADDRESSES[0], work_dir=str(work))
    (work / ".perfsim-owner").write_text(f"{remote.owner_token}\n")
    try:
        with pytest.raises(HostError, match="not removed"):
            remote.sh(remote.remove_script())
        assert (work / "locked" / "file").exists()
    finally:
        (work / "locked").chmod(0o700)
    remote.sh(remote.remove_script())
    assert not work.exists()


def test_state_file_is_enough_to_reach_every_host_again(tmp_path):
    chain, hosts = machines_chain()
    chain.created = [True, False, True]
    chain.started = [["sampler", "rpc", "node"], [], ["node"]]
    boot = _rv4_boot_id()
    chain.identities = [
        {name: {"pid": 100 + i, "starttime": 500 + i, "session": 100 + i,
                "boot_id": boot, "owner_token": chain.owner_token}
         for i, name in enumerate(["sampler", "rpc", "node"])},
        {},
        {"node": {"pid": 200, "starttime": 600, "session": 200,
                  "boot_id": boot, "owner_token": chain.owner_token}},
    ]
    chain.tunnels = [{"host": "validator-0", "local_port": 31000, "remote_port": 27650,
                      "pid": 999_999_999, "starttime": 1, "boot_id": boot,
                      "owner_token": f"{chain.owner_token}:validator-0:31000:27650"}]
    state = json.loads(json.dumps(chain.state()))
    assert state["schema"] == "postfiat-performance-simulator-run-state-v3"
    rebuilt = [host_from_state(entry, runner=Recorder()) for entry in state["hosts"]]
    assert [h.argv_for("true") for h in rebuilt] == [h.argv_for("true") for h in hosts]
    (tmp_path / "run-state.json").write_text(json.dumps(state))
    recorder = Recorder(stdout="gone\n")
    problems = stop_run(tmp_path, remove_remote=True, runner=recorder, log=lambda _m: None)
    assert problems == []
    for index, services, removed in ((0, ["sampler", "rpc", "node"], True), (1, [], False),
                                     (2, ["node"], True)):
        mine = [c for c in recorder.commands if f"bench@{ADDRESSES[index]}" in " ".join(c)]
        assert sum("kill -TERM" in " ".join(c) for c in mine) == len(services)
        assert sum("kill -KILL" in " ".join(c) for c in mine) == len(services)
        assert any("rm -rf -- /var/tmp/postfiat-perfsim/RUN/validator-" in " ".join(c)
                   for c in mine) is removed
    # A successful `stop --remove-remote` clears ownership state; rewrite state to test a dead host.
    (tmp_path / "run-state.json").write_text(json.dumps(state))
    dead = Recorder(dead={ADDRESSES[2]})
    problems = stop_run(tmp_path, runner=dead, log=lambda _m: None)
    assert {p["host"] for p in problems} == {"validator-2"}
    # A state file of the first version names no service the run may signal: nothing is signalled, and it is said.
    (tmp_path / "run-state.json").write_text(json.dumps({
        "schema": "postfiat-performance-simulator-run-state-v1",
        "hosts": [hosts[0].state()], "services": ["sampler", "rpc", "node"]}))
    recorder = Recorder()
    with pytest.raises(ValueError, match="nothing can tell these services from any other process"):
        stop_run(tmp_path, runner=recorder, log=lambda _m: None)
    assert recorder.commands == []


def test_two_runs_cannot_reserve_the_same_ports(tmp_path):
    """Review finding S13: the range was probed, released, and bound seconds later."""

    first = reserve_base_port(6, lock_dir=tmp_path)
    second = reserve_base_port(6, lock_dir=tmp_path)
    assert first.base != second.base
    for reservation in (first, second):
        assert PORT_RANGE[0] <= reservation.base and reservation.base + 1000 + 6 < 32768
    held = first.base
    first.release()
    assert reserve_base_port(6, lock_dir=tmp_path).base == held      # free again after release
    # Another process holding a lock is respected too.
    holder = subprocess.Popen([sys.executable, "-c", textwrap.dedent(f"""
        import sys, time
        sys.path.insert(0, {str(ROOT / 'python')!r})
        from pathlib import Path
        from postfiat_perfsim.chain import reserve_base_port
        r = reserve_base_port(6, lock_dir=Path({str(tmp_path / 'other')!r}))
        print(r.base, flush=True); time.sleep(30)""")], stdout=subprocess.PIPE, text=True)
    try:
        theirs = int(holder.stdout.readline())
        assert reserve_base_port(6, lock_dir=tmp_path / "other").base != theirs
    finally:
        holder.kill()
        holder.wait()
    assert reserve_base_port(6, lock_dir=tmp_path / "other").base == theirs   # freed by its death
    with pytest.raises(ChainError):
        reserve_base_port(6, start=30000, stop=30100, lock_dir=tmp_path)


def test_clean_up_never_removes_anything_on_this_machine(tmp_path):
    recorder = Recorder()
    local = LocalHost(name="validator-0", address="127.0.0.1", work_dir=str(tmp_path / "h"),
                      runner=recorder)
    chain = Chain(hosts=[local], node_bin=Path("n"), run_dir=tmp_path, chain_id="c",
                  settings=NodeSettings(), p2p_base_port=1, rpc_base_port=2)
    chain.created = [True]
    chain.started = [["node", "rpc"]]
    chain.clean_up(tmp_path / "out", remove_remote=True)
    assert not any("rm -rf" in " ".join(c) for c in recorder.commands)
    assert chain.remote_bin(local) == "n"   # LOCAL mode runs the built binary in place


def test_settings_changed_from_defaults_are_listed_with_reasons():
    changed = {item["setting"]: item for item in NodeSettings().changed_from_defaults()}
    assert {"rpc_submit_per_peer", "rpc_submit_total", "signer", "storage activation",
            "rpc max-requests"} == set(changed)
    assert changed["rpc_submit_per_peer"]["default"] == 16 and "R4" in changed["rpc_submit_per_peer"]["reason"]
    custom = {i["setting"] for i in NodeSettings.from_template(
        {"view_timeout_ms": 5000, "storage": "json"}).changed_from_defaults()}
    assert {"view_timeout_ms", "storage"} <= custom
    for bad in ({"nonsense": 1}, {"storage": "other"}):
        with pytest.raises(ChainError):
            NodeSettings.from_template(bad)

def test_sampler_script_writes_json_lines_for_a_real_process(tmp_path):
    """The sampler is the one piece of remote shell with logic; run it here."""

    script = tmp_path / "sampler.sh"
    script.write_text(SAMPLER_SH)
    sleeper = subprocess.Popen(["sleep", "30"], start_new_session=True)
    try:
        (tmp_path / "node.pid").write_text(str(sleeper.pid))
        (tmp_path / "rpc.pid").write_text("999999999")
        out = tmp_path / "samples.jsonl"
        sampler = subprocess.Popen(["sh", str(script), str(out), "0.2", str(tmp_path),
                                    str(tmp_path / "node.pid"), str(tmp_path / "rpc.pid")])
        try:
            deadline = time.monotonic() + 20
            while time.monotonic() < deadline and not (
                    out.exists() and len(out.read_text().splitlines()) >= 2):
                time.sleep(0.1)
        finally:
            sampler.kill()
            sampler.wait()
    finally:
        sleeper.kill()
        sleeper.wait()
    samples = metrics.read_jsonl(out)
    assert len(samples) >= 2
    assert samples[0]["node"]["up"] is True and samples[0]["node"]["rss_kb"] > 0
    assert samples[0]["node"]["hwm_kb"] >= samples[0]["node"]["rss_kb"] > 0
    assert samples[0]["node"]["threads"] == 1 and samples[0]["rpc"] == {"up": False}
    assert samples[0]["data_kb"] > 0 and samples[0]["clk_tck"] > 0
    # A down service in the samples is what C4 reads.
    numbers = metrics.validator_numbers("v", samples, 1, 1)
    assert numbers["rpc_down_samples"] == len(samples) and numbers["node_down_samples"] == 0


def test_the_sampler_reads_the_service_under_its_timeout_wrapper(tmp_path):
    """Every service of a run is started under `timeout`, so its pid file names
    the wrapper. On a real run the sampler read the wrapper: CPU per block came
    out 0.0, open files 3 and the memory high-water mark 1,792 KB. The services
    are started the way a run starts them; the sampler must read the process the
    wrapper started, and count the wrapper to nothing."""

    host = LocalHost(name="validator-0", address="127.0.0.1", work_dir=str(tmp_path))
    script = tmp_path / "sampler.sh"
    script.write_text(SAMPLER_SH)
    try:
        host.spawn("node", ["sh", "-c", "while :; do :; done"], max_seconds=60)   # uses CPU
        host.spawn("rpc", ["sh", "-c", "sleep 60 & wait"], max_seconds=60)        # has a child
        # The pid file names the wrapper: `setsid nohup` hand over to `timeout`.
        wrapper = int((tmp_path / "node.pid").read_text())
        deadline = time.monotonic() + 10
        while (Path(f"/proc/{wrapper}/comm").read_text().strip() != "timeout"
               and time.monotonic() < deadline):
            time.sleep(0.05)
        assert Path(f"/proc/{wrapper}/comm").read_text().strip() == "timeout"
        out = tmp_path / "samples.jsonl"
        sampler = subprocess.Popen(["sh", str(script), str(out), "0.3", str(tmp_path),
                                    str(tmp_path / "node.pid"), str(tmp_path / "rpc.pid")])
        try:
            deadline = time.monotonic() + 20
            while time.monotonic() < deadline and not (
                    out.exists() and len(out.read_text().splitlines()) >= 3):
                time.sleep(0.1)
        finally:
            sampler.kill()
            sampler.wait()
        samples = metrics.read_jsonl(out)
        node = [s["node"] for s in samples]
        rpc = [s["rpc"] for s in samples]
        assert len(samples) >= 3 and all(s.get("up") for s in node + rpc)
        assert max(s["cpu_ticks"] for s in node) > 0            # the wrapper's stayed at 0
        assert all(s["pid"] != wrapper for s in node)
        assert Path(f"/proc/{node[0]['pid']}/comm").read_text().strip() == "sh"
        assert all(s["hwm_kb"] >= s["rss_kb"] > 0 for s in node)   # the service's own mark
        assert all(s["threads"] == 1 for s in node)             # the service, without the wrapper
        assert all(s["threads"] == 2 for s in rpc)              # the service and its child
        numbers = metrics.validator_numbers("v", samples, 1, 1)
        assert numbers["cpu_s_per_block"]["node"] > 0
        assert numbers["threads_peak"]["node"] == 1 and numbers["threads_peak"]["rpc"] == 2
    finally:
        host.stop("node")
        host.stop("rpc")
        deadline = time.monotonic() + 10
        while processes_of(tmp_path) and time.monotonic() < deadline:
            time.sleep(0.1)
    assert processes_of(tmp_path) == []


def test_local_clock_offset_and_ssh_offset_from_the_round_trip():
    assert LocalHost(name="v", address="a", work_dir="/tmp").clock_offset_ms()["offset_ms"] == 0.0

    class Clock(Recorder):
        def __call__(self, argv, *, timeout, input_text=None):
            self.commands.append(argv)
            return subprocess.CompletedProcess(argv, 0, f"{time.time_ns() + 250_000_000}\n", "")

    _, hosts = machines_chain(runner=Clock())
    reading = hosts[0].clock_offset_ms(tries=3)
    assert 240 < reading["offset_ms"] < 260 and reading["uncertainty_ms"] < 5

# -- senders ----------------------------------------------------------------

def test_every_named_type_is_measured_or_stubbed_with_a_reason():
    assert set(ALL_KEYS) == {"transfer", "order_book_swap", "nav_reserve_submit", "fast_payment",
                             "governance", "solana_bridge_in", "solana_bridge_out",
                             "private_payment"}
    assert set(MEASURED_KEYS) == {"transfer", "order_book_swap", "nav_reserve_submit"}
    assert {stub.benchmark_id for stub in STUBS.values()} == {"T2", "T4", "T6", "T7"}
    for stub in STUBS.values():
        assert len(stub.reason) > 40 and len(stub.needs) > 10
    assert [make_type(key).benchmark_id for key in MEASURED_KEYS] == ["T1", "T3", "T5"]
    assert make_type("nav_reserve_submit").measured_status == "measured_without_proof_check"
    assert make_type("transfer").measured_status == "measured"
    with pytest.raises(KeyError):
        make_type("fast_payment")


class FakeSender:
    def __init__(self, address="pf" + "1" * 40):
        self.wallet = Wallet(address=address, key_file=Path("k"))


def test_payloads():
    fixed = Transfer("fixed")
    fixed._recipients = {0: "pf" + "a" * 40}
    assert fixed.payload(0, FakeSender(), 0) == {"to": "pf" + "a" * 40, "amount": 100}
    fresh = Transfer("fresh")
    first, second = (fresh.payload(0, FakeSender(), n)["to"] for n in (0, 1))
    assert first != second and first.startswith("pf") and len(first) == 42
    with pytest.raises(ValueError):
        Transfer("other")
    swap = OrderBookSwap()
    swap.asset_a, swap.asset_b = "a" * 96, "b" * 96
    payload = swap.payload(0, FakeSender(), 0)
    assert (payload["taker_gets_asset_id"], payload["taker_pays_asset_id"]) == ("a" * 96, "b" * 96)
    assert payload["taker_gets_amount"] == payload["taker_pays_amount"]
    assert payload["expiration_height"] > 0   # 0 cannot be signed today
    nav = NavReserveProof()
    nav._assets = {0: ("c" * 96, "pf" + "2" * 40)}
    one, two = (nav.payload(0, FakeSender(), n) for n in (0, 1))
    assert (one["epoch"], two["epoch"]) == (1, 2)
    assert one["reserve_packet_hash"] != two["reserve_packet_hash"]
    assert one["reserve_accounts"] == ["pf" + "2" * 40] and "ledger-transparent" in nav.note


def test_the_swap_check_needs_exactly_the_confirmed_amount():
    """Review finding S7: an over-fill passed (`>=`)."""

    swap = OrderBookSwap()
    swap.maker_offer_amount = 1_000_000
    for remaining, passes in ((994_000, True), (995_000, False), (993_000, False), (None, False)):
        swap.remaining = lambda remaining=remaining: remaining
        verdict = swap.verify(None, 6)
        assert verdict["pass"] is passes, remaining
        assert verdict["expected_filled"] == 6_000


# -- the sender's retry rule and the closed loop --------------------------------

class FakeClient:
    def __init__(self, answers):
        self.answers = list(answers)
        self.calls = []

    def transfer_fee_quote_response(self, *args, **kwargs):
        self.calls.append("quote")
        answer = self.answers[0] if self.answers and getattr(self.answers[0], "at_quote", False) else None
        if answer is not None:
            if len(self.answers) > 1:
                self.answers.pop(0)
            raise answer
        return {"result": {}}

    def call_response(self, method, params, request_id=None):
        self.calls.append(method)
        answer = self.answers.pop(0)
        if isinstance(answer, Exception):
            raise answer
        return answer


def make_sender(tmp_path, answers, deadline=30.0):
    client = FakeClient(answers)
    sender = Sender(binaries=Binaries("node", "sdk"), wallet=Wallet("pf" + "1" * 40, Path("k")),
                    endpoint="127.0.0.1:1", work_dir=tmp_path, name="s", retry_sleep_seconds=0.0,
                    tx_deadline_seconds=deadline, client_factory=lambda ep, t: client)
    sender._sign = lambda family, quote: "{}"   # no binary in a unit test
    return sender, client


CONFIRMED = {"result": {"tx_id": "ab", "finality": {"confirmed": True, "block": {"header": {"height": 7}}}}}
PAYLOAD = {"to": "pfx", "amount": 1}


def test_send_confirms_and_records_the_block(tmp_path):
    sender, _ = make_sender(tmp_path, [CONFIRMED])
    record = sender.send("transfer", "transfer", PAYLOAD, step="s1")
    assert (record.status, record.tx_id, record.height, record.step) == ("confirmed", "ab", 7, "s1")
    out = record.to_json()
    assert out["confirm_ms"] == out["elapsed_ms"] >= 0 and out["ended_unix_ms"] >= out["first_try_unix_ms"]


def test_send_retries_a_refusal_with_a_new_quote_and_a_client_error_with_the_same_bytes(tmp_path):
    refusal = RpcError("mempool_submit_signed_transfer_finality",
                       {"code": "rpc_finality_submit_failed", "message": "stale"})
    sender, client = make_sender(tmp_path, [refusal, CONFIRMED])
    record = sender.send("transfer", "transfer", PAYLOAD)
    assert record.status == "confirmed" and record.refusals[0]["code"] == "rpc_finality_submit_failed"
    assert client.calls.count("quote") == 2
    sender, client = make_sender(tmp_path, [TimeoutError("read timed out"), CONFIRMED])
    record = sender.send("transfer", "transfer", PAYLOAD)
    assert record.status == "confirmed" and record.refusals[0]["code"] == "client_TimeoutError"
    # The client does its part: the same signed bytes go out again, with no new
    # quote. That the node then treats them as one transaction is the node's
    # behaviour and is not tested here.
    assert client.calls.count("quote") == 1


def test_a_transaction_the_rpc_keeps_refusing_ends_abandoned_never_as_a_success(tmp_path):
    """Review finding B3: this branch ended as `refused` and failed no check."""

    refusal = RpcError("transfer_fee_quote", {"code": "rpc_fee_quote_failed", "message": "no"})
    refusal.at_quote = True
    sender, _ = make_sender(tmp_path, [refusal], deadline=0.0)
    record = sender.send("transfer", "transfer", PAYLOAD, step="s")
    assert record.status == "abandoned" and record.code == "rpc_fee_quote_failed"
    assert record.confirmed_unix_ms is None and record.elapsed_ms is not None
    assert record.ended_unix_ms is not None and "confirm_ms" not in record.to_json()
    # The same for a failure of the client's connection.
    sender, _ = make_sender(tmp_path, [TimeoutError("x")] * 3, deadline=0.0)
    assert sender.send("transfer", "transfer", PAYLOAD).status == "abandoned"
    with pytest.raises(SendError):
        sender.must_send("transfer", "transfer", PAYLOAD)
    # And every such record fails C8 once it reaches the checks.
    inputs = small_run()
    inputs["tx_records"].append({**record.to_json(), "step": "s"})
    inputs["steps_raw"][0]["workload"] = workload({"transactions": 7}, 7, 7)
    assert failed_checks(inputs) == ["C8"]


def test_send_stops_on_a_final_rejected_receipt_and_on_a_signing_failure(tmp_path):
    error = RuntimeError("transaction `ab` was final with rejected receipt `bad_sequence`: x")
    sender, client = make_sender(tmp_path, [error, CONFIRMED])
    record = sender.send("transfer", "transfer", PAYLOAD)
    assert record.status == "refused" and record.code == "final_rejected_receipt:bad_sequence"
    assert len(client.answers) == 1   # not retried
    sender, _ = make_sender(tmp_path, [CONFIRMED])
    sender._sign = lambda family, quote: (_ for _ in ()).throw(SendError("local_sign_failed", "no key"))
    assert sender.send("transfer", "transfer", PAYLOAD).status == "not_sent"
    assert refusal_code(TimeoutError()) == "client_TimeoutError"
    assert refusal_code(RpcError("m", {"code": "rpc_x", "message": "y"})) == "rpc_x"



# -- the sender's closed loop: every claim is accounted for ------------------------

class LoopSender:
    def __init__(self):
        self.sent = 0

    def send(self, tx_type, family, payload, step=None):
        self.sent += 1
        time.sleep(0.01)
        return SendRecord(tx_type=tx_type, sender="s", endpoint="e", first_try_unix_ms=1,
                          confirmed_unix_ms=2, status="confirmed", step=step)


class LoopType:
    key, family = "transfer", "transfer"

    def payload(self, index, sender, sequence):
        return {"n": sequence}


def test_closed_loop_sends_what_was_asked_and_ends_only_as_its_target_says():
    senders = [LoopSender() for _ in range(4)]
    kept = []
    out = run_closed_loop(LoopType(), senders, step="s", transactions=22, on_record=kept.append)
    assert len(out["records"]) == 22 == len(kept) and sum(s.sent for s in senders) == 22
    assert out["stopped_early"] is False
    assert out["workload"]["complete"] is True
    assert out["workload"] == {"target": {"transactions": 22, "blocks": None, "max_seconds": None},
                               "claimed": 22, "recorded": 22, "complete": True,
                               "stop_reason": "senders_stopped", "worker_errors": 0}
    # A block target that is reached is the step's workload done, not an early end.
    one = [LoopSender()]
    out = run_closed_loop(LoopType(), one, step="s", stop_when=lambda: one[0].sent >= 3, blocks=10)
    assert out["stopped_early"] is False and len(out["records"]) >= 3
    assert (out["workload"]["complete"], out["workload"]["stop_reason"]) == (True, "block_target")
    # A step with only a time limit is done when the time limit ends it.
    out = run_closed_loop(LoopType(), [LoopSender()], step="s", max_seconds=0.3)
    assert out["stopped_early"] is False
    assert (out["workload"]["complete"], out["workload"]["stop_reason"]) == (True, "time_limit")
    # The time limit ending a fixed count first leaves it incomplete.
    slow = [LoopSender()]
    slow[0].send = lambda *args, **kwargs: time.sleep(0.2) or SendRecord(
        tx_type="transfer", sender="s", endpoint="e", first_try_unix_ms=1, status="confirmed")
    out = run_closed_loop(LoopType(), slow, step="s", transactions=20, max_seconds=0.3)
    assert (out["stopped_early"], out["workload"]["complete"], out["workload"]["stop_reason"]) == (
        True, False, "time_limit")
    with pytest.raises(ValueError):
        run_closed_loop(LoopType(), one, step="s")
    # An interrupt of the run stops the senders: no transaction starts after it.
    busy = [LoopSender()]

    def interrupt():
        if busy[0].sent >= 2:
            raise KeyboardInterrupt
        return False

    with pytest.raises(KeyboardInterrupt):
        run_closed_loop(LoopType(), busy, step="s", stop_when=interrupt)
    sent = busy[0].sent
    time.sleep(0.2)
    assert busy[0].sent <= sent + 1


def test_a_sender_that_breaks_off_cannot_shorten_the_workload_without_a_trace():
    """Review rv-521-2, blocker 2: the worker raised after its first success. A
    request for 20 returned one record, `stopped_early=False`, and no exception
    reached the caller. Each claim keeps its record and the error is raised."""

    class Breaker(LoopType):
        def payload(self, index, sender, sequence):
            if sequence == 1:
                raise RuntimeError("synthetic worker failure")
            return super().payload(index, sender, sequence)

    kept = []
    try:
        out = run_closed_loop(Breaker(), [LoopSender()], step="s", transactions=20, on_record=kept.append)
    except Exception as error:  # noqa: BLE001 - the error must reach the caller
        out = error
    from postfiat_perfsim.driver import LoadError
    assert isinstance(out, LoadError), "the sender's error did not reach the caller"
    assert str(out) == "sender 0 failed in step s: RuntimeError: synthetic worker failure"
    assert (out.claimed, out.recorded) == (2, 2)
    assert [record.status for record in kept] == ["confirmed", "not_sent"]
    assert kept[1].code == "worker_error:RuntimeError"
    assert kept[1].detail == "RuntimeError: synthetic worker failure"
    # Every other sender stops too: nothing more is claimed.
    many = [LoopSender() for _ in range(4)]

    class OnTheThird(LoopType):
        def payload(self, index, sender, sequence):
            if index == 2 and sequence == 1:
                raise ValueError("no payload")
            return super().payload(index, sender, sequence)

    with pytest.raises(LoadError, match="no payload"):
        run_closed_loop(OnTheThird(), many, step="s", transactions=200)
    assert sum(sender.sent for sender in many) < 20


def test_a_step_whose_sender_breaks_off_fails_the_run_and_keeps_what_it_recorded(tmp_path, monkeypatch):
    """The same through `Run.execute`: the error is the run's error, the claims
    that were made are in the result, and the step is not complete."""

    class Breaker(LoopType):
        benchmark_id, title, note, measured_status = "T1", "", "", "measured"

        def verify(self, ctx, confirmed):
            return None

        def prepare(self, ctx, senders, per_sender):
            return [LoopSender() for _ in range(senders)]

        def payload(self, index, sender, sequence):
            if index == 1 and sequence == 1:
                raise RuntimeError("the sender broke")
            return super().payload(index, sender, sequence)

    monkeypatch.setattr(runner_module, "make_type", lambda key, options=None: Breaker())
    monkeypatch.setattr(Run, "sequences", lambda self, senders: [0] * len(senders))

    def steps(run):
        run.run_step(None, {"name": "s", "type": "transfer", "senders": 2, "transactions": 10, "load": None})

    run = fake_run(tmp_path, steps)
    result = run.execute()
    assert result["error"] == "LoadError: sender 1 failed in step s: RuntimeError: the sender broke"
    assert result["pass"] is False and result["outcome"] == "FAIL"
    assert processes_of(run.run_dir) == []
    step = result["steps"][0]
    assert step["transactions"]["attempted"] == step["workload"]["recorded"]   # every claim has its record
    assert step["workload"]["claimed"] == step["workload"]["recorded"]
    assert (step["workload"]["complete"], step["workload"]["stop_reason"]) == (False, "worker_error")
    assert "C5" in [check["id"] for check in result["checks"] if not check["pass"]]
    records = [json.loads(line) for line in (run.run_dir / "tx.jsonl").read_text().splitlines()]
    lost = [record for record in records if record["code"] == "worker_error:RuntimeError"]
    assert lost and all(record["status"] == "not_sent" for record in lost)
    assert "the sender broke" in lost[0]["detail"]


def test_a_step_with_a_block_target_ends_when_the_chain_reaches_it(tmp_path, monkeypatch):
    """Found on a real run while this round was made: the step's stop condition
    read a name that the workload record had reused, so every poll of the
    chain's height failed, silently, and the step ran into its time limit with
    216 transactions where 24 blocks were asked for. The step now keeps what it
    asked and what it saw."""

    class WalletSender(LoopSender):
        wallet = Wallet(SENDER, Path("k"))

    class Quiet(LoopType):
        benchmark_id, title, note, measured_status = "T1", "", "", "measured"

        def prepare(self, ctx, senders, per_sender):
            return [WalletSender() for _ in range(senders)]

        def verify(self, ctx, confirmed):
            return None

    monkeypatch.setattr(runner_module, "make_type", lambda key, options=None: Quiet())
    monkeypatch.setattr(Run, "sequences", lambda self, senders: [0] * len(senders))
    heights = iter([10, 11, 12, 13, 14, 15, 16])

    def next_height(self, endpoint):
        return next(heights)

    monkeypatch.setattr(Run, "chain_height", next_height)

    def steps(run):
        run.run_step(None, {"name": "b", "type": "transfer", "senders": 1, "blocks": 3,
                            "max_seconds": 30})

    run = fake_run(tmp_path, steps)
    result = run.execute()
    assert result["error"] is None
    step = result["steps"][0]
    assert (step["workload"]["complete"], step["workload"]["stop_reason"]) == (True, "block_target")
    assert step["stopped_early"] is False and step["duration_s"] < 10
    assert step["block_target"] == {"start_height": 10, "target_height": 13,
                                    "last_height_seen": 13, "polls": 3, "failed_polls": 0,
                                    "last_error": None}

    # An RPC that cannot answer the height: the polls are counted, and the step is not complete.
    calls = []

    def flaky_height(self, endpoint):
        calls.append(1)
        if len(calls) == 1:
            return 10
        raise ConnectionError("the RPC is down")

    monkeypatch.setattr(Run, "chain_height", flaky_height)

    def short(run):
        run.run_step(None, {"name": "b", "type": "transfer", "senders": 1, "blocks": 3,
                            "max_seconds": 1})

    run = fake_run(tmp_path / "flaky", short)
    result = run.execute()
    step = result["steps"][0]
    assert (step["workload"]["complete"], step["workload"]["stop_reason"]) == (False, "time_limit")
    assert step["block_target"]["failed_polls"] > 0 and step["block_target"]["polls"] == 0
    assert step["block_target"]["last_error"] == "ConnectionError: the RPC is down"
    assert step["block_target"]["last_height_seen"] is None
    assert "C5" in [check["id"] for check in result["checks"] if not check["pass"]]


def test_reachability_does_not_pass_a_host_that_did_not_answer():
    """Review rv-521-2, finding 5: a failed or timed-out SSH probe came back as
    empty output and was taken for zero unreachable peers."""
    script = Recorder(dead={ADDRESSES[0]})
    chain, _ = machines_chain(3, runner=script)
    with pytest.raises(ChainError, match="could not be asked whether it reaches the others"):
        chain.unreachable_pairs()
    for half_answer in ("", "reach validator-1 ok\nreach_done 1\n",
                        "reach validator-1 ok\nreach validator-2 ok\nreach_done 1\n"):
        chain, _ = machines_chain(3, runner=Recorder(stdout=half_answer))
        with pytest.raises(ChainError, match="did not answer for every other validator"):
            chain.unreachable_pairs()
    # Complete answers, with one pair failing: that pair, and only that pair.
    class Answers(Recorder):
        def __call__(self, argv, *, timeout, input_text=None):
            self.commands.append(list(argv))
            index = next(i for i in range(3) if f"bench@{ADDRESSES[i]}" in " ".join(argv))
            lines = [f"reach validator-{other} {'FAIL' if (index, other) == (0, 1) else 'ok'}"
                     for other in range(3) if other != index]
            return subprocess.CompletedProcess(argv, 0, "\n".join(lines) + "\nreach_done 2\n", "")

    chain, _ = machines_chain(3, runner=Answers())
    assert chain.unreachable_pairs() == ["validator-0 cannot reach validator-1"]
    text = chain.reachability_script(1)
    assert text.count("echo 'reach ") == 4          # one line for a pass and one for a failure, per pair
    assert text.endswith("echo reach_done 2")       # and a count at the end
    assert "/dev/tcp/203.0.113.10/26600" in text and "/dev/tcp/203.0.113.11/" not in text


def test_a_host_that_cannot_remove_the_folder_is_reported_not_clean(tmp_path):
    class Refuses(Recorder):
        def __call__(self, argv, *, timeout, input_text=None):
            if "rm -rf --" in " ".join(argv):
                self.commands.append(list(argv))
                return subprocess.CompletedProcess(
                    argv, 1, "not removed: /var/tmp/postfiat-perfsim/RUN/validator-1", "rm: Permission denied")
            return super().__call__(argv, timeout=timeout, input_text=input_text)

    chain, _ = machines_chain(2, runner=Refuses())
    chain.created = [True, True]
    chain.started = [["rpc", "node"] for _ in range(2)]
    chain._started = True
    report_ = chain.clean_up(tmp_path, remove_remote=True)
    assert report_["hosts_not_cleaned"] == ["validator-0", "validator-1"]
    assert all(problem["phase"] == "remove the run's folder" for problem in report_["problems"])
    assert "not removed" in report_["problems"][0]["error"]
    assert chain.created == [True, True]            # still there, and still the run's to remove


def test_the_offer_signer_is_given_the_request_the_sender_sent(tmp_path, monkeypatch):
    """Pull request #523, merged to main on 5 December, made `--quote-request`
    required for `wallet-sign-offer-transaction`: the SDK signs an offer quote
    only for the request the caller sent. The simulator's sender writes that
    request down as the repository's wallet does and hands it to the signer. An
    SDK built before that change ignores the extra file."""

    import postfiat_perfsim.txkit as txkit
    from postfiat_rpc.client import RPC_VERSION, PostFiatRpcClient

    sent = []
    monkeypatch.setattr(txkit, "_run", lambda argv, **_kwargs: sent.append(list(argv)) or "{ }")
    quote = {"id": "perfsim-s-q1", "result": {"minimum_fee": 10}}

    class Client:
        def offer_fee_quote_response(self, source, payload, request_id=None):
            self.asked = (source, payload, request_id)
            return quote

    wallet = Wallet(SENDER, tmp_path / "k", backup_file=tmp_path / "b")
    sender = Sender(binaries=Binaries("node", "sdk"), wallet=wallet, endpoint="127.0.0.1:1",
                    work_dir=tmp_path, name="s", client_factory=lambda ep, t: Client())
    payload = {"operation": "offer_create", "owner": SENDER, "expiration_height": 1_000_000_000,
               "taker_gets_amount": 1}
    response = sender._quote("offer", payload)
    assert response == quote and sender.client.asked == (SENDER, payload, "perfsim-s-q1")
    request = json.loads((tmp_path / "offer-request.json").read_text())
    assert request == {
        "version": RPC_VERSION, "id": "perfsim-s-q1", "method": "offer_fee_quote",
        "params": {"source": SENDER,
                   "operation_json": json.dumps(payload, separators=(",", ":"))}}
    # It is the request the repository's client sends for the same quote.
    assert PostFiatRpcClient("127.0.0.1:1")._request(  # noqa: SLF001 - the one builder of requests
        "offer_fee_quote", request["params"], request_id="perfsim-s-q1") == request
    assert sender._sign("offer", response) == "{ }"
    argv = sent[0]
    assert argv[1] == "wallet-sign-offer-transaction"
    assert argv[argv.index("--quote-request") + 1] == str(tmp_path / "offer-request.json")
    assert argv[argv.index("--quote-response") + 1] == str(tmp_path / "offer-quote.json")
    assert argv[argv.index("--backup-file") + 1] == str(tmp_path / "b")
    # The transfer and the asset transaction take no request file.
    sender._sign("asset", response)
    assert sent[1][1] == "wallet-sign-asset-transaction" and "--quote-request" not in sent[1]
    sender._sign("transfer", response)
    assert sent[2][1] == "wallet-sign-transfer" and "--quote-request" not in sent[2]


# =============================================================================
# Review rv-521-3 fixes (each test below fails on commit 160f1ef78)
# =============================================================================

def test_compare_and_loader_reject_damaged_first_reference_with_empty_steps(tmp_path):
    """Review rv-521-3, blocker 1a (finding 3): emptying only the first
    reference's `steps` array while leaving template and C5 detail intact gave
    PASS exit 0 against a threefold-slower candidate without comparing a single
    time."""

    ref1 = result_fixture(run_id="ref-1")
    ref1["checks"].append({"id": "C5", "rule": "whole workload", "pass": True,
                           "detail": {"steps": [{"step": "transfer-L0", "confirmed": 50,
                                                 "attempted": 50, "complete": True}]}})
    ref2 = scaled(result_fixture(run_id="ref-2"), 1.02)
    ref2["checks"].append({"id": "C5", "rule": "whole workload", "pass": True,
                           "detail": {"steps": [{"step": "transfer-L0", "confirmed": 50,
                                                 "attempted": 50, "complete": True}]}})
    slow = scaled(new_build("cand-slow"), 3.0)
    slow["checks"].append({"id": "C5", "rule": "whole workload", "pass": True,
                           "detail": {"steps": [{"step": "transfer-L0", "confirmed": 50,
                                                 "attempted": 50, "complete": True}]}})
    damaged = copy.deepcopy(ref1)
    damaged["steps"] = []

    # Loader refuses damaged reference before comparison starts.
    problems = report.result_problems(damaged)
    assert problems and any("lacks template step" in p for p in problems)
    p_cand = tmp_path / "cand.json"
    p_dmg = tmp_path / "dmg.json"
    p_ref2 = tmp_path / "ref2.json"
    p_cand.write_text(json.dumps(slow))
    p_dmg.write_text(json.dumps(damaged))
    p_ref2.write_text(json.dumps(ref2))
    assert cli_main(["compare", str(p_cand), str(p_dmg), "--old-repeat", str(p_ref2)]) == 2

    # Even direct `report.compare` refuses it: NOT COMPARABLE, never PASS.
    out = report.compare(slow, [damaged, ref2])
    assert out["verdict"] == "NOT COMPARABLE" and out["exit_code"] == 4
    assert out["pass"] is False and out["times_judged_against_a_measured_spread"] is False
    assert any("lacks template step" in r for r in out["not_comparable_because"])

    # Also validate extra/unexpected step and incomplete reference coverage.
    extra_step = copy.deepcopy(ref1)
    extra_step["steps"].append({**ref1["steps"][0], "name": "invented-step"})
    assert report.compare(slow, [extra_step, ref2])["verdict"] == "NOT COMPARABLE"
    bad_cov = copy.deepcopy(ref1)
    bad_cov["steps"][0]["workload"]["complete"] = False
    assert report.compare(slow, [bad_cov, ref2])["verdict"] == "NOT COMPARABLE"


def test_compare_refuses_candidate_used_as_its_own_reference():
    """Review rv-521-3, blocker 1a (finding 3): an unchanged candidate could
    serve as one of its own two references."""

    r1 = result_fixture(run_id="same-1")
    r2 = scaled(result_fixture(run_id="same-2"), 1.01)
    out = report.compare(r2, [r1, copy.deepcopy(r2)])
    assert out["verdict"] == "NOT COMPARABLE" and out["exit_code"] == 4
    assert any("cannot be its own reference" in r for r in out["not_comparable_because"])
    out_single = report.compare(r1, copy.deepcopy(r1))
    assert out_single["verdict"] == "NOT COMPARABLE" and out_single["exit_code"] == 4


def test_compare_never_passes_when_no_time_was_judged():
    """Review rv-521-3, blocker 1a (finding 3): compare must never report PASS
    unless times were actually judged against a measured spread."""

    def short_times(run):
        step = run["steps"][0]
        step["transactions"].update(attempted=5, confirmed=5)
        step["workload"] = workload({"transactions": 5}, 5, 5)
        run["template"]["content"]["steps"] = [{"name": "transfer-L0", "transactions": 5}]
        for c in run["checks"]:
            if c["id"] == "C5":
                c["detail"]["steps"][0].update(attempted=5, confirmed=5)
        step["time_to_confirm_s"] = series(1.0, count=5)
        step["time_until_final_s"] = series(0.9, count=5)
        step["blocks"]["count"] = 5
        step["blocks"]["gap_s"] = series(0.5, count=5)
        step["blocks"]["make_block_s"] = series(0.3, count=5)
        return run

    old = [short_times(result_fixture(run_id="o1")), short_times(result_fixture(run_id="o2"))]
    cand = short_times(new_build("cand"))
    out = report.compare(cand, old)
    assert out["times_judged_against_a_measured_spread"] is False
    assert out["verdict"] == "NOT DECIDED" and out["exit_code"] == 3 and out["pass"] is False
    assert "no time or rate was judged" in report.headline(out) or out["not_decided"] > 0


def test_compare_handles_mixed_candidate_repeats_with_missing_p95_without_typeerror():
    """Review rv-521-3, blocker 1a (finding 3): a mixed candidate repeat with
    one present p95 and one legitimately unavailable p95 raised TypeError."""

    old = two_references()
    cand_full = new_build("c1")
    cand_short = new_build("c2")
    cand_short["steps"][0]["blocks"]["make_block_s"] = series(0.3, count=39)  # p95=None, too_few_for=['p95','p99']
    out = report.compare([cand_full, cand_short], old)
    assert out["verdict"] == "NOT DECIDED" and out["exit_code"] == 3
    mk_p95 = row(out, "time to make a block, p95")
    assert mk_p95["verdict"] == "not decided" and "too few observations" in (mk_p95["reason"] or "")

    # A candidate repeat genuinely missing p95 (not `too_few_for` and not `withheld`) must FAIL, not crash.
    cand_broken = new_build("c3")
    cand_broken["steps"][0]["blocks"]["make_block_s"]["p95"] = None
    cand_broken["steps"][0]["blocks"]["make_block_s"]["too_few_for"] = ["p99"]
    out_missing = report.compare([cand_full, cand_broken], old)
    assert out_missing["verdict"] == "FAIL" and out_missing["exit_code"] == 1
    assert row(out_missing, "time to make a block, p95")["verdict"] == "missing"


def test_run_against_publishes_result_with_comparison_in_one_write(tmp_path, monkeypatch):
    """Review rv-521-3, KPI colors / open work 1: `run --against` must not first
    publish raw PASS and then rewrite `result.json` with the comparison."""

    import postfiat_perfsim.runner as runner_module

    published_results = []
    real_write_atomic = runner_module.write_atomic

    def spy_write_atomic(path, text):
        if Path(path).name == "result.json":
            published_results.append(json.loads(text))
        return real_write_atomic(path, text)

    monkeypatch.setattr(runner_module, "write_atomic", spy_write_atomic)
    base = result_fixture(run_id="ref-1")
    ref2 = scaled(result_fixture(run_id="ref-2"), 1.02)
    cand = new_build("cand-live", types_headline="2 of 3 transaction types measured")
    run = fake_run(tmp_path, lambda _run: None)
    run.against = [base, ref2]
    run.build_result = lambda *_a, **_kw: copy.deepcopy(cand)
    res = run.execute()
    assert len(published_results) == 1
    assert published_results[0]["comparison"]["verdict"] == "PASS"
    assert published_results[0]["comparison"]["times_judged_against_a_measured_spread"] is True
    assert published_results[0]["outcome"] == "PASS"
    assert res["comparison"]["reference_run_ids"] == ["ref-1", "ref-2"]


def test_stop_kill_never_signals_a_reused_session_or_its_children(tmp_path):
    """Review rv-521-3, blocker 1b (finding 4): the KILL path scanned and
    signalled the recorded session even after recognizing a reused PID, exposing
    an unrelated session that now owns that PID."""

    host = LocalHost(name="v", address="127.0.0.1", work_dir=str(tmp_path))
    # Unrelated process that leads its OWN session and has a child in it.
    other = subprocess.Popen(["sh", "-c", "sleep 300 & wait"], start_new_session=True)
    try:
        time.sleep(0.25)
        other_start = starttime_of(other.pid)
        other_members_before = subprocess.run(
            ["ps", "-o", "pid=", "-s", str(other.pid)], capture_output=True, text=True
        ).stdout.split()
        assert len(other_members_before) >= 2
        # Point svc.pid / svc.start at other.pid with an older start time (reused session!).
        (tmp_path / "svc.pid").write_text(f"{other.pid}\n")
        (tmp_path / "svc.start").write_text(
            f"{other.pid} {other_start - 10} {other.pid} {_rv4_boot_id()} {host.owner_token}\n")
        assert host.alive("svc") is False
        host.sh(host.stop_script("svc", "TERM"))
        host.sh(host.stop_script("svc", "KILL"))
        time.sleep(0.3)
        assert other.poll() is None
        other_members_after = subprocess.run(
            ["ps", "-o", "pid=", "-s", str(other.pid)], capture_output=True, text=True
        ).stdout.split()
        assert set(other_members_before) <= set(other_members_after)
    finally:
        try:
            os.killpg(other.pid, signal.SIGKILL)
        except OSError:
            pass
        other.wait()

    # Case 2: unrelated session whose leader already exited (`state=gone`), leaving
    # an unrelated child in session `orphan_sid` without POSTFIAT_PERFSIM_OWNER.
    child_pid_file = tmp_path / "unrelated-child.pid"
    launcher = subprocess.Popen(
        ["sh", "-c", f"sleep 300 >/dev/null 2>&1 < /dev/null & echo $! > {shlex.quote(str(child_pid_file))}"],
        start_new_session=True,
    )
    orphan_sid = launcher.pid
    launcher.wait(timeout=5)
    deadline = time.monotonic() + 5
    while not child_pid_file.exists() and time.monotonic() < deadline:
        time.sleep(0.05)
    unrelated_child = int(child_pid_file.read_text().strip())
    try:
        (tmp_path / "svc.pid").write_text(f"{orphan_sid}\n")
        (tmp_path / "svc.start").write_text(
            f"{orphan_sid} 1 {orphan_sid} {_rv4_boot_id()} {host.owner_token}\n")
        host.sh(host.stop_script("svc", "KILL"))
        time.sleep(0.2)
        assert Path(f"/proc/{unrelated_child}/stat").exists()  # unrelated orphan untouched!
    finally:
        try:
            os.kill(unrelated_child, signal.SIGKILL)
        except OSError:
            pass

    # Case 3: OUR spawned service whose leader is SIGKILLed leaving OUR child in our session.
    host.spawn("ours", ["sh", "-c", "sleep 300 & wait"], max_seconds=120)
    time.sleep(0.3)
    our_sid = int((tmp_path / "ours.pid").read_text().strip())
    # Kill only the session leader (timeout); children keep POSTFIAT_PERFSIM_OWNER and our_sid.
    os.kill(our_sid, signal.SIGKILL)
    time.sleep(0.3)
    host.sh(host.stop_script("ours", "KILL"))
    remaining = subprocess.run(
        ["ps", "-o", "pid=,stat=", "-s", str(our_sid)], capture_output=True, text=True
    ).stdout
    live_remaining = [line for line in remaining.splitlines() if line.split() and not line.split()[1].startswith("Z")]
    assert live_remaining == []


def test_recovery_waits_for_ssh_forward_and_checks_port(tmp_path):
    """Review rv-521-3, blocker 1b (finding 4): recovery sent TERM to an SSH
    forward without waiting, escalating to KILL, or checking the port."""

    port = chain_module.free_port(31500, 32600)
    # Process that binds `port` and ignores SIGTERM so recovery MUST wait, escalate
    # to SIGKILL, and confirm the port is closed.
    tunnel_tok = f"test-chain:validator-0:{port}:27650"
    stubborn = subprocess.Popen([
        sys.executable, "-c",
        f"import signal, socket, time; signal.signal(signal.SIGTERM, signal.SIG_IGN); "
        f"s = socket.socket(); s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1); "
        f"s.bind(('127.0.0.1', {port})); s.listen(1); print('READY', flush=True); time.sleep(300)",
    ], stdout=subprocess.PIPE, text=True, env={**os.environ, "POSTFIAT_PERFSIM_TUNNEL_OWNER": tunnel_tok})
    try:
        assert stubborn.stdout.readline().strip() == "READY"
        assert not chain_module.port_closed(port)
        st = starttime_of(stubborn.pid)
        state = {
            "schema": "postfiat-performance-simulator-run-state-v3",
            "chain_id": "test-chain",
            "owner_token": "test-chain",
            "hosts": [],
            "tunnels": [{"host": "validator-0", "local_port": port, "remote_port": 27650,
                         "pid": stubborn.pid, "starttime": st, "boot_id": _rv4_boot_id(),
                         "owner_token": tunnel_tok}],
        }
        (tmp_path / "run-state.json").write_text(json.dumps(state))
        # Shorten wait_s via monkeypatch? No, wait_s=10s is fine or test via close_tunnel_entry directly + stop_run.
        orig_close = chain_module.close_tunnel_entry
        problems = stop_run(tmp_path, log=lambda _m: None)
        assert problems == []
        assert stubborn.wait(timeout=5) is not None
        assert chain_module.port_closed(port)
        updated = json.loads((tmp_path / "run-state.json").read_text())
        assert updated["tunnels"] == []
        assert orig_close is chain_module.close_tunnel_entry
    finally:
        if stubborn.poll() is None:
            stubborn.kill()
            stubborn.wait()


def test_cleanup_and_stop_preserve_recovery_evidence_on_stop_or_fetch_failure(tmp_path):
    """Review rv-521-3, blocker 1b (finding 4): normal remote cleanup deleted
    identity files and original logs even after a stop or fetch failure,
    defeating retry; recovery with `--remove-remote` did the same on stop failure."""

    # Case A: fetch failure during normal clean_up must NOT remove remote dir.
    class FailFetch(Recorder):
        def __call__(self, argv, *, timeout, input_text=None):
            self.commands.append(list(argv))
            if argv[0] == "scp" and "loop-events.jsonl" in " ".join(argv):
                return subprocess.CompletedProcess(argv, 1, "", "scp lost connection")
            return subprocess.CompletedProcess(argv, 0, "gone\n", "")

    rec = FailFetch()
    chain, _ = machines_chain(2, runner=rec)
    chain.created = [True, True]
    chain.started = [["node"], ["node"]]
    chain.ran = [{"node"}, {"node"}]
    rep = chain.clean_up(tmp_path / "out", remove_remote=True)
    assert any(p["phase"] == "fetch loop-events.jsonl" for p in rep["problems"])
    assert not any("rm -rf" in " ".join(c) for c in rec.commands)
    assert chain.created == [True, True]

    # Case B: stop_run with --remove-remote must NOT remove remote dir when kill fails.
    class FailKill(Recorder):
        def __call__(self, argv, *, timeout, input_text=None):
            self.commands.append(list(argv))
            if "kill -KILL" in " ".join(argv):
                return subprocess.CompletedProcess(argv, 1, "", "still running")
            return subprocess.CompletedProcess(argv, 0, "zombie\n", "")

    fk = FailKill()
    chain2, hosts2 = machines_chain(1, runner=fk)
    chain2.created = [True]
    chain2.started = [["node"]]
    chain2.identities = [{"node": {"pid": 300, "starttime": 700, "session": 300,
                                   "boot_id": _rv4_boot_id(), "owner_token": chain2.owner_token}}]
    state_dir = tmp_path / "recover"
    state_dir.mkdir()
    (state_dir / "run-state.json").write_text(json.dumps(chain2.state()))
    problems = stop_run(state_dir, remove_remote=True, runner=fk, log=lambda _m: None)
    assert any(p["phase"] == "kill node" for p in problems)
    assert any(p["phase"] == "remove" for p in problems)
    assert not any("rm -rf" in " ".join(c) for c in fk.commands)
    persisted = json.loads((state_dir / "run-state.json").read_text())
    assert persisted["hosts"][0]["created"] is True
    assert persisted["hosts"][0]["services"] == ["node"]


def test_lost_acknowledgement_during_deploy_and_spawn_still_allows_safe_recovery(tmp_path):
    """Review rv-521-3, open work 2: a lost SSH acknowledgement after remote
    mkdir or spawn must still leave recovery able to clean up safely without
    touching a stranger's folder."""

    # Case A: mkdir transport drop (exit 255) marks created_uncertain + owner_token.
    class DropMkdir(Recorder):
        def __call__(self, argv, *, timeout, input_text=None):
            self.commands.append(list(argv))
            return subprocess.CompletedProcess(argv, 255, "", "Connection closed")

    chain, _ = machines_chain(1, runner=DropMkdir())
    chain.run_dir = tmp_path
    with pytest.raises(HostError, match=r"command failed \(255\)"):
        chain.deploy("ab" * 32, parallel=1)
    assert chain.created == [False] and chain.created_uncertain == [True]
    state = chain.state()
    assert state["hosts"][0]["created_uncertain"] is True and state["owner_token"] == chain.chain_id

    # Verify owner_token guard on a real filesystem: removes ours, refuses a stranger's.
    ours = tmp_path / "uncertain" / "validator-0"
    ours.mkdir(parents=True)
    (ours / ".perfsim-owner").write_text("run-token-1\n")
    h_ours = LocalHost(name="v", address="127.0.0.1", work_dir=str(ours))
    h_ours.sh(h_ours.remove_script(owner_token="run-token-1"))
    assert not ours.exists()

    stranger = tmp_path / "stranger" / "validator-0"
    stranger.mkdir(parents=True)
    (stranger / "keep.txt").write_text("precious")
    h_stranger = LocalHost(name="v", address="127.0.0.1", work_dir=str(stranger))
    with pytest.raises(HostError, match=r"command failed \(4\)"):
        h_stranger.sh(h_stranger.remove_script(owner_token="run-token-1"))
    assert (stranger / "keep.txt").read_text() == "precious"

    # Case B: lost ack during spawn leaves service recorded in state for recovery.
    class DropAfterSpawn(Recorder):
        def __call__(self, argv, *, timeout, input_text=None):
            self.commands.append(list(argv))
            text = " ".join(argv)
            if ".start" in text and "cat " in text:
                return subprocess.CompletedProcess(argv, 255, "", "Connection closed")
            return subprocess.CompletedProcess(argv, 0, "", "")

    chain_s, _ = machines_chain(1, runner=DropAfterSpawn())
    chain_s.created = [True]
    with pytest.raises(HostError, match=r"command failed \(255\)"):
        chain_s._spawn_service(0, "node", ["true"])
    assert "node" in chain_s.started[0] and "node" in chain_s.spawn_uncertain[0]
    # And stop_script with allow_absent=True exits 0 cleanly if spawn never reached the host.
    empty_dir = tmp_path / "never-spawned"
    empty_dir.mkdir()
    h_empty = LocalHost(name="v", address="127.0.0.1", work_dir=str(empty_dir))
    assert h_empty.sh(h_empty.stop_script("node", "KILL", allow_absent=True)).strip() == "absent"


def test_remove_script_never_removes_preexisting_parent_and_stop_clears_state(tmp_path):
    """Review rv-521-3, finding 1: cleanup called rmdir on the parent even when
    the parent already existed, and successful `stop --remove-remote` left old
    ownership flags in `run-state.json`."""

    from postfiat_perfsim.hosts import SshHost

    # Pre-existing empty parent must survive remove_script.
    existing_parent = tmp_path / "preexisting-parent"
    existing_parent.mkdir()
    work_existing = existing_parent / "validator-0"
    ssh_host = SshHost(name="validator-0", address=ADDRESSES[0], work_dir=str(work_existing))
    chain = Chain(hosts=[ssh_host], node_bin=Path("/bin/true"), run_dir=tmp_path,
                  chain_id="chain-parent-test", settings=NodeSettings(),
                  p2p_base_port=26600, rpc_base_port=27650)
    local_exec = LocalHost(name="validator-0", address="127.0.0.1", work_dir=str(work_existing))
    local_exec.sh(chain.make_folder_script(0))
    assert work_existing.is_dir() and not (work_existing / ".perfsim-created-parent").exists()
    local_exec.sh(ssh_host.remove_script())
    assert not work_existing.exists()
    assert existing_parent.is_dir()  # pre-existing parent was NOT removed!

    # Newly created parent IS removed once leaf is gone.
    new_parent = tmp_path / "fresh-run-parent"
    work_new = new_parent / "validator-0"
    ssh_new = SshHost(name="validator-0", address=ADDRESSES[0], work_dir=str(work_new))
    chain_new = Chain(hosts=[ssh_new], node_bin=Path("/bin/true"), run_dir=tmp_path,
                      chain_id="chain-new-parent", settings=NodeSettings(),
                      p2p_base_port=26600, rpc_base_port=27650)
    local_new = LocalHost(name="validator-0", address="127.0.0.1", work_dir=str(work_new))
    local_new.sh(chain_new.make_folder_script(0))
    assert (work_new / ".perfsim-created-parent").exists()
    local_new.sh(ssh_new.remove_script())
    assert not work_new.exists() and not new_parent.exists()

    # Successful `stop --remove-remote` clears ownership flags so a retry sends zero commands.
    chain3, _ = machines_chain(2)
    chain3.created = [True, True]
    chain3.started = [["node"], ["rpc"]]
    boot = _rv4_boot_id()
    chain3.identities = [
        {"node": {"pid": 301, "starttime": 701, "session": 301, "boot_id": boot, "owner_token": chain3.owner_token}},
        {"rpc": {"pid": 302, "starttime": 702, "session": 302, "boot_id": boot, "owner_token": chain3.owner_token}},
    ]
    state_dir = tmp_path / "cleared-state"
    state_dir.mkdir()
    (state_dir / "run-state.json").write_text(json.dumps(chain3.state()))
    rec1 = Recorder(stdout="gone\n")
    assert stop_run(state_dir, remove_remote=True, runner=rec1, log=lambda _m: None) == []
    saved = json.loads((state_dir / "run-state.json").read_text())
    assert all(h["created"] is False and h["services"] == [] for h in saved["hosts"])
    rec2 = Recorder(stdout="gone\n")
    assert stop_run(state_dir, remove_remote=True, runner=rec2, log=lambda _m: None) == []
    assert rec2.commands == []


def test_preflight_refuses_failed_probes_and_existing_empty_work_dir(tmp_path):
    """Review rv-521-3, finding 5: failed `ps` became zero through its pipeline,
    failed `ss`/`df` could slip through or TypeError, and an existing empty
    destination passed preflight."""

    host = LocalHost(name="v", address="127.0.0.1", work_dir=str(tmp_path / "run" / "validator-0"))
    script = host.preflight_script([26600, 27650])
    # Simulate failing `ps`, failing `ss`/`netstat`, and failing `df`.
    broken = parse_facts(host.sh(
        "ps() { return 1; }; ss() { return 1; }; netstat() { return 1; }; df() { return 1; }; " + script
    ))
    assert broken["node_processes"] == "unknown"
    assert broken["ports_in_use"] == "unknown"
    assert broken["free_kb"] == "unknown"
    problems = preflight_problems([host], [broken])
    assert any("could not be counted" in p for p in problems)
    assert any("ports cannot be checked" in p for p in problems)
    assert any("free disk space could not be read" in p for p in problems)

    # An existing empty destination folder must be refused at preflight.
    _, hosts = machines_chain(1)
    empty_problems = preflight_problems([hosts[0]], [fact("a", work_dir_entries=0)])
    assert empty_problems and "already exists (empty)" in empty_problems[0]


def test_machines_comparison_uses_preflight_machine_id_and_refuses_missing_ids():
    """Review rv-521-3, finding 5: a failed post-deploy fact read left no
    top-level machine ID while preflight's verified ID was nested, and two runs
    lacking machine IDs compared as identical machines."""

    def nested_only(ids):
        return [{"name": f"validator-{i}",
                 "machine": {"cpu_model": "c", "vcpus": 2,
                             "preflight": {"machine_id_sha256": m}}}
                for i, m in enumerate(ids)]

    def no_ids():
        return [{"name": f"validator-{i}", "machine": {"cpu_model": "c", "vcpus": 2}}
                for i in range(2)]

    old = [result_fixture(run_id=f"o{i}", mode="machines", validators=nested_only(["m1", "m2"]))
           for i in (1, 2)]
    same = report.compare(new_build(mode="machines", validators=nested_only(["m1", "m2"])), old)
    assert same["verdict"] == "PASS"
    diff = report.compare(new_build(mode="machines", validators=nested_only(["m1", "m9"])), old)
    assert diff["verdict"] == "NOT COMPARABLE"

    # Both runs missing machine IDs must NEVER compare as "same machines".
    old_blank = [result_fixture(run_id=f"b{i}", mode="machines", validators=no_ids()) for i in (1, 2)]
    cand_blank = new_build(mode="machines", validators=no_ids())
    out = report.compare(cand_blank, old_blank)
    assert out["verdict"] == "NOT COMPARABLE"
    assert any("lacks a machine id" in r for r in out["not_comparable_because"])


def test_c9_validates_against_configured_sample_interval_and_requires_usable_fields():
    """Review rv-521-3, finding 6: keeping only first and last of 36 readings
    passed all checks, keeping timestamp-only lines with no service/resource
    fields also passed all checks, and C4 defaulted absent service status to up."""

    # Case A: 35-second run at sample_interval_s=1 with only first & last sample kept.
    sparse = small_run(blocks=35)
    sparse["rules"] = {"sample_interval_s": 1.0}
    for name in sparse["validator_names"]:
        sparse["samples"][name] = [sparse["samples"][name][0], sparse["samples"][name][-1]]
    assert failed_checks(sparse) == ["C9"]
    assert any(item.get("problem") == "a hole between two samples"
               for item in detail(sparse, "C9")["incomplete"])

    # Case B: two timestamps with NO service or resource data.
    bare = small_run(blocks=6)
    bare["rules"] = {"sample_interval_s": 1.0}
    for name in bare["validator_names"]:
        bare["samples"][name] = [{"unix_ms": 9_000}, {"unix_ms": 16_000}]
    out = metrics.evaluate(**bare)
    failed = [c["id"] for c in out["checks"] if not c["pass"]]
    assert "C4" in failed and "C9" in failed
    assert out["validators"][0]["node_unknown_samples"] == 2
    assert out["validators"][0]["rpc_unknown_samples"] == 2
    assert out["validators"][0]["node_down_samples"] == 0  # unknown, not silently up or mislabelled down
    assert out["memory_per_validator_mb"]["count"] == 0


def test_unread_clock_produces_strict_json_null_with_reason_and_no_double_doubling():
    """Review rv-521-3, finding 8: an unread end clock emitted numeric gap_s
    with `clock_error_ms_at_most=Infinity` (rejected by strict JSON), and
    long_run_numbers doubled an already doubled gap clock bound."""

    raw = long_inputs()
    unread_end = {
        "validator-0": clock_reading(0.0),
        "validator-1": {"start": {"offset_ms": 0.0, "uncertainty_ms": 5.0, "client_unix_ms": 9_000},
                        "end": {"offset_ms": None, "uncertainty_ms": None, "client_unix_ms": None}},
    }
    out = metrics.evaluate(**raw, clocks=unread_end)
    # Must serialize under strict JSON (allow_nan=False).
    serialized = json.dumps(out, allow_nan=False)
    assert "Infinity" not in serialized
    gap = out["steps"][0]["blocks"]["gap_s"]
    assert gap["median"] is None and gap["clock_error_ms_at_most"] is None and gap.get("withheld")
    assert out["long_run"]["gap"]["verdict"] == "undecidable"
    assert out["long_run"]["gap"]["first_quarter_median_ms"] is None

    # No double-doubling: clock_error=40 ms -> gap_error=80 ms <= 100 ms (10% of 1,000 ms gap) -> holds!
    within = {"validator-0": {"start": {"offset_ms": 0.0, "uncertainty_ms": 10.0, "client_unix_ms": 9_000},
                              "end": {"offset_ms": 30.0, "uncertainty_ms": 10.0, "client_unix_ms": 700_000}},
              "validator-1": clock_reading(0.0)}
    out_ok = metrics.evaluate(**raw, clocks=within)
    assert out_ok["clock_error_ms_at_most"] == 40.0
    assert out_ok["steps"][0]["blocks"]["gap_s"]["clock_error_ms_at_most"] == 80.0
    assert out_ok["long_run"]["gap"]["verdict"] == "holds"

    # clock_error=60 ms -> gap_error=120 ms > 100 ms -> undecidable, citing 120 ms (not 240 ms).
    over = {"validator-0": {"start": {"offset_ms": 0.0, "uncertainty_ms": 10.0, "client_unix_ms": 9_000},
                            "end": {"offset_ms": 50.0, "uncertainty_ms": 10.0, "client_unix_ms": 700_000}},
            "validator-1": clock_reading(0.0)}
    out_over = metrics.evaluate(**raw, clocks=over)
    assert out_over["long_run"]["gap"]["verdict"] == "undecidable"
    assert "120 ms apart" in out_over["long_run"]["gap"]["undecidable_because"]


def test_compare_propagates_clock_uncertainty_and_matches_run_against_on_undecidable_c1(tmp_path, monkeypatch):
    """Review rv-521-3, finding 8: comparator ignored `clock_error_ms_at_most`,
    and standalone `compare` returned FAIL on a valid candidate with only an
    undecidable C1 while `run --against` returned NOT DECIDED."""

    old = two_references()  # gap_s median = 0.5 s (o1) and 0.52 s (o2), limit ~14.2%
    # Candidate with 150 ms clock error on a 0.5 s gap = 30% uncertainty (> limit!):
    # unchanged 0% shift MUST be NOT DECIDED (never false PASS).
    uncertain = new_build("c-unc")
    uncertain["steps"][0]["blocks"]["gap_s"]["clock_error_ms_at_most"] = 150.0
    out_unc = report.compare(uncertain, old)
    gap_row = row(out_unc, "gap between blocks, median")
    assert gap_row["verdict"] == "not decided" and gap_row["clock_uncertainty_pct"] == 30.0
    assert out_unc["verdict"] == "NOT DECIDED" and report.WHY_CLOCK in out_unc["not_enough_evidence_by_kind"]

    # A 20% shift inside 30% clock uncertainty MUST NOT falsely FAIL.
    shifted = new_build("c-shift")
    shifted["steps"][0]["blocks"]["gap_s"] = {**series(0.60), "clock_error_ms_at_most": 150.0}
    out_shift = report.compare(shifted, old)
    assert row(out_shift, "gap between blocks, median")["verdict"] == "not decided"
    assert out_shift["verdict"] == "NOT DECIDED"

    # A 60% slowdown (60% - 30% = 30% > limit) STILL fails cleanly.
    really_slow = new_build("c-slow")
    really_slow["steps"][0]["blocks"]["gap_s"] = {**series(0.80), "clock_error_ms_at_most": 150.0}
    out_slow = report.compare(really_slow, old)
    assert row(out_slow, "gap between blocks, median")["verdict"] == "worse"
    assert out_slow["verdict"] == "FAIL"

    # Candidate with ONLY an undecidable C1 (valid run, no failed decidable checks):
    # BOTH standalone `compare` AND `run --against` must return NOT DECIDED (exit 3).
    undec_checks = copy.deepcopy(new_build("c-undec-c1")["checks"])
    undec_checks[0] = {"id": "C1", "rule": "no stop", "pass": False, "undecidable": True,
                       "reason": "clocks moved"}
    undec_c1 = new_build("c-undec-c1", **{
        "pass": False, "outcome": "NOT DECIDED", "undecidable": ["C1"],
        "checks": undec_checks,
    })
    out_c1 = report.compare(undec_c1, old)
    assert out_c1["verdict"] == "NOT DECIDED" and out_c1["exit_code"] == 3
    p_cand = tmp_path / "undec_c1.json"
    p_o1 = tmp_path / "o1.json"
    p_o2 = tmp_path / "o2.json"
    p_cand.write_text(json.dumps(undec_c1))
    p_o1.write_text(json.dumps(old[0]))
    p_o2.write_text(json.dumps(old[1]))
    assert cli_main(["compare", str(p_cand), str(p_o1), "--old-repeat", str(p_o2)]) == 3
    # Same candidate WITH a real regression fails in BOTH entry points (exit 1).
    undec_c1_slow = scaled(copy.deepcopy(undec_c1), 3.0)
    assert report.compare(undec_c1_slow, old)["verdict"] == "FAIL"


def test_plan_uses_port_placeholder_for_ssh_forward():
    """Review rv-521-3, finding 10: the printed forward hardcoded 31000 + 20*i
    while execution dynamically searches for a free port."""

    chain, _ = machines_chain(3)
    lines = dict(chain.plan_lines(1))
    forward_cmd = lines["forward the RPC to this machine (an ssh -N that stays open until the run ends)"]
    assert "<free local port>" in forward_cmd
    assert "31020" not in forward_cmd


def test_local_6_template_is_structurally_able_to_reach_comparison_pass():
    """Requirement 3 & 4: local-6 has enough observations in every step to reach
    a valid comparison PASS, while keeping C6 limits unchanged."""

    tpl = load_template("local-6")
    for step in tpl["steps"]:
        if step["senders"] == 1:
            assert step.get("transactions", 0) >= 41, f"{step['name']} needs >= 41 tx for >= 40 gaps"
        else:
            assert step.get("blocks", 0) >= 41, f"{step['name']} needs >= 41 blocks for >= 40 gaps"
    # C6 limits unchanged per requirement 4.
    assert tpl["long_run"] == {
        "min_blocks": 200, "max_rise_pct": 20,
        "max_rise_pct_per_1000_blocks": 20, "max_more_failed_proposals": 2,
    }


# =============================================================================
# Review rv-521-4 fixes & root-cause attacks (every test below is RED on a1c6943fe)
# =============================================================================

def _rv4_validators(count: int, mem_mb: float, *, mode: str = "local") -> list[dict]:
    both_kb = int(round(mem_mb * 1024))
    rpc_kb = int(round(both_kb * 0.2))
    node_kb = both_kb - rpc_kb
    out = []
    for i in range(count):
        machine = {"cpu_model": "cpu", "vcpus": 32, "machine_id_sha256": f"m{i}" if mode == "machines" else "m1"}
        out.append({
            "name": f"validator-{i}",
            "samples": 20,
            "memory_peak_kb": {
                "node": node_kb, "rpc": rpc_kb, "both": both_kb,
                "both_at_one_sample": both_kb - 1024,
                "node_sampled": node_kb, "rpc_sampled": rpc_kb,
            },
            "threads_peak": {"node": 12, "rpc": 8},
            "open_files_peak": {"node": 20, "rpc": 10},
            "cpu_s_per_block": {"node": 0.25, "rpc": 0.05},
            "cpu_window": {"node": {"from_unix_ms": 0, "to_unix_ms": 1000, "blocks": 50},
                           "rpc": {"from_unix_ms": 0, "to_unix_ms": 1000, "blocks": 50}},
            "data_dir_kb": {"first": 1000, "last": 35000, "growth_per_block": 680.0,
                            "window": {"from_unix_ms": 0, "to_unix_ms": 1000, "blocks": 50}},
            "node_down_samples": 0, "rpc_down_samples": 0,
            "node_unknown_samples": 0, "rpc_unknown_samples": 0,
            "loop_starts": 1, "machine": machine,
        })
    return out


def _rv4_full_checks(step_name: str = "transfer-L0") -> list[dict]:
    return [
        {"id": "C1", "rule": "no stop", "pass": True, "detail": {}},
        {"id": "C2", "rule": "nothing lost, nothing twice", "pass": True, "detail": {}},
        {"id": "C3", "rule": "one state", "pass": True, "detail": {}},
        {"id": "C4", "rule": "no crash", "pass": True, "detail": {}},
        {"id": "C5", "rule": "every step ran its whole workload and confirmed transactions", "pass": True,
         "detail": {"steps": [{"step": step_name, "confirmed": 50, "attempted": 50, "complete": True}]}},
        {"id": "C8", "rule": "transactions are answered", "pass": True, "detail": {}},
        {"id": "C9", "rule": "the records are complete and cover the run", "pass": True, "detail": {}},
        {"id": "I1", "rule": "informative", "pass": True, "detail": {}},
    ]


def _rv4_strict_result(run_id: str, *, started_utc: str, chain_id: str, genesis_hash: str,
                       mem_mb: float = 120.0, mode: str = "local", validators_count: int = 6,
                       new_binary: bool = False, clock_error_ms: float | None = 0.0) -> dict:
    base = new_build(run_id) if new_binary else result_fixture(run_id=run_id)
    base["mode"] = mode
    base["started_utc"] = started_utc
    base["ended_utc"] = started_utc[:-1] + "9Z" if started_utc.endswith("Z") else started_utc + "-end"
    base["chain"] = {
        "chain_id": chain_id, "genesis_hash": genesis_hash, "validators": validators_count,
        "faults_tolerated": (validators_count - 1) // 3, "storage": "transactional",
        "signature_scheme": "ML-DSA-65", "vote_format": "postfiat-consensus-vote-v2",
        "benchmark_edition": 1,
    }
    base["validators"] = _rv4_validators(validators_count, mem_mb, mode=mode)
    base["memory_per_validator_mb"] = {
        "count": validators_count, "min": mem_mb, "q1": mem_mb, "median": mem_mb,
        "q3": mem_mb, "p95": None, "p99": None, "max": mem_mb, "mean": mem_mb,
        "too_few_for": ["p95", "p99"],
    }
    base["checks"] = _rv4_full_checks()
    base["clocks"] = {"limit_ms": 50.0, "validators": [], "m2_withheld": None,
                      "error_ms_at_most": clock_error_ms}
    base["clean_up"] = {"problems": [], "hosts_not_cleaned": []}
    return base


def _rv4_boot_id() -> str:
    return Path("/proc/sys/kernel/random/boot_id").read_text().strip()


def test_rv4_item1_damaged_reference_cannot_turn_regression_green(tmp_path):
    """Review rv-521-4, item 1 (and disposition #5, #7): deleting memory,
    workload, checks, validators, embedded template, LOCAL machine ID, or the
    nested build-record SDK hash from one reference turned a 20% memory
    regression (or valid comparison) into PASS exit 0."""

    ref1 = _rv4_strict_result("ref-1", started_utc="2026-12-05T10:00:00Z",
                              chain_id="chain-ref-1", genesis_hash="gen-ref-1", mem_mb=100.0)
    ref2 = _rv4_strict_result("ref-2", started_utc="2026-12-05T10:20:00Z",
                              chain_id="chain-ref-2", genesis_hash="gen-ref-2", mem_mb=120.0)
    cand = _rv4_strict_result("cand-1", started_utc="2026-12-05T10:40:00Z",
                              chain_id="chain-cand-1", genesis_hash="gen-cand-1", mem_mb=120.0,
                              new_binary=True)

    p_cand = tmp_path / "cand.json"
    p_ref1 = tmp_path / "ref1.json"
    p_ref2 = tmp_path / "ref2.json"
    p_cand.write_text(json.dumps(cand))
    p_ref1.write_text(json.dumps(ref1))
    p_ref2.write_text(json.dumps(ref2))

    # Control: intact references catch the 20% memory regression (100 MB -> 120 MB).
    assert cli_main(["compare", str(p_cand), str(p_ref1), "--old-repeat", str(p_ref2)]) == 1

    mutations = {
        "missing_memory": lambda r: r.pop("memory_per_validator_mb", None),
        "empty_memory": lambda r: r.__setitem__("memory_per_validator_mb", {}),
        "missing_workload": lambda r: r["steps"][0].pop("workload", None),
        "only_c1_check": lambda r: r.__setitem__("checks", [r["checks"][0]]),
        "missing_validators": lambda r: r.__setitem__("validators", []),
        "missing_template_content": lambda r: r["template"].pop("content", None),
        "missing_local_machine_id": lambda r: r["client"].pop("machine_id_sha256", None),
        "missing_build_record_sdk_hash": lambda r: r["build"]["build_record"].pop("sdk_binary_sha256", None),
    }
    for label, mutate in mutations.items():
        dmg = copy.deepcopy(ref1)
        mutate(dmg)
        p_dmg = tmp_path / f"dmg_{label}.json"
        p_dmg.write_text(json.dumps(dmg))
        # Strict loader must refuse on CLI (exit 2), NEVER exit 0 (PASS).
        cli_rc = cli_main(["compare", str(p_cand), str(p_dmg), "--old-repeat", str(p_ref2)])
        assert cli_rc != 0, f"{label}: CLI compare exited 0 on damaged reference"
        assert cli_rc == 2, f"{label}: expected exit 2 from strict loader, got {cli_rc}"
        # Even bypassing CLI, report.compare must refuse (NOT COMPARABLE exit 4), never PASS.
        out = report.compare(cand, [dmg, ref2])
        assert out["verdict"] == "NOT COMPARABLE" and out["exit_code"] == 4, (
            f"{label}: direct compare returned {out['verdict']} instead of NOT COMPARABLE")


def test_rv4_item2_copied_measurement_with_new_run_ids_cannot_count_as_three_runs(tmp_path):
    """Review rv-521-4, item 2: copying one real committed result three times
    and changing only the run IDs (keeping same started_utc and chain_id)
    returned PASS with 65 rows judged."""

    sample_path = (ROOT / "benchmarks" / "performance-simulator" / "samples"
                   / "local-6-e6f6b7d0" / "2026-12-05-local-6-e6f6b7d0.ref-1.result.json")
    base = json.loads(sample_path.read_text())
    r1 = copy.deepcopy(base)
    r2 = copy.deepcopy(base)
    cand = copy.deepcopy(base)
    r1["run_id"] = "copied-ref-1"
    r2["run_id"] = "copied-ref-2"
    cand["run_id"] = "copied-cand"

    p_r1, p_r2, p_cand = tmp_path / "r1.json", tmp_path / "r2.json", tmp_path / "cand.json"
    p_r1.write_text(json.dumps(r1))
    p_r2.write_text(json.dumps(r2))
    p_cand.write_text(json.dumps(cand))
    assert cli_main(["compare", str(p_cand), str(p_r1), "--old-repeat", str(p_r2)]) == 4
    out = report.compare(cand, [r1, r2])
    assert out["verdict"] == "NOT COMPARABLE" and out["exit_code"] == 4

    # Even changing run_id + started_utc while keeping the same chain_id must be refused.
    r2_same_chain = copy.deepcopy(r2)
    r2_same_chain["started_utc"] = "2026-12-05T11:11:11Z"
    cand_fresh = copy.deepcopy(cand)
    cand_fresh["started_utc"] = "2026-12-05T12:22:22Z"
    cand_fresh["chain"]["chain_id"] = "postfiat-perfsim-distinct-cand"
    cand_fresh["chain"]["genesis_hash"] = "distinct-genesis-cand"
    assert report.compare(cand_fresh, [r1, r2_same_chain])["verdict"] == "NOT COMPARABLE"

    # And changing run_id + chain_id while keeping the same started_utc must be refused.
    r2_same_start = copy.deepcopy(r2)
    r2_same_start["chain"]["chain_id"] = "postfiat-perfsim-distinct-r2"
    r2_same_start["chain"]["genesis_hash"] = "distinct-genesis-r2"
    assert report.compare(cand_fresh, [r1, r2_same_start])["verdict"] == "NOT COMPARABLE"


def test_rv4_item3_recovery_uses_saved_identity_tokens_for_services_dirs_and_tunnels(tmp_path, monkeypatch):
    """Review rv-521-4, item 3: recovery ignored saved run tokens, service PIDs,
    start times, and boot IDs—sending byte-identical path-trusting commands and
    signalling a tunnel PID matched only by ticks since boot across reboots."""

    from postfiat_perfsim.hosts import SshHost

    shared_work = "/var/tmp/postfiat-perfsim/SHARED/validator-0"
    boot = _rv4_boot_id()

    def make_state_dir(label: str, token: str, pid: int, starttime: int) -> Path:
        folder = tmp_path / label
        folder.mkdir()
        host = SshHost(name="validator-0", address=ADDRESSES[0], work_dir=shared_work)
        chain = Chain(hosts=[host], node_bin=Path("/bin/true"), run_dir=folder,
                      chain_id=token, settings=NodeSettings(),
                      p2p_base_port=26600, rpc_base_port=27650)
        chain.created = [True]
        chain.started = [["node"]]
        chain.identities = [{"node": {"pid": pid, "starttime": starttime, "session": pid,
                                      "boot_id": boot, "owner_token": getattr(chain, "owner_token", token)}}]
        (folder / "run-state.json").write_text(json.dumps(chain.state()))
        return folder

    d1 = make_state_dir("run1", "run-token-alpha", 41111, 111111)
    d2 = make_state_dir("run2", "run-token-beta", 42222, 222222)
    rec1 = Recorder(stdout="gone\n")
    rec2 = Recorder(stdout="gone\n")
    assert stop_run(d1, remove_remote=True, runner=rec1, log=lambda _m: None) == []
    assert stop_run(d2, remove_remote=True, runner=rec2, log=lambda _m: None) == []
    # Commands for two runs with different tokens/PIDs/starttimes MUST NOT be identical.
    assert rec1.commands != rec2.commands
    joined1 = "\n".join(" ".join(c) for c in rec1.commands)
    joined2 = "\n".join(" ".join(c) for c in rec2.commands)
    assert "41111" in joined1 and "111111" in joined1 and "run-token-alpha" in joined1
    assert "42222" in joined2 and "222222" in joined2 and "run-token-beta" in joined2
    # Removal MUST check `.perfsim-owner` against each run's saved token, even when created=True.
    rm1 = [c for c in rec1.commands if "rm -rf" in " ".join(c)]
    rm2 = [c for c in rec2.commands if "rm -rf" in " ".join(c)]
    assert rm1 and ".perfsim-owner" in " ".join(rm1[0]) and "run-token-alpha" in " ".join(rm1[0])
    assert rm2 and ".perfsim-owner" in " ".join(rm2[0]) and "run-token-beta" in " ".join(rm2[0])

    # SSH forward recovery across a different boot MUST NOT send SIGTERM even if (pid, starttime) matches.
    victim = subprocess.Popen(["sleep", "300"], start_new_session=True)
    signals_sent: list[tuple[int, int]] = []
    real_kill = os.kill
    try:
        st = starttime_of(victim.pid)
        monkeypatch.setattr(os, "kill", lambda pid, sig: signals_sent.append((pid, sig)))
        different_boot_entry = {
            "host": "validator-0", "local_port": chain_module.free_port(31600, 32600),
            "remote_port": 27650, "pid": victim.pid, "starttime": st,
            "boot_id": "00000000-0000-0000-0000-000000000000",
            "owner_token": "tunnel-token-old-boot",
        }
        chain_module.close_tunnel_entry(different_boot_entry, wait_s=0.5)
        assert signals_sent == [], f"signalled process across a simulated reboot: {signals_sent}"
    finally:
        monkeypatch.setattr(os, "kill", real_kill)
        victim.kill()
        victim.wait()


def test_rv4_item4_recovery_never_reports_stopped_while_service_alive_and_persists_mkdir_intent(tmp_path):
    """Review rv-521-4, item 4: (a) recovery on a v2 state file with a live
    previous-head service (no owner tag) printed 'stopped', exited 0, and erased
    the entry while the process stayed alive; (b) an unverified live process at
    the exact saved PID/starttime/session was treated as 'reused' and reported
    stopped; (c) created_uncertain was still false at the moment the host
    received make_folder_script."""

    # Part A: live service spawned without POSTFIAT_PERFSIM_OWNER + schema v2 state.
    legacy_dir = tmp_path / "legacy-run"
    legacy_work = legacy_dir / "hosts" / "validator-0"
    legacy_work.mkdir(parents=True)
    proc_a = subprocess.Popen(["sleep", "300"], start_new_session=True)
    try:
        st_a = starttime_of(proc_a.pid)
        (legacy_work / "node.pid").write_text(f"{proc_a.pid}\n")
        (legacy_work / "node.start").write_text(f"{proc_a.pid} {st_a} {proc_a.pid}\n")
        v2_state = {
            "schema": "postfiat-performance-simulator-run-state-v2",
            "chain_id": "legacy-chain",
            "hosts": [{"kind": "local", "name": "validator-0", "address": "127.0.0.1",
                       "work_dir": str(legacy_work), "created": True, "services": ["node"]}],
            "tunnels": [],
        }
        (legacy_dir / "run-state.json").write_text(json.dumps(v2_state))
        rc = cli_main(["stop", str(legacy_dir)])
        assert rc != 0, "stop exited 0 while legacy v2 service was still alive"
        assert proc_a.poll() is None
        saved = json.loads((legacy_dir / "run-state.json").read_text())
        assert saved["hosts"][0]["services"] == ["node"]
    finally:
        proc_a.kill()
        proc_a.wait()

    # Part B: live service at exact saved (pid, start, sid, boot_id) missing our owner tag.
    unver_dir = tmp_path / "unverified-run"
    unver_work = unver_dir / "hosts" / "validator-0"
    unver_work.mkdir(parents=True)
    proc_b = subprocess.Popen(["sleep", "300"], start_new_session=True)
    try:
        st_b = starttime_of(proc_b.pid)
        boot = _rv4_boot_id()
        host_b = LocalHost(name="validator-0", address="127.0.0.1", work_dir=str(unver_work))
        chain_b = Chain(hosts=[host_b], node_bin=Path("/bin/true"), run_dir=unver_dir,
                        chain_id="unver-chain", settings=NodeSettings(),
                        p2p_base_port=26600, rpc_base_port=27650)
        chain_b.created = [True]
        chain_b.started = [["node"]]
        chain_b.identities = [{"node": {"pid": proc_b.pid, "starttime": st_b, "session": proc_b.pid,
                                        "boot_id": boot,
                                        "owner_token": getattr(chain_b, "owner_token", "unver-chain")}}]
        (unver_work / "node.pid").write_text(f"{proc_b.pid}\n")
        (unver_work / "node.start").write_text(f"{proc_b.pid} {st_b} {proc_b.pid}\n")
        (unver_dir / "run-state.json").write_text(json.dumps(chain_b.state()))
        logs: list[str] = []
        problems = stop_run(unver_dir, log=logs.append)
        assert problems, "stop_run returned zero problems while unverified live service stayed alive"
        assert not any(line.endswith(": stopped") for line in logs), f"misleading stopped log: {logs}"
        saved_b = json.loads((unver_dir / "run-state.json").read_text())
        assert saved_b["hosts"][0]["services"] == ["node"]
        assert proc_b.poll() is None
    finally:
        proc_b.kill()
        proc_b.wait()

    # Part C: at the instant the host receives make_folder_script, created_uncertain MUST already be True on disk.
    crash_dir = tmp_path / "crash-at-mkdir"
    crash_dir.mkdir()
    observed_state: dict = {}

    class CrashOnMkdir(Recorder):
        def __call__(self, argv, *, timeout, input_text=None):
            self.commands.append(list(argv))
            if "mkdir -m 0700" in " ".join(argv):
                observed_state.update(json.loads((crash_dir / "run-state.json").read_text()))
                raise BaseException("simulated controller SIGKILL in flight")
            return subprocess.CompletedProcess(argv, 0, "", "")

    chain_c, _ = machines_chain(1, runner=CrashOnMkdir())
    chain_c.run_dir = crash_dir
    chain_c.on_change = lambda: (crash_dir / "run-state.json").write_text(json.dumps(chain_c.state()))
    chain_c.on_change()
    with pytest.raises(BaseException, match="simulated controller SIGKILL"):
        chain_c._deploy_one(0, "ab" * 32)
    assert observed_state["hosts"][0]["created_uncertain"] is True
    assert observed_state["owner_token"]


def test_rv4_item5_failed_node_or_rpc_log_fetch_preserves_remote_dir_and_fails_c10(tmp_path):
    """Review rv-521-4, item 5: (a) a failed fetch of node.log (or rpc.log) on a
    host that ran that service reported zero problems and deleted the remote
    folder; (b) missing sample-file fetches in clean_up produced C10 pass=True."""

    for log_name, service_name in (("node.log", "node"), ("rpc.log", "rpc")):
        class FailLogFetch(Recorder):
            def __call__(self, argv, *, timeout, input_text=None):
                self.commands.append(list(argv))
                if argv[0] == "scp" and log_name in " ".join(argv):
                    return subprocess.CompletedProcess(argv, 1, "", "scp failed")
                return subprocess.CompletedProcess(argv, 0, "gone\n", "")

        rec = FailLogFetch()
        chain, _ = machines_chain(1, runner=rec)
        chain.created = [True]
        chain.started = [[service_name]]
        chain.ran = [{service_name}]
        rep = chain.clean_up(tmp_path / f"out_{service_name}", remove_remote=True)
        assert any(p["phase"] == f"fetch {log_name}" for p in rep["problems"]), (
            f"failed fetch of {log_name} was silently ignored: {rep}")
        assert not any("rm -rf" in " ".join(c) for c in rec.commands), (
            f"remote directory was deleted despite failed {log_name} fetch")
        assert chain.created == [True]

    # Part B: four missing sample-file fetches in clean_up must fail C10 (never C10 pass=True).
    run = fake_run(tmp_path / "c10", lambda _r: None)
    run.establish_identity()
    run.claim_run_dir()
    hosts = run.make_hosts()
    run.chain = run.make_chain(hosts)
    run.clean_up = {
        "problems": [{"host": f"validator-{i}", "phase": "fetch samples.jsonl", "error": "not fetched"}
                     for i in range(4)],
        "hosts_not_cleaned": [],
    }
    res = run.build_result(
        started_ms=1_000, node_sha="aa" * 32,
        end_state={"height": 1, "heights": [1] * len(hosts), "heights_equal": True,
                   "state_roots_equal": True, "distinct_state_roots": 1, "state_root": "r"},
        alive={h.name: {"node": True, "rpc": True} for h in hosts},
        error=None,
    )
    c10 = next(c for c in res["checks"] if c["id"] == "C10")
    assert c10["pass"] is False


def test_rv4_item6_resource_checks_reject_sparse_metric_fields_and_unread_clock_cpu_window():
    """Review rv-521-4, item 6 (and disposition #9): (a) keeping all 36 sample
    timestamps and service statuses while keeping CPU/memory/disk in only the
    first two readings passed every check; (b) an unread clock still emitted a
    numeric CPU window."""

    # Part A: 35-second run with 36 timestamps and service up=True, but resource fields only in first 2.
    raw = small_run(blocks=35)
    raw["rules"] = {"sample_interval_s": 1.0}
    sample_times = [9_000 + i * 1_000 for i in range(36)]
    for name in raw["validator_names"]:
        full_series = [sample(t, ticks=i * 10, data_kb=1_000 + i * 100) for i, t in enumerate(sample_times)]
        stripped = full_series[:2] + [
            {"unix_ms": s["unix_ms"], "clk_tck": 100, "node": {"up": True}, "rpc": {"up": True}}
            for s in full_series[2:]
        ]
        raw["samples"][name] = stripped
    out = metrics.evaluate(**raw)
    failed = [c["id"] for c in out["checks"] if not c["pass"]]
    assert "C9" in failed, f"sparse resource fields passed C9; failed={failed}"

    # Part B: unread clock must withhold numeric CPU and disk windows/rates.
    lr = long_inputs()
    unread = {
        "validator-0": clock_reading(0.0),
        "validator-1": {"start": {"offset_ms": 0.0, "uncertainty_ms": 5.0, "client_unix_ms": 9_000},
                        "end": {"offset_ms": None, "uncertainty_ms": None, "client_unix_ms": None}},
    }
    out_unread = metrics.evaluate(**lr, clocks=unread)
    for v in out_unread["validators"]:
        assert v["cpu_s_per_block"]["node"] is None
        assert v["cpu_window"]["node"]["blocks"] is None
        assert v["data_dir_kb"]["growth_per_block"] is None
        assert v["data_dir_kb"]["window"]["blocks"] is None


def test_rv4_item7_exact_clock_interval_and_m2_clock_bound():
    """Review rv-521-4, item 7: (a) 1.000 s +/- 50 ms vs 1.154 s +/- 0 at a 10%
    limit was falsely marked worse even though at 1.050 s the increase is 9.90%;
    (b) raw replay with a 20 ms clock bound emitted 40 ms on gap_s and no bound
    on time_until_final_s, which the comparator treated as zero."""

    # Part A: exact interval bound on gap_s (1.000 +/- 0.050 vs 1.154 +/- 0.0 at 10% limit).
    r1 = _rv4_strict_result("r-clk-1", started_utc="2026-12-05T10:00:00Z",
                            chain_id="c-clk-1", genesis_hash="g-clk-1", mode="machines",
                            clock_error_ms=25.0)
    r2 = _rv4_strict_result("r-clk-2", started_utc="2026-12-05T10:20:00Z",
                            chain_id="c-clk-2", genesis_hash="g-clk-2", mode="machines",
                            clock_error_ms=25.0)
    cand = _rv4_strict_result("c-clk-1", started_utc="2026-12-05T10:40:00Z",
                              chain_id="c-clk-3", genesis_hash="g-clk-3", mode="machines",
                              new_binary=True, clock_error_ms=0.0)
    for r in (r1, r2):
        r["steps"][0]["blocks"]["gap_s"] = {**series(1.000), "clock_error_ms_at_most": 50.0}
        r["steps"][0]["time_until_final_s"] = {**series(0.900), "clock_error_ms_at_most": 25.0}
    cand["steps"][0]["blocks"]["gap_s"] = {**series(1.154), "clock_error_ms_at_most": 0.0}
    cand["steps"][0]["time_until_final_s"] = {**series(0.900), "clock_error_ms_at_most": 0.0}

    out = report.compare(cand, [r1, r2])
    gap_row = row(out, "gap between blocks, median")
    assert gap_row["verdict"] == "not decided", (
        f"1.000+/-0.050 vs 1.154 at 10% limit must be not decided, got {gap_row}")
    assert out["verdict"] == "NOT DECIDED"

    # At 1.156 s: even at allowed old_hi=1.050 s, (1.156 - 1.050) / 1.050 = +10.10% > 10% -> worse!
    cand_worse = copy.deepcopy(cand)
    cand_worse["steps"][0]["blocks"]["gap_s"] = {**series(1.156), "clock_error_ms_at_most": 0.0}
    out_worse = report.compare(cand_worse, [r1, r2])
    assert row(out_worse, "gap between blocks, median")["verdict"] == "worse"
    assert out_worse["verdict"] == "FAIL"

    # Part B: raw replay with 20 ms clock bound emits 40 ms on gap_s AND 20 ms on time_until_final_s.
    raw = small_run(blocks=10)
    clocks_20 = {
        name: {"start": {"offset_ms": 0.0, "uncertainty_ms": 20.0, "client_unix_ms": 9_000},
               "end": {"offset_ms": 0.0, "uncertainty_ms": 20.0, "client_unix_ms": 25_000}}
        for name in raw["validator_names"]
    }
    ev = metrics.evaluate(**raw, clocks=clocks_20)
    assert ev["steps"][0]["blocks"]["gap_s"].get("clock_error_ms_at_most") == 40.0
    assert ev["steps"][0]["time_until_final_s"].get("clock_error_ms_at_most") == 20.0
    assert ev["steps"][0]["answer_return_s"].get("clock_error_ms_at_most") == 20.0

    # Part C: MACHINES result omitting clock_error_ms_at_most on time_until_final_s must NOT assume 0.
    r1_m2 = copy.deepcopy(r1)
    r2_m2 = copy.deepcopy(r2)
    cand_m2 = copy.deepcopy(cand)
    for r in (r1_m2, r2_m2):
        r["clocks"]["error_ms_at_most"] = 50.0
        r["steps"][0]["blocks"]["gap_s"] = {**series(1.000), "clock_error_ms_at_most": 0.0}
        r["steps"][0]["time_until_final_s"] = series(1.000)  # deliberately omit clock_error_ms_at_most
    cand_m2["clocks"]["error_ms_at_most"] = 0.0
    cand_m2["steps"][0]["blocks"]["gap_s"] = {**series(1.000), "clock_error_ms_at_most": 0.0}
    cand_m2["steps"][0]["time_until_final_s"] = series(1.154)  # +15.4% raw, +9.90% at 1.050 -> not decided
    out_m2 = report.compare(cand_m2, [r1_m2, r2_m2])
    assert row(out_m2, "time until final, median")["verdict"] == "not decided"


def test_rv4_item8_prior_undecided_comparison_does_not_contaminate_new_comparison(tmp_path):
    """Review rv-521-4, item 8: a valid prior NOT DECIDED comparison (and its
    matching outcome='NOT DECIDED') on a passing candidate contaminated a fresh
    comparison against two references into NOT DECIDED."""

    r1 = _rv4_strict_result("r-p8-1", started_utc="2026-12-05T10:00:00Z",
                            chain_id="c-p8-1", genesis_hash="g-p8-1")
    r2 = _rv4_strict_result("r-p8-2", started_utc="2026-12-05T10:20:00Z",
                            chain_id="c-p8-2", genesis_hash="g-p8-2")
    cand = _rv4_strict_result("c-p8-1", started_utc="2026-12-05T10:40:00Z",
                              chain_id="c-p8-3", genesis_hash="g-p8-3", new_binary=True)
    assert report.compare(cand, [r1, r2])["verdict"] == "PASS"

    # Attach a valid prior NOT DECIDED comparison and its matching outcome.
    cand_prior = copy.deepcopy(cand)
    cand_prior["comparison"] = {
        "verdict": "NOT DECIDED", "reference_run_ids": ["earlier-single-ref"],
        "headline": "NOT DECIDED: one earlier run only",
    }
    cand_prior["outcome"] = "NOT DECIDED"
    assert report.result_problems(cand_prior) == []
    out = report.compare(cand_prior, [r1, r2])
    assert out["verdict"] == "PASS" and out["exit_code"] == 0

    p_c, p_r1, p_r2 = tmp_path / "c.json", tmp_path / "r1.json", tmp_path / "r2.json"
    p_c.write_text(json.dumps(cand_prior))
    p_r1.write_text(json.dumps(r1))
    p_r2.write_text(json.dumps(r2))
    assert cli_main(["compare", str(p_c), str(p_r1), "--old-repeat", str(p_r2)]) == 0


def test_rv4_item9_listening_port_cannot_mask_dead_ssh_forward(monkeypatch):
    """Review rv-521-4, item 9: a mock forward that exited 255 paired with an
    already-responsive listening socket was accepted by _open_endpoints because
    it never polled the process before/after connect."""

    import socket

    listener = socket.socket()
    listener.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    listener.bind(("127.0.0.1", 0))
    listener.listen(5)
    port = listener.getsockname()[1]

    class DeadForward:
        pid = 999_999_999
        returncode = 255

        def poll(self):
            return 255

    try:
        chain, _ = machines_chain(1)
        chain.open_tunnel = lambda argv, **_kw: DeadForward()
        monkeypatch.setattr(chain_module, "free_port", lambda *_a, **_kw: port)
        with pytest.raises(ChainError, match="SSH forward"):
            chain._open_endpoints(forward_timeout_s=2.0)
        assert chain.endpoints == []
    finally:
        listener.close()


def test_rv4_attack_rc1_corrupted_derived_fields_and_duplicates_refused(tmp_path):
    """Extra Root Cause 1 attack (beyond rv-521-4): keeping every key present
    while forging derived memory medians, breaking node+rpc=both, nulling
    chain_end counts on one reference, corrupting series order/p95, duplicating
    vote tuples or check IDs, or setting build_record dirty flags must be
    refused with non-zero exit (never PASS)."""

    ref1 = _rv4_strict_result("atk1-r1", started_utc="2026-12-05T10:00:00Z",
                              chain_id="atk1-c1", genesis_hash="atk1-g1", mem_mb=100.0)
    ref2 = _rv4_strict_result("atk1-r2", started_utc="2026-12-05T10:20:00Z",
                              chain_id="atk1-c2", genesis_hash="atk1-g2", mem_mb=120.0)
    cand = _rv4_strict_result("atk1-n1", started_utc="2026-12-05T10:40:00Z",
                              chain_id="atk1-c3", genesis_hash="atk1-g3", mem_mb=120.0,
                              new_binary=True)
    p_cand, p_r2 = tmp_path / "cand.json", tmp_path / "r2.json"
    p_cand.write_text(json.dumps(cand))
    p_r2.write_text(json.dumps(ref2))

    def dup_vote_tuple(r):
        t = r["steps"][0]["blocks"]["one_transaction_record_bytes_by_votes"]
        t.append(copy.deepcopy(t[0]))

    def dup_check(r):
        r["checks"].append({"id": "C5", "rule": "dup", "pass": True, "detail": {}})

    attacks = {
        "forged_memory_median": lambda r: r["memory_per_validator_mb"].__setitem__("median", 120.0),
        "broken_both_sum": lambda r: r["validators"][0]["memory_peak_kb"].__setitem__("both", 12345),
        "null_chain_end_count": lambda r: r["chain_end"].__setitem__("failed_proposals", None),
        "inverted_series_min": lambda r: r["steps"][0]["time_to_confirm_s"].__setitem__("min", 9.9),
        "missing_p95_at_count_50": lambda r: r["steps"][0]["time_to_confirm_s"].__setitem__("p95", None),
        "duplicate_vote_tuple": dup_vote_tuple,
        "duplicate_check_id": dup_check,
        "dirty_build_record": lambda r: r["build"]["build_record"].__setitem__("commit_dirty", True),
    }
    for name, mutate in attacks.items():
        bad = copy.deepcopy(ref1)
        mutate(bad)
        p_bad = tmp_path / f"bad_{name}.json"
        p_bad.write_text(json.dumps(bad))
        assert cli_main(["compare", str(p_cand), str(p_bad), "--old-repeat", str(p_r2)]) == 2, name
        out = report.compare(cand, [bad, ref2])
        assert out["verdict"] == "NOT COMPARABLE" and out["exit_code"] == 4, (name, out["verdict"])


def test_rv4_attack_rc1_candidate_repeats_genesis_collision_and_machines_missing_clocks(tmp_path):
    """Extra Root Cause 1 attack (beyond rv-521-4): duplicate candidate repeats
    sharing chain_id or started_utc, cross-side genesis_hash collision even
    after renaming run_id/started_utc/chain_id, and MACHINES results with
    missing clocks must all be refused (never PASS)."""

    ref1 = _rv4_strict_result("atk2-r1", started_utc="2026-12-05T10:00:00Z",
                              chain_id="atk2-c1", genesis_hash="atk2-g1")
    ref2 = _rv4_strict_result("atk2-r2", started_utc="2026-12-05T10:20:00Z",
                              chain_id="atk2-c2", genesis_hash="atk2-g2")
    c1 = _rv4_strict_result("atk2-n1", started_utc="2026-12-05T10:40:00Z",
                            chain_id="atk2-c3", genesis_hash="atk2-g3", new_binary=True)
    # Candidate repeat with different run_id & started_utc but SAME chain_id.
    c2_same_chain = _rv4_strict_result("atk2-n2", started_utc="2026-12-05T11:00:00Z",
                                       chain_id="atk2-c3", genesis_hash="atk2-g4", new_binary=True)
    assert report.compare([c1, c2_same_chain], [ref1, ref2])["verdict"] == "NOT COMPARABLE"

    # Cross-side collision on genesis_hash even after renaming run_id, started_utc, and chain_id.
    c_same_gen = _rv4_strict_result("atk2-n3", started_utc="2026-12-05T11:20:00Z",
                                    chain_id="atk2-c9", genesis_hash="atk2-g1", new_binary=True)
    assert report.compare(c_same_gen, [ref1, ref2])["verdict"] == "NOT COMPARABLE"

    # MACHINES result with clocks section deleted must be refused on load and never PASS.
    m_r1 = _rv4_strict_result("atk2-mr1", started_utc="2026-12-05T10:00:00Z",
                              chain_id="atk2-mc1", genesis_hash="atk2-mg1", mode="machines",
                              clock_error_ms=10.0)
    m_r2 = _rv4_strict_result("atk2-mr2", started_utc="2026-12-05T10:20:00Z",
                              chain_id="atk2-mc2", genesis_hash="atk2-mg2", mode="machines",
                              clock_error_ms=10.0)
    m_cand = _rv4_strict_result("atk2-mn1", started_utc="2026-12-05T10:40:00Z",
                                chain_id="atk2-mc3", genesis_hash="atk2-mg3", mode="machines",
                                new_binary=True, clock_error_ms=10.0)
    m_r1.pop("clocks")
    p_mr1, p_mr2, p_mc = tmp_path / "mr1.json", tmp_path / "mr2.json", tmp_path / "mc.json"
    p_mr1.write_text(json.dumps(m_r1))
    p_mr2.write_text(json.dumps(m_r2))
    p_mc.write_text(json.dumps(m_cand))
    assert cli_main(["compare", str(p_mc), str(p_mr1), "--old-repeat", str(p_mr2)]) == 2
    assert report.compare(m_cand, [m_r1, m_r2])["verdict"] != "PASS"


def test_rv4_attack_rc2_symlink_swap_and_uncertain_spawn_replacement_blocked(tmp_path):
    """Extra Root Cause 2 attack (beyond rv-521-4): (a) symlink swap at work_dir
    or .perfsim-owner must never delete a victim directory; (b) uncertain-spawn
    recovery from a crashed run A must never signal a live replacement service
    spawned by run B at the same path."""

    # Part A: symlink swap at work_dir -> victim dir (even if victim has matching .perfsim-owner!).
    victim = tmp_path / "victim"
    victim.mkdir()
    (victim / "precious.txt").write_text("keep me")
    (victim / ".perfsim-owner").write_text("token-A\n")
    link_work = tmp_path / "work-link"
    link_work.symlink_to(victim)
    h_link = LocalHost(name="v", address="127.0.0.1", work_dir=str(link_work))
    with pytest.raises(HostError):
        h_link.sh(h_link.remove_script(owner_token="token-A"))
    assert (victim / "precious.txt").read_text() == "keep me"

    # Symlink swap of .perfsim-owner inside a real directory.
    secret_tok = tmp_path / "tok.txt"
    secret_tok.write_text("token-A\n")
    other_dir = tmp_path / "other-dir"
    other_dir.mkdir()
    (other_dir / "precious.txt").write_text("still here")
    (other_dir / ".perfsim-owner").symlink_to(secret_tok)
    h_other = LocalHost(name="v", address="127.0.0.1", work_dir=str(other_dir))
    with pytest.raises(HostError):
        h_other.sh(h_other.remove_script(owner_token="token-A"))
    assert (other_dir / "precious.txt").read_text() == "still here"

    # Part B: crashed Run A (services_uncertain=['node'], no saved PID) vs Run B live at same work_dir.
    shared = tmp_path / "shared-host-dir"
    shared.mkdir()
    run_a_dir = tmp_path / "run-a"
    run_a_dir.mkdir()
    host_a = LocalHost(name="validator-0", address="127.0.0.1", work_dir=str(shared))
    chain_a = Chain(hosts=[host_a], node_bin=Path("/bin/true"), run_dir=run_a_dir,
                    chain_id="chain-run-A", settings=NodeSettings(),
                    p2p_base_port=26600, rpc_base_port=27650)
    chain_a.created = [True]
    chain_a._note_starting(0, "node")  # started=['node'], spawn_uncertain={'node'}, no identity saved!
    (run_a_dir / "run-state.json").write_text(json.dumps(chain_a.state()))

    # Now Run B owns `shared` and spawns its own live `node` service there!
    host_b = LocalHost(name="validator-0", address="127.0.0.1", work_dir=str(shared))
    chain_b = Chain(hosts=[host_b], node_bin=Path("/bin/true"), run_dir=tmp_path / "run-b",
                    chain_id="chain-run-B", settings=NodeSettings(),
                    p2p_base_port=26620, rpc_base_port=27670)
    (shared / ".perfsim-owner").write_text(f"{getattr(chain_b, 'owner_token', 'chain-run-B')}\n")
    ident_b = host_b.spawn("node", ["sleep", "300"], max_seconds=120)
    try:
        logs: list[str] = []
        problems = stop_run(run_a_dir, log=logs.append)
        # Run B's live service MUST STILL BE ALIVE!
        assert host_b.alive("node") is True, "stale Run A recovery killed Run B's live replacement service!"
        assert problems, "stale Run A uncertain recovery silently succeeded against Run B's directory"
        assert not any(line.endswith(": stopped") for line in logs)
    finally:
        host_b.sh(host_b.stop_script("node", "KILL"), check=False)
        try:
            os.killpg(ident_b["pid"], signal.SIGKILL)
        except OSError:
            pass


def test_rv4_item11_committed_run4_vs_run2_matches_spec_row_counts():
    """Review rv-521-4, item 11: verify committed run-4 vs run-2 reproduces the
    exact spec counts (19 same, 20 listed, 42 not decided, 81 total) and that
    every committed sample file passes strict result loading."""

    from collections import Counter as _Counter
    from postfiat_perfsim.cli import load_result

    samples_dir = ROOT / "benchmarks" / "performance-simulator" / "samples"
    all_samples = sorted(samples_dir.rglob("*.result.json"))
    assert len(all_samples) == 17
    for sample_path in all_samples:
        loaded = load_result(str(sample_path))
        assert report.result_problems(loaded) == []

    run4 = load_result(str(samples_dir / "2026-12-05-local-6-42e73bcf.run-4.result.json"))
    run2 = load_result(str(samples_dir / "2026-12-05-local-6-42e73bcf.run-2.result.json"))
    out = report.compare(run4, [run2])
    verdicts = _Counter(r["verdict"] for r in out["rows"])
    assert out["verdict"] == "NOT DECIDED" and out["exit_code"] == 3
    assert len(out["rows"]) == 81
    assert verdicts["same"] == 19
    assert verdicts["not decided"] == 42
    assert out["rows_listed"] == 20


