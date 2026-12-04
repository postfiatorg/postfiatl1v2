"""The performance simulator (docs/specs/performance-simulator-v1.md).

Everything here runs without a chain and without a machine: the statistics,
the pass and fail rules, the result comparison, the templates, the inventory
file, and every command MACHINES mode would send, checked through a recording
runner. MACHINES mode itself was never run against real machines.
"""

from __future__ import annotations

import json
import subprocess
from pathlib import Path

import pytest

from postfiat_perfsim import SCHEMA_INVENTORY, SCHEMA_RESULT, SCHEMA_TEMPLATE, metrics, report
from postfiat_perfsim.chain import Chain, ChainError, NodeSettings, SAMPLER_SH
from postfiat_perfsim.driver import run_closed_loop
from postfiat_perfsim.hosts import (HostError, InventoryError, LocalHost,
                                    parse_facts, parse_inventory, ssh_hosts)
from postfiat_perfsim.runner import (TEMPLATE_DIR, TemplateError, load_template,
                                     per_sender_budget, validate_template)
from postfiat_perfsim.senders import (ALL_KEYS, MEASURED_KEYS, STUBS, NavReserveProof,
                                      OrderBookSwap, Transfer, make_type)
from postfiat_perfsim.stats import linear_slope, long_run_check, nearest_rank, summarize
from postfiat_rpc.client import RpcError
from postfiat_perfsim.txkit import SendError, SendRecord, Sender, Binaries, Wallet, refusal_code

ROOT = Path(__file__).resolve().parents[2]


# -- statistics -------------------------------------------------------------

def test_nearest_rank_is_the_method_of_the_benchmark_plan():
    values = [15, 20, 35, 40, 50]
    assert nearest_rank(values, 5) == 15
    assert nearest_rank(values, 30) == 20
    assert nearest_rank(values, 40) == 20
    assert nearest_rank(values, 50) == 35
    assert nearest_rank(values, 95) == 50
    assert nearest_rank(values, 100) == 50
    assert nearest_rank([], 50) is None
    with pytest.raises(ValueError):
        nearest_rank(values, 0)


def test_summarize_reports_every_field_and_handles_no_values():
    out = summarize([3.0, 1.0, 2.0, 10.0])
    assert out == {"count": 4, "min": 1.0, "median": 2.0, "p95": 10.0, "p99": 10.0,
                   "max": 10.0, "mean": 4.0}
    assert summarize([])["median"] is None and summarize([])["count"] == 0


def test_linear_slope():
    assert linear_slope([1, 2, 3, 4], [10, 12, 14, 16]) == pytest.approx(2.0)
    assert linear_slope([1], [1]) is None
    assert linear_slope([2, 2, 2], [1, 2, 3]) is None


def test_long_run_holds_when_the_block_time_is_flat():
    heights = list(range(1, 401))
    out = long_run_check(heights, [300.0 + (h % 7) for h in heights])
    assert out["verdict"] == "holds"
    assert abs(out["rise_pct"]) < 2
    assert len(out["deciles_median_ms"]) == 10


def test_long_run_rises_when_the_last_quarter_is_slower():
    heights = list(range(1, 401))
    out = long_run_check(heights, [300.0 + h for h in heights])  # 301 ms to 700 ms
    assert out["verdict"] == "rises"
    assert out["rise_pct"] > 20
    assert out["slope_ms_per_block"] == pytest.approx(1.0, rel=1e-3)


def test_long_run_one_slow_block_does_not_decide():
    heights = list(range(1, 401))
    times = [300.0] * 400
    times[390] = 30_000.0
    assert long_run_check(heights, times)["verdict"] == "holds"


def test_long_run_needs_enough_blocks():
    heights = list(range(1, 51))
    out = long_run_check(heights, [300.0 + 10 * h for h in heights], min_blocks=200)
    assert out["verdict"] == "too_few_blocks"
    assert out["rise_pct"] is not None  # still reported


# -- metrics ----------------------------------------------------------------

def block_event(height, unix_ms, round_ms=300, transactions=1, view=0, apply_ms=20.0):
    return {"schema": "postfiat-validator-loop-event-v1", "event": "block", "height": height,
            "unix_ms": unix_ms, "view": view, "transactions": transactions, "round_ms": round_ms,
            "round_timings_ms": {"local_apply_ms": apply_ms, "proposal_ms": 30.0}}


def test_parse_loop_events_joins_all_validators_and_counts_faults():
    loop = metrics.parse_loop_events({
        "validator-0": [{"event": "started"}, block_event(2, 2000), {"event": "view_change"}],
        "validator-1": [{"event": "started"}, {"event": "started"}, block_event(1, 1000),
                        {"event": "proposal_failed"}, {"event": "tick_error"}],
    })
    assert sorted(loop["blocks"]) == [1, 2]
    assert loop["blocks"][1]["proposer"] == "validator-1"
    assert loop["failed_proposals"] == 1 and loop["view_changes"] == 1
    assert loop["starts"] == {"validator-0": 1, "validator-1": 2}


def test_record_bytes_is_the_compact_json_size():
    record = {"header": {"height": 1}, "receipt_ids": ["ab"]}
    assert metrics.record_bytes(record) == len('{"header":{"height":1},"receipt_ids":["ab"]}')


def stored_block(height, receipts=("t",), size_pad=0):
    return metrics.block_facts({
        "header": {"height": height, "receipt_count": len(receipts), "proposer": "validator-1",
                   "view": 0, "certificate": {"votes": [{}, {}, {}]}, "pad": "x" * size_pad},
        "receipt_ids": list(receipts)})


def test_step_numbers_measures_confirm_final_gap_and_size():
    loop = metrics.parse_loop_events({"validator-0": [
        block_event(10, 10_000), block_event(11, 12_000, round_ms=500, transactions=2),
        block_event(12, 13_000), block_event(13, 99_000)]})  # 13 is outside the step
    stored = metrics.index_blocks([stored_block(10), stored_block(11, ("a", "b")), stored_block(12)])
    records = [
        {"status": "confirmed", "first_try_unix_ms": 9_000, "confirmed_unix_ms": 10_100,
         "height": 10, "refusals": []},
        {"status": "confirmed", "first_try_unix_ms": 10_500, "confirmed_unix_ms": 12_200,
         "height": 11, "refusals": [{"code": "rpc_error"}]},
        {"status": "refused", "code": "rpc_x", "first_try_unix_ms": 10_500, "refusals": [{"code": "rpc_x"}]},
        {"status": "failed", "code": "client_TimeoutError", "first_try_unix_ms": 10_500, "refusals": []},
    ]
    step = {"step": "s", "type": "transfer", "load": "L0", "senders": 1,
            "started_unix_ms": 9_000, "ended_unix_ms": 14_000}
    out = metrics.step_numbers(step, records, loop["blocks"], stored)
    assert out["transactions"]["attempted"] == 4
    assert out["transactions"]["confirmed"] == 2
    assert out["transactions"]["refused"] == 1 and out["transactions"]["failed"] == 1
    assert out["transactions"]["refusals_by_code"] == {"rpc_error": 1, "rpc_x": 1}
    assert out["time_to_confirm_s"]["median"] == 1.1 and out["time_to_confirm_s"]["max"] == 1.7
    assert out["time_until_final_s"]["median"] == 1.0   # 10_000 - 9_000
    assert out["answer_return_s"]["max"] == 0.2
    assert out["client_before_submit_s"]["count"] == 0   # no submit time in these records
    assert out["throughput_tps"] == pytest.approx(2 / 5.0)
    assert out["blocks"]["count"] == 3
    assert out["blocks"]["gap_s"]["max"] == 2.0 and out["blocks"]["gap_s"]["min"] == 1.0
    assert out["blocks"]["make_block_s"]["max"] == 0.5
    assert out["blocks"]["one_transaction_record_bytes"] == stored[10]["record_bytes"]


def test_receipt_placement_finds_twice_missing_and_wrong_height():
    stored = metrics.index_blocks([stored_block(1, ("a",)), stored_block(2, ("b", "a")),
                                   stored_block(3, ("c",))])
    records = [{"status": "confirmed", "tx_id": "a", "height": 1},
               {"status": "confirmed", "tx_id": "c", "height": 2},
               {"status": "confirmed", "tx_id": "zz", "height": 3},
               {"status": "failed", "tx_id": None}]
    out = metrics.receipt_placement(stored, records)
    assert out["confirmed_twice"] == ["a"]
    assert out["confirmed_but_not_on_chain"] == ["zz"]
    assert out["confirmed_at_another_height"] == ["a", "c"]


def test_no_stop_check_uses_the_view_timeouts_of_the_block():
    steps = [{"started_unix_ms": 0, "ended_unix_ms": 101_000}]
    fine = {1: {"unix_ms": 1_000, "view": 0}, 2: {"unix_ms": 45_999, "view": 0},
            3: {"unix_ms": 80_000, "view": 0}}
    assert metrics.no_stop_check(fine, steps)["violations"] == []
    stalled = {1: {"unix_ms": 1_000, "view": 0}, 2: {"unix_ms": 46_000, "view": 0},
               3: {"unix_ms": 80_000, "view": 0}}
    found = metrics.no_stop_check(stalled, steps)["violations"]
    assert len(found) == 1 and found[0]["allowed_ms"] == 45_000 and found[0]["height"] == 2
    # A block made at view 1 may take 30 s + 60 s + 15 s.
    view_one = {1: {"unix_ms": 1_000, "view": 0}, 2: {"unix_ms": 100_000, "view": 1}}
    assert metrics.no_stop_check(view_one, steps)["violations"] == []
    # A chain that stops for good: no later block, but the step went on for a minute.
    dead = metrics.no_stop_check({1: {"unix_ms": 1_000, "view": 0}},
                                 [{"step": "s", "started_unix_ms": 0, "ended_unix_ms": 61_000}])
    assert dead["violations"][0]["no_block_until_the_step_ended"] is True
    never = metrics.no_stop_check({}, [{"step": "s", "started_unix_ms": 0, "ended_unix_ms": 45_000}])
    assert never["violations"][0]["gap_ms"] == 45_000
    # A gap outside every load step is idle time, not a stop.
    idle = metrics.no_stop_check(stalled, [{"started_unix_ms": 0, "ended_unix_ms": 10_000}])
    assert idle["violations"] == [] and idle["worst"] is None


def sample(unix_ms, node_rss, rpc_rss, ticks, data_kb, up=True):
    return {"unix_ms": unix_ms, "clk_tck": 100, "data_kb": data_kb,
            "node": {"up": up, "rss_kb": node_rss, "hwm_kb": node_rss, "threads": 12,
                     "cpu_ticks": ticks, "fds": 9} if up else {"up": False},
            "rpc": {"up": True, "rss_kb": rpc_rss, "hwm_kb": rpc_rss, "threads": 2,
                    "cpu_ticks": 5, "fds": 4}}


def test_validator_numbers_peaks_cpu_and_growth():
    out = metrics.validator_numbers("validator-0", [
        sample(1, 100_000, 20_000, 100, 1_000), sample(2, 150_000, 30_000, 400, 3_000),
        sample(3, 120_000, 25_000, 600, 5_000)], blocks_made=10, loop_starts=1)
    assert out["memory_peak_kb"] == {"node": 150_000, "rpc": 30_000, "both": 180_000,
                                     "node_process_high_water": 150_000}
    assert out["cpu_s_per_block"]["node"] == pytest.approx(0.5)   # 500 ticks / 100 / 10 blocks
    assert out["data_dir_kb"]["growth_per_block"] == 400.0
    assert out["node_down_samples"] == 0
    down = metrics.validator_numbers("v", [sample(1, 1, 1, 1, 1, up=False)], 1, 1)
    assert down["node_down_samples"] == 1 and down["memory_peak_kb"]["node"] is None


def passing_inputs():
    step = {"name": "s", "transactions": {"confirmed": 3}}
    return dict(
        steps=[step], end_state={"heights_equal": True, "state_roots_equal": True},
        loop={"failed_proposals": 0, "view_changes": 0, "tick_errors": 0},
        no_stop={"worst": None, "violations": []}, lost=0, twice=[], crashed=[],
        long_run={"verdict": "holds", "make_block": {"rise_pct": 1.0, "blocks": 300}},
        type_checks=[{"check": "offers crossed", "pass": True}])


def test_checks_pass_and_each_rule_can_fail():
    assert all(check["pass"] for check in metrics.build_checks(**passing_inputs()))
    failing = {
        "C1": {"no_stop": {"worst": None, "violations": [{"height": 2}]}},
        "C2": {"lost": 1},
        "C3": {"end_state": {"heights_equal": True, "state_roots_equal": False}},
        "C4": {"crashed": ["validator-2"]},
        "C5": {"steps": [{"name": "s", "transactions": {"confirmed": 0}}]},
        "C6": {"long_run": {"verdict": "rises", "make_block": {"rise_pct": 40.0, "blocks": 300}}},
        "C7": {"type_checks": [{"check": "offers crossed", "pass": False}]},
    }
    for check_id, change in failing.items():
        checks = metrics.build_checks(**{**passing_inputs(), **change})
        failed = [check["id"] for check in checks if not check["pass"]]
        assert failed == [check_id], (check_id, failed)
    twice = metrics.build_checks(**{**passing_inputs(), "twice": ["ab"]})
    assert [c["id"] for c in twice if not c["pass"]] == ["C2"]
    too_few = metrics.build_checks(**{**passing_inputs(), "long_run": {
        "verdict": "too_few_blocks", "make_block": {"rise_pct": None, "blocks": 3}}})
    assert [c["id"] for c in too_few if not c["pass"]] == ["C6"]


def test_budgets_are_filled_in_and_never_gate():
    steps = [
        {"type": "transfer", "load": "L0", "time_to_confirm_s": {"p95": 1.0},
         "blocks": {"make_block_s": {"p95": 0.4}, "one_transaction_record_bytes": 300_000}},
        {"type": "transfer", "load": "L1", "time_to_confirm_s": {"p95": 7.5},
         "blocks": {"make_block_s": {"p95": 1.6}, "one_transaction_record_bytes": None}},
    ]
    budgets = {b["id"]: b for b in metrics.budget_table(steps, 16)}
    assert budgets["B1"]["measured"] == 7.5 and budgets["B1"]["holds"] is False  # read under L1
    assert budgets["B2"]["holds"] is False
    assert budgets["B3"]["measured"] == 300_000 and budgets["B3"]["holds"] is False
    assert budgets["B4"]["measured"] is None and budgets["B4"]["holds"] is None
    assert not any(b["gating"] for b in budgets.values())


# -- the result file: summary and comparison ----------------------------------

def result_fixture(**changes):
    step = {
        "name": "transfer-L0", "type": "transfer", "benchmark_id": "T1", "load": "L0",
        "senders": 1, "started_unix_ms": 0, "ended_unix_ms": 1000,
        "transactions": {"attempted": 5, "confirmed": 5, "refused": 0, "failed": 0},
        "time_to_confirm_s": {"count": 5, "median": 1.0, "p95": 2.0, "p99": 2.0, "max": 2.0},
        "time_until_final_s": {"count": 5, "median": 0.9, "p95": 1.9, "p99": 1.9, "max": 1.9},
        "throughput_tps": 5.0,
        "blocks": {"count": 5, "gap_s": {"count": 4, "median": 0.5, "p95": 0.6, "p99": 0.6, "max": 0.6},
                   "make_block_s": {"count": 5, "median": 0.3, "p95": 0.4, "p99": 0.4, "max": 0.4},
                   "record_bytes": {"median": 100_000}, "one_transaction_record_bytes": 100_000},
    }
    result = {
        "schema": SCHEMA_RESULT, "run_id": "r1", "label": "LOCAL run", "mode": "local",
        "counted": False, "rehearsal": True, "rehearsal_reason": "local", "error": None,
        "pass": True, "started_utc": "a", "ended_utc": "b", "duration_s": 1.0,
        "build": {"commit": "abc", "commit_dirty": False, "node_binary_sha256": "ff"},
        "template": {"name": "local-6", "sha256": "t1"},
        "chain": {"validators": 6, "signature_scheme": "ML-DSA-65"},
        "client": {"cpu_model": "cpu", "vcpus": 32, "memory_kb": 1024},
        "steps": [step], "transaction_types": {"transfer": {
            "benchmark_id": "T1", "status": "measured", "note": "n"}},
        "validators": [], "memory_per_validator_mb": {"median": 120.0, "max": 130.0},
        "long_run": None, "checks": [{"id": "C1", "rule": "no stop", "pass": True}],
        "budgets_proposed": [], "settings_changed_from_defaults": [], "not_measured": [],
    }
    result.update(changes)
    return result


def test_summary_states_the_label_the_build_and_the_result():
    text = report.render_summary(result_fixture())
    assert "**LOCAL run**" in text and "commit `abc`" in text and "**PASS**" in text
    assert "| transfer-L0 | T1 transfer | 1 | 5 of 5 | 1 / 2 / 2 / 2 s |" in text


def test_compare_same_run_passes_and_a_bigger_block_fails():
    old = result_fixture()
    assert report.compare(result_fixture(run_id="r2"), old)["pass"] is True
    bigger = result_fixture(run_id="r2")
    bigger["steps"][0]["blocks"]["record_bytes"]["median"] = 120_000      # +20 %
    out = report.compare(bigger, old, tolerance_pct=10.0)
    assert out["pass"] is False and out["worse"] == 1 and out["worse_that_decide"] == 1
    row = next(r for r in out["rows"] if r["number"] == "transfer-L0: block record, median bytes")
    assert row["verdict"] == "worse" and row["change_pct"] == 20.0 and row["decides"] is True
    assert report.compare(bigger, old, tolerance_pct=25.0)["pass"] is True
    fatter = result_fixture(run_id="r3", memory_per_validator_mb={"median": 150.0, "max": 160.0})
    assert report.compare(fatter, old)["pass"] is False


def test_compare_lists_a_slower_local_time_but_lets_it_decide_only_when_asked():
    old = result_fixture()
    slower = result_fixture(run_id="r2")
    slower["steps"][0]["time_to_confirm_s"]["median"] = 1.2      # +20 %, lower is better
    out = report.compare(slower, old)
    row = next(r for r in out["rows"] if r["number"] == "transfer-L0: time to confirm, median s")
    assert row["verdict"] == "worse" and row["decides"] is False
    assert out["worse"] == 1 and out["worse_that_decide"] == 0 and out["pass"] is True
    assert "do not decide" in report.render_compare(out)
    gated = report.compare(slower, old, gate_times=True)
    assert gated["pass"] is False and gated["worse_that_decide"] == 1
    # On separate machines a time decides by default.
    machines = report.compare(result_fixture(run_id="m2", mode="machines", steps=slower["steps"]),
                              result_fixture(mode="machines"))
    assert machines["times_decide"] is True and machines["pass"] is False


def test_compare_knows_which_direction_is_better():
    old = result_fixture()
    faster = result_fixture(run_id="r2")
    faster["steps"][0]["throughput_tps"] = 7.0                   # higher is better
    faster["steps"][0]["time_to_confirm_s"]["p95"] = 1.0         # lower is better
    out = report.compare(faster, old, gate_times=True)
    assert out["pass"] is True
    assert {r["verdict"] for r in out["rows"] if r["change_pct"]} == {"better"}
    fewer = result_fixture(run_id="r3")
    fewer["steps"][0]["throughput_tps"] = 3.0
    assert report.compare(fewer, old, gate_times=True)["worse"] == 1


def test_compare_refuses_runs_that_are_not_comparable():
    old = result_fixture()
    for change in ({"mode": "machines"}, {"template": {"name": "x", "sha256": "t2"}},
                   {"chain": {"validators": 25}}, {"client": {"cpu_model": "other", "vcpus": 32}}):
        out = report.compare(result_fixture(**change), old)
        assert out["comparable"] is False and out["pass"] is False
    failed = report.compare(result_fixture(**{"pass": False}), old)
    assert failed["comparable"] is True and failed["pass"] is False
    assert "| Number | Old | New |" in report.render_compare(failed)
    assert "The new run itself passed: no" in report.render_compare(failed)


# -- templates --------------------------------------------------------------

def test_the_shipped_templates_are_valid_and_25_is_the_default():
    names = {path.stem for path in TEMPLATE_DIR.glob("*.json")}
    assert {"default-25", "validators-20", "validators-30", "local-6", "local-4-smoke",
            "local-4-json-control"} == names
    sizes = {name: load_template(name)["validators"] for name in names}
    assert sizes["default-25"] == 25 and sizes["validators-20"] == 20
    assert sizes["validators-30"] == 30 and sizes["local-6"] == 6
    from postfiat_perfsim.cli import main
    with pytest.raises(SystemExit):
        main(["run", "--help"])


def test_default_template_runs_the_loads_of_the_benchmark_plan():
    steps = {step["name"]: step for step in load_template("default-25")["steps"]}
    assert (steps["transfer-L0"]["senders"], steps["transfer-L0"]["transactions"]) == (1, 50)
    assert (steps["transfer-L1"]["senders"], steps["transfer-L1"]["transactions"]) == (20, 1000)
    assert steps["nav-L0"]["transactions"] == 10
    assert steps["long-run"]["long_run"] is True and steps["long-run"]["max_seconds"] == 3600
    for size in (20, 30):
        other = load_template(f"validators-{size}")
        assert other["steps"] == load_template("default-25")["steps"]


def template(**changes):
    base = {"schema": SCHEMA_TEMPLATE, "name": "t", "validators": 4,
            "steps": [{"name": "a", "type": "transfer", "senders": 1, "transactions": 2}]}
    base.update(changes)
    return base


def test_template_rules():
    validate_template(template())
    bad = [
        template(schema="other"), template(validators=3), template(steps=[]),
        template(extra=1),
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


def test_a_stubbed_type_cannot_be_put_in_a_template():
    for key in STUBS:
        with pytest.raises(TemplateError, match="no sender yet"):
            validate_template(template(steps=[
                {"name": "a", "type": key, "senders": 1, "transactions": 1}]))


def test_per_sender_budget_covers_the_step():
    assert per_sender_budget({"senders": 20, "transactions": 1000}) == 55
    assert per_sender_budget({"senders": 4, "blocks": 600}) == 650
    assert per_sender_budget({"senders": 20, "max_seconds": 3600}) == 14450


# -- senders ----------------------------------------------------------------

def test_every_named_type_is_measured_or_stubbed_with_a_reason():
    assert set(ALL_KEYS) == {"transfer", "order_book_swap", "nav_reserve_submit", "fast_payment",
                             "governance", "solana_bridge_in", "solana_bridge_out",
                             "private_payment"}
    assert set(MEASURED_KEYS) == {"transfer", "order_book_swap", "nav_reserve_submit"}
    ids = {stub.benchmark_id for stub in STUBS.values()}
    assert ids == {"T2", "T4", "T6", "T7"}
    for stub in STUBS.values():
        assert len(stub.reason) > 40 and len(stub.needs) > 10
    assert [make_type(key).benchmark_id for key in MEASURED_KEYS] == ["T1", "T3", "T5"]
    with pytest.raises(KeyError):
        make_type("fast_payment")


class FakeSender:
    def __init__(self, address="pf" + "1" * 40):
        self.wallet = Wallet(address=address, key_file=Path("k"))


def test_transfer_payload_fixed_and_fresh():
    fixed = Transfer("fixed")
    fixed._recipients = {0: "pf" + "a" * 40}
    assert fixed.payload(0, FakeSender(), 0) == {"to": "pf" + "a" * 40, "amount": 100}
    fresh = Transfer("fresh")
    first, second = (fresh.payload(0, FakeSender(), n)["to"] for n in (0, 1))
    assert first != second and first.startswith("pf") and len(first) == 42
    with pytest.raises(ValueError):
        Transfer("other")


def test_swap_payload_crosses_the_resting_offer():
    swap = OrderBookSwap()
    swap.asset_a, swap.asset_b = "a" * 96, "b" * 96
    payload = swap.payload(0, FakeSender(), 0)
    assert payload["operation"] == "offer_create"
    assert (payload["taker_gets_asset_id"], payload["taker_pays_asset_id"]) == ("a" * 96, "b" * 96)
    assert payload["taker_gets_amount"] == payload["taker_pays_amount"]
    assert payload["expiration_height"] > 0   # 0 cannot be signed today


def test_nav_payload_submits_the_next_epoch_with_its_own_packet():
    nav = NavReserveProof()
    nav._assets = {0: ("c" * 96, "pf" + "2" * 40)}
    first, second = (nav.payload(0, FakeSender(), n) for n in (0, 1))
    assert (first["epoch"], second["epoch"]) == (1, 2)
    assert first["reserve_packet_hash"] != second["reserve_packet_hash"]
    assert first["verified_net_assets"] == first["circulating_supply"] == nav.RESERVE_ATOMS
    assert first["reserve_accounts"] == ["pf" + "2" * 40]
    assert "ledger-transparent" in nav.note


# -- the sender's retry rule and the closed loop --------------------------------

class FakeClient:
    def __init__(self, answers):
        self.answers = list(answers)
        self.calls = []

    def transfer_fee_quote_response(self, *args, **kwargs):
        self.calls.append("quote")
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


def test_send_confirms_and_records_the_block(tmp_path):
    sender, _ = make_sender(tmp_path, [CONFIRMED])
    record = sender.send("transfer", "transfer", {"to": "pfx", "amount": 1}, step="s1")
    assert (record.status, record.tx_id, record.height, record.step) == ("confirmed", "ab", 7, "s1")
    assert record.to_json()["confirm_ms"] >= 0 and record.refusals == []


def test_send_retries_a_refusal_inside_the_time_to_confirm(tmp_path):
    refusal = RpcError("mempool_submit_signed_transfer_finality",
                       {"code": "rpc_finality_submit_failed", "message": "stale"})
    sender, client = make_sender(tmp_path, [refusal, CONFIRMED])
    record = sender.send("transfer", "transfer", {"to": "pfx", "amount": 1})
    assert record.status == "confirmed" and len(record.refusals) == 1
    assert record.refusals[0]["code"] == "rpc_finality_submit_failed"
    assert client.calls.count("quote") == 2   # a refusal by the chain: a new quote and signature


def test_send_resends_the_same_signed_transaction_after_a_client_error(tmp_path):
    sender, client = make_sender(tmp_path, [TimeoutError("read timed out"), CONFIRMED])
    record = sender.send("transfer", "transfer", {"to": "pfx", "amount": 1})
    assert record.status == "confirmed" and record.refusals[0]["code"] == "client_TimeoutError"
    assert client.calls.count("quote") == 1   # the same bytes again, so it cannot land twice


def test_send_stops_on_a_final_rejected_receipt(tmp_path):
    error = RuntimeError("transaction `ab` was final with rejected receipt `bad_sequence`: x")
    sender, client = make_sender(tmp_path, [error, CONFIRMED])
    record = sender.send("transfer", "transfer", {"to": "pfx", "amount": 1})
    assert record.status == "refused" and record.code == "final_rejected_receipt:bad_sequence"
    assert len(client.answers) == 1   # not retried


def test_send_gives_up_at_the_deadline(tmp_path):
    sender, _ = make_sender(tmp_path, [RuntimeError("no")] * 3, deadline=0.0)
    record = sender.send("transfer", "transfer", {"to": "pfx", "amount": 1})
    assert record.status == "failed" and record.confirmed_unix_ms is None
    with pytest.raises(SendError):
        sender.must_send("transfer", "transfer", {"to": "pfx", "amount": 1})


def test_refusal_code_names_the_kind_of_failure():
    assert refusal_code(SendError("local_sign_failed", "x")) == "local_sign_failed"
    assert refusal_code(TimeoutError()) == "client_TimeoutError"
    assert refusal_code(RpcError("m", {"code": "rpc_x", "message": "y"})) == "rpc_x"


class LoopSender:
    def __init__(self):
        self.sent = 0

    def send(self, tx_type, family, payload, step=None):
        self.sent += 1
        return SendRecord(tx_type=tx_type, sender="s", endpoint="e", first_try_unix_ms=1,
                          confirmed_unix_ms=2, status="confirmed", step=step)


class LoopType:
    key, family = "transfer", "transfer"

    def payload(self, index, sender, sequence):
        return {"n": sequence}


def test_closed_loop_sends_exactly_the_transactions_asked_for():
    senders = [LoopSender() for _ in range(4)]
    out = run_closed_loop(LoopType(), senders, step="s", transactions=22)
    assert len(out["records"]) == 22 and sum(s.sent for s in senders) == 22
    assert out["stopped_early"] is False and out["senders"] == 4


def test_closed_loop_stops_on_a_condition():
    senders = [LoopSender()]
    out = run_closed_loop(LoopType(), senders, step="s", stop_when=lambda: senders[0].sent >= 3)
    assert out["stopped_early"] is True and len(out["records"]) >= 3
    with pytest.raises(ValueError):
        run_closed_loop(LoopType(), senders, step="s")


# -- hosts, the inventory and MACHINES mode's commands --------------------------

class Recorder:
    """Stands in for `subprocess.run`: records every command, runs none."""

    def __init__(self, stdout="", returncode=0):
        self.commands = []
        self.stdout = stdout
        self.returncode = returncode

    def __call__(self, argv, *, timeout, input_text=None):
        self.commands.append(list(argv))
        return subprocess.CompletedProcess(argv, self.returncode, self.stdout, "boom")


def inventory(count=3, **top):
    hosts = [{"name": f"m{i}", "address": f"203.0.113.{10 + i}", "provider": "p", "place": "fra",
              "cpu_class": "shared", "vcpus": 2, "memory_gb": 4} for i in range(count)]
    return {"schema": SCHEMA_INVENTORY, "hosts": hosts, **top}


def test_inventory_takes_the_first_n_hosts_in_order():
    parsed = parse_inventory(inventory(5, ssh={"user": "bench", "port": 2222}))
    assert [h["name"] for h in parsed.first(3)] == ["m0", "m1", "m2"]
    assert parsed.remote_dir == "/var/tmp/postfiat-perfsim"
    with pytest.raises(InventoryError, match="5 hosts"):
        parsed.first(6)


def test_inventory_rules():
    bad = [
        {"schema": "x", "hosts": []}, inventory(0), inventory(2, extra=1),
        inventory(2, ssh={"password": "x"}), inventory(2, remote_dir="/"),
        inventory(2, remote_dir="relative"),
        {"schema": SCHEMA_INVENTORY, "hosts": [{"name": "a", "address": "1.1.1.1"}] * 2},
        {"schema": SCHEMA_INVENTORY, "hosts": [{"name": "a; rm -rf /", "address": "1.1.1.1"}]},
        {"schema": SCHEMA_INVENTORY, "hosts": [{"name": "a", "address": "1.1.1.1", "secret": "x"}]},
        {"schema": SCHEMA_INVENTORY, "hosts": [{"name": "a"}]},
    ]
    for item in bad:
        with pytest.raises(InventoryError):
            parse_inventory(item)


def test_the_example_inventory_in_the_repository_is_valid():
    example = ROOT / "benchmarks" / "performance-simulator" / "inventory.example.json"
    parsed = parse_inventory(json.loads(example.read_text()))
    assert len(parsed.hosts) >= 4
    # Documentation addresses only (RFC 5737): no real machine is named.
    assert all(h["address"].startswith(("192.0.2.", "198.51.100.", "203.0.113."))
               for h in parsed.hosts)


def machines_chain(count=3, runner=None):
    parsed = parse_inventory(inventory(count, ssh={"user": "bench", "port": 2222,
                                                    "identity_file": "/keys/bench"}))
    hosts = ssh_hosts(parsed, count, "RUN", runner=runner or Recorder())
    chain = Chain(hosts=hosts, node_bin=Path("/build/postfiat-node"), run_dir=Path("/runs/RUN"),
                  chain_id="postfiat-perfsim-run", settings=NodeSettings(),
                  p2p_base_port=parsed.p2p_base_port, rpc_base_port=parsed.rpc_base_port)
    return chain, hosts


def test_ssh_commands_carry_the_user_port_key_and_quoted_script():
    _, hosts = machines_chain()
    host = hosts[1]
    assert host.name == "validator-1" and host.work_dir == "/var/tmp/postfiat-perfsim/RUN/validator-1"
    argv = host.argv_for("echo 'a b' > x")
    assert argv[0] == "ssh" and "BatchMode=yes" in argv and argv[-2] == "bench@203.0.113.11"
    assert argv[argv.index("-p") + 1] == "2222" and argv[argv.index("-i") + 1] == "/keys/bench"
    assert argv[-1] == "bash -c 'echo '\"'\"'a b'\"'\"' > x'"
    scp = host.scp_argv("local", "bench@203.0.113.11:/remote")
    assert scp[0] == "scp" and scp[scp.index("-P") + 1] == "2222" and scp[-2:] == [
        "local", "bench@203.0.113.11:/remote"]
    tunnel = host.tunnel_argv(20001, 27651)
    assert "-N" in tunnel and tunnel[tunnel.index("-L") + 1] == "127.0.0.1:20001:127.0.0.1:27651"


def test_ssh_host_runs_copies_and_reports_failures_through_the_runner(tmp_path):
    recorder = Recorder(stdout="hello\n")
    _, hosts = machines_chain(runner=recorder)
    assert hosts[0].sh("true") == "hello\n"
    hosts[0].put(Path("/build/postfiat-node"), "/remote/bin")
    assert hosts[0].get("/remote/file", tmp_path / "x") is True
    assert [c[0] for c in recorder.commands] == ["ssh", "scp", "scp"]
    assert recorder.commands[1][-1] == "bench@203.0.113.10:/remote/bin"
    failing = Recorder(returncode=255)
    _, hosts = machines_chain(runner=failing)
    with pytest.raises(HostError, match="validator-0"):
        hosts[0].sh("true")
    assert hosts[0].sh("true", check=False) == ""
    with pytest.raises(HostError):
        hosts[0].put(Path("a"), "b")
    assert hosts[0].get("a", tmp_path / "y", check=False) is False


def test_node_and_rpc_commands_for_a_machine():
    chain, hosts = machines_chain()
    node = chain.node_argv(2)
    work = "/var/tmp/postfiat-perfsim/RUN/validator-2"
    assert node[:2] == [f"{work}/bin/postfiat-node", "transport-validator-node"]
    assert node[node.index("--data-dir") + 1] == f"{work}/data"
    assert node[node.index("--bind-host") + 1] == "0.0.0.0"
    # The node's own defaults for the loop's timers (network-benchmark-v1: `main`'s defaults).
    assert node[node.index("--heartbeat-ms") + 1] == "300000"
    assert node[node.index("--view-timeout-ms") + 1] == "30000"
    assert node[node.index("--max-view-timeout-ms") + 1] == "300000"
    rpc = chain.rpc_argv(2)
    assert rpc[1] == "rpc-serve" and rpc[rpc.index("--port") + 1] == "27652"
    assert rpc[rpc.index("--bind-host") + 1] == "127.0.0.1"   # reached through the SSH forward only
    assert "--allow-mempool-submit-finality" in rpc and "--keep-alive" in rpc
    assert rpc[rpc.index("--max-mempool-submit-per-peer") + 1] == "1000000"
    assert chain.p2p_port(2) == 26604 and chain.rpc_port(2) == 27652
    assert chain.node_env(2)["POSTFIAT_TRANSPORT_VALIDATOR_READY_FILE"] == f"{work}/node.ready.json"
    sampler = chain.sampler_argv(2)
    assert sampler[:2] == ["sh", f"{work}/sampler.sh"] and sampler[3] == "5.0"


def test_prepare_script_checks_the_binary_before_it_imports_the_snapshot():
    chain, _ = machines_chain()
    script = chain.prepare_script(1, "ab" * 32)
    assert script.startswith("set -e; cd /var/tmp/postfiat-perfsim/RUN/validator-1")
    check, unpack, imported = (script.index("sha256sum -c"), script.index("tar -xzf"),
                               script.index("snapshot-import"))
    assert check < unpack < imported
    assert "--node-id validator-1" in script and ("ab" * 32) in script
    assert "install -m 0600 validator_keys.json" in script
    rebuild = chain.rebuild_script(1, "t" * 96, "r" * 96)
    assert "storage-rebuild-transactional --offline-confirmed" in rebuild
    assert f"--expected-tip {'t' * 96}" in rebuild and f"--expected-state-root {'r' * 96}" in rebuild


def test_deploy_sends_binary_snapshot_topology_and_keys_to_every_machine(tmp_path):
    recorder = Recorder(stdout="vcpus=2\nmemory_kb=4000000\ncpu_model=Test CPU\n")
    chain, hosts = machines_chain(runner=recorder)
    chain.run_dir = tmp_path
    chain.deploy("ab" * 32, parallel=1)
    copied = [c[-1] for c in recorder.commands if c[0] == "scp"]
    for index in range(3):
        work = f"bench@203.0.113.{10 + index}:/var/tmp/postfiat-perfsim/RUN/validator-{index}"
        assert {f"{work}/bin/postfiat-node", f"{work}/snapshot.tar.gz", f"{work}/topology.json",
                f"{work}/sampler.sh", f"{work}/validator_keys.json"} <= set(copied)
    assert hosts[0].facts["vcpus"] == 2 and hosts[0].facts["cpu_model"] == "Test CPU"
    assert hosts[0].facts["declared"]["place"] == "fra"
    # No faucet key, seed or wallet file ever goes to a machine.
    assert not any("faucet" in " ".join(c) or ".seed" in " ".join(c) for c in recorder.commands)


def test_spawn_stop_and_remove_are_safe_shell(tmp_path):
    recorder = Recorder(stdout="up\n")
    chain, hosts = machines_chain(runner=recorder)
    hosts[0].spawn("node", ["bin", "--flag", "a b"], env={"K": "v w"})
    script = recorder.commands[-1][-1]
    assert "cd /var/tmp/postfiat-perfsim/RUN/validator-0 || exit 1; K=" in script
    assert "setsid nohup bin --flag" in script and "> node.log 2>&1 < /dev/null &" in script
    assert "echo $! > /var/tmp/postfiat-perfsim/RUN/validator-0/node.pid" in script
    assert hosts[0].alive("node") is True
    hosts[0].stop("node")
    assert "kill -TERM -- -$pid" in recorder.commands[-1][-1]
    chain.remove_remote()
    removed = [c[-1] for c in recorder.commands if "rm -rf" in c[-1]]
    assert len(removed) == 3 and all("/var/tmp/postfiat-perfsim/RUN/validator-" in r for r in removed)


def test_remove_remote_never_touches_this_machine(tmp_path):
    recorder = Recorder()
    local = LocalHost(name="validator-0", address="127.0.0.1", work_dir=str(tmp_path),
                      runner=recorder)
    chain = Chain(hosts=[local], node_bin=Path("n"), run_dir=tmp_path, chain_id="c",
                  settings=NodeSettings(), p2p_base_port=1, rpc_base_port=2)
    chain.remove_remote()
    assert recorder.commands == []
    assert chain.remote_bin(local) == "n"   # LOCAL mode runs the built binary in place


def test_settings_changed_from_defaults_are_listed_with_reasons():
    changed = {item["setting"]: item for item in NodeSettings().changed_from_defaults()}
    assert {"rpc_submit_per_peer", "rpc_submit_total", "signer", "storage activation",
            "rpc max-requests"} == set(changed)
    assert changed["rpc_submit_per_peer"]["default"] == 16 and "R4" in changed["rpc_submit_per_peer"]["reason"]
    assert all(item["reason"] for item in changed.values())
    custom = {i["setting"] for i in NodeSettings.from_template(
        {"view_timeout_ms": 5000, "storage": "json"}).changed_from_defaults()}
    assert {"view_timeout_ms", "storage"} <= custom
    with pytest.raises(ChainError):
        NodeSettings.from_template({"nonsense": 1})
    with pytest.raises(ChainError):
        NodeSettings.from_template({"storage": "other"})


def test_parse_facts_and_sampler_script():
    facts = parse_facts("cpu_model=AMD EPYC\nvcpus=2\nmemory_kb=x\nclock_offset_s=-0.000012\nkernel=6.8\n")
    assert facts == {"cpu_model": "AMD EPYC", "vcpus": 2, "memory_kb": None,
                     "clock_offset_s": -0.000012, "kernel": "6.8"}
    assert SAMPLER_SH.startswith("#!/bin/sh") and '"rss_kb"' in SAMPLER_SH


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
            for _ in range(100):
                if out.exists() and len(out.read_text().splitlines()) >= 2:
                    break
                subprocess.run(["sleep", "0.1"], check=True)
        finally:
            sampler.kill()
            sampler.wait()
    finally:
        sleeper.kill()
        sleeper.wait()
    samples = metrics.read_jsonl(out)
    assert len(samples) >= 2
    assert samples[0]["node"]["up"] is True and samples[0]["node"]["rss_kb"] > 0
    assert samples[0]["node"]["threads"] == 1 and samples[0]["rpc"] == {"up": False}
    assert samples[0]["data_kb"] > 0 and samples[0]["clk_tck"] > 0
