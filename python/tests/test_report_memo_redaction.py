"""Public payment memos do not fail the sensitive-material check of RPC reports."""

from __future__ import annotations

import runpy
import unittest
from pathlib import Path

from postfiat_rpc import __main__ as cli


ACCOUNT_TX_SCRIPT = Path(__file__).resolve().parents[2] / "scripts" / "postfiat-rpc-account-tx"


def _row(memo_text: str) -> dict[str, object]:
    return {
        "tx_id": "ab" * 24,
        "block_height": 7,
        "transaction_kind": "payment_v2",
        "from": "pf" + "1" * 40,
        "to": "pf" + "2" * 40,
        "amount": 1,
        "fee": 10,
        "memo_count": 1,
        "memos": [
            {
                "memo_type": "",
                "memo_format": "",
                "memo_data": memo_text.encode("utf-8").hex(),
                "memo_data_text": memo_text,
            }
        ],
    }


def _account_tx_report(memo_text: str, *, error: str | None = None) -> dict[str, object]:
    return {
        "schema": "postfiat-rpc-account-tx-v1",
        "endpoints": [
            {
                "label": "validator-0",
                "ok": error is None,
                "error": error,
                "rows": [_row(memo_text)],
            }
        ],
    }


def _query_report(memo_text: str, *, error: str | None = None) -> dict[str, object]:
    return {
        "schema": "postfiat-rpc-query-v1",
        "method": "account_tx",
        "ok": error is None,
        "error": error,
        "result": {"address": "pf" + "2" * 40, "rows": [_row(memo_text)]},
    }


class AccountTxReportMemoTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        module = runpy.run_path(str(ACCOUNT_TX_SCRIPT))
        cls.scan = staticmethod(module["report_has_sensitive_text"])

    def test_ipv4_like_memo_is_not_sensitive(self) -> None:
        for memo in ("srv 10.0.0.1", "order v1.4.2.0", "invoice 42"):
            with self.subTest(memo=memo):
                self.assertFalse(self.scan(_account_tx_report(memo)))

    def test_ipv4_outside_memos_is_still_sensitive(self) -> None:
        report = _account_tx_report("invoice 42", error="connect to 10.0.0.1:5005 refused")
        self.assertTrue(self.scan(report))

    def test_sensitive_key_name_is_still_sensitive(self) -> None:
        report = _account_tx_report("invoice 42")
        report["endpoints"][0]["private_key"] = "redacted"
        self.assertTrue(self.scan(report))

    def test_memos_field_that_is_not_a_memo_list_is_still_scanned(self) -> None:
        report = _account_tx_report("invoice 42")
        report["endpoints"][0]["memos"] = "fetched from 10.0.0.6"
        self.assertTrue(self.scan(report))

    def test_memo_object_key_names_are_skipped_like_the_cli(self) -> None:
        report = _account_tx_report("invoice 42")
        report["endpoints"][0]["rows"][0]["memos"][0]["private_key_text"] = "x"
        self.assertFalse(self.scan(report))
        self.assertFalse(cli.report_has_sensitive_text(report))


class RpcQueryReportMemoTests(unittest.TestCase):
    def test_memo_text_is_not_sensitive(self) -> None:
        for memo in ("srv 10.0.0.1", "secret santa gift", "new password reset fee"):
            with self.subTest(memo=memo):
                self.assertFalse(cli.report_has_sensitive_text(_query_report(memo)))

    def test_sensitive_text_outside_memos_is_still_sensitive(self) -> None:
        for error in ("10.0.0.1 timed out", "secret file missing"):
            with self.subTest(error=error):
                report = _query_report("invoice 42", error=error)
                self.assertTrue(cli.report_has_sensitive_text(report))

    def test_memos_field_that_is_not_a_memo_list_is_still_scanned(self) -> None:
        for where in ("top", "endpoint"):
            with self.subTest(where=where):
                report = _query_report("invoice 42")
                if where == "top":
                    report["memos"] = "fetched from 10.0.0.6"
                else:
                    report["endpoints"] = [{"memos": "fetched from 10.0.0.6"}]
                self.assertTrue(cli.report_has_sensitive_text(report))


if __name__ == "__main__":
    unittest.main()
