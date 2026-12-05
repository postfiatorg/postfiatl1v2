#!/usr/bin/env python3
"""Unit tests for scripts/check-superstructure assurance and audit validation."""
import importlib.machinery
import importlib.util
import io
import json
import os
import shutil
import subprocess
import tempfile
import unittest
from contextlib import redirect_stdout

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
CHECKER_PATH = os.path.join(ROOT, "scripts", "check-superstructure")


def load_checker():
    loader = importlib.machinery.SourceFileLoader("check_superstructure", CHECKER_PATH)
    spec = importlib.util.spec_from_loader(loader.name, loader)
    mod = importlib.util.module_from_spec(spec)
    loader.exec_module(mod)
    return mod


CS = load_checker()


def git(cwd, *args):
    subprocess.run(["git", *args], cwd=cwd, check=True, capture_output=True, text=True)


def init_repo(tmp, *, core=True, required_method="spec-fact-check"):
    git(tmp, "init", "-q")
    git(tmp, "config", "user.email", "test@example.com")
    git(tmp, "config", "user.name", "Test")
    os.makedirs(os.path.join(tmp, "docs", "specs"), exist_ok=True)
    os.makedirs(os.path.join(tmp, "crates", "demo"), exist_ok=True)
    os.makedirs(os.path.join(tmp, "superstructure", "demo", "audits"), exist_ok=True)
    with open(os.path.join(tmp, "docs", "specs", "demo.md"), "w") as fh:
        fh.write("# Demo\n")
    with open(os.path.join(tmp, "crates", "demo", "lib.rs"), "w") as fh:
        fh.write("pub fn f() {}\n")
    with open(os.path.join(tmp, "superstructure", "product.toml"), "w") as fh:
        fh.write(
            'id = "demo"\ntitle = "Demo"\nvertical = "Test"\n'
            'visibility = "community"\nsource_roots = ["crates"]\n'
        )
    with open(os.path.join(tmp, "superstructure", "demo", "component.toml"), "w") as fh:
        fh.write(
            'id = "demo"\ntitle = "Demo"\nkind = "feature"\n'
            f'core = {str(core).lower()}\n'
            'visibility = "community"\nproof_not_applicable = "Test fixture."\n\n'
            '[spec]\npath = "docs/specs/demo.md"\n\n'
            f'[assurance]\nrequired = ["{required_method}"]\n\n'
            '[code]\npaths = ["crates/demo"]\n'
        )
    git(tmp, "add", ".")
    git(tmp, "commit", "-q", "-m", "initial")
    commit = subprocess.run(
        ["git", "rev-parse", "--short=9", "HEAD"], cwd=tmp, check=True, capture_output=True, text=True
    ).stdout.strip()
    return commit


def run_checker(tmp, *extra_args):
    buf = io.StringIO()
    with redirect_stdout(buf):
        rc = CS.main(root=tmp, argv=["check-superstructure", "--json", *extra_args])
    return rc, json.loads(buf.getvalue())


def write_audit(tmp, name, content, comp="demo"):
    audits_dir = os.path.join(tmp, "superstructure", comp, "audits")
    os.makedirs(audits_dir, exist_ok=True)
    p = os.path.join(audits_dir, name)
    with open(p, "w") as fh:
        fh.write(content)
    return p


class CheckSuperstructureAssuranceTests(unittest.TestCase):
    def review_record(self, date, method, commit, slug, finished="not recorded"):
        return {
            "_file": f"{date}-{method}-{slug}.toml", "date": date, "method": method,
            "reviewed_commit": commit, "finished": finished, "result": "open",
            "findings": {"open": {"blocker": 0, "should-fix": 0, "nit": 1}, "closed": {}},
        }

    def assert_latest_review(self, records, date, commit, method):
        card = CS.evaluate_component_assurance("demo", {}, [], True, records, [], [])
        self.assertEqual(card["latest_review_date"], date)
        self.assertEqual(card["latest_review_commit"], commit)
        self.assertEqual(card["latest_review_method"], method)
        latest = f"{date}@{commit} method={method}" if date else "none"
        self.assertTrue(card["summary_line"].endswith(f" latest={latest}"), card["summary_line"])

    def test_latest_review_by_record_date_across_methods(self):
        newest = self.review_record("2026-12-02", "code-review", "abc0002", "new")
        later_finish = self.review_record(
            "2026-12-01", "spec-fact-check", "abc0001", "old", "2026-12-03T00:00:00Z"
        )
        oldest = self.review_record("2026-11-30", "performance-audit", "abc0000", "first")
        self.assert_latest_review([later_finish, newest, oldest], "2026-12-02", "abc0002", "code-review")

    def test_latest_review_tie_uses_greatest_filename(self):
        a = self.review_record("2026-12-02", "code-review", "abc0002", "alpha")
        z = self.review_record("2026-12-02", "code-review", "abc0001", "zeta")
        for records in ([a, z], [z, a]):
            self.assert_latest_review(records, "2026-12-02", "abc0001", "code-review")

    def test_latest_review_undated_record(self):
        dated = self.review_record("2026-12-01", "code-review", "abc0001", "dated")
        undated = self.review_record("not recorded", "replay", "abc0002", "undated")
        self.assert_latest_review([dated, undated], "2026-12-01", "abc0001", "code-review")
        self.assert_latest_review([undated], "not recorded", "abc0002", "replay")

    def test_latest_review_no_records(self):
        self.assert_latest_review([], None, None, None)

    def test_invalid_kpi_is_a_plain_checker_error(self):
        with tempfile.TemporaryDirectory() as tmp:
            init_repo(tmp)
            with open(os.path.join(tmp, "superstructure/demo/component.toml"), "a") as f:
                f.write('\n[[kpi]]\nname = "Votes"\nsource = "sh -c anything"\n')
            rc, report = run_checker(tmp)
            self.assertNotEqual(rc, 0)
            self.assertTrue(any("kpi #1" in err for err in report["errors"]))

    def test_invalid_integration_kpi_is_a_checker_error(self):
        with tempfile.TemporaryDirectory() as tmp:
            init_repo(tmp)
            folder = os.path.join(tmp, "integrations", "external", "superstructure", "tasks")
            os.makedirs(folder)
            with open(os.path.join(folder, "component.toml"), "w") as f:
                f.write('id = "tasks"\n[kpi]\nname = "tasks"\n')
            rc, report = run_checker(tmp)
            self.assertNotEqual(rc, 0)
            self.assertTrue(any("integrations/external" in err and "kpi" in err for err in report["errors"]))
            self.assertTrue(any("title is required" in err for err in report["errors"]))

    def test_integration_without_kpis_is_valid(self):
        with tempfile.TemporaryDirectory() as tmp:
            init_repo(tmp)
            folder = os.path.join(tmp, "integrations", "example", "superstructure", "demo")
            os.makedirs(folder)
            with open(os.path.join(folder, "component.toml"), "w") as f:
                f.write('id = "demo"\ntitle = "Demo"\n')
            rc, report = run_checker(tmp)
            self.assertEqual(rc, 0, report["errors"])

    def test_valid_passed_record_marks_component_assured(self):
        with tempfile.TemporaryDirectory() as tmp:
            c1 = init_repo(tmp)
            write_audit(
                tmp,
                "2026-12-02-spec-fact-check-initial.toml",
                f'''component = "demo"
method = "spec-fact-check"
date = "2026-12-02"
title = "Fact-check demo spec"
reviewed_commit = "{c1}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "2026-12-02T10:00:00Z"
finished = "2026-12-02T10:30:00Z"
result = "passed"
closed_by = []

[scope]
paths = ["docs/specs/demo.md"]

[findings.open]
blocker = 0
should-fix = 0
nit = 1

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            rc, rep = run_checker(tmp, "--strict")
            self.assertEqual(rc, 0, rep)
            self.assertEqual(rep["errors"], [])
            self.assertEqual(rep["gaps"], [])
            self.assertEqual(rep["assured"], 1)
            self.assertTrue(rep["assurance"]["demo"]["assured"])

    def test_stale_record_detected_after_scope_file_changes(self):
        with tempfile.TemporaryDirectory() as tmp:
            c1 = init_repo(tmp)
            write_audit(
                tmp,
                "2026-12-02-spec-fact-check-initial.toml",
                f'''component = "demo"
method = "spec-fact-check"
date = "2026-12-02"
title = "Fact-check demo spec"
reviewed_commit = "{c1}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []

[scope]
paths = ["docs/specs/demo.md"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            with open(os.path.join(tmp, "docs", "specs", "demo.md"), "a") as fh:
                fh.write("Edited after review.\n")
            git(tmp, "add", "docs/specs/demo.md")
            git(tmp, "commit", "-q", "-m", "edit spec")
            rc_plain, rep = run_checker(tmp)
            self.assertEqual(rc_plain, 0)
            self.assertEqual(rep["errors"], [])
            self.assertFalse(rep["assurance"]["demo"]["assured"])
            self.assertEqual(rep["assurance"]["demo"]["methods"]["spec-fact-check"]["state"], "stale")
            rc_strict, _ = run_checker(tmp, "--strict")
            self.assertEqual(rc_strict, 1)

    def test_rejects_bad_filename_bad_commit_bad_counts_and_inconsistent_result(self):
        with tempfile.TemporaryDirectory() as tmp:
            init_repo(tmp)
            write_audit(
                tmp,
                "2026-12-02-code-review-wrong.toml",
                '''component = "demo"
method = "spec-fact-check"
date = "2026-12-01"
title = "Bad record"
reviewed_commit = "NOTHEX!"
reviewer = "alice"
reviewer_kind = "robot"
independent = true
brief_sha256 = "short"
started = "2026-12-02T12:00:00Z"
finished = "2026-12-02T11:00:00Z"
result = "passed"
closed_by = []

[scope]
paths = ["docs/specs/demo.md"]

[findings.open]
blocker = 1
should-fix = -1
nit = 0

[findings.closed]
blocker = 2
should-fix = 0
nit = 0
''',
            )
            rc, rep = run_checker(tmp)
            self.assertEqual(rc, 1)
            joined = "\n".join(rep["errors"])
            self.assertIn("does not match filename method", joined)
            self.assertIn("does not match filename date", joined)
            self.assertIn("reviewed_commit", joined)
            self.assertIn("reviewer_kind", joined)
            self.assertIn("brief_sha256", joined)
            self.assertIn("precedes started", joined)
            self.assertIn("non-negative integers", joined)
            self.assertIn("closed_by must name at least one closing commit", joined)

    def test_withheld_record_forbids_report_and_notes(self):
        with tempfile.TemporaryDirectory() as tmp:
            c1 = init_repo(tmp)
            write_audit(
                tmp,
                "2026-12-02-spec-fact-check-withheld.toml",
                f'''component = "demo"
method = "spec-fact-check"
date = "2026-12-02"
title = "Withheld"
reviewed_commit = "{c1}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "open"
closed_by = []
detail = "withheld"
report = "https://example.com/leak"
notes = "should not be allowed"

[scope]
paths = ["docs/specs/demo.md"]

[findings.open]
blocker = 1
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            rc, rep = run_checker(tmp)
            self.assertEqual(rc, 1)
            joined = "\n".join(rep["errors"])
            self.assertIn("omit report", joined)
            self.assertIn("omit notes", joined)

            # Empty-string report/notes on a withheld record must also be refused.
            write_audit(
                tmp,
                "2026-12-02-spec-fact-check-withheld-empty.toml",
                f'''component = "demo"
method = "spec-fact-check"
date = "2026-12-02"
title = "Withheld empty strings"
reviewed_commit = "{c1}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "open"
closed_by = []
detail = "withheld"
report = ""
notes = ""

[scope]
paths = ["docs/specs/demo.md"]

[findings.open]
blocker = 1
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            rc2, rep2 = run_checker(tmp)
            self.assertEqual(rc2, 1)
            empty_errs = [e for e in rep2["errors"] if "withheld-empty.toml" in e]
            self.assertTrue(any("omit report" in e for e in empty_errs), empty_errs)
            self.assertTrue(any("omit notes" in e for e in empty_errs), empty_errs)

    def test_constraint_soundness_and_model_proof_extra_fields(self):
        with tempfile.TemporaryDirectory() as tmp:
            c1 = init_repo(tmp)
            write_audit(
                tmp,
                "2026-12-02-constraint-soundness-missing.toml",
                f'''component = "demo"
method = "constraint-soundness"
date = "2026-12-02"
title = "Missing gate fields"
reviewed_commit = "{c1}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []

[scope]
paths = ["crates/demo"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            write_audit(
                tmp,
                "2026-12-02-model-proof-missing.toml",
                f'''component = "demo"
method = "model-proof"
date = "2026-12-02"
title = "Missing boundary fields"
reviewed_commit = "{c1}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []

[scope]
paths = ["crates/demo"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            rc, rep = run_checker(tmp)
            self.assertEqual(rc, 1)
            joined = "\n".join(rep["errors"])
            self.assertIn("[scope].gates", joined)
            self.assertIn("evidence_kind", joined)
            self.assertIn("pointing to the per-gate cell account", joined)
            self.assertIn("[scope].functions", joined)
            self.assertIn("model_boundary", joined)
            self.assertIn("lean_package", joined)

    def test_missing_assurance_table_uses_default_rule_and_warns(self):
        with tempfile.TemporaryDirectory() as tmp:
            init_repo(tmp)
            with open(os.path.join(tmp, "superstructure", "demo", "component.toml"), "w") as fh:
                fh.write(
                    'id = "demo"\ntitle = "Demo"\nkind = "feature"\ncore = true\n'
                    'visibility = "community"\nproof_not_applicable = "Test fixture."\n\n'
                    '[spec]\npath = "docs/specs/demo.md"\n\n'
                    '[code]\npaths = ["crates/demo"]\n'
                )
            rc_plain, rep = run_checker(tmp)
            self.assertEqual(rc_plain, 0)
            self.assertEqual(rep["errors"], [])
            self.assertEqual(rep["assurance"]["demo"]["required"], ["spec-fact-check"])
            self.assertFalse(rep["assurance"]["demo"]["declared"])
            self.assertTrue(any("no [assurance] table" in w for w in rep["warnings"]))
            self.assertTrue(any("spec-fact-check" in g and "never reviewed" in g for g in rep["gaps"]))
            rc_strict, _ = run_checker(tmp, "--strict")
            self.assertEqual(rc_strict, 1)

    def test_unknown_method_in_assurance_required_is_error(self):
        with tempfile.TemporaryDirectory() as tmp:
            init_repo(tmp)
            with open(os.path.join(tmp, "superstructure", "demo", "component.toml"), "w") as fh:
                fh.write(
                    'id = "demo"\ntitle = "Demo"\nkind = "feature"\ncore = true\n'
                    'visibility = "community"\nproof_not_applicable = "Test fixture."\n\n'
                    '[spec]\npath = "docs/specs/demo.md"\n\n'
                    '[assurance]\nrequired = ["vibes-check"]\n\n'
                    '[code]\npaths = ["crates/demo"]\n'
                )
            rc, rep = run_checker(tmp)
            self.assertEqual(rc, 1)
            self.assertTrue(any("unknown method" in e for e in rep["errors"]))

    def test_result_count_consistency_rules(self):
        with tempfile.TemporaryDirectory() as tmp:
            c1 = init_repo(tmp)
            write_audit(
                tmp,
                "2026-12-02-spec-fact-check-bad-pass.toml",
                f'''component = "demo"
method = "spec-fact-check"
date = "2026-12-02"
title = "Pass with open should-fix"
reviewed_commit = "{c1}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []

[scope]
paths = ["docs/specs/demo.md"]

[findings.open]
blocker = 0
should-fix = 1
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            write_audit(
                tmp,
                "2026-12-02-code-review-empty-open.toml",
                f'''component = "demo"
method = "code-review"
date = "2026-12-02"
title = "Open with zero findings"
reviewed_commit = "{c1}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "open"
closed_by = []

[scope]
paths = ["crates/demo"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            rc, rep = run_checker(tmp)
            self.assertEqual(rc, 1)
            joined = "\n".join(rep["errors"])
            self.assertIn("result 'passed' requires zero open blocker and zero open should-fix", joined)
            self.assertIn("result 'open' requires at least one open finding", joined)

    def test_closed_record_passes_fresh_when_reviewed_commit_matches_closing_commit(self):
        with tempfile.TemporaryDirectory() as tmp:
            _c1 = init_repo(tmp)
            with open(os.path.join(tmp, "docs", "specs", "demo.md"), "a") as fh:
                fh.write("Fix finding.\n")
            git(tmp, "add", "docs/specs/demo.md")
            git(tmp, "commit", "-q", "-m", "close finding")
            c2 = subprocess.run(
                ["git", "rev-parse", "--short=9", "HEAD"], cwd=tmp, check=True, capture_output=True, text=True
            ).stdout.strip()
            write_audit(
                tmp,
                "2026-12-02-spec-fact-check-closed.toml",
                f'''component = "demo"
method = "spec-fact-check"
date = "2026-12-02"
title = "Fact-check closed and re-read at c2"
reviewed_commit = "{c2}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = ["{c2}"]

[scope]
paths = ["docs/specs/demo.md"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 1
should-fix = 0
nit = 0
''',
            )
            rc, rep = run_checker(tmp, "--strict")
            self.assertEqual(rc, 0, rep)
            self.assertTrue(rep["assurance"]["demo"]["assured"])
            self.assertEqual(rep["assurance"]["demo"]["methods"]["spec-fact-check"]["state"], "passed")
            self.assertFalse(any("not in closed_by" in w for w in rep["warnings"]))

    def test_model_proof_does_not_satisfy_constraint_soundness(self):
        with tempfile.TemporaryDirectory() as tmp:
            c1 = init_repo(tmp)
            with open(os.path.join(tmp, "superstructure", "demo", "component.toml"), "w") as fh:
                fh.write(
                    'id = "demo"\ntitle = "Demo"\nkind = "feature"\ncore = false\n'
                    'visibility = "community"\n\n'
                    '[spec]\npath = "docs/specs/demo.md"\n\n'
                    '[assurance]\nrequired = ["constraint-soundness"]\n\n'
                    '[code]\npaths = ["crates/demo"]\n'
                )
            os.makedirs(os.path.join(tmp, "formal", "lean", "demo-model"), exist_ok=True)
            with open(os.path.join(tmp, "formal", "lean", "demo-model", "lean-check.toml"), "w") as fh:
                fh.write("[theorems]\n")
            write_audit(
                tmp,
                "2026-12-02-model-proof-lean.toml",
                f'''component = "demo"
method = "model-proof"
date = "2026-12-02"
title = "Lean model proof"
reviewed_commit = "{c1}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []
model_boundary = "Covers hand-written model only; Rust code and proof circuits are outside this proof."
lean_package = "formal/lean/demo-model"

[scope]
paths = ["crates/demo/lib.rs"]
functions = ["f"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            rc_plain, rep = run_checker(tmp)
            self.assertEqual(rc_plain, 0)
            self.assertEqual(rep["errors"], [])
            self.assertFalse(rep["assurance"]["demo"]["assured"])
            self.assertEqual(
                rep["assurance"]["demo"]["methods"]["constraint-soundness"]["state"],
                "never reviewed",
            )
            rc_strict, _ = run_checker(tmp, "--strict")
            self.assertEqual(rc_strict, 1)

    def test_unrecorded_reviewer_cannot_be_independent(self):
        with tempfile.TemporaryDirectory() as tmp:
            c1 = init_repo(tmp)
            write_audit(
                tmp,
                "2026-12-02-replay-unrecorded.toml",
                f'''component = "demo"
method = "replay"
date = "2026-12-02"
title = "Replay with bogus independence"
reviewed_commit = "{c1}"
reviewer = "not recorded"
reviewer_kind = "not recorded"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []

[replay]
chain = "postfiat-wan-devnet-2"
from_height = 1
blocks = 100
snapshot_exported = "2026-12-02T20:20:33Z"
tool = "scripts/release-replay-check"

[scope]
paths = ["crates/demo"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            rc, rep = run_checker(tmp)
            self.assertEqual(rc, 1)
            self.assertTrue(any("independent cannot be true" in e for e in rep["errors"]))

    def test_withheld_record_cannot_pass(self):
        with tempfile.TemporaryDirectory() as tmp:
            c1 = init_repo(tmp)
            write_audit(
                tmp,
                "2026-12-02-constraint-soundness-withheld-pass.toml",
                f'''component = "demo"
method = "constraint-soundness"
date = "2026-12-02"
title = "Withheld pass attempt"
reviewed_commit = "{c1}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []
detail = "withheld"
evidence_kind = ["dishonest-witness-test"]

[scope]
paths = ["crates/demo/lib.rs"]
gates = ["gate-1"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            rc, rep = run_checker(tmp)
            self.assertEqual(rc, 1)
            self.assertTrue(any("detail = 'withheld' cannot have result 'passed'" in e for e in rep["errors"]))

    def test_non_independent_pass_does_not_satisfy_required_method(self):
        with tempfile.TemporaryDirectory() as tmp:
            c1 = init_repo(tmp)
            write_audit(
                tmp,
                "2026-12-02-spec-fact-check-self.toml",
                f'''component = "demo"
method = "spec-fact-check"
date = "2026-12-02"
title = "Self-reviewed spec"
reviewed_commit = "{c1}"
reviewer = "alice"
reviewer_kind = "person"
independent = false
independence_note = "Author read own draft."
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []

[scope]
paths = ["docs/specs/demo.md"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            rc_plain, rep = run_checker(tmp)
            self.assertEqual(rc_plain, 0)
            self.assertEqual(rep["errors"], [])
            self.assertFalse(rep["assurance"]["demo"]["assured"])
            self.assertEqual(rep["assurance"]["demo"]["methods"]["spec-fact-check"]["state"], "not independent")
            rc_strict, _ = run_checker(tmp, "--strict")
            self.assertEqual(rc_strict, 1)

    def test_newer_pass_cannot_mask_older_open_record(self):
        with tempfile.TemporaryDirectory() as tmp:
            c1 = init_repo(tmp)
            write_audit(
                tmp,
                "2026-12-01-spec-fact-check-open.toml",
                f'''component = "demo"
method = "spec-fact-check"
date = "2026-12-01"
title = "Open review"
reviewed_commit = "{c1}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "open"
closed_by = []

[scope]
paths = ["docs/specs/demo.md"]

[findings.open]
blocker = 2
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            write_audit(
                tmp,
                "2026-12-02-spec-fact-check-newer-pass.toml",
                f'''component = "demo"
method = "spec-fact-check"
date = "2026-12-02"
title = "Newer pass"
reviewed_commit = "{c1}"
reviewer = "bob"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []

[scope]
paths = ["docs/specs/demo.md"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            rc_plain, rep = run_checker(tmp)
            self.assertEqual(rc_plain, 0)
            self.assertFalse(rep["assurance"]["demo"]["assured"])
            self.assertEqual(rep["assurance"]["demo"]["methods"]["spec-fact-check"]["state"], "open")
            self.assertIn("2 findings", rep["assurance"]["demo"]["methods"]["spec-fact-check"]["detail"])

    def test_code_change_makes_spec_fact_check_and_code_review_stale(self):
        with tempfile.TemporaryDirectory() as tmp:
            c1 = init_repo(tmp)
            with open(os.path.join(tmp, "superstructure", "demo", "component.toml"), "w") as fh:
                fh.write(
                    'id = "demo"\ntitle = "Demo"\nkind = "feature"\ncore = true\n'
                    'visibility = "community"\nproof_not_applicable = "Test fixture."\n\n'
                    '[spec]\npath = "docs/specs/demo.md"\n\n'
                    '[assurance]\nrequired = ["spec-fact-check", "code-review"]\n\n'
                    '[code]\npaths = ["crates/demo"]\n'
                )
            write_audit(
                tmp,
                "2026-12-02-spec-fact-check-ok.toml",
                f'''component = "demo"
method = "spec-fact-check"
date = "2026-12-02"
title = "Spec checked"
reviewed_commit = "{c1}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []

[scope]
paths = ["docs/specs/demo.md"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            write_audit(
                tmp,
                "2026-12-02-code-review-pr.toml",
                f'''component = "demo"
method = "code-review"
date = "2026-12-02"
title = "Reviewed lib.rs"
reviewed_commit = "{c1}"
reviewer = "bob"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []

[scope]
paths = ["crates/demo"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            with open(os.path.join(tmp, "crates", "demo", "other.rs"), "w") as fh:
                fh.write("pub fn g() {}\n")
            git(tmp, "add", "crates/demo/other.rs")
            git(tmp, "commit", "-q", "-m", "unreviewed file in component code path")
            rc_plain, rep = run_checker(tmp)
            self.assertEqual(rc_plain, 0)
            self.assertFalse(rep["assurance"]["demo"]["assured"])
            self.assertEqual(rep["assurance"]["demo"]["methods"]["spec-fact-check"]["state"], "stale")
            self.assertEqual(rep["assurance"]["demo"]["methods"]["code-review"]["state"], "stale")

    def test_unverified_staleness_fails_closed_and_spec_scope_mismatch_is_gap(self):
        with tempfile.TemporaryDirectory() as tmp:
            c1 = init_repo(tmp)
            write_audit(
                tmp,
                "2026-12-02-spec-fact-check-missing-commit.toml",
                '''component = "demo"
method = "spec-fact-check"
date = "2026-12-02"
title = "Commit absent from local git"
reviewed_commit = "deadbeef0"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []

[scope]
paths = ["docs/specs/demo.md"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            rc_strict, rep = run_checker(tmp, "--strict")
            self.assertEqual(rc_strict, 1)
            self.assertFalse(rep["assurance"]["demo"]["assured"])
            self.assertEqual(rep["assurance"]["demo"]["methods"]["spec-fact-check"]["state"], "unverified")

            os.unlink(
                os.path.join(tmp, "superstructure", "demo", "audits", "2026-12-02-spec-fact-check-missing-commit.toml")
            )
            write_audit(
                tmp,
                "2026-12-02-spec-fact-check-wrong-file.toml",
                f'''component = "demo"
method = "spec-fact-check"
date = "2026-12-02"
title = "Checked wrong file"
reviewed_commit = "{c1}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []

[scope]
paths = ["crates/demo"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            rc_strict2, rep2 = run_checker(tmp, "--strict")
            self.assertEqual(rc_strict2, 1)
            self.assertEqual(rep2["assurance"]["demo"]["methods"]["spec-fact-check"]["state"], "scope mismatch")

    def test_replay_and_external_audit_required_fields(self):
        with tempfile.TemporaryDirectory() as tmp:
            c1 = init_repo(tmp)
            write_audit(
                tmp,
                "2026-12-02-replay-missing-table.toml",
                f'''component = "demo"
method = "replay"
date = "2026-12-02"
title = "Missing replay table"
reviewed_commit = "{c1}"
reviewer = "not recorded"
reviewer_kind = "not recorded"
independent = false
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []

[scope]
paths = ["crates/demo"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            write_audit(
                tmp,
                "2026-12-02-external-audit-no-report.toml",
                f'''component = "demo"
method = "external-audit"
date = "2026-12-02"
title = "External audit missing report"
reviewed_commit = "{c1}"
reviewer = "model-x"
reviewer_kind = "model"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []

[scope]
paths = ["crates/demo"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            rc, rep = run_checker(tmp)
            self.assertEqual(rc, 1)
            joined = "\n".join(rep["errors"])
            self.assertIn("[replay] table", joined)
            self.assertIn("passed external-audit record requires 'report'", joined)
            self.assertIn("reviewer_kind = 'person'", joined)

    def test_performance_audit_is_a_method_and_needs_a_report_to_pass(self):
        with tempfile.TemporaryDirectory() as tmp:
            c1 = init_repo(tmp, core=False, required_method="performance-audit")
            write_audit(
                tmp,
                "2026-12-04-performance-audit-load.toml",
                f'''component = "demo"
method = "performance-audit"
date = "2026-12-04"
title = "Measured under load"
reviewed_commit = "{c1}"
reviewer = "model-x"
reviewer_kind = "model"
independent = false
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []
report = "https://example.com/performance-report"
[scope]
paths = ["crates/demo/lib.rs"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            # A change inside the component but outside the measured path stays fresh.
            with open(os.path.join(tmp, "crates", "demo", "other.rs"), "w") as fh:
                fh.write("pub fn other() {}\n")
            git(tmp, "add", "crates/demo/other.rs")
            git(tmp, "commit", "-q", "-m", "add unmeasured code")
            rc, rep = run_checker(tmp, "--strict")
            self.assertEqual(rc, 0, rep)
            self.assertEqual(rep["errors"], [])
            demo = rep["assurance"]["demo"]
            self.assertTrue(demo["assured"])
            self.assertEqual(demo["methods"]["performance-audit"]["state"], "passed")

            with open(os.path.join(tmp, "crates", "demo", "lib.rs"), "a") as fh:
                fh.write("pub fn g() {}\n")
            git(tmp, "add", "crates/demo/lib.rs")
            git(tmp, "commit", "-q", "-m", "edit measured code")
            rc, rep = run_checker(tmp, "--strict")
            self.assertEqual(rc, 1, rep)
            self.assertEqual(rep["errors"], [])
            demo = rep["assurance"]["demo"]
            self.assertFalse(demo["assured"])
            self.assertEqual(demo["methods"]["performance-audit"]["state"], "stale")
            write_audit(
                tmp,
                "2026-12-04-performance-audit-no-report.toml",
                f'''component = "demo"
method = "performance-audit"
date = "2026-12-04"
title = "Measured under load, no report"
reviewed_commit = "{c1}"
reviewer = "model-x"
reviewer_kind = "model"
independent = false
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []

[scope]
paths = ["crates/demo"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            rc, rep = run_checker(tmp)
            self.assertEqual(rc, 1)
            self.assertIn("passed performance-audit record requires 'report'", "\n".join(rep["errors"]))

    def test_same_day_finished_timestamp_ordering(self):
        with tempfile.TemporaryDirectory() as tmp:
            c1 = init_repo(tmp)
            # Earlier finished time with alphabetically later filename fails;
            # later finished time with alphabetically earlier filename passes.
            write_audit(
                tmp,
                "2026-12-02-spec-fact-check-zz-earlier.toml",
                f'''component = "demo"
method = "spec-fact-check"
date = "2026-12-02"
title = "Earlier failed attempt"
reviewed_commit = "{c1}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "2026-12-02T08:00:00Z"
finished = "2026-12-02T09:00:00Z"
result = "failed"
closed_by = []

[scope]
paths = ["docs/specs/demo.md"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            write_audit(
                tmp,
                "2026-12-02-spec-fact-check-aa-later.toml",
                f'''component = "demo"
method = "spec-fact-check"
date = "2026-12-02"
title = "Later passing attempt"
reviewed_commit = "{c1}"
reviewer = "bob"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "2026-12-02T10:00:00Z"
finished = "2026-12-02T11:00:00Z"
result = "passed"
closed_by = []

[scope]
paths = ["docs/specs/demo.md"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            rc, rep = run_checker(tmp, "--strict")
            self.assertEqual(rc, 0, rep)
            self.assertTrue(rep["assurance"]["demo"]["assured"])

    def test_cli_exit_codes_summary_line_and_json_shape(self):
        # Plain mode on the live repository exits 0 (zero ERRORs), prints assurance lines;
        # --strict exits 1 while GAPs exist; --json emits expected top-level keys.
        plain = subprocess.run(
            ["python3", CHECKER_PATH], cwd=ROOT, capture_output=True, text=True
        )
        self.assertEqual(plain.returncode, 0, plain.stdout + plain.stderr)
        self.assertNotIn("ERROR  ", plain.stdout)
        self.assertIn("assurance  signatures:", plain.stdout)
        self.assertIn("assurance  navcoin:", plain.stdout)

        strict = subprocess.run(
            ["python3", CHECKER_PATH, "--strict"], cwd=ROOT, capture_output=True, text=True
        )
        self.assertEqual(strict.returncode, 1)
        self.assertIn("GAP    ", strict.stdout)

        js = subprocess.run(
            ["python3", CHECKER_PATH, "--json"], cwd=ROOT, capture_output=True, text=True
        )
        self.assertEqual(js.returncode, 0)
        data = json.loads(js.stdout)
        for key in (
            "components",
            "with_spec",
            "with_proof",
            "assured",
            "proof_not_applicable",
            "assurance",
            "errors",
            "gaps",
            "warnings",
            "unclaimed_source_folders",
        ):
            self.assertIn(key, data)
        self.assertEqual(data["errors"], [])
        self.assertEqual(data["assurance"]["navcoin"]["findings_closed"], "not recorded")
        self.assertTrue(data["assurance"]["navcoin"]["findings_closed_unrecorded"])
        self.assertEqual(data["assurance"]["orchard"]["findings_closed"], "not recorded")
        self.assertTrue(data["assurance"]["orchard"]["findings_closed_unrecorded"])
        self.assertEqual(data["assurance"]["signatures"]["findings_closed"], 22)
        self.assertFalse(data["assurance"]["signatures"]["findings_closed_unrecorded"])

    def test_failed_abandoned_pr_does_not_revoke_fresh_pass(self):
        with tempfile.TemporaryDirectory() as tmp:
            c1 = init_repo(tmp)
            # Create a separate unmerged branch for the abandoned PR commit.
            git(tmp, "checkout", "-q", "-b", "abandoned-pr")
            with open(os.path.join(tmp, "docs", "specs", "demo.md"), "a") as fh:
                fh.write("Abandoned draft.\n")
            git(tmp, "add", "docs/specs/demo.md")
            git(tmp, "commit", "-q", "-m", "abandoned draft")
            c_abandoned = subprocess.run(
                ["git", "rev-parse", "--short=9", "HEAD"], cwd=tmp, check=True, capture_output=True, text=True
            ).stdout.strip()
            git(tmp, "checkout", "-q", "-")
            write_audit(
                tmp,
                "2026-12-01-spec-fact-check-good.toml",
                f'''component = "demo"
method = "spec-fact-check"
date = "2026-12-01"
title = "Passed review"
reviewed_commit = "{c1}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []

[scope]
paths = ["docs/specs/demo.md"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            write_audit(
                tmp,
                "2026-12-02-spec-fact-check-abandoned.toml",
                f'''component = "demo"
method = "spec-fact-check"
date = "2026-12-02"
title = "Abandoned draft PR"
reviewed_commit = "{c_abandoned}"
reviewer = "bob"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "failed"
closed_by = []

[scope]
paths = ["docs/specs/demo.md"]

[findings.open]
blocker = 1
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            rc, rep = run_checker(tmp, "--strict")
            self.assertEqual(rc, 0, rep)
            self.assertTrue(rep["assurance"]["demo"]["assured"])
            self.assertEqual(rep["assurance"]["demo"]["methods"]["spec-fact-check"]["state"], "passed")
            self.assertTrue(any("not an ancestor of HEAD" in w for w in rep["warnings"]))

    def test_failed_review_on_merged_commit_blocks_assurance(self):
        with tempfile.TemporaryDirectory() as tmp:
            c1 = init_repo(tmp)
            write_audit(
                tmp,
                "2026-12-01-spec-fact-check-good.toml",
                f'''component = "demo"
method = "spec-fact-check"
date = "2026-12-01"
title = "Older passed review"
reviewed_commit = "{c1}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []

[scope]
paths = ["docs/specs/demo.md"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            write_audit(
                tmp,
                "2026-12-02-spec-fact-check-merged-defect.toml",
                f'''component = "demo"
method = "spec-fact-check"
date = "2026-12-02"
title = "Re-review found defect on merged HEAD commit"
reviewed_commit = "{c1}"
reviewer = "bob"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "failed"
closed_by = []

[scope]
paths = ["docs/specs/demo.md"]

[findings.open]
blocker = 2
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            rc, rep = run_checker(tmp, "--strict")
            self.assertEqual(rc, 1)
            self.assertFalse(rep["assurance"]["demo"]["assured"])
            self.assertEqual(rep["assurance"]["demo"]["methods"]["spec-fact-check"]["state"], "failed")
            self.assertIn("commit in HEAD", rep["assurance"]["demo"]["methods"]["spec-fact-check"]["detail"])

    def test_non_core_missing_assurance_table_is_gap_not_silent(self):
        with tempfile.TemporaryDirectory() as tmp:
            init_repo(tmp)
            with open(os.path.join(tmp, "superstructure", "demo", "component.toml"), "w") as fh:
                fh.write(
                    'id = "demo"\ntitle = "Demo"\nkind = "feature"\ncore = false\n'
                    'visibility = "community"\n\n'
                    '[spec]\npath = "docs/specs/demo.md"\n\n'
                    '[code]\npaths = ["crates/demo"]\n'
                )
            rc_plain, rep = run_checker(tmp)
            self.assertEqual(rc_plain, 0)
            self.assertEqual(rep["errors"], [])
            self.assertTrue(any("no [assurance] table declared" in g for g in rep["gaps"]))
            rc_strict, _ = run_checker(tmp, "--strict")
            self.assertEqual(rc_strict, 1)

    def test_constraint_soundness_requires_independent_reviewer(self):
        with tempfile.TemporaryDirectory() as tmp:
            c1 = init_repo(tmp)
            with open(os.path.join(tmp, "superstructure", "demo", "component.toml"), "w") as fh:
                fh.write(
                    'id = "demo"\ntitle = "Demo"\nkind = "feature"\ncore = false\n'
                    'visibility = "community"\n\n'
                    '[spec]\npath = "docs/specs/demo.md"\n\n'
                    '[assurance]\nrequired = ["constraint-soundness"]\n\n'
                    '[code]\npaths = ["crates/demo"]\n'
                )
            write_audit(
                tmp,
                "2026-12-02-constraint-soundness-self.toml",
                f'''component = "demo"
method = "constraint-soundness"
date = "2026-12-02"
title = "Self-certified circuit"
reviewed_commit = "{c1}"
reviewer = "alice"
reviewer_kind = "person"
independent = false
independence_note = "Author checked own circuit."
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []
evidence_kind = ["dishonest-witness-test"]
report = "https://example.com/report"

[scope]
paths = ["crates/demo/lib.rs"]
gates = ["gate-1"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            rc_plain, rep = run_checker(tmp)
            self.assertEqual(rc_plain, 0)
            self.assertFalse(rep["assurance"]["demo"]["assured"])
            self.assertEqual(rep["assurance"]["demo"]["methods"]["constraint-soundness"]["state"], "not independent")
            rc_strict, _ = run_checker(tmp, "--strict")
            self.assertEqual(rc_strict, 1)

    def test_closed_by_never_advances_staleness_past_reviewed_commit(self):
        with tempfile.TemporaryDirectory() as tmp:
            c1 = init_repo(tmp)
            with open(os.path.join(tmp, "docs", "specs", "demo.md"), "a") as fh:
                fh.write("Author fix commit.\n")
            git(tmp, "add", "docs/specs/demo.md")
            git(tmp, "commit", "-q", "-m", "close finding")
            c2 = subprocess.run(
                ["git", "rev-parse", "--short=9", "HEAD"], cwd=tmp, check=True, capture_output=True, text=True
            ).stdout.strip()
            write_audit(
                tmp,
                "2026-12-02-spec-fact-check-prefixed.toml",
                f'''component = "demo"
method = "spec-fact-check"
date = "2026-12-02"
title = "Pre-fix reviewed_commit stays stale"
reviewed_commit = "{c1}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = ["{c2}"]

[scope]
paths = ["docs/specs/demo.md"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 1
should-fix = 0
nit = 0
''',
            )
            rc_plain, rep = run_checker(tmp)
            self.assertEqual(rc_plain, 0)
            self.assertEqual(rep["errors"], [])
            self.assertFalse(rep["assurance"]["demo"]["assured"])
            self.assertEqual(rep["assurance"]["demo"]["methods"]["spec-fact-check"]["state"], "stale")
            self.assertIn(c1, rep["assurance"]["demo"]["methods"]["spec-fact-check"]["detail"])
            self.assertTrue(any("not in closed_by" in w for w in rep["warnings"]))
            rc_strict, _ = run_checker(tmp, "--strict")
            self.assertEqual(rc_strict, 1)

    def test_strict_component_filter_gates_single_component_incrementally(self):
        with tempfile.TemporaryDirectory() as tmp:
            _c1 = init_repo(tmp)
            os.makedirs(os.path.join(tmp, "superstructure", "beta"), exist_ok=True)
            os.makedirs(os.path.join(tmp, "crates", "beta"), exist_ok=True)
            with open(os.path.join(tmp, "docs", "specs", "beta.md"), "w") as fh:
                fh.write("# Beta spec\n")
            with open(os.path.join(tmp, "crates", "beta", "lib.rs"), "w") as fh:
                fh.write("pub fn beta() {}\n")
            with open(os.path.join(tmp, "superstructure", "beta", "component.toml"), "w") as fh:
                fh.write(
                    'id = "beta"\ntitle = "Beta"\nkind = "feature"\ncore = true\n'
                    'visibility = "community"\nproof_not_applicable = "unit test"\n\n'
                    '[spec]\npath = "docs/specs/beta.md"\n\n'
                    '[assurance]\nrequired = ["spec-fact-check"]\n\n'
                    '[code]\npaths = ["crates/beta"]\n'
                )
            git(tmp, "add", ".")
            git(tmp, "commit", "-q", "-m", "add beta")
            c2 = subprocess.run(
                ["git", "rev-parse", "--short=9", "HEAD"], cwd=tmp, check=True, capture_output=True, text=True
            ).stdout.strip()
            write_audit(
                tmp,
                "2026-12-02-spec-fact-check-ok.toml",
                f'''component = "demo"
method = "spec-fact-check"
date = "2026-12-02"
title = "Demo assured"
reviewed_commit = "{c2}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []

[scope]
paths = ["docs/specs/demo.md"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            rc_all, _ = run_checker(tmp, "--strict")
            self.assertEqual(rc_all, 1)
            rc_demo, rep_demo = run_checker(tmp, "--strict", "--component", "demo")
            self.assertEqual(rc_demo, 0, rep_demo)
            self.assertTrue(rep_demo["assurance"]["demo"]["assured"])
            self.assertFalse(rep_demo["assurance"]["beta"]["assured"])
            rc_beta, _ = run_checker(tmp, "--strict", "--component", "beta")
            self.assertEqual(rc_beta, 1)
            rc_unk, rep_unk = run_checker(tmp, "--strict", "--component", "no-such-comp")
            self.assertEqual(rc_unk, 1)
            self.assertTrue(any("unknown component" in e for e in rep_unk["errors"]))

    def test_new_circuit_file_makes_constraint_soundness_stale(self):
        with tempfile.TemporaryDirectory() as tmp:
            c1 = init_repo(tmp)
            with open(os.path.join(tmp, "superstructure", "demo", "component.toml"), "w") as fh:
                fh.write(
                    'id = "demo"\ntitle = "Demo"\nkind = "feature"\ncore = false\n'
                    'visibility = "community"\n\n'
                    '[spec]\npath = "docs/specs/demo.md"\n\n'
                    '[assurance]\nrequired = ["constraint-soundness"]\n\n'
                    '[code]\npaths = ["crates/demo"]\n'
                )
            write_audit(
                tmp,
                "2026-12-02-constraint-soundness-ok.toml",
                f'''component = "demo"
method = "constraint-soundness"
date = "2026-12-02"
title = "Checked lib.rs circuit"
reviewed_commit = "{c1}"
reviewer = "bob"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []
evidence_kind = ["extracted-constraint-proof"]
report = "https://example.com/circuit-proof"

[scope]
paths = ["crates/demo/lib.rs"]
gates = ["gate-1"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            rc0, rep0 = run_checker(tmp, "--strict")
            self.assertEqual(rc0, 0, rep0)
            self.assertTrue(rep0["assurance"]["demo"]["assured"])

            with open(os.path.join(tmp, "crates", "demo", "new_circuit.rs"), "w") as fh:
                fh.write("pub fn new_gate() {}\n")
            git(tmp, "add", "crates/demo/new_circuit.rs")
            git(tmp, "commit", "-q", "-m", "add unaudited circuit file")
            rc1, rep1 = run_checker(tmp, "--strict")
            self.assertEqual(rc1, 1)
            self.assertFalse(rep1["assurance"]["demo"]["assured"])
            self.assertEqual(rep1["assurance"]["demo"]["methods"]["constraint-soundness"]["state"], "stale")

    def test_open_record_closed_later_sorts_by_finished_date(self):
        with tempfile.TemporaryDirectory() as tmp:
            c1 = init_repo(tmp)
            with open(os.path.join(tmp, "docs", "specs", "demo.md"), "a") as fh:
                fh.write("Updated spec.\n")
            git(tmp, "add", "docs/specs/demo.md")
            git(tmp, "commit", "-q", "-m", "update spec")
            c2 = subprocess.run(
                ["git", "rev-parse", "--short=9", "HEAD"], cwd=tmp, check=True, capture_output=True, text=True
            ).stdout.strip()
            # Record opened Nov 29 at old commit c1 (stale) and finished Nov 29.
            write_audit(
                tmp,
                "2026-11-29-spec-fact-check-older-finish.toml",
                f'''component = "demo"
method = "spec-fact-check"
date = "2026-11-29"
title = "Finished Nov 29 at c1"
reviewed_commit = "{c1}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "2026-11-29T10:00:00Z"
finished = "2026-11-29T11:00:00Z"
result = "passed"
closed_by = []

[scope]
paths = ["docs/specs/demo.md"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            # Record opened Nov 28, closed and re-read at c2 on Dec 1 (fresh).
            write_audit(
                tmp,
                "2026-11-28-spec-fact-check-closed-later.toml",
                f'''component = "demo"
method = "spec-fact-check"
date = "2026-11-28"
title = "Opened Nov 28, finished Dec 1 at c2"
reviewed_commit = "{c2}"
reviewer = "bob"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "2026-11-28T10:00:00Z"
finished = "2026-12-01T09:00:00Z"
result = "passed"
closed_by = ["{c2}"]

[scope]
paths = ["docs/specs/demo.md"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 1
should-fix = 0
nit = 0
''',
            )
            rc, rep = run_checker(tmp, "--strict")
            self.assertEqual(rc, 0, rep)
            self.assertTrue(rep["assurance"]["demo"]["assured"])

    def test_core_component_cannot_drop_spec_fact_check_in_assurance_required(self):
        with tempfile.TemporaryDirectory() as tmp:
            init_repo(tmp)
            with open(os.path.join(tmp, "superstructure", "demo", "component.toml"), "w") as fh:
                fh.write(
                    'id = "demo"\ntitle = "Demo"\nkind = "feature"\ncore = true\n'
                    'visibility = "community"\nproof_not_applicable = "Test fixture."\n\n'
                    '[spec]\npath = "docs/specs/demo.md"\n\n'
                    '[assurance]\nrequired = []\n\n'
                    '[code]\npaths = ["crates/demo"]\n'
                )
            rc, rep = run_checker(tmp)
            self.assertEqual(rc, 1)
            self.assertTrue(any("core component must include 'spec-fact-check'" in e for e in rep["errors"]))

    def test_halo2_create_gate_requires_constraint_soundness_and_full_gate_coverage(self):
        with tempfile.TemporaryDirectory() as tmp:
            init_repo(tmp)
            with open(os.path.join(tmp, "crates", "demo", "circuit.rs"), "w") as fh:
                fh.write(
                    'fn cfg(meta: &mut M) {\n'
                    '    meta.create_gate("demo gate alpha", |_| vec![]);\n'
                    '    meta.create_gate("demo gate beta", |_| vec![]);\n'
                    '}\n'
                )
            with open(os.path.join(tmp, "crates", "demo", "legacy.rs"), "w") as fh:
                fh.write(
                    'fn cfg_legacy(meta: &mut M) {\n'
                    '    meta.create_gate("demo gate alpha", |_| vec![]);\n'
                    '}\n'
                )
            git(tmp, "add", "crates/demo/circuit.rs", "crates/demo/legacy.rs")
            git(tmp, "commit", "-q", "-m", "add halo2 gates including shared name across two files")
            c2 = subprocess.run(
                ["git", "rev-parse", "--short=9", "HEAD"], cwd=tmp, check=True, capture_output=True, text=True
            ).stdout.strip()

            # 1. Manifest omitting constraint-soundness fails with ERROR.
            rc_err, rep_err = run_checker(tmp)
            self.assertEqual(rc_err, 1)
            self.assertTrue(any("defines Halo2 create_gate" in e for e in rep_err["errors"]))

            # 2. Manifest declares both required methods; bare duplicate gate name fails with GAP.
            with open(os.path.join(tmp, "superstructure", "demo", "component.toml"), "w") as fh:
                fh.write(
                    'id = "demo"\ntitle = "Demo"\nkind = "feature"\ncore = true\n'
                    'visibility = "community"\nproof_not_applicable = "Test fixture."\n\n'
                    '[spec]\npath = "docs/specs/demo.md"\n\n'
                    '[assurance]\nrequired = ["spec-fact-check", "constraint-soundness"]\n\n'
                    '[code]\npaths = ["crates/demo"]\n'
                )
            write_audit(
                tmp,
                "2026-12-02-spec-fact-check-ok.toml",
                f'''component = "demo"
method = "spec-fact-check"
date = "2026-12-02"
title = "Spec checked"
reviewed_commit = "{c2}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []

[scope]
paths = ["docs/specs/demo.md"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            write_audit(
                tmp,
                "2026-12-02-constraint-soundness-partial.toml",
                f'''component = "demo"
method = "constraint-soundness"
date = "2026-12-02"
title = "Unqualified shared gate name does not cover both files"
reviewed_commit = "{c2}"
reviewer = "bob"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []
evidence_kind = ["dishonest-witness-test"]
report = "https://example.com/partial"

[scope]
paths = ["crates/demo"]
gates = ["demo gate alpha", "demo gate beta"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            rc_gap, rep_gap = run_checker(tmp, "--strict")
            self.assertEqual(rc_gap, 1)
            self.assertEqual(rep_gap["errors"], [])
            self.assertEqual(
                rep_gap["assurance"]["demo"]["methods"]["constraint-soundness"]["state"],
                "scope mismatch",
            )
            self.assertTrue(any("crates/demo/legacy.rs::demo gate alpha" in g for g in rep_gap["gaps"]))

            # 3. Qualifying both definitions of the shared gate name clears the GAP and surfaces evidence_kind.
            os.unlink(
                os.path.join(tmp, "superstructure", "demo", "audits", "2026-12-02-constraint-soundness-partial.toml")
            )
            write_audit(
                tmp,
                "2026-12-02-constraint-soundness-full.toml",
                f'''component = "demo"
method = "constraint-soundness"
date = "2026-12-02"
title = "All three gate definitions listed"
reviewed_commit = "{c2}"
reviewer = "bob"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []
evidence_kind = ["extracted-constraint-proof"]
report = "https://example.com/full"

[scope]
paths = ["crates/demo/circuit.rs", "crates/demo/legacy.rs"]
gates = [
  "crates/demo/circuit.rs::demo gate alpha",
  "crates/demo/legacy.rs::demo gate alpha",
  "demo gate beta",
]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            rc_ok, rep_ok = run_checker(tmp, "--strict")
            self.assertEqual(rc_ok, 0, rep_ok)
            self.assertTrue(rep_ok["assurance"]["demo"]["assured"])
            cs_m = rep_ok["assurance"]["demo"]["methods"]["constraint-soundness"]
            self.assertIn("[extracted-constraint-proof]", cs_m["detail"])
            self.assertEqual(cs_m["evidence_kind"], ["extracted-constraint-proof"])

    def test_narrow_code_review_cannot_mark_component_assured(self):
        with tempfile.TemporaryDirectory() as tmp:
            c1 = init_repo(tmp)
            with open(os.path.join(tmp, "superstructure", "demo", "component.toml"), "w") as fh:
                fh.write(
                    'id = "demo"\ntitle = "Demo"\nkind = "feature"\ncore = false\n'
                    'visibility = "community"\nproof_not_applicable = "Test fixture."\n\n'
                    '[spec]\npath = "docs/specs/demo.md"\n\n'
                    '[assurance]\nrequired = ["code-review"]\n\n'
                    '[code]\npaths = ["crates/demo"]\n'
                )
            write_audit(
                tmp,
                "2026-12-02-code-review-narrow.toml",
                f'''component = "demo"
method = "code-review"
date = "2026-12-02"
title = "Narrow single-file PR review"
reviewed_commit = "{c1}"
reviewer = "bob"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []

[scope]
paths = ["crates/demo/lib.rs"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            rc_plain, rep = run_checker(tmp)
            self.assertEqual(rc_plain, 0)
            self.assertEqual(rep["errors"], [])
            self.assertFalse(rep["assurance"]["demo"]["assured"])
            self.assertEqual(rep["assurance"]["demo"]["methods"]["code-review"]["state"], "scope mismatch")
            self.assertTrue(any("crates/demo" in g for g in rep["gaps"]))
            rc_strict, _ = run_checker(tmp, "--strict")
            self.assertEqual(rc_strict, 1)

    def test_baseline_plus_incremental_pr_code_review_keeps_component_assured(self):
        with tempfile.TemporaryDirectory() as tmp:
            c1 = init_repo(tmp)
            with open(os.path.join(tmp, "superstructure", "demo", "component.toml"), "w") as fh:
                fh.write(
                    'id = "demo"\ntitle = "Demo"\nkind = "feature"\ncore = false\n'
                    'visibility = "community"\nproof_not_applicable = "Test fixture."\n\n'
                    '[spec]\npath = "docs/specs/demo.md"\n\n'
                    '[assurance]\nrequired = ["code-review"]\n\n'
                    '[code]\npaths = ["crates/demo"]\n'
                )
            # 1. Full-scope baseline review at c1.
            write_audit(
                tmp,
                "2026-12-01-code-review-baseline.toml",
                f'''component = "demo"
method = "code-review"
date = "2026-12-01"
title = "Baseline review of crates/demo"
reviewed_commit = "{c1}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []

[scope]
paths = ["crates/demo"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            rc0, rep0 = run_checker(tmp, "--strict")
            self.assertEqual(rc0, 0, rep0)
            self.assertTrue(rep0["assurance"]["demo"]["assured"])

            # 2. A narrow code PR changes crates/demo/fix.rs; before PR review it is stale.
            with open(os.path.join(tmp, "crates", "demo", "fix.rs"), "w") as fh:
                fh.write("pub fn fix() {}\n")
            git(tmp, "add", "crates/demo/fix.rs")
            git(tmp, "commit", "-q", "-m", "add fix.rs")
            c2 = subprocess.run(
                ["git", "rev-parse", "--short=9", "HEAD"], cwd=tmp, check=True, capture_output=True, text=True
            ).stdout.strip()
            rc1, rep1 = run_checker(tmp, "--strict")
            self.assertEqual(rc1, 1)
            self.assertEqual(rep1["assurance"]["demo"]["methods"]["code-review"]["state"], "stale")

            # 3. Filing an independent per-PR code-review covering crates/demo/fix.rs restores assurance.
            write_audit(
                tmp,
                "2026-12-02-code-review-pr-fix.toml",
                f'''component = "demo"
method = "code-review"
date = "2026-12-02"
title = "PR review of fix.rs"
reviewed_commit = "{c2}"
reviewer = "bob"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []

[scope]
paths = ["crates/demo/fix.rs"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            rc2, rep2 = run_checker(tmp, "--strict")
            self.assertEqual(rc2, 0, rep2)
            self.assertTrue(rep2["assurance"]["demo"]["assured"])
            self.assertIn(f"baseline {c1}", rep2["assurance"]["demo"]["methods"]["code-review"]["detail"])

    def test_unrelated_ui_edit_does_not_stale_halo2_constraint_soundness(self):
        with tempfile.TemporaryDirectory() as tmp:
            init_repo(tmp)
            os.makedirs(os.path.join(tmp, "crates", "demo", "src"), exist_ok=True)
            os.makedirs(os.path.join(tmp, "ui", "demo"), exist_ok=True)
            with open(os.path.join(tmp, "crates", "demo", "src", "circuit.rs"), "w") as fh:
                fh.write('fn cfg(meta: &mut M) { meta.create_gate("demo gate", |_| vec![]); }\n')
            with open(os.path.join(tmp, "ui", "demo", "app.js"), "w") as fh:
                fh.write("console.log('v1');\n")
            with open(os.path.join(tmp, "superstructure", "demo", "component.toml"), "w") as fh:
                fh.write(
                    'id = "demo"\ntitle = "Demo"\nkind = "feature"\ncore = false\n'
                    'visibility = "community"\nproof_not_applicable = "Test fixture."\n\n'
                    '[spec]\npath = "docs/specs/demo.md"\n\n'
                    '[assurance]\nrequired = ["constraint-soundness"]\n\n'
                    '[code]\npaths = ["crates/demo", "ui/demo"]\n'
                )
            git(tmp, "add", ".")
            git(tmp, "commit", "-q", "-m", "add circuit and ui")
            c1 = subprocess.run(
                ["git", "rev-parse", "--short=9", "HEAD"], cwd=tmp, check=True, capture_output=True, text=True
            ).stdout.strip()
            write_audit(
                tmp,
                "2026-12-02-constraint-soundness-ok.toml",
                f'''component = "demo"
method = "constraint-soundness"
date = "2026-12-02"
title = "Checked circuit gate"
reviewed_commit = "{c1}"
reviewer = "bob"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []
evidence_kind = ["extracted-constraint-proof"]
report = "https://example.com/circuit"

[scope]
paths = ["crates/demo/src/circuit.rs"]
gates = ["demo gate"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            rc0, rep0 = run_checker(tmp, "--strict")
            self.assertEqual(rc0, 0, rep0)
            # Editing ui/demo/app.js does NOT invalidate the Halo2 circuit review.
            with open(os.path.join(tmp, "ui", "demo", "app.js"), "w") as fh:
                fh.write("console.log('v2');\n")
            git(tmp, "add", "ui/demo/app.js")
            git(tmp, "commit", "-q", "-m", "edit ui")
            rc1, rep1 = run_checker(tmp, "--strict")
            self.assertEqual(rc1, 0, rep1)
            self.assertTrue(rep1["assurance"]["demo"]["assured"])
            # Adding a new file in crates/demo/src DOES invalidate the circuit review.
            with open(os.path.join(tmp, "crates", "demo", "src", "helper.rs"), "w") as fh:
                fh.write("pub fn gadget() {}\n")
            git(tmp, "add", "crates/demo/src/helper.rs")
            git(tmp, "commit", "-q", "-m", "add circuit helper")
            rc2, rep2 = run_checker(tmp, "--strict")
            self.assertEqual(rc2, 1)
            self.assertEqual(rep2["assurance"]["demo"]["methods"]["constraint-soundness"]["state"], "stale")

    def test_scope_paths_must_exist_at_reviewed_commit_and_reject_globs(self):
        with tempfile.TemporaryDirectory() as tmp:
            c1 = init_repo(tmp)
            # 1. Nonexistent path at reviewed_commit is refused with ERROR.
            write_audit(
                tmp,
                "2026-12-02-spec-fact-check-phantom.toml",
                f'''component = "demo"
method = "spec-fact-check"
date = "2026-12-02"
title = "Phantom path"
reviewed_commit = "{c1}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []

[scope]
paths = ["docs/specs/demo.md", "does/not/exist.rs"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            write_audit(
                tmp,
                "2026-12-02-dishonest-input-test-glob.toml",
                f'''component = "demo"
method = "dishonest-input-test"
date = "2026-12-02"
title = "Glob path"
reviewed_commit = "{c1}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []
report = "docs/specs/demo.md"

[scope]
paths = ["docs/*", "../escape.rs"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            rc, rep = run_checker(tmp)
            self.assertEqual(rc, 1)
            joined = "\n".join(rep["errors"])
            self.assertIn("does not exist at reviewed_commit", joined)
            self.assertIn("without globs", joined)

            # 2. A file that existed at c1 and was deleted at c2 passes git-at-commit validation
            #    (checked via git, not working tree) and fails closed as stale against HEAD.
            os.unlink(os.path.join(tmp, "superstructure", "demo", "audits", "2026-12-02-spec-fact-check-phantom.toml"))
            os.unlink(os.path.join(tmp, "superstructure", "demo", "audits", "2026-12-02-dishonest-input-test-glob.toml"))
            with open(os.path.join(tmp, "crates", "demo", "old.rs"), "w") as fh:
                fh.write("pub fn old() {}\n")
            git(tmp, "add", "crates/demo/old.rs")
            git(tmp, "commit", "-q", "-m", "add old.rs")
            c_old = subprocess.run(
                ["git", "rev-parse", "--short=9", "HEAD"], cwd=tmp, check=True, capture_output=True, text=True
            ).stdout.strip()
            os.unlink(os.path.join(tmp, "crates", "demo", "old.rs"))
            git(tmp, "add", "-u")
            git(tmp, "commit", "-q", "-m", "remove old.rs")
            write_audit(
                tmp,
                "2026-12-02-spec-fact-check-old-file.toml",
                f'''component = "demo"
method = "spec-fact-check"
date = "2026-12-02"
title = "File existed at c_old"
reviewed_commit = "{c_old}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []

[scope]
paths = ["docs/specs/demo.md", "crates/demo/old.rs"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            rc_plain, rep_old = run_checker(tmp)
            self.assertEqual(rc_plain, 0, rep_old)
            self.assertEqual(rep_old["errors"], [])
            self.assertEqual(rep_old["assurance"]["demo"]["methods"]["spec-fact-check"]["state"], "stale")

    def test_rejects_stored_stale_and_unknown_keys(self):
        with tempfile.TemporaryDirectory() as tmp:
            c1 = init_repo(tmp)
            with open(os.path.join(tmp, "superstructure", "demo", "component.toml"), "w") as fh:
                fh.write(
                    'id = "demo"\ntitle = "Demo"\nkind = "feature"\ncore = true\n'
                    'visibility = "community"\nproof_not_applicable = "Test fixture."\n\n'
                    '[spec]\npath = "docs/specs/demo.md"\n\n'
                    '[assurance]\nrequired = ["spec-fact-check"]\nextra = true\n\n'
                    '[code]\npaths = ["crates/demo"]\n'
                )
            write_audit(
                tmp,
                "2026-12-02-spec-fact-check-unknown.toml",
                f'''component = "demo"
method = "spec-fact-check"
date = "2026-12-02"
title = "Stored stale and unknown keys"
reviewed_commit = "{c1}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []
stale = false
made_up_key = "anything"
lean_package = "formal/lean/nope"

[scope]
paths = ["docs/specs/demo.md"]
bogus_scope = 1

[findings]
extra_bucket = {{}}

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            write_audit(
                tmp,
                "2026-12-02-replay-unknown-replay-key.toml",
                f'''component = "demo"
method = "replay"
date = "2026-12-02"
title = "Unknown replay key"
reviewed_commit = "{c1}"
reviewer = "not recorded"
reviewer_kind = "not recorded"
independent = false
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []

[replay]
chain = "postfiat-wan-devnet-2"
from_height = 1
blocks = 10
snapshot_exported = "2026-12-02T20:20:33Z"
tool = "scripts/release-replay-check"
bogus = "x"

[scope]
paths = ["crates/demo"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            rc, rep = run_checker(tmp)
            self.assertEqual(rc, 1)
            joined = "\n".join(rep["errors"])
            self.assertIn("[assurance] has unknown keys", joined)
            self.assertIn("'stale' must never be stored", joined)
            self.assertIn("unknown key(s) in audit record", joined)
            self.assertIn("[scope] has unknown key(s)", joined)
            self.assertIn("[findings] has unknown key(s)", joined)
            self.assertIn("[replay] has unknown key(s)", joined)

    def test_core_missing_assurance_table_emits_gap_even_with_passing_default(self):
        with tempfile.TemporaryDirectory() as tmp:
            c1 = init_repo(tmp)
            with open(os.path.join(tmp, "superstructure", "demo", "component.toml"), "w") as fh:
                fh.write(
                    'id = "demo"\ntitle = "Demo"\nkind = "feature"\ncore = true\n'
                    'visibility = "community"\nproof_not_applicable = "Test fixture."\n\n'
                    '[spec]\npath = "docs/specs/demo.md"\n\n'
                    '[code]\npaths = ["crates/demo"]\n'
                )
            write_audit(
                tmp,
                "2026-12-02-spec-fact-check-ok.toml",
                f'''component = "demo"
method = "spec-fact-check"
date = "2026-12-02"
title = "Fresh independent pass"
reviewed_commit = "{c1}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []

[scope]
paths = ["docs/specs/demo.md"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            rc_plain, rep = run_checker(tmp)
            self.assertEqual(rc_plain, 0)
            self.assertEqual(rep["errors"], [])
            self.assertFalse(rep["assurance"]["demo"]["assured"])
            self.assertEqual(rep["assured"], 0)
            self.assertTrue(any("no [assurance] table declared" in g for g in rep["gaps"]), rep["gaps"])
            rc_strict, _ = run_checker(tmp, "--strict")
            self.assertEqual(rc_strict, 1)

    def test_future_dates_and_timestamps_rejected_and_cannot_mask_failed(self):
        with tempfile.TemporaryDirectory() as tmp:
            c1 = init_repo(tmp)
            write_audit(
                tmp,
                "2026-12-02-spec-fact-check-failed.toml",
                f'''component = "demo"
method = "spec-fact-check"
date = "2026-12-02"
title = "Real failure on HEAD"
reviewed_commit = "{c1}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "failed"
closed_by = []

[scope]
paths = ["docs/specs/demo.md"]

[findings.open]
blocker = 1
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            write_audit(
                tmp,
                "2099-01-01-spec-fact-check-future.toml",
                f'''component = "demo"
method = "spec-fact-check"
date = "2099-01-01"
title = "Future pass attempt"
reviewed_commit = "{c1}"
reviewer = "bob"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "2099-01-01T10:00:00Z"
finished = "2099-01-01T11:00:00Z"
result = "passed"
closed_by = []

[scope]
paths = ["docs/specs/demo.md"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            write_audit(
                tmp,
                "2026-12-02-replay-future-snap.toml",
                f'''component = "demo"
method = "replay"
date = "2026-12-02"
title = "Future snapshot"
reviewed_commit = "{c1}"
reviewer = "not recorded"
reviewer_kind = "not recorded"
independent = false
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []

[replay]
chain = "postfiat-wan-devnet-2"
from_height = 1
blocks = 10
snapshot_exported = "2099-01-01T00:00:00Z"
tool = "scripts/release-replay-check"

[scope]
paths = ["crates/demo"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            rc, rep = run_checker(tmp, "--strict")
            self.assertEqual(rc, 1)
            self.assertFalse(rep["assurance"]["demo"]["assured"])
            joined = "\n".join(rep["errors"])
            self.assertIn("date '2099-01-01' is in the future", joined)
            self.assertIn("started (2099-01-01T10:00:00Z) is in the future", joined)
            self.assertIn("finished (2099-01-01T11:00:00Z) is in the future", joined)
            self.assertIn("[replay].snapshot_exported (2099-01-01T00:00:00Z) is in the future", joined)

    def test_empty_code_paths_cannot_be_assured_by_code_review(self):
        with tempfile.TemporaryDirectory() as tmp:
            c1 = init_repo(tmp)
            with open(os.path.join(tmp, "superstructure", "demo", "component.toml"), "w") as fh:
                fh.write(
                    'id = "demo"\ntitle = "Demo"\nkind = "feature"\ncore = false\n'
                    'visibility = "community"\n\n'
                    '[spec]\npath = "docs/specs/demo.md"\n\n'
                    '[assurance]\nrequired = ["code-review"]\n\n'
                    '[code]\npaths = []\nkeywords = ["demo"]\n'
                )
            write_audit(
                tmp,
                "2026-12-02-code-review-unrelated.toml",
                f'''component = "demo"
method = "code-review"
date = "2026-12-02"
title = "Reviewed unrelated doc"
reviewed_commit = "{c1}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []

[scope]
paths = ["docs/specs/demo.md"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            rc_plain, rep = run_checker(tmp)
            self.assertEqual(rc_plain, 0)
            self.assertEqual(rep["errors"], [])
            self.assertFalse(rep["assurance"]["demo"]["assured"])
            m = rep["assurance"]["demo"]["methods"]["code-review"]
            self.assertEqual(m["state"], "scope mismatch")
            self.assertEqual(m["reviewed_commit"], c1)
            self.assertIn(c1, m["detail"])
            self.assertTrue(any("declares no [code].paths" in g for g in rep["gaps"]), rep["gaps"])
            rc_strict, _ = run_checker(tmp, "--strict")
            self.assertEqual(rc_strict, 1)

    def test_reviewed_commit_reported_for_open_and_scope_mismatch(self):
        with tempfile.TemporaryDirectory() as tmp:
            c1 = init_repo(tmp)
            with open(os.path.join(tmp, "superstructure", "demo", "component.toml"), "w") as fh:
                fh.write(
                    'id = "demo"\ntitle = "Demo"\nkind = "feature"\ncore = true\n'
                    'visibility = "community"\nproof_not_applicable = "Test fixture."\n\n'
                    '[spec]\npath = "docs/specs/demo.md"\n\n'
                    '[assurance]\nrequired = ["spec-fact-check", "code-review"]\n\n'
                    '[code]\npaths = ["crates/demo"]\n'
                )
            write_audit(
                tmp,
                "2026-12-02-spec-fact-check-open.toml",
                f'''component = "demo"
method = "spec-fact-check"
date = "2026-12-02"
title = "Open spec review"
reviewed_commit = "{c1}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "open"
closed_by = []

[scope]
paths = ["docs/specs/demo.md"]

[findings.open]
blocker = 1
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            write_audit(
                tmp,
                "2026-12-02-code-review-narrow.toml",
                f'''component = "demo"
method = "code-review"
date = "2026-12-02"
title = "Narrow review"
reviewed_commit = "{c1}"
reviewer = "bob"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []

[scope]
paths = ["crates/demo/lib.rs"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            rc, rep = run_checker(tmp)
            self.assertEqual(rc, 0)
            sfc = rep["assurance"]["demo"]["methods"]["spec-fact-check"]
            cr = rep["assurance"]["demo"]["methods"]["code-review"]
            self.assertEqual(sfc["state"], "open")
            self.assertEqual(sfc["reviewed_commit"], c1)
            self.assertIn(f"open@{c1}: 1 finding", sfc["detail"])
            self.assertEqual(cr["state"], "scope mismatch")
            self.assertEqual(cr["reviewed_commit"], c1)
            self.assertIn(f"@{c1}", cr["detail"])

    def test_non_required_open_blocker_blocks_assurance(self):
        with tempfile.TemporaryDirectory() as tmp:
            c1 = init_repo(tmp)
            write_audit(
                tmp,
                "2026-12-02-spec-fact-check-ok.toml",
                f'''component = "demo"
method = "spec-fact-check"
date = "2026-12-02"
title = "Passed required spec check"
reviewed_commit = "{c1}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []

[scope]
paths = ["docs/specs/demo.md"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            write_audit(
                tmp,
                "2026-12-02-code-review-open-blocker.toml",
                f'''component = "demo"
method = "code-review"
date = "2026-12-02"
title = "Non-required open blockers"
reviewed_commit = "{c1}"
reviewer = "bob"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "open"
closed_by = []

[scope]
paths = ["crates/demo"]

[findings.open]
blocker = 3
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            rc_strict, rep = run_checker(tmp, "--strict")
            self.assertEqual(rc_strict, 1)
            self.assertFalse(rep["assurance"]["demo"]["assured"])
            self.assertTrue(any("open non-required 'code-review'" in g for g in rep["gaps"]), rep["gaps"])

            # Non-required open record with only nits (0 blocker, 0 should-fix) does not block assured.
            write_audit(
                tmp,
                "2026-12-02-code-review-open-blocker.toml",
                f'''component = "demo"
method = "code-review"
date = "2026-12-02"
title = "Non-required open nit only"
reviewed_commit = "{c1}"
reviewer = "bob"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "open"
closed_by = []

[scope]
paths = ["crates/demo"]

[findings.open]
blocker = 0
should-fix = 0
nit = 1

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            rc_ok, rep_ok = run_checker(tmp, "--strict")
            self.assertEqual(rc_ok, 0, rep_ok)
            self.assertTrue(rep_ok["assurance"]["demo"]["assured"])

    def test_code_review_unverified_and_newer_non_independent_symmetry(self):
        with tempfile.TemporaryDirectory() as tmp:
            c1 = init_repo(tmp)
            with open(os.path.join(tmp, "superstructure", "demo", "component.toml"), "w") as fh:
                fh.write(
                    'id = "demo"\ntitle = "Demo"\nkind = "feature"\ncore = true\n'
                    'visibility = "community"\nproof_not_applicable = "Test fixture."\n\n'
                    '[spec]\npath = "docs/specs/demo.md"\n\n'
                    '[assurance]\nrequired = ["spec-fact-check", "code-review"]\n\n'
                    '[code]\npaths = ["crates/demo"]\n'
                )
            # 1. Baseline code-review at c1; edit fix.rs at c2; per-PR code-review cites missing commit -> unverified (not stale).
            write_audit(
                tmp,
                "2026-12-01-code-review-baseline.toml",
                f'''component = "demo"
method = "code-review"
date = "2026-12-01"
title = "Baseline"
reviewed_commit = "{c1}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []

[scope]
paths = ["crates/demo"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            with open(os.path.join(tmp, "crates", "demo", "fix.rs"), "w") as fh:
                fh.write("pub fn fix() {}\n")
            git(tmp, "add", "crates/demo/fix.rs")
            git(tmp, "commit", "-q", "-m", "add fix.rs")
            c2 = subprocess.run(
                ["git", "rev-parse", "--short=9", "HEAD"], cwd=tmp, check=True, capture_output=True, text=True
            ).stdout.strip()
            write_audit(
                tmp,
                "2026-12-02-code-review-pr-missing.toml",
                '''component = "demo"
method = "code-review"
date = "2026-12-02"
title = "PR review with missing commit"
reviewed_commit = "deadbeef0"
reviewer = "bob"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []

[scope]
paths = ["crates/demo/fix.rs"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            # 2. Fresh independent spec-fact-check at c2 + newer non-independent spec-fact-check at c2:
            #    symmetric with code-review, the older independent pass still satisfies spec-fact-check.
            write_audit(
                tmp,
                "2026-12-01-spec-fact-check-indep.toml",
                f'''component = "demo"
method = "spec-fact-check"
date = "2026-12-01"
title = "Independent spec check"
reviewed_commit = "{c2}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []

[scope]
paths = ["docs/specs/demo.md"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            write_audit(
                tmp,
                "2026-12-02-spec-fact-check-self.toml",
                f'''component = "demo"
method = "spec-fact-check"
date = "2026-12-02"
title = "Newer self check"
reviewed_commit = "{c2}"
reviewer = "carol"
reviewer_kind = "person"
independent = false
independence_note = "Author re-read own edit."
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []

[scope]
paths = ["docs/specs/demo.md"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            rc_plain, rep_plain = run_checker(tmp)
            self.assertEqual(rc_plain, 0, rep_plain)
            self.assertEqual(rep_plain["errors"], [])
            self.assertTrue(
                any("absent from local git" in w for w in rep_plain["warnings"]),
                rep_plain["warnings"],
            )
            self.assertEqual(rep_plain["assurance"]["demo"]["methods"]["code-review"]["state"], "unverified")
            self.assertEqual(rep_plain["assurance"]["demo"]["methods"]["code-review"]["reviewed_commit"], "deadbeef0")
            self.assertEqual(rep_plain["assurance"]["demo"]["methods"]["spec-fact-check"]["state"], "passed")

            rc, rep = run_checker(tmp, "--strict")
            self.assertEqual(rc, 1)
            self.assertTrue(
                any("absent from local git" in e and "--strict" in e for e in rep["errors"]),
                rep["errors"],
            )
            self.assertEqual(rep["assurance"]["demo"]["methods"]["code-review"]["state"], "unverified")
            self.assertEqual(rep["assurance"]["demo"]["methods"]["code-review"]["reviewed_commit"], "deadbeef0")
            self.assertEqual(rep["assurance"]["demo"]["methods"]["spec-fact-check"]["state"], "passed")

    def test_input_hygiene_duplicates_closed_by_sha_notes_whitespace_globs_cli_flags(self):
        with tempfile.TemporaryDirectory() as tmp:
            c1 = init_repo(tmp)
            full_c1 = subprocess.run(
                ["git", "rev-parse", "HEAD"], cwd=tmp, check=True, capture_output=True, text=True
            ).stdout.strip()
            # 1. Full 40-char reviewed_commit matches 9-char closed_by prefix without spurious R9 warning.
            write_audit(
                tmp,
                "2026-12-02-spec-fact-check-fullsha.toml",
                f'''component = "demo"
method = "spec-fact-check"
date = "2026-12-02"
title = "Full SHA matches short closed_by"
reviewed_commit = "{full_c1}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = ["{c1}"]

[scope]
paths = ["docs/specs/demo.md"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 1
should-fix = 0
nit = 0
''',
            )
            rc0, rep0 = run_checker(tmp, "--strict")
            self.assertEqual(rc0, 0, rep0)
            self.assertFalse(any("not in closed_by" in w for w in rep0["warnings"]), rep0["warnings"])

            # 2. Unknown CLI flag fails with exit 1 and ERROR.
            rc_flag, rep_flag = run_checker(tmp, "--strct")
            self.assertEqual(rc_flag, 1)
            self.assertTrue(any("unknown argument: --strct" in e for e in rep_flag["errors"]))

            # 3. Duplicate audit record under a second slug is rejected with ERROR.
            write_audit(
                tmp,
                "2026-12-02-spec-fact-check-fullsha-copy.toml",
                f'''component = "demo"
method = "spec-fact-check"
date = "2026-12-02"
title = "Duplicate under another slug"
reviewed_commit = "{c1}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = ["{c1}"]

[scope]
paths = ["docs/specs/demo.md"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 1
should-fix = 0
nit = 0
''',
            )
            # 4. Nonexistent closed_by, whitespace-padded reviewer, non-string notes, glob report, malformed URL.
            write_audit(
                tmp,
                "2026-12-02-code-review-hygiene.toml",
                f'''component = "demo"
method = "code-review"
date = "2026-12-02"
title = "Hygiene violations"
reviewed_commit = "{c1}"
reviewer = " not recorded "
reviewer_kind = "not recorded"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = ["{c1}", "deadbeef0"]
notes = 123
report = "docs/*"

[scope]
paths = ["crates/demo"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 1
should-fix = 0
nit = 0
''',
            )
            write_audit(
                tmp,
                "2026-12-02-code-review-badurl.toml",
                f'''component = "demo"
method = "code-review"
date = "2026-12-02"
title = "Bad URL"
reviewed_commit = "{c1}"
reviewer = "bob"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []
report = "https://"

[scope]
paths = ["crates/demo"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            rc1, rep1 = run_checker(tmp)
            self.assertEqual(rc1, 1)
            joined = "\n".join(rep1["errors"])
            self.assertIn("duplicate audit record", joined)
            self.assertIn("closed_by commit 'deadbeef0' not found in local git", joined)
            self.assertIn("'reviewer' must not have leading or trailing whitespace", joined)
            self.assertIn("independent cannot be true when reviewer is 'not recorded'", joined)
            self.assertIn("'notes' must be a non-empty string", joined)
            self.assertIn("report path does not exist: docs/*", joined)
            self.assertIn("report URL is malformed: https://", joined)

    def test_closed_findings_not_recorded_and_bool_severity_validation(self):
        with tempfile.TemporaryDirectory() as tmp:
            c1 = init_repo(tmp)
            # Valid 'not recorded' in [findings.closed].
            write_audit(
                tmp,
                "2026-12-02-spec-fact-check-unrecorded-closed.toml",
                f'''component = "demo"
method = "spec-fact-check"
date = "2026-12-02"
title = "Closed counts not recorded"
reviewed_commit = "{c1}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = ["{c1}"]

[scope]
paths = ["docs/specs/demo.md"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = "not recorded"
should-fix = "not recorded"
nit = "not recorded"
''',
            )
            rc0, rep0 = run_checker(tmp, "--strict")
            self.assertEqual(rc0, 0, rep0)
            self.assertTrue(rep0["assurance"]["demo"]["assured"])
            self.assertEqual(rep0["assurance"]["demo"]["findings_closed"], "not recorded")
            self.assertTrue(rep0["assurance"]["demo"]["findings_closed_unrecorded"])

            # Mixed numeric + unrecorded closed findings emit "<N>+unrecorded" in JSON rather than an integer.
            write_audit(
                tmp,
                "2026-12-02-dishonest-input-test-numeric-closed.toml",
                f'''component = "demo"
method = "dishonest-input-test"
date = "2026-12-02"
title = "Numeric closed counts alongside unrecorded"
reviewed_commit = "{c1}"
reviewer = "bob"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = ["{c1}"]
report = "docs/specs/demo.md"

[scope]
paths = ["crates/demo"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 2
should-fix = 1
nit = 0
''',
            )
            rc_mix, rep_mix = run_checker(tmp, "--strict")
            self.assertEqual(rc_mix, 0, rep_mix)
            self.assertEqual(rep_mix["assurance"]["demo"]["findings_closed"], "3+unrecorded")
            self.assertTrue(rep_mix["assurance"]["demo"]["findings_closed_unrecorded"])

            # Invalid: 'not recorded' in [findings.open], bool counts, extra/missing severities, bad closed_by hex.
            write_audit(
                tmp,
                "2026-12-02-code-review-bad-counts.toml",
                f'''component = "demo"
method = "code-review"
date = "2026-12-02"
title = "Bad findings counts"
reviewed_commit = "{c1}"
reviewer = "bob"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = ["NOTHEX!"]

[scope]
paths = ["crates/demo"]

[findings.open]
blocker = "not recorded"
should-fix = true
extra = 0

[findings.closed]
blocker = true
should-fix = "maybe"
nit = 0
''',
            )
            rc1, rep1 = run_checker(tmp)
            self.assertEqual(rc1, 1)
            joined = "\n".join(rep1["errors"])
            self.assertIn("[findings.open] has unknown severities", joined)
            self.assertIn("[findings.open] is missing severities", joined)
            self.assertIn("[findings.open] counts must be non-negative integers", joined)
            self.assertIn("[findings.closed] counts must be non-negative integers or 'not recorded'", joined)
            self.assertIn("closed_by must be a list of 7-40 character lowercase hex commit ids", joined)

    def test_untested_method_and_directory_branches(self):
        with tempfile.TemporaryDirectory() as tmp:
            c1 = init_repo(tmp)
            os.makedirs(os.path.join(tmp, "formal", "lean", "demo-model"), exist_ok=True)
            with open(os.path.join(tmp, "formal", "lean", "demo-model", "lean-check.toml"), "w") as fh:
                fh.write("[theorems]\n")
            with open(os.path.join(tmp, "crates", "demo", "gate_a.rs"), "w") as fh:
                fh.write('fn cfg(meta: &mut M) { meta.create_gate("g1", |_| vec![]); }\n')
            git(tmp, "add", ".")
            git(tmp, "commit", "-q", "-m", "add model and gate")
            c2 = subprocess.run(
                ["git", "rev-parse", "--short=9", "HEAD"], cwd=tmp, check=True, capture_output=True, text=True
            ).stdout.strip()

            # 1. Duplicate method in [assurance].required, unknown method in audit, bad replay fields,
            #    dishonest-input-test without report, bad date, wrong component, non-toml, subdir, duplicate evidence_kind.
            with open(os.path.join(tmp, "superstructure", "demo", "component.toml"), "w") as fh:
                fh.write(
                    'id = "demo"\ntitle = "Demo"\nkind = "feature"\ncore = true\n'
                    'visibility = "community"\nproof_not_applicable = "Test fixture."\n\n'
                    '[spec]\npath = "docs/specs/demo.md"\n\n'
                    '[assurance]\nrequired = ["spec-fact-check", "spec-fact-check", "constraint-soundness"]\n\n'
                    '[code]\npaths = ["crates/demo/gate_a.rs"]\n'
                )
            os.makedirs(os.path.join(tmp, "superstructure", "demo", "audits", "nested"), exist_ok=True)
            write_audit(tmp, "notes.txt", "not a toml\n")
            write_audit(
                tmp,
                "2026-12-02-formal-vibes-bad.toml",
                f'''component = "demo"
method = "formal-vibes"
date = "2026-12-02"
title = "Unknown method in audit file"
reviewed_commit = "{c2}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []

[scope]
paths = ["crates/demo/gate_a.rs"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            write_audit(
                tmp,
                "2026-02-30-dishonest-input-test-bad.toml",
                f'''component = "other"
method = "dishonest-input-test"
date = "2026-02-30"
title = "Bad date and missing report"
reviewed_commit = "{c2}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []

[scope]
paths = ["crates/demo/gate_a.rs"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            write_audit(
                tmp,
                "2026-12-02-replay-bad-fields.toml",
                f'''component = "demo"
method = "replay"
date = "2026-12-02"
title = "Bad replay fields"
reviewed_commit = "{c2}"
reviewer = "not recorded"
reviewer_kind = "not recorded"
independent = false
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []

[replay]
chain = ""
from_height = 2
blocks = 0
snapshot_exported = "2026-12-02"
tool = ""

[scope]
paths = ["crates/demo/gate_a.rs"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            write_audit(
                tmp,
                "2026-12-02-constraint-soundness-dup-ek.toml",
                f'''component = "demo"
method = "constraint-soundness"
date = "2026-12-02"
title = "Duplicate evidence_kind"
reviewed_commit = "{c2}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []
evidence_kind = ["dishonest-witness-test", "dishonest-witness-test"]
report = "docs/specs/demo.md"

[scope]
paths = ["crates/demo/gate_a.rs"]
gates = ["g1"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            rc1, rep1 = run_checker(tmp)
            self.assertEqual(rc1, 1)
            joined = "\n".join(rep1["errors"])
            self.assertIn("lists duplicate method 'spec-fact-check'", joined)
            self.assertIn("unexpected subdirectory inside audits/", joined)
            self.assertIn("notes.txt: filename must match", joined)
            self.assertIn("method must be one of", joined)
            self.assertIn("filename date '2026-02-30' is not a valid calendar date", joined)
            self.assertIn("component must equal folder name 'demo'", joined)
            self.assertIn("passed dishonest-input-test record requires 'report'", joined)
            self.assertIn("[replay].chain must be a non-empty string", joined)
            self.assertIn("[replay].from_height must be 1", joined)
            self.assertIn("[replay].blocks must be a positive integer", joined)
            self.assertIn("[replay].snapshot_exported must be an ISO-8601 UTC timestamp or 'not recorded'", joined)
            self.assertIn("[replay].tool must be a non-empty string", joined)
            self.assertIn("non-empty unique evidence_kind", joined)

            # 2. Clean up errors; verify omitted circuit file in constraint-soundness scope.paths (when gates match),
            #    model-proof staleness on lean_package edit, replay with snapshot_exported='not recorded',
            #    and passing dishonest-input-test.
            os.rmdir(os.path.join(tmp, "superstructure", "demo", "audits", "nested"))
            for fn in os.listdir(os.path.join(tmp, "superstructure", "demo", "audits")):
                os.unlink(os.path.join(tmp, "superstructure", "demo", "audits", fn))
            with open(os.path.join(tmp, "superstructure", "demo", "component.toml"), "w") as fh:
                fh.write(
                    'id = "demo"\ntitle = "Demo"\nkind = "feature"\ncore = false\n'
                    'visibility = "community"\n\n'
                    '[spec]\npath = "docs/specs/demo.md"\n\n'
                    '[assurance]\nrequired = ["constraint-soundness", "model-proof", "dishonest-input-test", "replay"]\n\n'
                    '[code]\npaths = ["crates/demo/gate_a.rs"]\n'
                )
            write_audit(
                tmp,
                "2026-12-02-constraint-soundness-omit-file.toml",
                f'''component = "demo"
method = "constraint-soundness"
date = "2026-12-02"
title = "Gate named but circuit file omitted from scope.paths"
reviewed_commit = "{c2}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []
evidence_kind = ["dishonest-witness-test"]
report = "docs/specs/demo.md"

[scope]
paths = ["docs/specs/demo.md"]
gates = ["g1"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            write_audit(
                tmp,
                "2026-12-02-model-proof-ok.toml",
                f'''component = "demo"
method = "model-proof"
date = "2026-12-02"
title = "Model proof"
reviewed_commit = "{c2}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []
model_boundary = "Model only; code and circuits excluded."
lean_package = "formal/lean/demo-model"

[scope]
paths = ["crates/demo/lib.rs"]
functions = ["f"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            write_audit(
                tmp,
                "2026-12-02-dishonest-input-test-ok.toml",
                f'''component = "demo"
method = "dishonest-input-test"
date = "2026-12-02"
title = "Fuzz test"
reviewed_commit = "{c2}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []
report = "docs/specs/demo.md"

[scope]
paths = ["crates/demo/lib.rs"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            write_audit(
                tmp,
                "2026-12-02-replay-unrecorded-snap.toml",
                f'''component = "demo"
method = "replay"
date = "2026-12-02"
title = "Replay with unrecorded snapshot timestamp"
reviewed_commit = "{c2}"
reviewer = "not recorded"
reviewer_kind = "not recorded"
independent = false
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []

[replay]
chain = "postfiat-wan-devnet-2"
from_height = 1
blocks = 2259
snapshot_exported = "not recorded"
tool = "scripts/release-replay-check"

[scope]
paths = ["crates/demo/lib.rs"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            with open(os.path.join(tmp, "formal", "lean", "demo-model", "Proof.lean"), "w") as fh:
                fh.write("-- updated proof\n")
            git(tmp, "add", "formal/lean/demo-model/Proof.lean")
            git(tmp, "commit", "-q", "-m", "edit lean package")

            rc2, rep2 = run_checker(tmp)
            self.assertEqual(rc2, 0, rep2)
            self.assertEqual(rep2["errors"], [])
            ms = rep2["assurance"]["demo"]["methods"]
            self.assertEqual(ms["constraint-soundness"]["state"], "scope mismatch")
            self.assertIn("scope.paths omits 1 circuit file(s)", ms["constraint-soundness"]["detail"])
            self.assertEqual(ms["model-proof"]["state"], "stale")
            self.assertEqual(ms["dishonest-input-test"]["state"], "passed")
            self.assertEqual(ms["replay"]["state"], "passed")

    def test_absent_reviewed_commit_warns_plain_and_errors_under_strict(self):
        with tempfile.TemporaryDirectory() as tmp:
            _c1 = init_repo(tmp)
            # Add a second component 'other' that is clean and assured.
            os.makedirs(os.path.join(tmp, "docs", "specs"), exist_ok=True)
            os.makedirs(os.path.join(tmp, "crates", "other"), exist_ok=True)
            os.makedirs(os.path.join(tmp, "superstructure", "other"), exist_ok=True)
            with open(os.path.join(tmp, "docs", "specs", "other.md"), "w") as fh:
                fh.write("# Other\n")
            with open(os.path.join(tmp, "crates", "other", "lib.rs"), "w") as fh:
                fh.write("pub fn other() {}\n")
            with open(os.path.join(tmp, "superstructure", "other", "component.toml"), "w") as fh:
                fh.write(
                    'id = "other"\ntitle = "Other"\nkind = "feature"\ncore = true\n'
                    'visibility = "community"\nproof_not_applicable = "Fixture."\n\n'
                    '[spec]\npath = "docs/specs/other.md"\n\n'
                    '[assurance]\nrequired = ["spec-fact-check"]\n\n'
                    '[code]\npaths = ["crates/other"]\n'
                )
            git(tmp, "add", ".")
            git(tmp, "commit", "-q", "-m", "add other component")
            c2 = subprocess.run(
                ["git", "rev-parse", "--short=9", "HEAD"], cwd=tmp, check=True, capture_output=True, text=True
            ).stdout.strip()
            for comp, spec in (("demo", "docs/specs/demo.md"), ("other", "docs/specs/other.md")):
                write_audit(
                    tmp,
                    "2026-12-02-spec-fact-check-ok.toml",
                    f'''component = "{comp}"
method = "spec-fact-check"
date = "2026-12-02"
title = "Valid pass"
reviewed_commit = "{c2}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = ["{c2}"]

[scope]
paths = ["{spec}"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 1
should-fix = 0
nit = 0
''',
                    comp=comp,
                )
            # Non-required replay record on 'demo' with absent reviewed_commit and nonexistent scope path.
            write_audit(
                tmp,
                "2026-12-02-replay-absent.toml",
                '''component = "demo"
method = "replay"
date = "2026-12-02"
title = "Replay at absent commit"
reviewed_commit = "deadbeef0"
reviewer = "not recorded"
reviewer_kind = "not recorded"
independent = false
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = []

[replay]
chain = "postfiat-wan-devnet-2"
from_height = 1
blocks = 2259
snapshot_exported = "not recorded"
tool = "scripts/release-replay-check"

[scope]
paths = ["does/not/exist.rs"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            # Plain mode degrades absent reviewed_commit path check to warning (exit 0).
            rc_plain, rep_plain = run_checker(tmp)
            self.assertEqual(rc_plain, 0, rep_plain)
            self.assertEqual(rep_plain["errors"], [])
            self.assertTrue(
                any("reviewed_commit deadbeef0 is absent from local git" in w for w in rep_plain["warnings"]),
                rep_plain["warnings"],
            )

            # --strict scoped to 'other' does not fail on 'demo's absent commit.
            rc_other, rep_other = run_checker(tmp, "--strict", "--component", "other")
            self.assertEqual(rc_other, 0, rep_other)
            self.assertEqual(rep_other["errors"], [])

            # --strict (global or scoped to 'demo') promotes unverified [scope].paths to ERROR.
            rc_demo, rep_demo = run_checker(tmp, "--strict", "--component", "demo")
            self.assertEqual(rc_demo, 1)
            self.assertTrue(
                any("reviewed_commit deadbeef0 is absent from local git" in e and "--strict" in e for e in rep_demo["errors"]),
                rep_demo["errors"],
            )
            rc_all, rep_all = run_checker(tmp, "--strict")
            self.assertEqual(rc_all, 1)
            self.assertTrue(
                any("reviewed_commit deadbeef0 is absent from local git" in e and "--strict" in e for e in rep_all["errors"]),
                rep_all["errors"],
            )

            # Outside a git repo: warns in plain mode and errors under --strict (both scope paths and closed_by).
            with tempfile.TemporaryDirectory() as nongit:
                dst = os.path.join(nongit, "tree")
                shutil.copytree(tmp, dst, ignore=shutil.ignore_patterns(".git"))
                rc_ng_plain, rep_ng_plain = run_checker(dst)
                self.assertEqual(rc_ng_plain, 0, rep_ng_plain)
                self.assertEqual(rep_ng_plain["errors"], [])
                self.assertTrue(
                    any(
                        "not inside a git repository" in w and "[scope].paths existence" in w
                        for w in rep_ng_plain["warnings"]
                    ),
                    rep_ng_plain["warnings"],
                )
                self.assertTrue(
                    any(
                        "not inside a git repository" in w and "closed_by commit reachability" in w
                        for w in rep_ng_plain["warnings"]
                    ),
                    rep_ng_plain["warnings"],
                )
                rc_ng_strict, rep_ng_strict = run_checker(dst, "--strict")
                self.assertEqual(rc_ng_strict, 1)
                self.assertTrue(
                    any(
                        "not inside a git repository" in e
                        and "[scope].paths existence" in e
                        and "--strict" in e
                        for e in rep_ng_strict["errors"]
                    ),
                    rep_ng_strict["errors"],
                )
                self.assertTrue(
                    any(
                        "not inside a git repository" in e
                        and "closed_by commit reachability" in e
                        and "--strict" in e
                        for e in rep_ng_strict["errors"]
                    ),
                    rep_ng_strict["errors"],
                )

    def test_closed_by_rejects_commit_not_ancestor_of_head(self):
        with tempfile.TemporaryDirectory() as tmp:
            c1 = init_repo(tmp)
            default_branch = subprocess.run(
                ["git", "rev-parse", "--abbrev-ref", "HEAD"], cwd=tmp, check=True, capture_output=True, text=True
            ).stdout.strip()
            git(tmp, "checkout", "-q", "-b", "side-pr")
            with open(os.path.join(tmp, "docs", "specs", "demo.md"), "a") as fh:
                fh.write("side branch edit\n")
            git(tmp, "add", "docs/specs/demo.md")
            git(tmp, "commit", "-q", "-m", "side branch commit")
            c_side = subprocess.run(
                ["git", "rev-parse", "--short=9", "HEAD"], cwd=tmp, check=True, capture_output=True, text=True
            ).stdout.strip()
            git(tmp, "checkout", "-q", default_branch)

            # c_side exists in local git (via refs/heads/side-pr) but is NOT an ancestor of HEAD.
            write_audit(
                tmp,
                "2026-12-02-spec-fact-check-side-closed-by.toml",
                f'''component = "demo"
method = "spec-fact-check"
date = "2026-12-02"
title = "Closing commit only on unmerged side branch"
reviewed_commit = "{c1}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = ["{c_side}"]

[scope]
paths = ["docs/specs/demo.md"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 1
should-fix = 0
nit = 0
''',
            )
            rc, rep = run_checker(tmp)
            self.assertEqual(rc, 1)
            self.assertTrue(
                any(f"closed_by commit '{c_side}' is not an ancestor of HEAD" in e for e in rep["errors"]),
                rep["errors"],
            )

    def test_blocking_failed_precedes_non_independent_pass_and_code_review_top_rc_uses_covering_record(self):
        with tempfile.TemporaryDirectory() as tmp:
            c1 = init_repo(tmp)
            with open(os.path.join(tmp, "superstructure", "demo", "component.toml"), "w") as fh:
                fh.write(
                    'id = "demo"\ntitle = "Demo"\nkind = "feature"\ncore = true\n'
                    'visibility = "community"\nproof_not_applicable = "Fixture."\n\n'
                    '[spec]\npath = "docs/specs/demo.md"\n\n'
                    '[assurance]\nrequired = ["spec-fact-check", "code-review"]\n\n'
                    '[code]\npaths = ["crates/demo"]\n'
                )
            with open(os.path.join(tmp, "crates", "demo", "fix.rs"), "w") as fh:
                fh.write("pub fn fix() {}\n")
            git(tmp, "add", "crates/demo/fix.rs")
            git(tmp, "commit", "-q", "-m", "add fix.rs")
            c2 = subprocess.run(
                ["git", "rev-parse", "--short=9", "HEAD"], cwd=tmp, check=True, capture_output=True, text=True
            ).stdout.strip()

            with open(os.path.join(tmp, "docs", "unrelated.md"), "w") as fh:
                fh.write("# Unrelated\n")
            git(tmp, "add", "docs/unrelated.md")
            git(tmp, "commit", "-q", "-m", "add unrelated doc")
            c3 = subprocess.run(
                ["git", "rev-parse", "--short=9", "HEAD"], cwd=tmp, check=True, capture_output=True, text=True
            ).stdout.strip()

            write_audit(
                tmp,
                "2026-12-01-spec-fact-check-t1.toml",
                f'''component = "demo"
method = "spec-fact-check"
date = "2026-12-01"
title = "T1 independent pass"
reviewed_commit = "{c1}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "2026-12-01T10:00:00Z"
finished = "2026-12-01T10:30:00Z"
result = "passed"
closed_by = []

[scope]
paths = ["docs/specs/demo.md"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            write_audit(
                tmp,
                "2026-12-02-spec-fact-check-t2.toml",
                f'''component = "demo"
method = "spec-fact-check"
date = "2026-12-02"
title = "T2 blocking failed in HEAD"
reviewed_commit = "{c2}"
reviewer = "bob"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "2026-12-02T10:00:00Z"
finished = "2026-12-02T10:30:00Z"
result = "failed"
closed_by = []

[scope]
paths = ["docs/specs/demo.md"]

[findings.open]
blocker = 1
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            write_audit(
                tmp,
                "2026-12-03-spec-fact-check-t3.toml",
                f'''component = "demo"
method = "spec-fact-check"
date = "2026-12-03"
title = "T3 newer non-independent pass"
reviewed_commit = "{c3}"
reviewer = "author"
reviewer_kind = "person"
independent = false
independence_note = "Self-review."
brief_sha256 = "not recorded"
started = "2026-12-03T10:00:00Z"
finished = "2026-12-03T10:30:00Z"
result = "passed"
closed_by = []

[scope]
paths = ["docs/specs/demo.md"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )

            write_audit(
                tmp,
                "2026-12-01-code-review-base.toml",
                f'''component = "demo"
method = "code-review"
date = "2026-12-01"
title = "Baseline"
reviewed_commit = "{c1}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "2026-12-01T11:00:00Z"
finished = "2026-12-01T11:30:00Z"
result = "passed"
closed_by = []

[scope]
paths = ["crates/demo"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            write_audit(
                tmp,
                "2026-12-02-code-review-fix.toml",
                f'''component = "demo"
method = "code-review"
date = "2026-12-02"
title = "PR review covering fix.rs"
reviewed_commit = "{c2}"
reviewer = "bob"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "2026-12-02T11:00:00Z"
finished = "2026-12-02T11:30:00Z"
result = "passed"
closed_by = []

[scope]
paths = ["crates/demo/fix.rs"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            write_audit(
                tmp,
                "2026-12-03-code-review-unrelated.toml",
                f'''component = "demo"
method = "code-review"
date = "2026-12-03"
title = "Newer review outside component code paths"
reviewed_commit = "{c3}"
reviewer = "carol"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "2026-12-03T11:00:00Z"
finished = "2026-12-03T11:30:00Z"
result = "passed"
closed_by = []

[scope]
paths = ["docs/unrelated.md"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 0
should-fix = 0
nit = 0
''',
            )
            rc, rep = run_checker(tmp, "--strict")
            self.assertEqual(rc, 1)
            self.assertEqual(rep["errors"], [])
            spec_m = rep["assurance"]["demo"]["methods"]["spec-fact-check"]
            self.assertEqual(spec_m["state"], "failed")
            self.assertEqual(spec_m["detail"], f"failed@{c2} (commit in HEAD)")
            self.assertEqual(spec_m["reviewed_commit"], c2)

            cr_m = rep["assurance"]["demo"]["methods"]["code-review"]
            self.assertEqual(cr_m["state"], "passed")
            self.assertEqual(cr_m["reviewed_commit"], c2)
            self.assertEqual(cr_m["detail"], f"passed@{c2} (baseline {c1})")

    def test_manifest_paths_reject_dirty_paths_and_traversal(self):
        with tempfile.TemporaryDirectory() as tmp:
            init_repo(tmp)
            abs_existing = os.path.join(tmp, "docs", "specs", "demo.md")
            with open(os.path.join(tmp, "superstructure", "demo", "component.toml"), "w") as fh:
                fh.write(
                    'id = "demo"\ntitle = "Demo"\nkind = "feature"\ncore = true\n'
                    'visibility = "community"\nproof_not_applicable = "Fixture."\n\n'
                    '[spec]\npath = "./docs/specs/demo.md"\n\n'
                    '[[docs]]\npath = "docs/../docs/specs/demo.md"\n\n'
                    '[[docs]]\npath = "docs//specs/demo.md"\n\n'
                    f'[[docs]]\npath = "{abs_existing}"\n\n'
                    '[[docs]]\npath = "docs\\\\specs\\\\demo.md"\n\n'
                    '[assurance]\nrequired = ["spec-fact-check"]\n\n'
                    '[code]\npaths = ["crates/demo//", " crates/demo", "crates/*"]\n'
                )
            with open(os.path.join(tmp, "superstructure", "priorities.toml"), "w") as fh:
                fh.write(
                    '[[priority]]\n'
                    'id = "p1"\n'
                    'title = "Dirty doc path"\n'
                    f'document = "{abs_existing}"\n'
                    'components = ["demo"]\n'
                    'owner = "alice"\n'
                )
            rc, rep = run_checker(tmp)
            self.assertEqual(rc, 1)
            joined = "\n".join(rep["errors"])
            self.assertIn("spec.path does not exist: ./docs/specs/demo.md", joined)
            self.assertIn("docs.path does not exist: docs/../docs/specs/demo.md", joined)
            self.assertIn("docs.path does not exist: docs//specs/demo.md", joined)
            self.assertIn(f"docs.path does not exist: {abs_existing}", joined)
            self.assertIn("docs.path does not exist: docs\\specs\\demo.md", joined)
            self.assertIn("code.paths does not exist: crates/demo//", joined)
            self.assertIn("code.paths does not exist:  crates/demo", joined)
            self.assertIn("code.paths does not exist: crates/*", joined)
            self.assertIn(f"priorities.toml #1: document {abs_existing} does not exist", joined)

    def test_closed_by_shallow_clone_warns_for_absent_and_grafted_commits(self):
        with tempfile.TemporaryDirectory() as outer:
            src = os.path.join(outer, "src")
            os.makedirs(src)
            c1 = init_repo(src)
            git(src, "tag", "old-c1")
            with open(os.path.join(src, "docs", "specs", "demo.md"), "a") as fh:
                fh.write("v2\n")
            git(src, "add", "docs/specs/demo.md")
            git(src, "commit", "-q", "-m", "second commit")
            with open(os.path.join(src, "docs", "specs", "demo.md"), "a") as fh:
                fh.write("v3\n")
            git(src, "add", "docs/specs/demo.md")
            git(src, "commit", "-q", "-m", "third commit")
            c3 = subprocess.run(
                ["git", "rev-parse", "--short=9", "HEAD"], cwd=src, check=True, capture_output=True, text=True
            ).stdout.strip()
            write_audit(
                src,
                "2026-12-02-spec-fact-check-ok.toml",
                f'''component = "demo"
method = "spec-fact-check"
date = "2026-12-02"
title = "Closed in c1 and c3"
reviewed_commit = "{c3}"
reviewer = "alice"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "not recorded"
finished = "not recorded"
result = "passed"
closed_by = ["{c1}", "{c3}"]

[scope]
paths = ["docs/specs/demo.md"]

[findings.open]
blocker = 0
should-fix = 0
nit = 0

[findings.closed]
blocker = 1
should-fix = 0
nit = 0
''',
            )
            git(src, "add", ".")
            git(src, "commit", "-q", "-m", "add audit record")

            shallow = os.path.join(outer, "shallow")
            subprocess.run(
                ["git", "clone", "-q", "--depth=2", f"file://{src}", shallow],
                check=True,
                capture_output=True,
                text=True,
            )
            # Case 1: c1 is absent past the shallow boundary (while c3 is within depth=2) -> warning, no ERROR.
            rc1, rep1 = run_checker(shallow, "--strict")
            self.assertEqual(rc1, 0, rep1)
            self.assertEqual(rep1["errors"], [])
            self.assertEqual(rep1["assured"], 1)
            self.assertTrue(
                any(f"closed_by commit '{c1}' not found in shallow clone" in w for w in rep1["warnings"]),
                rep1["warnings"],
            )

            # Case 2: c1 is present in the object store past the shallow graft via fetched tag
            # (git merge-base --is-ancestor exits 1) -> warning (no ERROR), not false ancestor error.
            git(shallow, "fetch", "-q", "--depth=1", "origin", "tag", "old-c1")
            self.assertIsNotNone(CS.resolve_commit(c1, root=shallow))
            self.assertIs(CS.is_commit_in_head(c1, root=shallow), False)
            rc2, rep2 = run_checker(shallow, "--strict")
            self.assertEqual(rc2, 0, rep2)
            self.assertEqual(rep2["errors"], [])
            self.assertEqual(rep2["assured"], 1)
            self.assertTrue(
                any(
                    f"closed_by commit '{c1}' ancestry could not be verified in shallow clone" in w
                    for w in rep2["warnings"]
                ),
                rep2["warnings"],
            )


if __name__ == "__main__":
    unittest.main()
