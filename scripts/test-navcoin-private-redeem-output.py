#!/usr/bin/env python3
"""Tests for scripts/navcoin-private-redeem-output."""

import importlib.machinery
import importlib.util
import json
import tempfile
import unittest
from pathlib import Path

PATH = Path(__file__).with_name("navcoin-private-redeem-output")
LOADER = importlib.machinery.SourceFileLoader("navcoin_private_redeem_output", str(PATH))
SPEC = importlib.util.spec_from_loader(LOADER.name, LOADER)
tool = importlib.util.module_from_spec(SPEC)
LOADER.exec_module(tool)


class PrivateRedeemOutputTests(unittest.TestCase):
    def test_height_430_values(self) -> None:
        # 1,000,000 atoms at NAV 0.90103113 are worth 901,031.13 settlement atoms.
        ceil = tool.redeem_output(1_000_000, 90_103_113, 9_995, "ceil")
        floor = tool.redeem_output(1_000_000, 90_103_113, 9_995, "floor")
        self.assertEqual((ceil["base_value_atoms"], ceil["settlement_output_atoms"]), (901_032, 900_581))
        self.assertEqual((floor["base_value_atoms"], floor["settlement_output_atoms"]), (901_031, 900_580))

    def test_window_side_of_activation(self) -> None:
        self.assertEqual(tool.rounding_for_window(None, 10, 20), "ceil")
        self.assertEqual(tool.rounding_for_window(21, 10, 20), "ceil")
        self.assertEqual(tool.rounding_for_window(10, 10, 20), "floor")
        with self.assertRaisesRegex(ValueError, "crosses"):
            tool.rounding_for_window(15, 10, 20)

    def test_cli(self) -> None:
        with tempfile.TemporaryDirectory() as root:
            status = Path(root) / "status.json"
            status.write_text(json.dumps({"redeem_multiplier_bps": 9995,
                                          tool.FIELD: 500}))
            common = ["--route-status", str(status), "--nav-per-unit-usd-1e8", "90103113",
                      "--nav-amount-atoms", "1000000"]
            self.assertEqual(tool.main(common + ["--first-height", "500", "--last-height", "600"]), 0)
            self.assertEqual(tool.main(common + ["--first-height", "450", "--last-height", "550"]), 1)


if __name__ == "__main__":
    unittest.main()
