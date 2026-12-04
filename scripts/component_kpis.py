"""Component manifest KPI contract shared by the checker and collector."""
import math
from pathlib import Path

try:
    import tomllib
except ImportError:
    import tomli as tomllib

SOURCES = {"rpc:nav-proof", "rpc:vault-deposits", "rpc:explorer-votes",
           "command:activity-count", "no source yet"}
FIELDS = {"name", "unit", "measurement", "source", "good", "bad", "max_age_seconds"}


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
        if not isinstance(k, dict) or set(k) != FIELDS:
            errors.append(f"kpi #{index}: expected fields {sorted(FIELDS)}")
            continue
        for field in ("name", "unit", "measurement", "source"):
            if not isinstance(k[field], str) or not k[field].strip():
                problem.append(f"invalid {field}")
        name = k["name"]
        if isinstance(name, str):
            if name in names:
                problem.append("duplicate name")
            names.add(name)
        if not isinstance(k["source"], str) or k["source"] not in SOURCES:
            problem.append("unknown source")
        if not all(finite_number(k[f]) for f in ("good", "bad")) or k["good"] == k["bad"]:
            problem.append("good and bad must be distinct finite numbers")
        if type(k["max_age_seconds"]) is not int or k["max_age_seconds"] <= 0:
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
