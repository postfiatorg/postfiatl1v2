"""basis_policy counts a Solana stake account once, at its balance.

A stake account's delegated stake is part of its balance, so adding the
delegation to the balance double-counts the staked leg.
"""

import unittest
from decimal import Decimal

from postfiat_rpc.basis_policy import evaluate, policy_descriptor

LAMPORTS_PER_SOL = 1_000_000_000
RENT_EXEMPT_RESERVE = 2_282_880


def _descriptor():
    return policy_descriptor(
        "SOL",
        solana_accounts=["StakeAcc1"],
        hyperliquid_accounts=["0xabc"],
        hedge_band_bp=500,
        min_margin_ratio_bp=20000,
    )


def _hyperliquid(short_sol: str):
    return {
        "perp": {
            "account_value": "5000.0",
            "total_margin_used": "1500.0",
            "positions": [
                {"coin": "SOL", "szi": f"-{short_sol}", "entry_px": "150.0",
                 "position_value": "0", "unrealized_pnl": "0.0",
                 "margin_used": "1500.0"},
            ],
        }
    }


def _stake_account(balance_lamports, delegated_lamports, address="StakeAcc1"):
    return {
        "address": address,
        "balance_lamports": balance_lamports,
        "stake": {
            "delegated_lamports": delegated_lamports,
            "rent_exempt_reserve_lamports": RENT_EXEMPT_RESERVE,
            "voter": "",
        },
    }


class StakeAccountCountedOnceTest(unittest.TestCase):
    def test_mainnet_stake_account(self):
        # 2oZ8LtZeDqRfr4f1L9BTxPP25bEXzZSVnmsZ68szqa51, finalized:
        # getBalance (slot 481646624) = 5893341625 lamports;
        # getAccountInfo jsonParsed (slot 481646629) delegation.stake = 5892461134.
        # Balance plus delegation valued it at 11.785802759 SOL.
        account = _stake_account(
            5_893_341_625, 5_892_461_134, "2oZ8LtZeDqRfr4f1L9BTxPP25bEXzZSVnmsZ68szqa51"
        )
        result = evaluate(_descriptor(), [account], _hyperliquid("5.893341625"), Decimal("150"))
        self.assertEqual(Decimal(result["staked_qty"]), Decimal("5.893341625"))
        self.assertEqual(Decimal(result["hedge_gap_bp"]), 0)
        self.assertTrue(result["strategy_pass"])

    def test_one_to_one_hedge_passes(self):
        account = _stake_account(
            100 * LAMPORTS_PER_SOL, 100 * LAMPORTS_PER_SOL - RENT_EXEMPT_RESERVE
        )
        result = evaluate(_descriptor(), [account], _hyperliquid("100.0"), Decimal("150"))
        self.assertEqual(Decimal(result["staked_qty"]), Decimal(100))
        self.assertEqual(Decimal(result["nav"]), Decimal(100 * 150 + 5000))
        self.assertTrue(result["invariants"]["hedge_within_band"])

    def test_double_size_short_fails_the_band(self):
        account = _stake_account(
            100 * LAMPORTS_PER_SOL, 100 * LAMPORTS_PER_SOL - RENT_EXEMPT_RESERVE
        )
        result = evaluate(_descriptor(), [account], _hyperliquid("200.0"), Decimal("150"))
        self.assertFalse(result["invariants"]["hedge_within_band"])
        self.assertFalse(result["strategy_pass"])

    def test_delegation_above_balance_is_refused(self):
        account = _stake_account(0, 100 * LAMPORTS_PER_SOL)
        with self.assertRaises(ValueError):
            evaluate(_descriptor(), [account], _hyperliquid("100.0"), Decimal("150"))

    def test_delegation_equal_to_balance_is_counted_once(self):
        account = _stake_account(100 * LAMPORTS_PER_SOL, 100 * LAMPORTS_PER_SOL)
        result = evaluate(_descriptor(), [account], _hyperliquid("100.0"), Decimal("150"))
        self.assertEqual(Decimal(result["staked_qty"]), Decimal(100))
        self.assertEqual(Decimal(result["nav"]), Decimal(100 * 150 + 5000))
        self.assertTrue(result["strategy_pass"])

    def test_delegation_one_lamport_above_balance_is_refused(self):
        account = _stake_account(100 * LAMPORTS_PER_SOL, 100 * LAMPORTS_PER_SOL + 1)
        with self.assertRaises(ValueError):
            evaluate(_descriptor(), [account], _hyperliquid("100.0"), Decimal("150"))

    def test_refusal_checks_every_account(self):
        accounts = [
            _stake_account(5 * LAMPORTS_PER_SOL, 0, "StakeAcc1"),
            _stake_account(1 * LAMPORTS_PER_SOL, 2 * LAMPORTS_PER_SOL, "StakeAcc2"),
        ]
        with self.assertRaises(ValueError):
            evaluate(_descriptor(), accounts, _hyperliquid("5.0"), Decimal("150"))

    def test_two_accounts_are_summed(self):
        accounts = [
            _stake_account(
                100 * LAMPORTS_PER_SOL, 100 * LAMPORTS_PER_SOL - RENT_EXEMPT_RESERVE, "StakeAcc1"
            ),
            _stake_account(7 * LAMPORTS_PER_SOL, 0, "StakeAcc2"),
        ]
        result = evaluate(_descriptor(), accounts, _hyperliquid("107.0"), Decimal("150"))
        self.assertEqual(Decimal(result["staked_qty"]), Decimal(107))
        self.assertEqual(Decimal(result["nav"]), Decimal(107 * 150 + 5000))
        self.assertTrue(result["strategy_pass"])

    def test_plain_wallet_is_unchanged(self):
        wallet = {
            "address": "Wallet1",
            "balance_lamports": 7 * LAMPORTS_PER_SOL,
            "stake": {"delegated_lamports": 0, "rent_exempt_reserve_lamports": 0, "voter": ""},
        }
        result = evaluate(_descriptor(), [wallet], _hyperliquid("7.0"), Decimal("150"))
        self.assertEqual(Decimal(result["staked_qty"]), Decimal(7))
        self.assertEqual(Decimal(result["nav"]), Decimal(7 * 150 + 5000))


if __name__ == "__main__":
    unittest.main()
