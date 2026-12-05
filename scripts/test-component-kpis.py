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
valid = next(k for _, _, k in declarations(c.ROOT) if k["name"] == "FastSwap latency")


class ContractTests(unittest.TestCase):
    def test_declarations(self):
        entries = list(declarations(c.ROOT))
        self.assertEqual(len(entries), 8)
        self.assertIn(("tasknode", "tasks"), [(p, cid) for p, cid, spec in entries])
        for _, _, spec in entries:
            self.assertEqual(validate([spec]), [])

    def test_invalid_entries(self):
        for entries in ({}, [None], [valid, valid], [dict(valid, typo=1)], [dict(valid, unit=" ")],
                        [dict(valid, source="curl https://example.org")], [dict(valid, source=[])],
                        [dict(valid, good=True)], [dict(valid, good=float("inf"))],
                        [dict(valid, bad=valid["good"])], [valid, dict(valid, name=valid["name"]+" ")],
                        [dict(valid, max_age_seconds=2**63)], [dict(valid, informational=True)], [dict(valid, max_age_seconds=0)]):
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

    def test_certificate_pins_header_and_committee_even_if_tip_moves(self):
        header = dict(height=4, validators=["a","b","c"], votes=[
            dict(validator="a", accept=True), dict(validator="b", accept=True)])
        responses = [({"height":4,"network":{"chain_id":c.CHAIN}},4),
                     ({"block":{"height":4,"evidence":"cross-checked","header":header}},5)]
        with patch.object(c, "explorer", side_effect=responses) as read:
            self.assertAlmostEqual(c.signers()[0]["value"], 200/3)
            self.assertEqual([args[0][0] for args in read.call_args_list], ["/summary", "/block/4"])
        header["votes"].append(header["votes"][0])
        with patch.object(c, "explorer", side_effect=responses), self.assertRaises(ValueError):
            c.signers()

    def test_replica_ahead_and_first_missing_block(self):
        state = dict(block_height=11,block_tip_hash="a")
        block = dict(height=12,parent="a",time=1000,time_source="seen by the explorer",evidence="cross-checked")
        with patch.object(c,"replica",return_value=state), patch.object(c,"explorer_tip",return_value=10):
            self.assertEqual(c.replica_delay()[0]["value"],0)
        with patch.object(c,"replica",return_value=state), patch.object(c,"explorer_tip",return_value=15), patch.object(c,"explorer",return_value=({"block":block},16)), patch.object(c.time,"time",return_value=1600):
            self.assertEqual(c.replica_delay()[0]["value"],600)
            block["time_source"]="validator vote record"
            self.assertEqual(c.replica_delay()[0]["status"],"partial")
            block["parent"]="different"
            with self.assertRaises(ValueError):
                c.replica_delay()

    def test_deposit_scope_does_not_claim_an_unreported_height(self):
        d = dict(schema="postfiat-vault-bridge-status-v1", asset_id=c.PFUSDC, bridge_deposit_count=2,
                 bridge_deposits=[dict(deposit_id="a", status="finalized", amount_atoms=1234567),
                                  dict(deposit_id="b", status="pending", amount_atoms=9900000)])
        with patch.object(c,"replica"), patch.object(c,"rpc",return_value=d) as read:
            row = c.deposits()[0]
            self.assertEqual(row["value"],1.234567)
            self.assertNotIn("height",row)
            read.assert_called_once_with("vault_bridge_status",asset_id=c.PFUSDC)

    def test_nav_eligibility_and_live_expectation(self):
        assets = [ch*96 for ch in "abcdef"]
        profiles = [dict(asset_id=a, profile_id="p", halted=False, finalized_epoch=2,
                         finalized_reserve_packet_hash="h", max_snapshot_age_blocks=10) for a in assets]
        profiles[0]["halted"]=True
        profiles[1]["finalized_epoch"]=0
        profiles[2]["max_snapshot_age_blocks"]=0
        state=dict(active_nav_profiles=profiles,block_height=20)
        def proof(method,asset_id,connection):
            return dict(asset_id=asset_id,found=True,chain_id=c.CHAIN,current_height=21,
                        active_profile=dict(profile_id="p",max_snapshot_age_blocks=10),packets=[
                        dict(epoch=2,state="finalized",reserve_packet_hash="h",
                             observation_not_after=10 if asset_id==assets[4] else 11)])
        with patch.object(c,"replica",return_value=state), patch.object(c,"rpc") as read:
            rows=c.nav([])
            self.assertEqual([r["series"] for r in rows],assets[3:])
            self.assertTrue(all(r["value"] is None for r in rows))
            read.assert_not_called()
        with patch.object(c,"replica",side_effect=[state,dict(state,block_height=22)]), patch.object(c,"explorer_tip",return_value=19), patch.object(c,"rpc",side_effect=proof):
            rows=c.nav(assets[4:])
            self.assertEqual([r["value"] for r in rows],[None,0,None])
            self.assertEqual(rows[1]["height"],21)
            self.assertEqual(rows[2]["reason"],"prover availability unknown")
        with patch.object(c,"replica",return_value=state), patch.object(c,"explorer_tip",return_value=21), patch.object(c,"rpc") as read:
            rows = c.nav(assets)
            self.assertEqual(rows[0]["reason"],"replica behind explorer")
            self.assertEqual([r["reason"] for r in rows[-3:]],
                             ["excluded: profile halted","excluded: no finalized epoch",
                              "excluded: proof age check disabled"])
            self.assertTrue(all(r["status"] == "partial" and r["value"] is None for r in rows))
            read.assert_not_called()

    def test_nav_with_changed_finalization_missing_history_and_absent_asset(self):
        asset="a"*96
        profile=dict(asset_id=asset, profile_id="p", halted=False, finalized_epoch=2,
                     finalized_reserve_packet_hash="hash", max_snapshot_age_blocks=8)
        state=dict(active_nav_profiles=[profile],block_height=25)
        report=dict(found=True,chain_id=c.CHAIN,asset_id=asset,current_height=26,
                    active_profile=profile,packets=[])
        for epoch, reason in [(2,"finalized proof missing from bounded history"),
                              (3,"profile changed during observation")]:
            end=dict(block_height=27,active_nav_profiles=[dict(profile,finalized_epoch=epoch)])
            with patch.object(c,"replica",side_effect=[state,end]), patch.object(c,"explorer_tip",return_value=25), patch.object(c,"rpc",return_value=report):
                observed,absent=c.nav([asset,"b"*96])
                self.assertEqual(observed["reason"],reason)
                self.assertEqual(absent["reason"],"expected asset absent from replica")
                self.assertTrue(all(row["value"] is None for row in (observed,absent)))

    def test_failure_timeout_append_and_nonoverlap(self):
        specs = [("demo","c",dict(valid, name=s, source=s)) for s in
                 ("rpc:vault-deposits","rpc:tip-signers","no source yet")]
        with tempfile.TemporaryDirectory() as tmp, patch.object(c, "declarations", return_value=specs), patch.object(c, "deposits", side_effect=OSError), patch.object(c, "signers", side_effect=lambda: time.sleep(9)):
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
