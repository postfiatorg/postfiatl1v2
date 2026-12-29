#!/usr/bin/env python3
"""What could a NAVCoin's venues cost its holder? A yearly charge per venue, with the method behind each figure.

  nav_credit_spread.py quote examples/a666-epoch-8.json     price a coin from live public quotes
  nav_credit_spread.py replay                               FTX's token, May 2021 to November 2022

A reference implementation of Phase A of https://postfiat.org/blog/navcoin-counterparty-risk/, simplified as
README.md says. Read-only, standard library only, no keys. A charge is not a cap on the risk: it includes ordinary
volatility, and the market can still miss a failure.
"""
import argparse
import concurrent.futures
import datetime as dt
import gzip
import hashlib
import io
import json
import math
from pathlib import Path
import sys
import time
import urllib.request
import zipfile

HERE = Path(__file__).resolve().parent
DERIBIT = "https://www.deribit.com/api/v2/public/"
COINBASE = "https://api.exchange.coinbase.com/products/"
ARCHIVE = "https://data.binance.vision/data/spot/monthly/klines/"
HOUR, DAY, YEAR_DAYS = 3600, 86400, 365.25


# --- option arithmetic -------------------------------------------------------------------------------------------

def normal(x):
    return 0.5 * math.erfc(-x / math.sqrt(2))


def put_price(forward, strike, years, vol, rate):
    """Black's price of a European put on a forward."""
    width = vol * math.sqrt(years)
    d1 = math.log(forward / strike) / width + width / 2
    return math.exp(-rate * years) * (strike * normal(width - d1) - forward * normal(-d1))


def implied_vol(price, forward, strike, years, rate):
    low, high = 0.01, 20.0
    for _ in range(80):
        middle = (low + high) / 2
        if put_price(forward, strike, years, middle, rate) < price:
            low = middle
        else:
            high = middle
    return (low + high) / 2


def hazard(price, strike, years, rate):
    """Section 5.2, zero recovery: Q = P(K) / (K DF), then -ln(1 - Q) / T. A yearly rate."""
    chance = price / (strike * math.exp(-rate * years))
    return -math.log1p(-min(chance, 1 - 1e-9)) / years  # log1p keeps a chance too small to show in 1 - chance


def model_hazard(vol, share, years, rate):
    return hazard(put_price(1.0, share, years, vol, rate), share, years, rate)


# --- volatility forecast -----------------------------------------------------------------------------------------

class Forecast:
    """Yearly volatility from hourly closes: the mean of downside variance over a day, a week and a month.

    closes maps the start of an hour to its close. at(t) uses only hours that had ended by t.
    """

    def __init__(self, closes, method):
        self.windows, self.fill = method["forecast_windows_hours"], method["min_share_of_hours_present"]
        self.start = min(closes)
        self.square, self.count = [0.0], [0]
        for t in range(self.start, max(closes) + HOUR, HOUR):
            now, before = closes.get(t), closes.get(t - HOUR)
            move = math.log(now / before) if now and before else None
            self.square.append(self.square[-1] + (2 * move * move if move is not None and move < 0 else 0.0))
            self.count.append(self.count[-1] + (move is not None))

    def at(self, t):
        end, total = (t - self.start) // HOUR, 0.0
        for hours in self.windows:
            if end - hours < 0 or end >= len(self.square):
                return None
            seen = self.count[end] - self.count[end - hours]
            if seen < self.fill * hours:
                return None
            total += (self.square[end] - self.square[end - hours]) / seen * 24 * YEAR_DAYS
        return math.sqrt(total / len(self.windows)) or None


# --- public sources ----------------------------------------------------------------------------------------------

def fetch(url):
    request = urllib.request.Request(url, headers={"User-Agent": "nav-credit-spread"})
    for attempt in range(4):
        try:
            with urllib.request.urlopen(request, timeout=30) as answer:
                return answer.read()
        except OSError:
            if attempt == 3:
                raise
            time.sleep(2 ** attempt)


def deribit(path):
    return json.loads(fetch(DERIBIT + path))["result"]


def stamp(t):
    return dt.datetime.fromtimestamp(t, dt.timezone.utc).strftime("%Y-%m-%dT%H:%MZ")


def seconds(text):
    return int(dt.datetime.strptime(text, "%Y-%m-%dT%H:%MZ").replace(tzinfo=dt.timezone.utc).timestamp())


def volatility_index(coin, start, end):
    """Deribit's hourly index, keyed by the hour in which each value was the last."""
    out = {}
    while start < end:
        stop = min(start + 700 * HOUR, end)
        rows = deribit(f"get_volatility_index_data?currency={coin}&start_timestamp={start}000"
                       f"&end_timestamp={stop}000&resolution=3600")["data"]
        out.update({row[0] // 1000: row[4] / 100 for row in rows})
        start = stop
    return out


def recent_closes(coin, now):
    end, out = now // HOUR * HOUR, {}
    for page in range(3):
        a, b = stamp(end - (page + 1) * 299 * HOUR), stamp(end - page * 299 * HOUR)
        rows = json.loads(fetch(f"{COINBASE}{coin}-USD/candles?granularity=3600&start={a}&end={b}"))
        out.update({str(row[0]): row[4] for row in rows if row[0] < end})
        time.sleep(0.2)
    return out


def take_snapshot(method):
    """Everything a quote needs, so that the same answer can be worked out again offline."""
    now, puts = int(time.time()), []
    for book in ("BTC", "ETH", "USDC"):
        for row in deribit(f"get_book_summary_by_currency?currency={book}&kind=option"):
            name, expiry, strike, side = row["instrument_name"].split("-")
            coin = name.removesuffix("_USDC")
            if side != "P" or coin not in method["quoted_coins"] or not row["bid_price"] or not row["ask_price"]:
                continue
            ends = dt.datetime.strptime(expiry, "%d%b%y").replace(hour=8, tzinfo=dt.timezone.utc).timestamp()
            days, forward = (ends - now) / DAY, row["underlying_price"]
            strike = float(strike.replace("d", "."))
            low, high = method["expiry_window_days"]
            if low <= days <= high and strike <= forward:
                unit = 1.0 if name.endswith("_USDC") else forward  # BTC and ETH puts are quoted in the coin
                puts.append({"coin": coin, "name": row["instrument_name"], "days": round(days, 4), "strike": strike,
                             "forward": forward, "bid": row["bid_price"] * unit, "ask": row["ask_price"] * unit,
                             "open_interest_usd": row["open_interest"] * forward})
    models = [v["claim"] for v in method["venues"].values() if v["method"] == "model"]
    return {"taken_at": stamp(now), "puts": sorted(puts, key=lambda p: p["name"]),
            "closes": {c: recent_closes(c, now) for c in method["quoted_coins"] + models},
            "volatility_index": {c: {stamp(t): v for t, v in volatility_index(c, now - 3 * HOUR, now).items()}
                                 for c in method["market_coins"]}}


# --- pricing -----------------------------------------------------------------------------------------------------

def possible(put, method):
    """The same test for a saved and a live quote: finite positive prices, a bid no higher than the ask, an expiry in the window."""
    first, last = method["expiry_window_days"]
    prices = [put[k] for k in ("strike", "forward", "bid", "ask", "days")]
    return (all(type(v) in (int, float) and math.isfinite(v) and v > 0 for v in prices)
            and put["bid"] <= put["ask"] and first <= put["days"] <= last)


def usable_puts(puts, coin, method):
    """Puts of the expiry nearest the tenor that pass the gates, lowest strike first."""
    gates, mine = method["gates"], [p for p in puts if p["coin"] == coin and possible(p, method)]
    if not mine:
        return []
    days = min((p["days"] for p in mine), key=lambda d: abs(d - method["tenor_days"]))
    kept = {}
    for p in sorted(mine, key=lambda p: (p["open_interest_usd"], p["name"])):
        if (p["days"] == days
                and gates["min_strike_share_of_price"] <= p["strike"] / p["forward"] <= gates["max_strike_share_of_price"]
                and p["open_interest_usd"] >= gates["min_open_interest_usd"]
                and p["ask"] <= gates["max_ask_over_bid"] * p["bid"]
                and p["ask"] < p["strike"] * math.exp(-method["discount_rate"] * p["days"] / YEAR_DAYS)):  # no put is worth more
            kept[p["strike"]] = p  # BTC and ETH list the same put in two settlement currencies: keep the busier one
    return [kept[strike] for strike in sorted(kept)]


def vol_at(puts, share, price_of, rate):
    """Implied volatility at a strike given as a share of the price, straight-line between the two nearest quotes."""
    points = [(p["strike"] / p["forward"], implied_vol(price_of(p), p["forward"], p["strike"], p["days"] / YEAR_DAYS, rate))
              for p in puts]
    if not points or not points[0][0] <= share <= points[-1][0]:
        return None
    for (a, va), (b, vb) in zip(points, points[1:]):
        if a <= share <= b:
            return va + (vb - va) * (share - a) / (b - a)
    return points[0][1]


def ask(put):
    return put["ask"]


def middle(put):
    return (put["bid"] + put["ask"]) / 2


class Market:
    """The reference numbers one snapshot gives: forecasts, the premium deep puts carry, and crash risk."""

    def __init__(self, snapshot, method):
        self.method, self.rate, self.barrier = method, method["discount_rate"], method["barrier_share_of_price"]
        self.years = method["tenor_days"] / YEAR_DAYS
        self.puts = {c: usable_puts(snapshot["puts"], c, method) for c in method["quoted_coins"]}
        now = seconds(snapshot["taken_at"]) // HOUR * HOUR
        self.forecast = {c: f.at(now) or f.at(now - HOUR)  # the last hour's price can arrive late
                         for c, closes in snapshot["closes"].items() for f in [Forecast({int(t): p for t, p in closes.items()}, method)]}
        missing = [c for c, v in self.forecast.items() if v is None]
        if missing:
            raise ValueError(f"no volatility forecast, too few hourly prices or no hourly falls, for {', '.join(missing)}")
        self.multiplier = 1.0
        for coin in method["market_coins"]:
            last = max(snapshot["volatility_index"][coin])
            if seconds(snapshot["taken_at"]) - seconds(last) > 2 * HOUR:
                raise ValueError(f"the {coin} volatility index stops at {last}, more than two hours before the quotes")
            self.multiplier = max(self.multiplier, snapshot["volatility_index"][coin][last] / self.forecast[coin])
        self.premium = {}
        for coin, puts in self.puts.items():
            vol = vol_at(puts, self.barrier, ask, self.rate)
            if vol:
                self.premium[coin] = vol / (self.forecast[coin] * self.multiplier)

    def crash(self, share, years):
        """The larger of BTC's and ETH's hazard at the same share of price, so like is netted from like."""
        vols = [vol_at(self.puts[c], share, middle, self.rate) for c in self.method["market_coins"]]
        vols = [v for v in vols if v]
        return max(model_hazard(v, share, years, self.rate) for v in vols) if vols else None

    def quoted(self, claim):
        """The deepest usable put at or under the barrier with the highest strike. None when no quote passes."""
        puts = [p for p in self.puts.get(claim, []) if p["strike"] <= self.barrier * p["forward"]]
        if not puts:
            return None
        put = puts[-1]
        years = put["days"] / YEAR_DAYS
        low, high = (hazard(put[side], put["strike"], years, self.rate) for side in ("bid", "ask"))
        return {"low": low, "high": high, "market": self.crash(put["strike"] / put["forward"], years),
                "basis": f"{put['name']} bid {put['bid']:.4g}, ask {put['ask']:.4g}"}

    def model(self, claim):
        if not self.premium:
            return None
        vol = self.forecast[claim] * self.multiplier
        low, high = (model_hazard(vol * p, self.barrier, self.years, self.rate)
                     for p in (min(self.premium.values()), max(self.premium.values())))
        return {"low": low, "high": high, "market": self.crash(self.barrier, self.years),
                "basis": f"{claim} volatility {vol:.0%} times a premium of {min(self.premium.values()):.2f} to {max(self.premium.values()):.2f}"}

    def underpriced(self):
        """The post's own test: how often the model, with the other coins' premium, is under a real ask."""
        out = {}
        for coin, puts in self.puts.items():
            others = [p for c, p in self.premium.items() if c != coin]
            if puts and others:
                vol = self.forecast[coin] * self.multiplier * max(others)
                under = [p["name"] for p in puts
                         if put_price(p["forward"], p["strike"], p["days"] / YEAR_DAYS, vol, self.rate) < p["ask"]]
                out[coin] = {"quotes": len(puts), "under": under}
        return out

    def priced(self, venue):
        """A venue's range and how it was found: its own quote, else the model. A holding and the penalty both ask here."""
        found = self.quoted(venue["claim"]) if venue["method"] == "quoted" else None
        if found:
            return found, "quoted"
        return (self.model(venue["claim"]) if venue["claim"] in self.forecast else None), "model"

    def penalty(self):
        """Never better than the worst figure this snapshot can price (section 5.4)."""
        seen = [r["high"] for c in self.puts for r in [self.quoted(c)] if r]
        seen += [r["high"] for v in self.method["venues"].values() if v["method"] != "not_covered" for r in [self.priced(v)[0]] if r]
        if not seen:
            raise ValueError("no quote passed the gates, so there is nothing to set a penalty from")
        return max(seen)


def price_coin(coin, snapshot, method):
    if not all(type(h["value"]) in (int, float) and math.isfinite(h["value"]) for h in coin["holdings"]):
        raise ValueError("every holding needs a plain, finite number as its value")
    coin = {**coin, "holdings": [{**h, "venue": str(h.get("venue") or "").strip().lower().replace(" ", "_")} for h in coin["holdings"]]}
    total = sum(h["value"] for h in coin["holdings"])
    if not 0 < total < math.inf or any(h["value"] < 0 for h in coin["holdings"]):
        raise ValueError("holdings must be zero or more and add up to a finite number above zero")
    market, lines = Market(snapshot, method), []
    for h in coin["holdings"]:
        if h.get("kind") not in method["loss_if_venue_fails"]:
            raise ValueError(f"{h['name']}: kind must be one of {', '.join(method['loss_if_venue_fails'])}")
        loss, weight = method["loss_if_venue_fails"][h["kind"]], h["value"] / total
        venue = method["venues"].get(h.get("venue") or "")
        line = {"name": h["name"], "venue": h.get("venue") or "", "weight": weight}
        if loss == 0:
            line.update(method="none", low=0.0, high=0.0, basis="held on chain, no venue to fail; protocol risk is not counted")
        elif venue and venue["method"] == "not_covered":
            line.update(method="not covered", basis=venue["why"])
        else:
            found, how = market.priced(venue) if venue else (None, "")
            if found:
                line.update(method=how, low=found["low"] * loss, high=found["high"] * loss, basis=found["basis"])
                if found["market"] is not None and found["low"] > 0:  # a share of a zero charge means nothing
                    line.update(market_share_low=min(1.0, found["market"] / found["high"]),
                                market_share_high=min(1.0, found["market"] / found["low"]),
                                net_low=max(0.0, found["low"] - found["market"]) * loss,
                                net_high=max(0.0, found["high"] - found["market"]) * loss)
            else:
                rate = market.penalty() * loss
                line.update(method="penalty", low=rate, high=rate, basis="nothing to price this venue with, so it gets the worst figure in these quotes")
        lines.append(line)
    priced = [l for l in lines if l["method"] != "not covered"]
    venues = {}
    for l in lines:
        if l["method"] != "none":
            venues[l["venue"] or l["name"]] = venues.get(l["venue"] or l["name"], 0.0) + l["weight"]
    return {"schema": "postfiat.nav_credit_packet.v0", "coin": coin["coin"], "holdings_as_of": coin["as_of"],
            "holdings_source": coin["source"], "quotes_taken_at": snapshot["taken_at"],
            "methodology_sha256": digest(method), "snapshot_sha256": digest(snapshot),
            "charge_low": sum(l["weight"] * l["low"] for l in priced) if len(priced) == len(lines) else None,
            "charge_high": sum(l["weight"] * l["high"] for l in priced) if len(priced) == len(lines) else None,
            "share_not_covered": sum(l["weight"] for l in lines if l["method"] == "not covered"),
            "share_at_penalty": sum(l["weight"] for l in lines if l["method"] == "penalty"),
            "venue_concentration": sum(w * w for w in venues.values()), "holdings": lines, "model_under_real_ask": market.underpriced()}


def digest(value):
    return hashlib.sha256(json.dumps(value, sort_keys=True, separators=(",", ":")).encode()).hexdigest()


def span(low, high, places=1):
    a, b = f"{low:.{places}%}", f"{high:.{places}%}"
    return a if a == b else f"{a} to {b}"


def show(packet):
    print(f"{packet['coin']}: holdings of {packet['holdings_as_of']}, quotes of {packet['quotes_taken_at']}\n")
    print(f"{'holding':<21}{'weight':>7}  {'yearly charge':<16}{'crash risk in it':<18}method")
    for l in packet["holdings"]:
        charge = "not covered" if l["method"] == "not covered" else span(l["low"], l["high"])
        share = "-" if "market_share_low" not in l else span(l["market_share_low"], l["market_share_high"], 0)
        print(f"{l['name']:<21}{l['weight']:>7.1%}  {charge:<16}{share:<18}{l['method']}: {l['basis']}")
    if packet["charge_low"] is None:
        print(f"\nWhole coin: no figure. {packet['share_not_covered']:.1%} of it sits where this tool cannot price the risk. That is not zero risk.")
    else:
        print(f"\nWhole coin: {span(packet['charge_low'], packet['charge_high'])} a year, from quotes of {packet['quotes_taken_at']}.")
        print("It is what a deep put on the venue's own token costs. Ordinary price moves are in it too, and the real risk can be higher.")
    print(f"Venue concentration {packet['venue_concentration']:.2f} (1.00 is a single venue).")
    under = packet["model_under_real_ask"]
    print("Model check, puts it prices under the real ask: "
          + ", ".join(f"{c} {len(r['under'])} of {r['quotes']}" for c, r in under.items()) + ". The post asks for this to be rare.")
    print(f"Methodology {packet['methodology_sha256'][:16]}, snapshot {packet['snapshot_sha256'][:16]}")


# --- November 2022 -----------------------------------------------------------------------------------------------

def months(first, last):
    a, b = dt.datetime.fromtimestamp(first, dt.timezone.utc), dt.datetime.fromtimestamp(last, dt.timezone.utc)
    y, m = a.year, a.month
    while (y, m) <= (b.year, b.month):
        yield f"{y}-{m:02}"
        y, m = (y, m + 1) if m < 12 else (y + 1, 1)


def archived_month(job):
    coin, month, cache = job
    name = f"{coin}USDT-1h-{month}.zip"
    url, saved = f"{ARCHIVE}{coin}USDT/1h/{name}", cache / name
    want = fetch(url + ".CHECKSUM").decode().split()[0]
    raw = saved.read_bytes() if saved.exists() else fetch(url)
    if hashlib.sha256(raw).hexdigest() != want:
        raise ValueError(f"{name} does not match its published SHA-256")
    saved.write_bytes(raw)
    with zipfile.ZipFile(io.BytesIO(raw)) as z:
        rows = [line.split(",") for line in z.read(z.namelist()[0]).decode().split()]
    return coin, {int(r[0]) // 1000: float(r[4]) for r in rows if r[0].isdigit()}


INPUTS = HERE / "replay" / "inputs.csv.gz"


def fetch_inputs(method, cache):
    """Rebuild replay/inputs.csv.gz from the public archives: hourly closes, then the hourly volatility index."""
    r = method["replay"]
    first, last = seconds(r["from"]) - 31 * DAY, seconds(r["to"])
    cache.mkdir(parents=True, exist_ok=True)
    coins = r["claims"] + method["market_coins"]
    closes, jobs = {c: {} for c in coins}, [(c, m, cache) for c in coins for m in months(first, last - 1)]  # `to` itself is not replayed
    with concurrent.futures.ThreadPoolExecutor(6) as pool:
        for coin, rows in pool.map(archived_month, jobs):
            closes[coin].update(rows)
    index = {c: volatility_index(c, seconds(r["from"]) - 2 * HOUR, last) for c in method["market_coins"]}
    lines = [",".join(["hour_utc"] + [f"{c}_usdt" for c in coins] + [f"{c}_volatility_index" for c in method["market_coins"]])]
    for t in range(first, last, HOUR):
        cells = [closes[c].get(t) for c in coins] + [index[c].get(t) for c in method["market_coins"]]
        lines.append(",".join([stamp(t)] + ["" if v is None else repr(round(v, 8)) for v in cells]))
    print(f"{len(jobs)} monthly price files match their published SHA-256")
    return ("\n".join(lines) + "\n").encode()


def read_inputs(raw, method):
    head, *lines = raw.decode().splitlines()
    names, closes, index = head.split(","), {}, {}
    for line in lines:
        hour, *cells = line.split(",")
        for name, cell in zip(names[1:], cells):
            coin, kind = name.split("_", 1)
            if cell:
                (closes if kind == "usdt" else index).setdefault(coin, {})[seconds(hour)] = float(cell)
    return closes, index


def replay_series(claim, closes, index, method, premium):
    """hour -> (gross, net). The hour's own price and index are not used, only what had already closed."""
    r, rate, share = method["replay"], method["discount_rate"], method["barrier_share_of_price"]
    years, coins = method["tenor_days"] / YEAR_DAYS, method["market_coins"]
    forecasts, out = {c: Forecast(closes[c], method) for c in [claim] + coins}, {}
    for t in range(seconds(r["from"]), seconds(r["to"]), HOUR):
        vol, base = forecasts[claim].at(t), {c: forecasts[c].at(t) for c in coins}
        if not vol or not all(base.values()) or any(t - HOUR not in index[c] for c in coins):
            continue
        lift = max(1.0, *(index[c][t - HOUR] / base[c] for c in coins)) * premium
        gross = model_hazard(vol * lift, share, years, rate)
        crash = max(model_hazard(base[c] * lift, share, years, rate) for c in coins)
        out[t] = (gross, max(0.0, gross - crash))
    return out


def episodes(series, column, level, gap):
    out = []
    for t in sorted(series):
        value = series[t][column]
        if value > level:
            if out and t - out[-1]["last"] <= gap * HOUR:
                out[-1]["last"], out[-1]["peak"] = t, max(out[-1]["peak"], value)
            else:
                out.append({"first": t, "last": t, "peak": value})
    return out


def summarise(series, method):
    r = method["replay"]
    event, answer = seconds(r["event_window_starts"]), {}
    for column, name in enumerate(("gross", "net")):
        before = [v[column] for t, v in series.items() if t < event]
        high = max(before)
        record = next((t for t in sorted(series) if t >= event and series[t][column] > high), None)
        runs = episodes(series, column, r["alarm_level"], r["episode_gap_hours"])
        answer[name] = {
            "hours_before": len(before), "highest_before": round(high, 4),
            "share_of_hours_over_alarm_before": round(sum(v > r["alarm_level"] for v in before) / len(before), 4),
            "alarms_before": [{"first": stamp(e["first"]), "last": stamp(e["last"]), "peak": round(e["peak"], 4)}
                              for e in runs if e["last"] < event],
            "alarms_running_into_event": [{"first": stamp(e["first"]), "peak": round(e["peak"], 4)} for e in runs if e["first"] < event <= e["last"]],
            "alarms_from_event": [{"first": stamp(e["first"]), "peak": round(e["peak"], 4)} for e in runs if e["first"] >= event],
            "first_new_high": stamp(record) if record else None,
            "hours_from_new_high_to_stop": round((seconds(r["withdrawals_stopped"]) - record) / HOUR, 1) if record else None}
    return answer


def without_figure(series, method):
    """Every run of hours the replay could not price, as [first hour, last hour, hours]."""
    r, runs = method["replay"], []
    for t in range(seconds(r["from"]), seconds(r["to"]), HOUR):
        if t in series:
            continue
        if runs and t - runs[-1][1] == HOUR:
            runs[-1][1] = t
        else:
            runs.append([t, t])
    return [[stamp(a), stamp(b), (b - a) // HOUR + 1] for a, b in runs]


def replay(method, raw):
    closes, index = read_inputs(raw, method)
    r = method["replay"]
    result = {"methodology_sha256": digest(method), "inputs_sha256": hashlib.sha256(raw).hexdigest(), "runs": {}}
    print(f"{r['from'][:10]} to {r['to'][:10]}, hourly. Inputs {result['inputs_sha256'][:16]}, methodology {result['methodology_sha256'][:16]}.")
    print(f"FTX stopped paying withdrawals at about {r['withdrawals_stopped']} ({r['withdrawals_source']}).")
    print("gross: what the put costs. net: gross less the larger of BTC's and ETH's on the same rule.")
    for premium in (1.0, r["assumed_premium"]):
        for claim in r["claims"]:
            series = replay_series(claim, closes, index, method, premium)
            s = result["runs"][f"{claim} premium {premium}"] = summarise(series, method)
            print(f"\n{claim}, premium {premium}{' (assumed)' if premium != 1 else ''}")
            for name in ("gross", "net"):
                x = s[name]
                print(f"  {name}: over {r['alarm_level']:.0%} a year for {x['share_of_hours_over_alarm_before']:.1%} of {x['hours_before']} hours "
                      f"before {r['event_window_starts'][:10]}, highest {x['highest_before']:.0%}")
                for e in x["alarms_before"]:
                    print(f"      false alarm {e['first']} to {e['last']}, peak {e['peak']:.0%}")
                for e in x["alarms_running_into_event"]:
                    print(f"      alarm from {e['first']}, still on when the event began")
                gap = x["hours_from_new_high_to_stop"]
                print("      first reading above everything before: " + ("none" if gap is None else
                      f"{x['first_new_high']}, {abs(gap)} hours {'before' if gap >= 0 else 'AFTER'} withdrawals stopped"))
            s["hours_without_a_figure"] = without_figure(series, method)
            for a, b, hours in s["hours_without_a_figure"]:
                print(f"  no figure for {hours} hours, {a} to {b}")
            s["twelve_hourly"] = {stamp(t): [round(v, 4) for v in series[t]] if t in series else None
                                  for t in range(seconds("2022-11-01T00:00Z"), seconds(r["to"]), 12 * HOUR)}
            cells = [f"{t[5:13]}h {v[0]:.0%}/{v[1]:.0%}" for t, v in s["twelve_hourly"].items() if v]
            print("  gross / net, every 12 hours of November 2022 with a figure:")
            for i in range(0, len(cells), 10):
                print("    " + "  ".join(cells[i:i + 10]))
    return result


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--methodology", type=Path, default=HERE / "methodology.json")
    commands = parser.add_subparsers(dest="command", required=True)
    q = commands.add_parser("quote", help="price a coin's venues")
    q.add_argument("holdings", type=Path)
    q.add_argument("--snapshot", type=Path, help="use saved quotes, not live ones")
    q.add_argument("--save-snapshot", type=Path)
    q.add_argument("--json", action="store_true")
    p = commands.add_parser("replay", help="run November 2022 on archived prices")
    p.add_argument("--refetch", type=Path, metavar="CACHE", help="rebuild the inputs from the public archives and require the same bytes")
    p.add_argument("--out", type=Path, help="write the results as JSON")
    args = parser.parse_args(argv)
    method = json.loads(args.methodology.read_text(encoding="utf-8"))
    if args.command == "replay":
        raw = gzip.decompress(INPUTS.read_bytes()) if INPUTS.exists() else None
        if args.refetch:
            fresh = fetch_inputs(method, args.refetch)
            if raw is None:
                INPUTS.parent.mkdir(exist_ok=True)
                INPUTS.write_bytes(gzip.compress(fresh, 9, mtime=0))
            elif fresh != raw:
                raise ValueError("the public archives no longer give the inputs saved in the repository")
            print("Rebuilt inputs are identical to the saved ones" if raw else f"Saved {INPUTS.name}")
            raw = fresh
        result = replay(method, raw)
        if args.out:
            args.out.write_text(json.dumps(result, indent=1) + "\n", encoding="utf-8", newline="\n")
        return 0
    coin = json.loads(args.holdings.read_text(encoding="utf-8"))
    snapshot = json.loads(args.snapshot.read_text(encoding="utf-8")) if args.snapshot else take_snapshot(method)
    if args.save_snapshot:
        args.save_snapshot.write_text(json.dumps(snapshot, separators=(",", ":")) + "\n", encoding="utf-8", newline="\n")
    packet = price_coin(coin, snapshot, method)
    print(json.dumps(packet, indent=1)) if args.json else show(packet)
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (ValueError, KeyError, OSError) as error:
        sys.exit(f"nav_credit_spread: {type(error).__name__}: {error}")
