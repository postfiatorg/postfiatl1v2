"""The performance simulator (docs/specs/performance-simulator-v1.md).

No test here needs a chain or a remote machine. The checks are tested through
`metrics.evaluate`, the function a run uses to compute them from what it
collected: each test changes one raw record and asserts which check fails.
Clean-up is tested by running `Run.execute` over real processes and killing the
command. Every command MACHINES mode sends is checked through a recording
runner; MACHINES mode itself was never run against real machines.
"""

from __future__ import annotations

import copy
import json
import os
import signal
import subprocess
import sys
import textwrap
import time
from pathlib import Path

import pytest

from postfiat_perfsim import SCHEMA_INVENTORY, SCHEMA_RESULT, SCHEMA_TEMPLATE, metrics, report
from postfiat_perfsim import chain as chain_module
from postfiat_perfsim.chain import (Chain, ChainError, NodeSettings, SAMPLER_SH, PORT_RANGE,
                                    reserve_base_port)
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


def test_slopes_and_trend_test():
    assert linear_slope([1, 2, 3, 4], [10, 12, 14, 16]) == pytest.approx(2.0)
    assert linear_slope([2, 2, 2], [1, 2, 3]) is None
    assert theil_sen_slope([1, 2, 3, 4, 5], [10, 12, 14, 16, 1000]) == pytest.approx(2.0)
    assert mann_kendall_rising_p(list(range(20))) < 0.001
    assert mann_kendall_rising_p(list(range(20, 0, -1))) > 0.99
    assert mann_kendall_rising_p([1, 2, 3]) is None
    assert relative_spread_pct([100.0, 110.0]) == 10.0 and relative_spread_pct([5.0]) is None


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


def stored(height, receipts, votes=(3, 3, 3), pad=0):
    record = {
        "header": {"height": height, "receipt_count": len(receipts), "proposer": "validator-0",
                   "view": 0, "certificate": {"votes": [{"v": "x" * 10}] * votes[0]},
                   "consensus_v2_commit": {"prepare_qc": {"votes": [{"v": "x" * 10}] * votes[1]},
                                           "precommit_qc": {"votes": [{"v": "x" * 10}] * votes[2]}},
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
                        "first_try_unix_ms": moment - 900, "submit_unix_ms": moment - 850,
                        "confirmed_unix_ms": moment + 100, "ended_unix_ms": moment + 100,
                        "elapsed_ms": 1_000, "refusals": []})
    end_ms = 10_000 + blocks * 1_000
    return dict(
        validator_names=names,
        steps_raw=[{"step": "s", "type": "transfer", "load": "L0", "senders": senders,
                    "benchmark_id": "T1", "note": "n", "long_run": long_run,
                    "started_unix_ms": 9_000, "ended_unix_ms": end_ms, "stopped_early": False}],
        tx_records=records, loop_events=events, block_facts_list=facts,
        samples={name: [sample(9_000, ticks=0, data_kb=1_000),
                        sample(end_ms, ticks=100 * blocks, data_kb=1_000 + 400 * blocks)]
                 for name in names},
        end_state={"height": blocks, "heights": [blocks, blocks], "heights_equal": True,
                   "state_roots_equal": True, "distinct_state_roots": 1},
        alive={name: {"node": True, "rpc": True} for name in names},
        sequence_check=[sequence_cross_check("s", blocks, [0], [blocks])],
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
    assert step["time_until_final_s"]["median"] == 0.9 and step["answer_return_s"]["median"] == 0.1
    assert step["client_before_submit_s"]["median"] == 0.05
    assert step["blocks"]["count"] == 6 and step["blocks"]["gap_s"]["median"] == 1.0
    assert step["throughput_tps"] == pytest.approx(6 / 7.0, abs=1e-3)
    validator = out["validators"][0]
    assert validator["cpu_s_per_block"]["node"] == pytest.approx(1.0)
    assert validator["data_dir_kb"]["growth_per_block"] == 400.0
    assert out["memory_per_validator_mb"]["median"] == pytest.approx(120_000 / 1024, abs=0.1)


# C1 ----------------------------------------------------------------------------

def test_c1_fails_on_a_gap_of_a_view_timeout_plus_a_round_timeout():
    inputs = small_run()
    for name in inputs["loop_events"]:
        for event in inputs["loop_events"][name]:
            if event.get("event") == "block" and event["height"] >= 4:
                event["unix_ms"] += 45_000
    inputs["steps_raw"][0]["ended_unix_ms"] += 45_000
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

    check = sequence_cross_check("s", 6, [0, None], [6, 3])
    assert check["senders_unread"] == 1
    inputs = small_run()
    inputs["sequence_check"] = [check]
    assert failed_checks(inputs) == ["C2"]


# C3, C4 --------------------------------------------------------------------------

def test_c3_fails_on_two_state_roots_or_two_heights():
    roots = small_run()
    roots["end_state"].update(state_roots_equal=False, distinct_state_roots=2)
    assert failed_checks(roots) == ["C3"]
    heights = small_run()
    heights["end_state"].update(heights_equal=False, heights=[6, 5])
    assert failed_checks(heights) == ["C3"]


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
    for index in indexes:
        record = inputs["tx_records"][index]
        record.update(status="abandoned", code=code, tx_id=None, height=None,
                      confirmed_unix_ms=None, elapsed_ms=elapsed,
                      ended_unix_ms=record["first_try_unix_ms"] + elapsed,
                      refusals=[{"code": code}])
    confirmed = sum(1 for r in inputs["tx_records"] if r["status"] == "confirmed")
    inputs["sequence_check"] = [sequence_cross_check("s", confirmed, [0], [confirmed])]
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
    over = detail(inputs, "C8")["steps_over_their_limit"][0]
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


def test_memory_peak_uses_the_high_water_mark_of_both_services():
    inputs = small_run()
    inputs["samples"]["validator-0"] = [sample(9_000, node_rss=100_000, rpc_rss=20_000),
                                        sample(16_000, node_rss=90_000, rpc_rss=25_000,
                                               node_hwm=180_000, rpc_hwm=70_000)]
    peak = metrics.evaluate(**inputs)["validators"][0]["memory_peak_kb"]
    assert peak["node"] == 180_000 and peak["rpc"] == 70_000 and peak["both"] == 250_000
    assert peak["node_sampled"] == 100_000 and peak["rpc_sampled"] == 25_000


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


# -- the result file: summary and comparison ----------------------------------

TYPES = {
    "transfer": {"benchmark_id": "T1", "status": "measured", "note": "n"},
    "nav_reserve_submit": {"benchmark_id": "T5", "status": "measured_without_proof_check", "note": "n"},
    "fast_payment": {"benchmark_id": "T2", "status": "stubbed", "reason": "needs a committee"},
}


def result_fixture(**changes):
    def summary(median, p95):
        return {"count": 50, "median": median, "p95": p95, "p99": None, "max": p95,
                "too_few_for": ["p99"]}
    step = {
        "name": "transfer-L0", "type": "transfer", "benchmark_id": "T1", "load": "L0",
        "senders": 1, "started_unix_ms": 0, "ended_unix_ms": 1000,
        "transactions": {"attempted": 50, "confirmed": 50, "unconfirmed": 0},
        "time_to_confirm_s": summary(1.0, 2.0), "time_until_final_s": summary(0.9, 1.9),
        "throughput_tps": 5.0,
        "blocks": {"count": 50, "gap_s": summary(0.5, 0.6), "make_block_s": summary(0.3, 0.4),
                   "record_bytes": {"median": 100_000},
                   "one_transaction_fewest_votes_record_bytes": 100_000},
    }
    result = {
        "schema": SCHEMA_RESULT, "run_id": "r1", "label": base_label("local", 6), "mode": "local",
        "counted": False, "rehearsal": True, "rehearsal_reason": "local", "error": None,
        "interrupted": None, "pass": True, "started_utc": "a", "ended_utc": "b", "duration_s": 1.0,
        "build": {"commit": "abc", "commit_dirty": False, "node_binary_sha256": "sha-old",
                  "binary_reported_revision": "abc", "identity_ok": True},
        "template": {"name": "local-6", "sha256": "t1"},
        "chain": {"validators": 6, "signature_scheme": "ML-DSA-65"},
        "client": {"cpu_model": "cpu", "vcpus": 32, "memory_kb": 1024, "machine_id_sha256": "m1"},
        "steps": [step], "transaction_types": copy.deepcopy(TYPES),
        "validators": [], "memory_per_validator_mb": {"median": 120.0, "max": 130.0},
        "long_run": None, "checks": [{"id": "C1", "rule": "no stop", "pass": True}],
        "chain_end": {"failed_proposals": 0, "view_changes": 0},
        "budgets_proposed": [], "settings_changed_from_defaults": [], "not_measured": [],
    }
    result.update(changes)
    return result


def new_build(run_id="r2", **changes):
    """A run of another binary than `result_fixture()`."""

    result = result_fixture(run_id=run_id, **changes)
    result["build"] = {**result["build"], "node_binary_sha256": "sha-new",
                       "binary_reported_revision": "def"}
    return result


def scaled(result, factor):
    for step in result["steps"]:
        for key in ("time_to_confirm_s", "time_until_final_s"):
            for field in ("median", "p95"):
                step[key][field] = round(step[key][field] * factor, 3)
        for key in ("gap_s", "make_block_s"):
            for field in ("median", "p95"):
                step["blocks"][key][field] = round(step["blocks"][key][field] * factor, 3)
        step["throughput_tps"] = round(step["throughput_tps"] / factor, 3)
    return result


def row(out, text):
    return next(r for r in out["rows"] if text in r["number"])


def test_compare_a_chain_three_times_slower_fails():
    """Review finding B1: with one run on each side this was PASS."""

    out = report.compare(scaled(new_build(), 3.0), result_fixture())
    assert out["verdict"] == "FAIL" and out["exit_code"] == 1 and out["pass"] is False
    assert row(out, "time to confirm, median")["verdict"] == "worse"
    assert row(out, "time to confirm, median")["decides"] is True


def test_compare_never_says_pass_while_a_time_is_unjudged():
    """One run on each side: the spread of a time is unknown. A time 30 % worse
    is not a failure, and the comparison is not a pass either."""

    for factor in (1.0, 1.3):
        out = report.compare(scaled(new_build(), factor), result_fixture())
        assert out["verdict"] == "NOT DECIDED" and out["exit_code"] == 3 and out["pass"] is False
        assert row(out, "time to confirm, median")["verdict"] == "not decided"
        assert "This is not a pass" in report.headline(out)
        assert "NOT DECIDED" in report.render_compare(out)


def test_compare_judges_times_against_the_measured_spread_of_repeated_runs():
    old = [result_fixture(run_id="o1"), scaled(result_fixture(run_id="o2"), 1.04)]   # 4 % apart
    same = report.compare(scaled(new_build(), 1.05), old)
    assert same["verdict"] == "PASS" and same["exit_code"] == 0
    assert same["times_judged_against_a_measured_spread"] is True
    median = row(same, "time to confirm, median")
    assert median["decides"] is True and median["limit_pct"] == 10.0 and median["spread_pct"] == 4.0
    slower = report.compare(scaled(new_build(), 1.3), old)
    assert slower["verdict"] == "FAIL"
    assert row(slower, "time to confirm, median")["verdict"] == "worse"
    # A noisy number gets a limit of twice its spread: 30 % is then inside it.
    noisy = [result_fixture(run_id="o1"), scaled(result_fixture(run_id="o2"), 1.25)]
    inside = report.compare(scaled(new_build(), 1.3), noisy)
    assert row(inside, "time to confirm, median")["limit_pct"] > 40
    assert inside["verdict"] == "PASS"
    faster = report.compare(scaled(new_build(), 0.5), old)
    assert faster["verdict"] == "PASS" and row(faster, "transactions per second")["verdict"] == "better"


def test_compare_sizes_decide_at_one_percent_and_memory_at_five():
    """Review finding S1: 9 % bigger blocks and 9 % more memory were PASS."""

    old = [result_fixture(run_id="o1"), result_fixture(run_id="o2")]
    bigger = new_build()
    bigger["steps"][0]["blocks"]["one_transaction_fewest_votes_record_bytes"] = 101_500
    out = report.compare(bigger, old)
    assert out["verdict"] == "FAIL" and row(out, "fewest votes")["limit_pct"] == 1.0
    barely = new_build()
    barely["steps"][0]["blocks"]["one_transaction_fewest_votes_record_bytes"] = 100_900
    assert report.compare(barely, old)["verdict"] == "PASS"
    assert report.compare(new_build(memory_per_validator_mb={"median": 127.0}), old)["verdict"] == "FAIL"
    assert report.compare(new_build(memory_per_validator_mb={"median": 125.0}), old)["verdict"] == "PASS"
    # The median block depends on the votes and transactions blocks happened to hold: listed only.
    vote_noise = new_build()
    vote_noise["steps"][0]["blocks"]["record_bytes"]["median"] = 111_000
    out = report.compare(vote_noise, old)
    assert out["verdict"] == "PASS" and row(out, "block record, median")["verdict"] == "info"


def test_compare_fails_when_the_new_run_lacks_a_number_or_a_step():
    """Review finding S2: a run with its sizes and five steps missing was PASS."""

    old = [result_fixture(run_id="o1"), result_fixture(run_id="o2")]
    no_size = new_build()
    no_size["steps"][0]["blocks"]["one_transaction_fewest_votes_record_bytes"] = None
    out = report.compare(no_size, old)
    assert out["verdict"] == "FAIL" and row(out, "fewest votes")["verdict"] == "missing"
    assert report.compare(new_build(memory_per_validator_mb={}), old)["verdict"] == "FAIL"
    no_time = new_build()
    no_time["steps"][0]["time_to_confirm_s"]["median"] = None
    assert report.compare(no_time, old)["verdict"] == "FAIL"
    out = report.compare(new_build(steps=[]), old)
    assert out["verdict"] == "FAIL" and row(out, "the whole step")["verdict"] == "missing"
    # A percentile neither side has (too few values) is not a missing number.
    assert row(report.compare(new_build(), old), "time to confirm, p95")["verdict"] != "missing"
    both_none_old = [result_fixture(run_id="o1"), result_fixture(run_id="o2")]
    for item in both_none_old:
        item["steps"][0]["time_to_confirm_s"]["p95"] = None
    few = new_build()
    few["steps"][0]["time_to_confirm_s"]["p95"] = None
    out = report.compare(few, both_none_old)
    assert row(out, "time to confirm, p95")["verdict"] == "not measured" and out["verdict"] == "PASS"


def test_compare_refuses_runs_that_cannot_be_compared():
    old = result_fixture()
    for change in ({"mode": "machines"}, {"template": {"name": "x", "sha256": "t2"}},
                   {"chain": {"validators": 25}},
                   {"client": {"cpu_model": "other", "vcpus": 32, "machine_id_sha256": "m1"}},
                   {"client": {"cpu_model": "cpu", "vcpus": 32, "machine_id_sha256": "m2"}}):
        out = report.compare(new_build(**change), old)
        assert out["verdict"] == "NOT COMPARABLE" and out["exit_code"] == 4, change
    # A failed or interrupted old run is no reference.
    for change in ({"pass": False}, {"interrupted": "SIGTERM"}):
        out = report.compare(new_build(), result_fixture(**change))
        assert out["verdict"] == "NOT COMPARABLE" and "no reference" in out["not_comparable_because"][0]
    # A run whose binary was not its checkout's build has no known source.
    stale = new_build()
    stale["build"]["identity_ok"] = False
    assert report.compare(stale, old)["verdict"] == "NOT COMPARABLE"
    # Repeats must be repeats of one binary.
    mixed = report.compare(new_build(), [result_fixture(), new_build(run_id="o2")])
    assert "not all made with one binary" in mixed["not_comparable_because"][0]
    # A new run that failed its own checks fails the comparison.
    out = report.compare(new_build(**{"pass": False}), [result_fixture(), result_fixture(run_id="o2")])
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


def test_compare_failed_proposals_decide_when_they_appear():
    old = [result_fixture(run_id="o1"), result_fixture(run_id="o2")]
    out = report.compare(new_build(chain_end={"failed_proposals": 3, "view_changes": 0}), old)
    assert out["verdict"] == "FAIL" and row(out, "failed proposals")["verdict"] == "worse"
    out = report.compare(new_build(chain_end={"failed_proposals": 0, "view_changes": 1}), old)
    assert out["verdict"] == "FAIL" and row(out, "view changes")["verdict"] == "worse"


def test_compare_says_when_both_sides_ran_the_same_binary_and_carries_the_headlines():
    out = report.compare(result_fixture(run_id="r2"), result_fixture())
    assert out["same_binary"] is True
    text = report.render_compare(out)
    assert "Both sides ran the same binary" in text
    assert "Not the 25-machine baseline" in text                 # the label
    assert "2 of 3 transaction types measured" in text           # the stubs, in the headline
    assert "1 stubbed: fast_payment" in text and "nav_reserve_submit without proof check" in text
    assert report.compare(new_build(), result_fixture())["same_binary"] is False


def test_compare_exit_codes_through_the_command(tmp_path):
    paths = {}
    for name, result in (("old1", result_fixture(run_id="o1")),
                         ("old2", scaled(result_fixture(run_id="o2"), 1.02)),
                         ("same", new_build()), ("slow", scaled(new_build(), 3.0))):
        paths[name] = tmp_path / f"{name}.json"
        paths[name].write_text(json.dumps(result))
    run = lambda *args: cli_main(["compare", *map(str, args)])   # noqa: E731
    assert run(paths["same"], paths["old1"]) == 3                                   # not decided
    assert run(paths["same"], paths["old1"], "--old-repeat", paths["old2"]) == 0    # pass
    assert run(paths["slow"], paths["old1"]) == 1                                   # fail
    bad = tmp_path / "failed.json"
    bad.write_text(json.dumps(result_fixture(**{"pass": False})))
    assert run(paths["same"], bad) == 4                                             # not comparable


def test_summary_headline_carries_label_types_identity_and_too_few():
    text = report.render_summary(result_fixture())
    assert "**LOCAL run: 6 validators" in text and "Not the 25-machine baseline" in text
    assert "- Result: **PASS**" in text
    assert "- 2 of 3 transaction types measured (1 stubbed: fast_payment; nav_reserve_submit without proof check)" in text
    assert "binary revision `abc`, sha256 `sha-old`" in text
    assert "| 1 / 2 / too few / 2 s |" in text
    assert "not capacity" in text and "the sender's pace" in text
    stale = result_fixture()
    stale["build"].update(identity_ok=False, identity_problems=["the binary was built from x"])
    assert "**THE BINARY IS NOT THE CHECKOUT'S BUILD** (the binary was built from x)" in \
        report.render_summary(stale)
    stopped = report.render_summary(result_fixture(interrupted="SIGTERM", **{"pass": False}))
    assert "**INTERRUPTED (FAIL)**" in stopped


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


# -- the binary's identity and the label ----------------------------------------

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


def make_run(tmp_path, *, revision="abc12345", commit="abc12345ffff", dirty=False, **kwargs):
    return Run(template=load_template("local-4-smoke"), mode="local", validators=None,
               node_bin=Path("/bin/sleep"), sdk_bin=Path("/bin/sleep"), out_root=tmp_path,
               identity_probe=lambda _bin: {"revision": revision, "profile": "release"},
               build_info=lambda: {"commit": commit, "commit_dirty": dirty, "branch": "b"},
               log=lambda _message: None, **kwargs)


def test_a_run_is_named_after_the_binary_and_refuses_a_binary_that_is_not_the_checkouts(tmp_path):
    good = make_run(tmp_path)
    good.establish_identity()
    assert good.run_id.endswith("-local-4-abc12345") and good.identity["identity_ok"] is True
    stale = make_run(tmp_path, revision="0ld0ld00")
    with pytest.raises(IdentityError, match="built from 0ld0ld00"):
        stale.establish_identity()
    assert stale.run_id.endswith("-0ld0ld00")           # named after what would have run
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
    assert result["pass"] is False and "IdentityError" in result["error"]
    assert result["build"]["identity_ok"] is False
    assert result["build"]["binary_reported_revision"] == "0ld0ld00"
    assert json.loads((run.run_dir / "result.json").read_text())["label"].startswith("THE BINARY IS NOT")
    assert not (run.run_dir / "hosts").exists() and not (run.run_dir / "run-state.json").exists()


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
                "state_roots_equal": True, "distinct_state_roots": 1}

    def read_blocks(self, tip, **_kwargs):
        pass


def fake_chain(run, hosts):
    return FakeChain(hosts=hosts, node_bin=Path("/bin/sleep"), run_dir=run.run_dir,
                     chain_id="fake", settings=NodeSettings(sample_interval_s=0.2),
                     p2p_base_port=1, rpc_base_port=2, service_limit_s=300)


def fake_run(tmp_path, steps_runner):
    run = FakeRun(template=load_template("local-4-smoke"), mode="local", validators=None,
                  node_bin=Path("/bin/sleep"), sdk_bin=Path("/bin/sleep"), out_root=tmp_path,
                  identity_probe=lambda _bin: {"revision": "abc12345", "profile": "release"},
                  build_info=lambda: {"commit": "abc12345ffff", "commit_dirty": False, "branch": "b"},
                  log=lambda _message: None, chain_factory=fake_chain, steps_runner=steps_runner)
    return run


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
    assert result["chain"]["service_limit_s"] == 300
    assert all(v["samples"] > 0 for v in result["validators"])
    # The fake chain made no block, so the run cannot pass; what matters here is the record.
    assert result["pass"] is False
    assert (run.run_dir / "run-state.json").is_file() and (run.run_dir / "summary.md").is_file()
    assert not (run.run_dir / "genesis" / "faucet_key.json").exists()
    assert not (run.run_dir / "genesis" / "validator-0" / "validator_keys.json").exists()
    assert not list(run.run_dir.rglob("validator_keys.json"))


def test_a_run_that_fails_in_a_step_stops_everything_and_writes_the_error(tmp_path):
    def steps(run):
        raise RuntimeError("the sender broke")

    run = fake_run(tmp_path, steps)
    result = run.execute()
    assert processes_of(run.run_dir) == []
    assert result["error"] == "RuntimeError: the sender broke" and result["pass"] is False
    assert json.loads((run.run_dir / "result.json").read_text())["error"] == result["error"]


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
    assert result["pass"] is False and "interrupted by" in result["error"]
    assert [s["name"] for s in result["steps"]] == ["s"]          # what had been done is recorded
    assert result["clean_up"]["hosts_not_cleaned"] == []
    assert "INTERRUPTED" in (run_dir / "summary.md").read_text()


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


def inventory(count=3, **top):
    hosts = [{"name": f"m{i}", "address": f"203.0.113.{10 + i}", "host_key": f"{KEY}{i}",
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


def fact(machine, **changes):
    base = {"machine_id_sha256": machine, "node_processes": 0, "missing_tools": None,
            "work_dir_entries": 0, "free_kb": 9_000_000, "ports_in_use": 0}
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


def test_preflight_script_is_read_only_and_reads_real_facts(tmp_path):
    host = LocalHost(name="v", address="127.0.0.1", work_dir=str(tmp_path / "empty"))
    script = host.preflight_script([1, 2])
    assert not any(word in script for word in ("rm -", "mkdir", "kill ", "tee ", ">>"))
    import re
    assert set(re.findall(r">\s*[^\s;)\"']+", script)) <= {">/dev/null", ">&1"}   # no file is written
    facts = parse_facts(host.sh(script))
    assert len(facts["machine_id_sha256"]) == 16 and facts["missing_tools"] is None
    assert facts["work_dir_entries"] == 0 and facts["free_kb"] > 0
    assert isinstance(facts["node_processes"], int) and facts["ports_in_use"] == 0


def test_chain_preflight_asks_every_host_before_anything_is_copied():
    recorder = Recorder(stdout="machine_id_sha256=same\nnode_processes=0\nwork_dir_entries=0\n"
                               "free_kb=9000000\nports_in_use=0\nmissing_tools=\n")
    chain, _ = machines_chain(runner=recorder)
    problems = chain.preflight(parallel=1)
    assert len(problems) == 2 and all("same machine" in p for p in problems)
    assert all(c[0] == "ssh" for c in recorder.commands) and len(recorder.commands) == 3


def test_a_command_that_hangs_is_a_failed_command_not_an_escape():
    """Review finding B6: `subprocess.TimeoutExpired` left `Host.sh` even with check=False."""

    _, hosts = machines_chain(runner=Recorder(dead={"203.0.113.10"}))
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

    recorder = Recorder(dead={"203.0.113.11"})
    chain, hosts = machines_chain(4, runner=recorder)
    chain._started = True
    report_ = chain.clean_up(tmp_path, remove_remote=True)
    assert report_["hosts_not_cleaned"] == ["validator-1"]
    assert {p["host"] for p in report_["problems"]} == {"validator-1"}
    phases = {p["phase"] for p in report_["problems"]}
    assert {"stop node", "kill node", "remove the run's folder"} <= phases
    for index in (0, 2, 3):
        address = f"bench@203.0.113.{10 + index}"
        mine = [" ".join(c) for c in recorder.commands if address in " ".join(c)]
        assert any("kill -TERM" in c and "node.pid" in c for c in mine)
        assert any("kill -KILL" in c and "node.pid" in c for c in mine)
        assert any(c.startswith("scp") and "loop-events.jsonl" in c for c in mine)
        assert any("rm -rf -- /var/tmp/postfiat-perfsim/RUN/validator-" in c for c in mine)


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
    reach = chain.reachability_script(0)
    assert "/dev/tcp/203.0.113.11/26602" in reach and "/dev/tcp/203.0.113.10/" not in reach


def test_deploy_sends_binary_snapshot_topology_and_keys_and_no_client_secret(tmp_path):
    recorder = Recorder(stdout="vcpus=2\nmemory_kb=4000000\ncpu_model=Test CPU\nmachine_id_sha256=abcd\n")
    chain, hosts = machines_chain(runner=recorder)
    chain.run_dir = tmp_path
    chain.deploy("ab" * 32, parallel=1)
    copied = [c[-1] for c in recorder.commands if c[0] == "scp"]
    for index in range(3):
        work = f"bench@203.0.113.{10 + index}:/var/tmp/postfiat-perfsim/RUN/validator-{index}"
        assert {f"{work}/bin/postfiat-node", f"{work}/snapshot.tar.gz", f"{work}/topology.json",
                f"{work}/sampler.sh", f"{work}/validator_keys.json"} <= set(copied)
    assert hosts[0].facts["vcpus"] == 2 and hosts[0].facts["machine_id_sha256"] == "abcd"
    # The run's folder is closed to other users before the key file arrives.
    first = " ".join(recorder.commands[0])
    assert "chmod 0700 /var/tmp/postfiat-perfsim/RUN/validator-0" in first
    assert not any("faucet" in " ".join(c) or ".seed" in " ".join(c) for c in recorder.commands)


def test_plan_prints_every_command_a_run_sends():
    """Review finding S14: copies, start wrapper, stop, kill and removal were missing."""

    chain, _ = machines_chain()
    titles = [title for title, _ in chain.plan_lines(1)]
    assert titles[:2] == ["preflight (read-only)", "make the run's folder"]
    for wanted in ("copy postfiat-node", "copy snapshot.tar.gz", "copy topology.json",
                   "copy sampler.sh", "copy validator_keys.json",
                   "check the binary, import the snapshot", "start the validator service",
                   "start the RPC service", "after block 1, services stopped: rebuild the store",
                   "start the sampler", "check the other validators can be reached",
                   "forward the RPC to this machine", "stop node",
                   "kill node if it is still there", "stop rpc", "stop sampler",
                   "fetch loop-events.jsonl", "fetch samples.jsonl", "remove the run's folder"):
        assert wanted in titles, wanted
    lines = dict(chain.plan_lines(1))
    assert "setsid nohup timeout -k 30 9300" in lines["start the validator service"]
    assert "rm -rf -- /var/tmp/postfiat-perfsim/RUN/validator-1" in lines["remove the run's folder"]
    assert titles.index("remove the run's folder") == len(titles) - 1


def test_spawn_puts_a_service_in_its_own_session_under_a_time_limit_and_stop_ends_its_children(tmp_path):
    """Real processes: the service has a child; stopping the service must end both."""

    host = LocalHost(name="v", address="127.0.0.1", work_dir=str(tmp_path))
    script = host.spawn_script("svc", ["sh", "-c", "sleep 300 & wait"], env={"K": "v w"}, max_seconds=120)
    assert "setsid nohup timeout -k 30 120 sh -c" in script and "K='v w'" in script
    host.spawn("svc", ["sh", "-c", "sleep 300 & wait"], max_seconds=120)
    time.sleep(0.5)
    assert host.alive("svc") is True
    pid = int((tmp_path / "svc.pid").read_text())
    members = subprocess.run(["ps", "-o", "pid=", "-s", str(pid)], capture_output=True,
                             text=True).stdout.split()
    assert len(members) >= 3                              # timeout, sh, sleep: one session
    host.stop("svc")
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline and subprocess.run(
            ["ps", "-o", "pid=", "-s", str(pid)], capture_output=True, text=True).stdout.strip():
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


def test_state_file_is_enough_to_reach_every_host_again(tmp_path):
    chain, hosts = machines_chain()
    state = json.loads(json.dumps(chain.state()))
    rebuilt = [host_from_state(entry, runner=Recorder()) for entry in state["hosts"]]
    assert [h.argv_for("true") for h in rebuilt] == [h.argv_for("true") for h in hosts]
    assert state["services"] == ["sampler", "rpc", "node"]
    (tmp_path / "run-state.json").write_text(json.dumps(state))
    recorder = Recorder(stdout="down\n")
    problems = stop_run(tmp_path, remove_remote=True, runner=recorder, log=lambda _m: None)
    assert problems == []
    sent = [" ".join(c) for c in recorder.commands]
    for index in range(3):
        mine = [c for c in sent if f"bench@203.0.113.{10 + index}" in c]
        assert sum("kill -TERM" in c for c in mine) == 3 and sum("kill -KILL" in c for c in mine) == 3
        assert any("rm -rf -- /var/tmp/postfiat-perfsim/RUN/validator-" in c for c in mine)
    dead = Recorder(dead={"203.0.113.12"})
    problems = stop_run(tmp_path, runner=dead, log=lambda _m: None)
    assert {p["host"] for p in problems} == {"validator-2"}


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


def test_closed_loop_sends_what_was_asked_and_stops_on_a_condition_or_an_interrupt():
    senders = [LoopSender() for _ in range(4)]
    kept = []
    out = run_closed_loop(LoopType(), senders, step="s", transactions=22, on_record=kept.append)
    assert len(out["records"]) == 22 == len(kept) and sum(s.sent for s in senders) == 22
    assert out["stopped_early"] is False
    one = [LoopSender()]
    out = run_closed_loop(LoopType(), one, step="s", stop_when=lambda: one[0].sent >= 3)
    assert out["stopped_early"] is True and len(out["records"]) >= 3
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


def test_the_port_module_is_the_one_the_run_uses():
    assert chain_module.reserve_base_port is reserve_base_port
