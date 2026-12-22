import shutil
import tempfile
import unittest
from pathlib import Path

from chain_governance import POLICY, ROOT, SPEC, discover, render, update


class Inventory(unittest.TestCase):
    def test_checked_in_rows(self):
        actual = SPEC.read_text()
        table = render(discover(), POLICY.read_text())
        self.assertEqual(actual, update(actual, table))
        missing = actual.replace(table.splitlines()[2], "", 1)
        self.assertNotEqual(missing, update(missing, table))

    def test_new_actions_need_review(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            for directory in ("crates/types/src", "crates/consensus_cobalt/src"):
                shutil.copytree(ROOT / directory, root / directory)
            types = root / "crates/types/src"
            cobalt = root / "crates/consensus_cobalt/src"
            for file, anchor, extra, key in [
                (types / "core_chain.rs", "", 'pub const GOVERNANCE_KIND_NEW: &str = "new";', "new"),
                (types / "fastswap_types.rs", "pub enum FastLaneControlActionV1 {",
                 "    NewPolicy,", "fastlane.new_policy"),
                (types / "shielded_bridge_governance.rs", "pub enum BridgeAction {",
                 "    Freeze,", "freeze"),
                (types / "core_chain.rs", "", 'pub const NEW_PAUSE_TRANSACTION_KIND: &str = "pause";', "tx.pause"),
                (cobalt / "internal_validation.rs", "fn validate_amendment_kind(kind: &str) -> Result<(), String> {",
                 '    if kind.starts_with("added:") { return Ok(()); }', "added:"),
                (cobalt / "core_types.rs", "", 'pub const VALIDATOR_REGISTRY_OP_NEW: &str = "new";', "registry.new"),
                (types / "validator_profile/changes.rs", "pub enum Change {", "    Replace,", "profile.replace"),
                (types / "shielded_bridge_governance.rs", "pub struct GovernanceActionBatch {",
                 "    pub new_bootstraps: Vec<New>,", "batch.new_bootstraps"),
                (types / "root_accounts/governance.rs", "pub struct GovernanceApproval {",
                 "    pub extra: u64,", "root.extra"),
                (types / "transactions_mempool_receipts.rs", "pub enum AssetTransactionOperation {",
                 "    NewRoute(NewRoute),", "tx.new_route"),
            ]:
                with self.subTest(action=key):
                    source = file.read_text()
                    file.write_text(source.replace(anchor, anchor + "\n" + extra + "\n", 1))
                    with self.assertRaisesRegex(ValueError, "unclassified governed actions") as error:
                        render(discover(root), POLICY.read_text())
                    self.assertIn(key, str(error.exception))
                    file.write_text(source)

    def test_duplicate_or_stale_policy(self):
        policy = POLICY.read_text()
        with self.assertRaisesRegex(ValueError, "stale or duplicate"):
            render(discover(), policy + policy)


if __name__ == "__main__":
    unittest.main()
