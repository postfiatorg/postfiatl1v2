#!/usr/bin/env python3
"""Keep the account-tx index schema named in the docs equal to the node's.

The node's current schemas are the four constants in
crates/node/src/account_tx_disk_index.rs. The runbook's verification block
checks two of them with `jq -e` under `set -eu`, so a stale literal stops the
block after a good rebuild (#305). Stdlib only: python3 -m unittest
scripts/test_account_tx_doc_schemas.py
"""

from __future__ import annotations

import re
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]
RUST = REPO / "crates/node/src/account_tx_disk_index.rs"
RUNBOOK = REPO / "docs/runbooks/account-tx-index.md"
RPC_DOC = REPO / "docs/rpc/account-history.md"

# Constant name -> schema name without its "-vN" suffix.
CONSTANTS = {
    "ACCOUNT_TX_INDEX_SCHEMA": "postfiat-account-tx-index",
    "ACCOUNT_TX_DISK_INDEX_SCHEMA": "postfiat-account-tx-disk-index",
    "ACCOUNT_TX_ACCOUNT_HEAD_SCHEMA": "postfiat-account-tx-account-head",
    "ACCOUNT_TX_ACCOUNT_CHUNK_SCHEMA": "postfiat-account-tx-account-chunk",
}


def parse_schema_constants(source: str) -> tuple[dict[str, str], int]:
    """Return {constant: schema} and the version they share, or raise ValueError."""
    schemas: dict[str, str] = {}
    versions: set[int] = set()
    for name, stem in CONSTANTS.items():
        found = re.findall(
            rf'^const {name}: &str = "([^"\n]*)";$', source, flags=re.MULTILINE
        )
        if len(found) != 1:
            raise ValueError(f"{name}: expected one definition, found {len(found)}")
        match = re.fullmatch(rf"{re.escape(stem)}-v([1-9][0-9]*)", found[0])
        if match is None:
            raise ValueError(f"{name}: unparseable schema {found[0]!r}")
        schemas[name] = found[0]
        versions.add(int(match.group(1)))
    if len(versions) != 1:
        raise ValueError(
            f"schema constants disagree on the version: {sorted(versions)}"
        )
    return schemas, versions.pop()


def only(pattern: str, text: str, what: str) -> re.Match[str]:
    found = list(re.finditer(pattern, text, flags=re.MULTILINE))
    if len(found) != 1:
        raise AssertionError(f"{what}: expected one match, found {len(found)}")
    return found[0]


class ParseConstantsTest(unittest.TestCase):
    GOOD = "\n".join(
        f'const {name}: &str = "{stem}-v7";' for name, stem in CONSTANTS.items()
    )

    def test_parses_all_four(self) -> None:
        schemas, version = parse_schema_constants(self.GOOD)
        self.assertEqual(version, 7)
        self.assertEqual(
            schemas["ACCOUNT_TX_DISK_INDEX_SCHEMA"], "postfiat-account-tx-disk-index-v7"
        )

    def test_missing_constant_fails(self) -> None:
        source = self.GOOD.replace("const ACCOUNT_TX_ACCOUNT_CHUNK_SCHEMA", "// gone")
        with self.assertRaisesRegex(
            ValueError, "ACCOUNT_TX_ACCOUNT_CHUNK_SCHEMA: expected one"
        ):
            parse_schema_constants(source)

    def test_unparseable_constant_fails(self) -> None:
        for value in (
            "postfiat-account-tx-index",
            "postfiat-account-tx-index-v",
            "x-v7",
        ):
            source = self.GOOD.replace("postfiat-account-tx-index-v7", value)
            with self.subTest(value=value):
                with self.assertRaisesRegex(
                    ValueError, "ACCOUNT_TX_INDEX_SCHEMA: unparseable"
                ):
                    parse_schema_constants(source)

    def test_mixed_versions_fail(self) -> None:
        source = self.GOOD.replace("account-head-v7", "account-head-v6")
        with self.assertRaisesRegex(ValueError, "disagree"):
            parse_schema_constants(source)


class DocSchemaTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        cls.schemas, cls.version = parse_schema_constants(
            RUST.read_text(encoding="utf-8")
        )
        cls.runbook = RUNBOOK.read_text(encoding="utf-8")
        cls.rpc_doc = RPC_DOC.read_text(encoding="utf-8")

    def test_runbook_verification_block_checks_current_schemas(self) -> None:
        for file_name, name in (
            ("account_tx_index.json", "ACCOUNT_TX_INDEX_SCHEMA"),
            ("account_tx_index_meta.json", "ACCOUNT_TX_DISK_INDEX_SCHEMA"),
        ):
            match = only(
                rf"""^jq -e '\.schema == "([^"]+)"' "\$DATA/{re.escape(file_name)}"$""",
                self.runbook,
                f"runbook jq schema check of {file_name}",
            )
            self.assertEqual(match.group(1), self.schemas[name], file_name)

    def test_runbook_upgrade_backfill_names_all_four(self) -> None:
        match = only(
            r"^Index schema `([^`]+)` \(disk index\s+`([^`]+)`, account files\s+"
            r"`([^`]+)` and `([^`]+)`\)",
            self.runbook,
            "runbook Upgrade Backfill schema sentence",
        )
        self.assertEqual(list(match.groups()), list(self.schemas.values()))

    def test_runbook_rebuild_versions(self) -> None:
        match = only(
            r"^An older index \(v1, (?:v\d+, )*v\d+ or v(\d+)\) is never read",
            self.runbook,
            "runbook older-index sentence",
        )
        self.assertEqual(int(match.group(1)), self.version - 1)
        match = only(r"writes the v(\d+) files", self.runbook, "runbook rebuild output")
        self.assertEqual(int(match.group(1)), self.version)

    def test_rpc_doc_names_current_schema(self) -> None:
        match = only(
            r"^Schema `([^`]+)` adds\b", self.rpc_doc, "account-history schema sentence"
        )
        self.assertEqual(match.group(1), self.schemas["ACCOUNT_TX_INDEX_SCHEMA"])
        match = only(
            r"upgrading from v1–v(\d+),", self.rpc_doc, "account-history upgrade range"
        )
        self.assertEqual(int(match.group(1)), self.version - 1)


if __name__ == "__main__":
    unittest.main()
