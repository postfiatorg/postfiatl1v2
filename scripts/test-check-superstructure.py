#!/usr/bin/env python3
"""Unit tests for scripts/check-superstructure assurance and audit validation."""
import importlib.machinery
import importlib.util
import io
import json
import os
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


def init_repo(tmp):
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
            'id = "demo"\ntitle = "Demo"\nkind = "feature"\ncore = true\n'
            'visibility = "community"\nproof_not_applicable = "Test fixture."\n\n'
            '[spec]\npath = "docs/specs/demo.md"\n\n'
            '[assurance]\nrequired = ["spec-fact-check"]\n\n'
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


def write_audit(tmp, name, content):
    p = os.path.join(tmp, "superstructure", "demo", "audits", name)
    with open(p, "w") as fh:
        fh.write(content)
    return p


class CheckSuperstructureAssuranceTests(unittest.TestCase):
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
        self.assertIn("assurance  orchard:", plain.stdout)
        self.assertIn("constraint-soundness=never reviewed", plain.stdout)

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
        for key in ("components", "with_spec", "with_proof", "assured", "assurance", "errors", "gaps", "warnings"):
            self.assertIn(key, data)
        self.assertEqual(data["errors"], [])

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
            # Record opened Dec 2 at old commit c1 (stale) and finished Dec 2.
            write_audit(
                tmp,
                "2026-12-02-spec-fact-check-older-finish.toml",
                f'''component = "demo"
method = "spec-fact-check"
date = "2026-12-02"
title = "Finished Dec 2 at c1"
reviewed_commit = "{c1}"
reviewer = "alice"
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
            # Record opened Dec 1, closed and re-read at c2 on Dec 5 (fresh).
            write_audit(
                tmp,
                "2026-12-01-spec-fact-check-closed-later.toml",
                f'''component = "demo"
method = "spec-fact-check"
date = "2026-12-01"
title = "Opened Dec 1, finished Dec 5 at c2"
reviewed_commit = "{c2}"
reviewer = "bob"
reviewer_kind = "person"
independent = true
brief_sha256 = "not recorded"
started = "2026-12-01T10:00:00Z"
finished = "2026-12-05T09:00:00Z"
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


if __name__ == "__main__":
    unittest.main()
