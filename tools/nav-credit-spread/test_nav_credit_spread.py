"""Offline tests. The snapshot is real Deribit and Coinbase data of 25 December 2026, saved by the tool."""
import contextlib
import copy
import gzip
import io
import json
import math
from pathlib import Path
import unittest

import nav_credit_spread as tool

HERE = Path(__file__).resolve().parent
METHOD = json.loads((HERE / "methodology.json").read_text(encoding="utf-8"))
SNAPSHOT = json.loads((HERE / "fixtures" / "snapshot-20261225.json").read_text(encoding="utf-8"))


def coin(*holdings):
    return {"coin": "TEST", "as_of": "test", "source": "test",
            "holdings": [dict(zip(("name", "venue", "kind", "value"), h)) for h in holdings]}


def price(*holdings, snapshot=SNAPSHOT):
    return tool.price_coin(coin(*holdings), snapshot, METHOD)


def run(*arguments):
    out = io.StringIO()
    with contextlib.redirect_stdout(out):
        tool.main([str(a) for a in arguments])
    return out.getvalue()


class Arithmetic(unittest.TestCase):
    def test_put_price_against_a_textbook_value(self):
        # Hull, Options, Futures and Other Derivatives: European put on a futures price,
        # F = K = 60, r = 8%, volatility 30%, four months. Put 4.03.
        self.assertAlmostEqual(tool.put_price(60, 60, 4 / 12, 0.30, 0.08), 4.03, places=2)

    def test_implied_vol_undoes_the_price(self):
        for vol in (0.4, 1.0, 3.0):
            p = tool.put_price(100, 50, 0.25, vol, 0.04)
            self.assertAlmostEqual(tool.implied_vol(p, 100, 50, 0.25, 0.04), vol, places=6)

    def test_hazard_is_section_5_2_by_hand(self):
        # $0.40 for a $30 put: 0.40 / 30 is a 1.333% chance over a quarter of a year at a zero rate
        self.assertAlmostEqual(tool.hazard(0.40, 30, 0.25, 0.0), -math.log(1 - 0.4 / 30) / 0.25, places=12)
        self.assertGreater(tool.hazard(0.40, 30, 0.25, 0.10), tool.hazard(0.40, 30, 0.25, 0.0))

    def test_volatility_alone_already_shows_a_charge(self):
        # a charge is not only venue risk: no default risk here, only 100% volatility
        self.assertGreater(tool.model_hazard(1.0, 0.5, 90 / 365.25, 0.04), 0.05)


class Forecasts(unittest.TestCase):
    def closes(self, moves):
        out, p = {0: 100.0}, 100.0
        for i, move in enumerate(moves, 1):
            p *= math.exp(move)
            out[i * 3600] = p
        return out

    def test_rises_do_not_count_and_falls_do(self):
        up = tool.Forecast(self.closes([0.01] * 800), METHOD).at(800 * 3600)
        down = tool.Forecast(self.closes([-0.01] * 800), METHOD).at(800 * 3600)
        self.assertIsNone(up)
        self.assertAlmostEqual(down, math.sqrt(2 * 0.01 ** 2 * 24 * 365.25), places=9)

    def test_an_hour_that_has_not_closed_is_not_used(self):
        calm = [0.001, -0.001] * 400
        t = 760 * 3600
        a = tool.Forecast(self.closes(calm), METHOD).at(t)
        b = tool.Forecast(self.closes(calm[:759] + [-0.9] + calm[760:]), METHOD).at(t)
        c = tool.Forecast(self.closes(calm[:758] + [-0.9] + calm[759:]), METHOD).at(t)
        self.assertAlmostEqual(a, b, places=12)
        self.assertGreater(c, 5 * a)

    def test_missing_hours_give_no_forecast(self):
        closes = self.closes([0.001, -0.001] * 400)
        for hour in range(755, 760):
            del closes[hour * 3600]
        self.assertIsNone(tool.Forecast(closes, METHOD).at(780 * 3600))


class Pricing(unittest.TestCase):
    def test_hyperliquid_comes_from_the_quoted_put(self):
        line = price(("Perps", "hyperliquid", "exchange", 1))["holdings"][0]
        put = next(p for p in SNAPSHOT["puts"] if p["name"] == "HYPE_USDC-26MAR27-30-P")
        years = put["days"] / 365.25
        self.assertEqual(line["method"], "quoted")
        self.assertAlmostEqual(line["low"], -math.log(1 - put["bid"] / (30 * math.exp(-0.04 * years))) / years, places=12)
        self.assertAlmostEqual(line["high"], -math.log(1 - put["ask"] / (30 * math.exp(-0.04 * years))) / years, places=12)
        self.assertIn(put["name"], line["basis"])

    def test_binance_is_a_model_range_with_its_crash_share(self):
        line = price(("Margin", "binance", "exchange", 1))["holdings"][0]
        self.assertEqual(line["method"], "model")
        self.assertLess(line["low"], line["high"])
        self.assertTrue(0 < line["market_share_low"] <= line["market_share_high"] <= 1)
        self.assertAlmostEqual(line["net_high"], max(0, line["high"] - line["market_share_low"] * line["high"]), places=9)

    def test_a_venue_nobody_can_price_is_never_cheaper_than_one_that_is_priced(self):
        packet = price(("A", "hyperliquid", "exchange", 1), ("B", "binance", "exchange", 1), ("C", "unheard-of", "exchange", 2))
        lines = {l["name"]: l for l in packet["holdings"]}
        self.assertEqual(lines["C"]["method"], "penalty")
        self.assertGreaterEqual(lines["C"]["low"], max(lines["A"]["high"], lines["B"]["high"]))
        self.assertAlmostEqual(packet["share_at_penalty"], 0.5)

    def test_the_penalty_counts_a_quoted_venue_that_fell_back_to_the_model(self):
        snapshot = copy.deepcopy(SNAPSHOT)
        for put in snapshot["puts"]:
            if put["coin"] == "HYPE":
                put["open_interest_usd"] = 10
        lines = price(("A", "hyperliquid", "exchange", 1), ("B", "unheard-of", "exchange", 1), snapshot=snapshot)["holdings"]
        self.assertEqual([l["method"] for l in lines], ["model", "penalty"])
        self.assertGreaterEqual(lines[1]["low"], lines[0]["high"])

    def test_a_quote_that_cannot_be_is_never_used(self):
        for change in ({"bid": 0.50, "ask": 0.30}, {"bid": 0.0}, {"ask": float("inf")}, {"bid": float("nan")}, {"strike": -30.0}, {"days": 200.0}):
            snapshot = copy.deepcopy(SNAPSHOT)
            for put in snapshot["puts"]:
                if put["name"] == "HYPE_USDC-26MAR27-30-P":
                    put.update(change)
            line = price(("Perps", "hyperliquid", "exchange", 1), snapshot=snapshot)["holdings"][0]
            self.assertNotIn("HYPE_USDC-26MAR27-30-P", line["basis"], change)
            self.assertLessEqual(line["low"], line["high"])

    def test_a_chance_too_small_to_see_does_not_divide_by_zero(self):
        snapshot = copy.deepcopy(SNAPSHOT)
        snapshot["closes"]["BNB"] = {t: 600.0 * (1.001 if i % 2 else 1.0) for i, t in enumerate(sorted(snapshot["closes"]["BNB"], key=int))}
        line = price(("A", "binance", "exchange", 1), snapshot=snapshot)["holdings"][0]
        self.assertEqual(line["method"], "model")
        self.assertTrue(0 <= line["low"] <= line["high"] < 1e-6)
        self.assertEqual("market_share_low" in line, line["low"] > 0)

    def test_not_covered_gives_no_total_and_never_zero(self):
        packet = price(("Account", "schwab", "exchange", 1), ("On chain", "", "on_chain", 1))
        self.assertIsNone(packet["charge_high"])
        self.assertIsNone(price(("Account", " Schwab", "exchange", 1))["charge_high"])
        self.assertAlmostEqual(packet["share_not_covered"], 0.5)
        out = run("quote", HERE / "examples" / "b24.json", "--snapshot", HERE / "fixtures" / "snapshot-20261225.json")
        self.assertIn("no figure", out)
        self.assertIn("That is not zero risk", out)
        self.assertNotIn("0.0% a year", out)

    def test_the_total_is_the_weighted_sum(self):
        packet = price(("A", "hyperliquid", "exchange", 3), ("B", "", "on_chain", 1))
        self.assertAlmostEqual(packet["charge_high"], 0.75 * packet["holdings"][0]["high"])
        self.assertAlmostEqual(packet["venue_concentration"], 0.75 ** 2)

    def test_bad_weights_are_refused(self):
        for holdings in ([("A", "hyperliquid", "exchange", -1), ("B", "", "on_chain", 5)], [("A", "hyperliquid", "exchange", 0)]):
            with self.assertRaisesRegex(ValueError, "holdings must be"):
                price(*holdings)
        for value in (float("nan"), float("inf"), "45", True):
            with self.assertRaisesRegex(ValueError, "finite number"):
                price(("A", "hyperliquid", "exchange", value))
        with self.assertRaisesRegex(ValueError, "finite number above zero"):  # each value is finite, the sum is not
            price(("A", "binance", "exchange", 1e308), ("B", "binance", "exchange", 1e308))
        for holding in (("A", "hyperliquid", "exchnage", 1), ("A", "hyperliquid")):
            with self.assertRaisesRegex(ValueError, "A: kind must be one of"):
                tool.price_coin({**coin(holding), "holdings": [{"value": 1, **coin(holding)["holdings"][0]}]}, SNAPSHOT, METHOD)

    def test_a_wide_or_empty_book_falls_back_to_the_model(self):
        for change in ({"ask": 5.0}, {"open_interest_usd": 10}, {"bid": 29.8, "ask": 29.9}):  # no $30 put is worth $29.90
            snapshot = copy.deepcopy(SNAPSHOT)
            for put in snapshot["puts"]:
                if put["name"] == "HYPE_USDC-26MAR27-30-P":
                    put.update(change)
            self.assertEqual(price(("Perps", "hyperliquid", "exchange", 1), snapshot=snapshot)["holdings"][0]["method"], "model")

    def test_missing_or_old_data_is_refused(self):
        old_prices, old_index, empty, no_falls = (copy.deepcopy(SNAPSHOT) for _ in range(4))
        cut = max(map(int, old_prices["closes"]["BNB"])) - 48 * 3600
        old_prices["closes"]["BNB"] = {t: p for t, p in old_prices["closes"]["BNB"].items() if int(t) < cut}
        old_index["volatility_index"]["BTC"] = {"2026-12-24T00:00Z": 0.6}
        empty["puts"] = []
        no_falls["closes"]["BNB"] = {t: 600.0 for t in no_falls["closes"]["BNB"]}
        for snapshot, words in ((old_prices, "no volatility forecast.* for BNB"), (no_falls, "no hourly falls, for BNB"), (old_index, "volatility index stops at"),
                                (empty, "no quote passed the gates")):
            with self.assertRaisesRegex(ValueError, words):
                price(("A", "unheard-of", "exchange", 1), snapshot=snapshot)

    def test_the_model_check_reports_puts_it_prices_too_low(self):
        under = price(("A", "binance", "exchange", 1))["model_under_real_ask"]
        self.assertEqual({c: (len(r["under"]), r["quotes"]) for c, r in under.items()},
                         {"BTC": (2, 5), "ETH": (1, 3), "SOL": (2, 3), "HYPE": (1, 2)})

    def test_the_saved_quotes_repeat(self):
        def rounded(text):  # the last digits of a float depend on the machine's math library
            return json.loads(text, parse_float=lambda digits: round(float(digits), 9))
        saved = rounded((HERE / "fixtures" / "quotes-20261225.json").read_text(encoding="utf-8"))
        for name, packet in saved.items():
            command = ("quote", HERE / "examples" / f"{name}.json", "--snapshot", HERE / "fixtures" / "snapshot-20261225.json", "--json")
            self.assertEqual(rounded(run(*command)), packet)

    def test_the_index_does_not_move_a_quote(self):
        lifted = copy.deepcopy(SNAPSHOT)
        for hours in lifted["volatility_index"].values():
            hours.update({t: v * 3 for t, v in hours.items()})
        before, after = (price(("A", "binance", "exchange", 1), snapshot=s) for s in (SNAPSHOT, lifted))
        for side in ("charge_low", "charge_high"):
            self.assertAlmostEqual(before[side], after[side], places=9)

    def test_the_same_snapshot_prints_the_same_bytes(self):
        command = ("quote", HERE / "examples" / "a666-epoch-8.json", "--snapshot", HERE / "fixtures" / "snapshot-20261225.json", "--json")
        self.assertEqual(run(*command), run(*command))


class November2022(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.raw = gzip.decompress((HERE / "replay" / "inputs.csv.gz").read_bytes())
        with contextlib.redirect_stdout(io.StringIO()):
            cls.result = tool.replay(METHOD, cls.raw)

    def test_the_saved_results_repeat(self):
        self.assertEqual(self.result, json.loads((HERE / "replay" / "results.json").read_text(encoding="utf-8")))

    def test_what_the_readme_says_about_ftx(self):
        for premium in ("1.0", "1.44"):
            ftt, bnb = (self.result["runs"][f"{c} premium {premium}"] for c in ("FTT", "BNB"))
            self.assertEqual(ftt["net"]["first_new_high"], "2022-11-06T16:00Z")
            self.assertEqual(ftt["net"]["hours_from_new_high_to_stop"], 43.6)
            self.assertEqual(ftt["gross"]["hours_from_new_high_to_stop"], -3.4)
            self.assertIsNone(bnb["net"]["first_new_high"])
        self.assertEqual(len(self.result["runs"]["FTT premium 1.0"]["gross"]["alarms_before"]), 11)
        self.assertEqual(len(self.result["runs"]["FTT premium 1.0"]["net"]["alarms_before"]), 9)

    def test_all_of_november_is_replayed_and_gaps_are_reported(self):
        binance_down = [["2021-08-13T04:00Z", "2021-08-14T05:00Z", 26], ["2021-09-29T09:00Z", "2021-09-30T08:00Z", 24]]
        for premium in ("1.0", "1.44"):
            ftt, bnb = (self.result["runs"][f"{c} premium {premium}"] for c in ("FTT", "BNB"))
            self.assertEqual(bnb["hours_without_a_figure"], binance_down)  # so all 720 hours of November have one
            self.assertEqual(ftt["hours_without_a_figure"], binance_down + [["2022-11-15T06:00Z", "2022-11-30T23:00Z", 378]])
            self.assertEqual(len(bnb["twelve_hourly"]), 60)
            self.assertEqual(max(bnb["twelve_hourly"]), "2022-11-30T12:00Z")

    def test_nothing_after_an_hour_changes_that_hour(self):
        closes, index = tool.read_inputs(self.raw, METHOD)
        t = tool.seconds("2022-11-06T16:00Z")
        before = tool.replay_series("FTT", closes, index, METHOD, 1.0)[t]
        for table in (closes, index):
            for name in table:
                table[name] = {hour: value * (0.1 if hour >= t else 1) for hour, value in table[name].items()}
        self.assertEqual(tool.replay_series("FTT", closes, index, METHOD, 1.0)[t], before)


if __name__ == "__main__":
    unittest.main()
