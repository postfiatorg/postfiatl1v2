"""Component manifest KPI contract shared by the checker and collector."""
import math
import re
from pathlib import Path

try:
    import tomllib
except ImportError:
    import tomli as tomllib

SOURCES = {"rpc:live-nav-proof", "rpc:vault-deposits", "rpc:tip-signers", "rpc:replica-delay",
           "command:activity-count", "no source yet"}
FIELDS = {"name", "unit", "measurement", "source", "max_age_seconds"}


def finite_number(value):
    # TOML integers have a signed 64-bit representation.
    if type(value) is int:
        return -(2**63) <= value < 2**63
    return type(value) is float and math.isfinite(value)


def validate(entries):
    errors = []
    if not isinstance(entries, list):
        return ["kpi must be an array of tables"]
    names = set()
    for index, k in enumerate(entries, 1):
        problem = []
        if not isinstance(k, dict):
            errors.append(f"kpi #{index}: expected a table")
            continue
        info = k.get("informational") is True
        expected = FIELDS | ({"informational"} if info else {"good", "bad"})
        if k.get("source") == "rpc:live-nav-proof":
            expected.add("expected_assets")
        if set(k) != expected:
            errors.append(f"kpi #{index}: expected fields {sorted(expected)}")
            continue
        for field in ("name", "unit", "measurement", "source"):
            if not isinstance(k[field], str) or not k[field].strip():
                problem.append(f"invalid {field}")
        name = k["name"]
        if isinstance(name, str):
            name = name.strip()
            if name in names:
                problem.append("duplicate name")
            names.add(name)
        if not isinstance(k["source"], str) or k["source"] not in SOURCES:
            problem.append("unknown source")
        if "expected_assets" in expected:
            assets = k["expected_assets"]
            if (not isinstance(assets, list) or
                    not all(isinstance(a, str) and re.fullmatch(r"[a-f0-9]{96}", a) for a in assets) or
                    len(set(assets)) != len(assets)):
                problem.append("expected_assets must contain distinct 96-hex asset IDs")
        if not info and (not all(finite_number(k[f]) for f in ("good", "bad")) or k["good"] == k["bad"]):
            problem.append("good and bad must be distinct finite numbers")
        if type(k["max_age_seconds"]) is not int or not 0 < k["max_age_seconds"] < 2**63:
            problem.append("max_age_seconds must be a positive integer")
        errors.extend(f"kpi #{index}: {reason}" for reason in problem)
    return errors


def integration_manifests(root):
    return sorted(Path(root).glob("integrations/*/superstructure/*/component.toml"))


def declarations(root):
    manifests = [("postfiatl1v2", p) for p in sorted((Path(root) / "superstructure").glob("*/component.toml"))]
    manifests.extend((p.parents[2].name, p) for p in integration_manifests(root))
    for product, path in manifests:
        with path.open("rb") as f:
            entries = tomllib.load(f).get("kpi", [])
        errors = validate(entries)
        if errors:
            raise ValueError(f"{path}: {errors}")
        for entry in entries:
            yield product, path.parent.name, entry
