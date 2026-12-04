#!/usr/bin/env python3
import fcntl
from importlib.machinery import SourceFileLoader
from importlib.util import module_from_spec, spec_from_loader
import json
from pathlib import Path
import tempfile
import time
import unittest
from unittest.mock import patch

from component_kpis import declarations, validate

loader = SourceFileLoader("collector", str(Path(__file__).with_name("collect-component-kpis")))
c = module_from_spec(spec_from_loader(loader.name, loader))
loader.exec_module(c)
valid = next(declarations(c.ROOT))[2]


class ContractTests(unittest.TestCase):
    def test_declarations(self):
        entries = list(declarations(c.ROOT))
        self.assertEqual(len(entries), 7)
        self.assertIn(("tasknode", "tasks"), [(p, cid) for p, cid, spec in entries])
        for _, _, spec in entries:
            self.assertEqual(validate([spec]), [])

    def test_invalid_entries(self):
        for entries in ({}, [None], [valid, valid], [dict(valid, typo=1)], [dict(valid, unit=" ")],
                        [dict(valid, source="curl https://example.org")], [dict(valid, source=[])],
                        [dict(valid, good=True)], [dict(valid, good=float("inf"))],
                        [dict(valid, bad=valid["good"])], [dict(valid, max_age_seconds=0)]):
            with self.subTest(entries=entries):
                self.assertTrue(validate(entries))


class SourceTests(unittest.TestCase):
    def test_snapshot_time_and_zero(self):
        with tempfile.TemporaryDirectory() as tmp:
            p = Path(tmp) / "aggregate"
            p.write_text('{"value":0,"as_of_unix":1000}')
            self.assertEqual(c.activity(p), [dict(value=0, observed_at=c.stamp(1000))])
            for bad in ('{}', '{"value":false,"as_of_unix":1000}', '{'):
                p.write_text(bad)
                with self.assertRaises((ValueError, KeyError)):
                    c.activity(p)

    def test_votes_across_pages_and_cutoff(self):
        now = time.time()
        def block(h, seconds, n):
            return dict(height=h, time=now-seconds, votes=n, evidence="cross-checked", time_source="seen by the explorer")
        pages = [({"height": 4, "network": {"chain_id": c.CHAIN}}, 4),
                 ({"blocks": [block(4, 10, 5), block(3, 30, 6)]}, 4),
                 ({"blocks": [block(2, 86400, 5)]}, 4)]
        with patch.object(c, "explorer", side_effect=pages):
            self.assertEqual(c.votes()[0]["value"], 11)
        pages[1][0]["blocks"][0]["height"] = 3
        with patch.object(c, "explorer", side_effect=pages), self.assertRaises(ValueError):
            c.votes()

    def test_deposit_scope_and_unstable_tip(self):
        d = dict(schema="postfiat-vault-bridge-status-v1", asset_id=c.PFUSDC, bridge_deposit_count=2,
                 bridge_deposits=[dict(deposit_id="a", status="finalized", amount_atoms=1234567),
                                  dict(deposit_id="b", status="pending", amount_atoms=9900000)])
        tip = dict(block_tip_hash="one", block_height=2)
        with patch.object(c, "replica", return_value=(tip, 1000)), patch.object(c, "rpc", side_effect=[d, tip]):
            self.assertEqual(c.deposits(), [c.sample(1.234567, 1000, height=2)])
        with patch.object(c, "replica", return_value=(tip, 1000)), patch.object(c, "rpc", side_effect=[d, dict(block_tip_hash="two")]), self.assertRaises(ValueError):
            c.deposits()

    def test_nav_per_asset_and_no_false_healthy(self):
        assets = ["a"*96, "b"*96, "c"*96]
        profiles = [dict(asset_id=a, finalized_epoch=2, finalized_reserve_packet_hash="h", max_snapshot_age_blocks=10) for a in assets]
        def report(method, asset_id):
            submitted = 1 if asset_id == assets[0] else 15
            return dict(asset_id=asset_id, found=True, chain_id=c.CHAIN, current_height=20, packets=[
                dict(epoch=2, state="finalized", reserve_packet_hash="h", submitted_at_height=submitted)])
        with patch.object(c, "replica", return_value=(dict(active_nav_profiles=profiles, block_height=20), 1000)), patch.object(c, "rpc", side_effect=report):
            rows = c.nav()
        self.assertEqual([r["series"] for r in rows], assets)
        self.assertEqual([r["value"] for r in rows], [0, None, None])
        self.assertEqual(rows[1]["status"], "partial")
        self.assertIn("no source yet for prover GPU", rows[1]["reason"])

    def test_failure_timeout_append_and_nonoverlap(self):
        specs = [("demo","c",dict(valid, name=s, source=s)) for s in
                 ("rpc:vault-deposits","rpc:explorer-votes","no source yet")]
        with tempfile.TemporaryDirectory() as tmp, patch.object(c, "declarations", return_value=specs), patch.object(c, "deposits", side_effect=OSError), patch.object(c, "votes", side_effect=lambda: time.sleep(9)):
            root = Path(tmp)
            c.collect(root, None, 1)
            files = list(root.glob("*/*.json"))
            first = files[0].read_bytes()
            rows = json.loads(first)
            self.assertEqual([r["status"] for r in rows], ["failed", "failed", "no source yet"])
            self.assertEqual(rows[1]["reason"], "source deadline exceeded")
            self.assertTrue(all(r["value"] is None and r["timestamp"] for r in rows))
            with (root / ".lock").open("a") as lock:
                fcntl.flock(lock, fcntl.LOCK_EX)
                c.collect(root, None, 1)
            self.assertEqual(len(list(root.glob("*/*.json"))), 1)
            c.collect(root, None, 1)
            self.assertEqual(len(list(root.glob("*/*.json"))), 2)
            self.assertEqual(files[0].read_bytes(), first)


if __name__ == "__main__":
    unittest.main()
