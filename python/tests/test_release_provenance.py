"""Offline release policy and provenance regressions. Only gh is simulated."""

import hashlib
import json
from pathlib import Path
import re
import runpy
import subprocess
import sys
from unittest.mock import Mock

import pytest
import yaml

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "scripts/verify-release-provenance"
WORKFLOW = ".github/workflows/release-build.yml"
REPO = "postfiatorg/postfiatl1v2"
URL = f"https://github.com/{REPO}"
REF = "refs/tags/v1.2.3"
COMMIT = "a1" * 20
OUTPUTS = sorted(["postfiat-node-linux-x86_64", "postfiat-node-linux-aarch64", "postfiat-units.tar",
                  "postfiat-docker-profiles.tar", "postfiat-cargo-sbom.cdx.json"])
MANIFESTS = ["build-manifest-linux-x86_64.txt", "build-manifest-linux-aarch64.txt"]
SUBJECTS = OUTPUTS + MANIFESTS + ["SHA256SUMS"]


def test_workflow_policy():
    workflow = yaml.safe_load((ROOT / WORKFLOW).read_text())
    read_only = {"contents": "read"}
    assert workflow["permissions"] == read_only
    jobs = workflow["jobs"]
    for name, job in jobs.items():
        assert "continue-on-error" not in job
        if name != "attest":
            assert job.get("permissions", read_only) == read_only
        for step in [job, *job.get("steps", [])]:
            action = step.get("uses")
            if action and action != "./.github/workflows/pft-lane-export-identity.yml":
                assert re.fullmatch(r"[\w./-]+@[0-9a-f]{40}", action), action

    signer = jobs["attest"]
    assert signer["permissions"] == {**read_only, "id-token": "write", "attestations": "write"}
    assert signer["if"] == "github.event_name == 'push' && startsWith(github.ref, 'refs/tags/v')"
    assert set(signer["needs"]) == {"source", "bundle"}
    source = jobs["source"]["steps"][-1]["run"]
    assert 'test "$GITHUB_REF_PROTECTED" = true' in source
    assert 'git merge-base --is-ancestor "$GITHUB_SHA" refs/remotes/origin/main' in source
    assert jobs["verify"]["needs"] == "attest"
    assert set(jobs["bundle"]["needs"]) == {"node", "replay", "lane-export-identity", "local-chains"}
    assert not any("actions/checkout@" in s.get("uses", "") for s in signer["steps"])
    action, = [step for step in signer["steps"] if step.get("uses", "").startswith("actions/attest-build-provenance@")]
    assert "if" not in action and "continue-on-error" not in action
    assert set(action["with"]["subject-path"].splitlines()) == {f"release/{name}" for name in SUBJECTS}
    steps = jobs["verify"]["steps"]
    verify, = [step for step in steps if step.get("run", "").startswith("scripts/verify-release-provenance release ")]
    assert "if" not in verify and "continue-on-error" not in verify
    upload, = [step for step in steps if step.get("with", {}).get("name") == "postfiat-release-verified"]
    assert steps.index(verify) < steps.index(upload) and "if" not in upload


def test_native_build_and_replay_policy():
    jobs = yaml.safe_load((ROOT / WORKFLOW).read_text())["jobs"]
    for name in ("node", "replay"):
        job = jobs[name]
        assert job["runs-on"] == "${{ matrix.runner }}"
        assert {row["arch"]: row["runner"] for row in job["strategy"]["matrix"]["include"]} == {
            "linux-x86_64": "ubuntu-24.04", "linux-aarch64": "ubuntu-24.04-arm"}
    assert jobs["node"]["strategy"]["matrix"]["build"] == ["candidate", "rebuild"]
    build, = [step for step in jobs["node"]["steps"] if "cargo build" in step.get("run", "")]
    assert re.fullmatch(r"rust:1\.95\.0-bookworm@sha256:[0-9a-f]{64}", build["env"]["BUILD_IMAGE"])
    assert build["env"]["CARGO_INCREMENTAL"] == "0"
    for flag in ("SOURCE_DATE_EPOCH", "cargo fetch --locked", "cargo build --frozen", "--network none"):
        assert flag in build["run"]
    replay, = [step for step in jobs["replay"]["steps"] if "scripts/release-replay-check" in step.get("run", "")]
    assert replay["env"]["ARCH"] == "${{ matrix.arch }}"
    assert 'cmp "$candidate" "builds/rebuild-$ARCH/$binary"' in replay["run"]
    assert 'scripts/release-replay-check "$candidate"' in replay["run"]


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def write_sums(directory):
    (directory / "SHA256SUMS").write_text("".join(f"{digest(directory / n)}  {n}\n" for n in OUTPUTS))


@pytest.fixture
def release(tmp_path, monkeypatch):
    for name in OUTPUTS + MANIFESTS:
        (tmp_path / name).write_bytes(name.encode())
    write_sums(tmp_path)
    (tmp_path / "provenance.json").write_text("{}")
    statement = {
        "_type": "https://in-toto.io/Statement/v1",
        "predicateType": "https://slsa.dev/provenance/v1",
        "subject": [{"name": n, "digest": {"sha256": digest(tmp_path / n)}} for n in SUBJECTS],
        "predicate": {
            "buildDefinition": {
                "buildType": "https://actions.github.io/buildtypes/workflow/v1",
                "externalParameters": {"workflow": {"path": WORKFLOW, "ref": REF, "repository": URL}},
                "internalParameters": {"github": {"event_name": "push"}},
                "resolvedDependencies": [{"uri": f"git+{URL}@{REF}", "digest": {"gitCommit": COMMIT}}],
            },
            "runDetails": {"builder": {"id": f"{URL}/{WORKFLOW}@{REF}"},
                           "metadata": {"invocationId": f"{URL}/actions/runs/123/attempts/1"}},
        },
    }
    gh = Mock(side_effect=lambda command: json.dumps([{"verificationResult": {"statement": statement}}]))
    monkeypatch.setattr(subprocess, "check_output", gh)
    monkeypatch.setattr(sys, "argv", [str(SCRIPT), str(tmp_path), "--commit", COMMIT, "--tag", "v1.2.3",
                                      "--trusted-root", "/trusted/root.jsonl"])
    return runpy.run_path(str(SCRIPT))["main"], gh, statement


def test_bundle_verification_policy(release, tmp_path):
    main, gh, _ = release
    assert main() == 0
    command, = gh.call_args.args
    assert command[:4] == ["gh", "attestation", "verify", str(tmp_path / "SHA256SUMS")]
    assert "--deny-self-hosted-runners" in command
    for flag, expected in {
        "--repo": REPO, "--signer-workflow": f"{REPO}/{WORKFLOW}",
        "--cert-oidc-issuer": "https://token.actions.githubusercontent.com",
        "--bundle": str(tmp_path / "provenance.json"), "--predicate-type": "https://slsa.dev/provenance/v1",
        "--source-ref": REF, "--source-digest": COMMIT, "--signer-digest": COMMIT,
        "--custom-trusted-root": "/trusted/root.jsonl",
    }.items():
        assert command[command.index(flag) + 1] == expected


@pytest.mark.parametrize("change", ["binary", "missing", "duplicate", "traversal", "symlink"])
def test_checksum_refusals_before_gh(release, tmp_path, change):
    main, gh, _ = release
    sums = tmp_path / "SHA256SUMS"
    lines = sums.read_bytes().splitlines(keepends=True)
    if change == "binary":
        (tmp_path / "postfiat-node-linux-aarch64").write_bytes(b"modified")
    elif change == "missing":
        sums.write_bytes(b"".join(lines[1:]))
    elif change == "duplicate":
        sums.write_bytes(sums.read_bytes() + lines[0])
    elif change == "traversal":
        sums.write_bytes(sums.read_bytes().replace(b"  postfiat-", b"  ../postfiat-"))
    else:
        sums.rename(tmp_path / "copy")
        sums.symlink_to("copy")
    assert main() == 1
    gh.assert_not_called()


@pytest.mark.parametrize("change", ["rehash", "environment", "name", "missing", "sums", "commit", "builder",
                                    "predicate", "signature", "empty"])
def test_attestation_refusals(release, tmp_path, change):
    main, gh, statement = release
    if change == "rehash":
        (tmp_path / "postfiat-node-linux-x86_64").write_bytes(b"replacement")
        write_sums(tmp_path)
    elif change == "environment":
        (tmp_path / MANIFESTS[0]).write_bytes(b"replacement")
    elif change == "name":
        statement["subject"][0]["name"] = "other"
    elif change == "missing":
        statement["subject"].pop()
    elif change == "sums":
        statement["subject"][-1]["digest"]["sha256"] = "0" * 64
    elif change == "commit":
        statement["predicate"]["buildDefinition"]["resolvedDependencies"][0]["digest"]["gitCommit"] = "0" * 40
    elif change == "builder":
        statement["predicate"]["runDetails"]["builder"]["id"] = "other"
    elif change == "predicate":
        statement["predicateType"] = "other"
    elif change == "signature":
        gh.side_effect = subprocess.CalledProcessError(1, "gh")
    else:
        gh.side_effect = lambda command: "[]"
    assert main() == 1
    gh.assert_called_once()


def test_installer_checks_exact_arch_subject(release, tmp_path):
    main, gh, statement = release
    name = "postfiat-node-linux-x86_64"
    candidate = tmp_path / name
    sys.argv.extend(["--candidate", str(candidate), "--sha256", digest(candidate), "--arch", "linux-x86_64"])
    assert main() == 0
    assert str(candidate) in gh.call_args.args[0]
    next(s for s in statement["subject"] if s["name"] == name)["digest"]["sha256"] = "11" * 32
    assert main() == 1
    candidate.write_bytes(b"different")
    assert main() == 1
    assert gh.call_count == 2


def test_first_install_rechecks_staged_bytes_and_never_overwrites(tmp_path):
    module = runpy.run_path(str(ROOT / "scripts/verify-release"))
    candidate, dest = tmp_path / "candidate", tmp_path / "node"
    candidate.write_bytes(b"verified")
    with pytest.raises(module["NotVerified"]):
        module["install_verified"](candidate, dest, "00" * 32)
    assert not dest.exists()
    module["install_verified"](candidate, dest, digest(candidate))
    assert dest.read_bytes() == b"verified" and dest.stat().st_mode & 0o111
    with pytest.raises(FileExistsError):
        module["install_verified"](candidate, dest, digest(candidate))
