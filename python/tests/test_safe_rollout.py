from __future__ import annotations

import argparse
import json
import os
import pwd
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import unittest
from pathlib import Path, PurePosixPath
from unittest.mock import patch

from postfiat_ops.safe_rollout import (
    _COMMITTEE_ROSTER_PROBE_PY,
    _committee_roster_remote_script,
    CopyEntry,
    InventoryEntry,
    SafetyError,
    STATE_SCHEMA,
    apply_next,
    build_diff,
    copy_entries,
    create_backup,
    fleet_convergence,
    rpc_tunnel_endpoints,
    next_validator,
    parse_inventory,
    preflight,
    query_vultr_inventory,
    reject_unsafe_cli_tokens,
    resume_backup_verification,
    rollout_order,
    validate_copy_entries,
    validate_diff,
    verify_remote_committee_rosters,
)


def completed(argv: list[str], stdout: str = "") -> subprocess.CompletedProcess[str]:
    return subprocess.CompletedProcess(argv, 0, stdout, "")


class FakeRunner:
    def __init__(
        self, remote_hash_output: str = "", two_user: frozenset[str] = frozenset()
    ) -> None:
        self.calls: list[tuple[list[str], str | None]] = []
        self.remote_hash_output = remote_hash_output
        self.two_user = two_user

    def run(self, argv, *, input_text=None, capture=True):
        args = list(argv)
        self.calls.append((args, input_text))
        if len(args) > 1 and args[1].endswith("/scripts/verify-release"):
            import hashlib
            digest = hashlib.sha256(Path(args[-1]).read_bytes()).hexdigest()
            return subprocess.CompletedProcess(args, 0, json.dumps({"verified": True, "binary_sha256": digest}))
        if args[0] == "scp" and "-r" in args:
            Path(args[-1]).mkdir(parents=True, exist_ok=False)
        if "snapshot-export-signed-finalized-checkpoint" in args:
            destination = Path(args[args.index("--snapshot-dir") + 1])
            destination.mkdir(parents=True, exist_ok=False)
            (destination / "snapshot.signed-manifest.json").write_text(
                '{"schema":"test"}\n', encoding="utf-8"
            )
        if "snapshot-import-signed-finalized-checkpoint" in args:
            destination = Path(args[args.index("--data-dir") + 1])
            destination.mkdir(parents=True, exist_ok=False)
            (destination / "chain_tip.json").write_text(
                '{"height":600,"block_hash":"tip-a","state_root":"root-a"}\n',
                encoding="utf-8",
            )
        if len(args) > 1 and args[1] == "status":
            return completed(
                args,
                json.dumps(
                    {
                        "block_height": 600,
                        "block_tip_hash": "tip-a",
                        "state_root": "root-a",
                    }
                ),
            )
        if "verify-finalized-checkpoint" in args:
            return completed(
                args,
                json.dumps(
                    {
                        "verified": True,
                        "verification_basis": "consensus-v2-finalized-checkpoint",
                        "consensus_v2_activation_height": 1,
                        "certificate_id": "certificate-a",
                    }
                ),
            )
        if args[0] == "ssh" and input_text and "validate-local-keys" in input_text:
            validator_id = f"validator-{int(args[3].rsplit('.', 1)[-1]) - 1}"
            return completed(
                args,
                json.dumps(
                    {
                        "schema": "postfiat-safe-rollout-committee-roster-v1",
                        "node_id": validator_id,
                        "signer_mode": (
                            "two-user" if validator_id in self.two_user else "key-file"
                        ),
                        "local_signer_valid": True,
                        "local_signer_matches_registry": True,
                        "registry_root": "registry-a",
                        "registry_validator_count": 6,
                        "registry_validator_ids": [
                            f"validator-{index}" for index in range(6)
                        ],
                    }
                ),
            )
        if args[0] == "ssh" and input_text and " status --data-dir " in input_text:
            return completed(
                args,
                json.dumps(
                    {
                        "block_height": 600,
                        "block_tip_hash": "tip-a",
                        "state_root": "root-a",
                        "mempool_pending": 0,
                    }
                ),
            )
        if args[0] == "ssh" and input_text and "sha256sum" in input_text:
            return completed(args, self.remote_hash_output)
        return completed(args)


class SafeRolloutTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary = tempfile.TemporaryDirectory()
        self.root = Path(self.temporary.name)
        self.release_id = "release-safe-1"
        self.stage = self.root / "stage"
        self.rootfs = self.stage / "rootfs"
        self.stage.mkdir()
        validators = []
        for index in range(6):
            validator = f"validator-{index}"
            validators.append({"validator_id": validator})
            targets = [
                f"/etc/postfiat/releases/{self.release_id}/{validator}.bindings.json",
                f"/etc/postfiat/releases/{self.release_id}/{validator}.rpc.env",
                f"/etc/postfiat/releases/{self.release_id}/{validator}.transport.env",
                f"/etc/systemd/system/postfiat-{validator}.service",
                f"/etc/systemd/system/postfiat-{validator}-rpc.service",
            ]
            for target in targets:
                self._write_target(target, f"{validator}:{target}\n")
            self._write_target(
                f"/etc/postfiat/releases/{self.release_id}/{validator}.bindings.json",
                json.dumps(
                    {
                        "schema": "postfiat.deployment_validator_bindings.v1",
                        "validators": [
                            {
                                "validator_id": validator,
                                "services": [
                                    {
                                        "service_id": "rpc",
                                        "service_unit_file": f"/etc/systemd/system/postfiat-{validator}-rpc.service",
                                        "environment_file": f"/etc/postfiat/releases/{self.release_id}/{validator}.rpc.env",
                                    },
                                    {
                                        "service_id": "transport",
                                        "service_unit_file": f"/etc/systemd/system/postfiat-{validator}.service",
                                        "environment_file": f"/etc/postfiat/releases/{self.release_id}/{validator}.transport.env",
                                    },
                                ],
                            }
                        ],
                    }
                ),
            )
        for name in [
            "deployment-manifest.json",
            "deployment.public.json",
            "topology.json",
            "swap.metadata.json",
            "private-egress.metadata.json",
        ]:
            self._write_target(f"/etc/postfiat/releases/{self.release_id}/{name}", name)
        self._write_target(
            f"/opt/postfiat/releases/{self.release_id}/postfiat-node", "binary"
        )
        self.stage_report = self.stage / "stage-report.json"
        self.stage_report.write_text(
            json.dumps(
                {
                    "schema": "postfiat.deployment_validator_unit_stage.v1",
                    "release_id": self.release_id,
                    "rootfs_dir": str(self.rootfs),
                    "validators": validators,
                }
            ),
            encoding="utf-8",
        )
        self.inventory = self.root / "fleet.txt"
        self.inventory.write_text(
            "\n".join(
                f"validator-{index} 192.0.2.{index + 1} p2p={26650 + index * 2} "
                f"rpc={27650 + index} region=ewr "
                f"vultr_instance=00000000-0000-0000-0000-00000000000{index}"
                for index in range(6)
            )
            + "\n",
            encoding="utf-8",
        )

    def tearDown(self) -> None:
        self.temporary.cleanup()

    def _write_target(self, target: str, value: str) -> None:
        path = self.rootfs.joinpath(*PurePosixPath(target).parts[1:])
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(value, encoding="utf-8")

    def test_rejects_every_delete_shape_and_root_destination(self) -> None:
        for token in ["--delete", "--delete-delay", "--delete-excluded", "host:/", "/"]:
            with self.subTest(token=token), self.assertRaises(SafetyError):
                reject_unsafe_cli_tokens(["preflight", token])

    def test_rejects_operator_destination_and_rsync_passthrough(self) -> None:
        for token in ["--destination=/tmp", "--target-root=/", "--rsync-arg=-a"]:
            with self.subTest(token=token), self.assertRaises(SafetyError):
                reject_unsafe_cli_tokens([token])

    def test_stage_derives_only_release_and_named_unit_targets(self) -> None:
        release, entries = copy_entries(self.stage_report, "validator-1")
        self.assertEqual(self.release_id, release)
        self.assertEqual(11, len(entries))
        self.assertIn(
            PurePosixPath("/etc/systemd/system/postfiat-validator-1.service"),
            {entry.target for entry in entries},
        )

    def test_non_allowlisted_target_is_a_hard_error(self) -> None:
        source = self.root / "payload"
        source.write_text("payload", encoding="utf-8")
        with self.assertRaises(SafetyError):
            validate_copy_entries(
                [CopyEntry(source, PurePosixPath("/etc/passwd"))],
                self.release_id,
                "validator-1",
            )

    def test_diff_reports_exact_create_update_unchanged_without_deletes(self) -> None:
        _, entries = copy_entries(self.stage_report, "validator-1")
        remote = {
            str(entries[0].target): None,
            str(entries[1].target): "wrong",
            str(entries[2].target): __import__("hashlib").sha256(
                entries[2].source.read_bytes()
            ).hexdigest(),
        }
        rows = build_diff(entries, remote)
        self.assertEqual("create", rows[0]["action"])
        self.assertEqual("update", rows[1]["action"])
        self.assertEqual("unchanged", rows[2]["action"])
        self.assertNotIn("delete", {row["action"] for row in rows})

    def test_diff_rejects_delete_and_paths_outside_plan(self) -> None:
        with self.assertRaises(SafetyError):
            validate_diff([{"action": "delete", "path": "/etc/passwd"}], {"/etc/passwd"})
        with self.assertRaises(SafetyError):
            validate_diff([{"action": "create", "path": "/etc/passwd"}], {"/allowed"})

    def test_inventory_requires_all_six_unique_instance_bindings(self) -> None:
        rows = parse_inventory(self.inventory)
        self.assertEqual(6, len(rows))
        broken = self.root / "broken.txt"
        broken.write_text(self.inventory.read_text(encoding="utf-8").replace(
            "validator-5", "validator-4", 1
        ), encoding="utf-8")
        with self.assertRaises(SafetyError):
            parse_inventory(broken)

    def test_state_machine_requires_preflight_backup_and_canary_prefix(self) -> None:
        state = {
            "schema": STATE_SCHEMA,
            "order": rollout_order("validator-1"),
            "applied": [],
            "preflight": {"verified": True},
            "backup": {"verified": False},
        }
        with self.assertRaises(SafetyError):
            next_validator(state)
        state["backup"]["verified"] = True
        self.assertEqual("validator-1", next_validator(state))
        state["applied"] = ["validator-0"]
        with self.assertRaises(SafetyError):
            next_validator(state)

    @patch("postfiat_ops.safe_rollout.time.sleep")
    @patch("postfiat_ops.safe_rollout._fleet_convergence_once")
    def test_fleet_convergence_retries_only_transient_reachability(
        self, mock_once, mock_sleep
    ) -> None:
        expected = {"verified": True, "validator_count": 6}
        mock_once.side_effect = [ConnectionRefusedError(), expected]
        self.assertEqual(expected, fleet_convergence([]))
        mock_sleep.assert_called_once_with(1.0)

        mock_once.reset_mock()
        mock_sleep.reset_mock()
        mock_once.side_effect = SafetyError("fleet ledger divergence")
        with self.assertRaisesRegex(SafetyError, "ledger divergence"):
            fleet_convergence([])
        mock_sleep.assert_not_called()

    def test_rpc_tunnel_endpoints_are_explicit_localhost_only(self) -> None:
        inventory = parse_inventory(self.inventory)
        self.assertEqual(
            {
                f"validator-{index}": ("127.0.0.1", 28650 + index)
                for index in range(6)
            },
            rpc_tunnel_endpoints(inventory, 28650),
        )
        self.assertIsNone(rpc_tunnel_endpoints(inventory, None))
        with self.assertRaisesRegex(SafetyError, "1024..65535"):
            rpc_tunnel_endpoints(inventory, 65531)

    def test_preflight_rejects_one_node_with_incomplete_committee_roster(self) -> None:
        class IncompleteRosterRunner(FakeRunner):
            def run(self, argv, *, input_text=None, capture=True):
                result = super().run(argv, input_text=input_text, capture=capture)
                args = list(argv)
                if (
                    args[0] == "ssh"
                    and input_text
                    and "validate-local-keys" in input_text
                    and args[3] == "root@192.0.2.1"
                ):
                    report = json.loads(result.stdout)
                    report["registry_validator_count"] = 1
                    return completed(args, json.dumps(report))
                return result

        inventory = parse_inventory(self.inventory)
        with self.assertRaisesRegex(
            SafetyError, "incomplete or invalid committee roster on validator-0"
        ):
            verify_remote_committee_rosters(
                IncompleteRosterRunner(), inventory, "root"
            )

        reports = verify_remote_committee_rosters(FakeRunner(), inventory, "root")
        self.assertEqual(6, len(reports))
        self.assertTrue(
            all(report["registry_validator_count"] == 6 for report in reports)
        )
        self.assertEqual({"registry-a"}, {report["registry_root"] for report in reports})

    def test_vultr_inventory_uses_ipv4_acl_path_and_restores_dns(self) -> None:
        row = parse_inventory(self.inventory)[0]
        api_key = self.root / "api-key"
        api_key.write_text("test-token\n", encoding="utf-8")
        records = [
            (2, 1, 6, "", ("192.0.2.10", 443)),
            (10, 1, 6, "", ("2001:db8::10", 443, 0, 0)),
        ]
        payload = json.dumps(
            {
                "instance": {
                    "id": row.instance_id,
                    "main_ip": row.host,
                    "region": row.region,
                    "status": "active",
                    "power_status": "running",
                }
            }
        ).encode()

        def urlopen(_request, timeout):
            self.assertEqual(15, timeout)
            resolved = __import__("socket").getaddrinfo("api.vultr.com", 443)
            self.assertEqual([2], [record[0] for record in resolved])
            return __import__("io").BytesIO(payload)

        with patch("postfiat_ops.safe_rollout.socket.getaddrinfo", return_value=records):
            original = __import__("socket").getaddrinfo
            with patch("postfiat_ops.safe_rollout.urllib.request.urlopen", side_effect=urlopen):
                verified = query_vultr_inventory([row], api_key)
            self.assertIs(original, __import__("socket").getaddrinfo)
        self.assertEqual("validator-0", verified[0]["validator_id"])

    def test_vultr_inventory_bounds_the_response_and_requires_an_instance_object(self) -> None:
        row = parse_inventory(self.inventory)[0]
        api_key = self.root / "api-key"
        api_key.write_text("test-token", encoding="utf-8")
        from postfiat_ops import safe_rollout

        def respond(payload: bytes):
            return patch(
                "postfiat_ops.safe_rollout.urllib.request.urlopen",
                return_value=__import__("io").BytesIO(payload),
            )

        oversized = b"{" + b" " * safe_rollout.VULTR_RESPONSE_MAX_BYTES + b"}"
        with respond(oversized), patch("postfiat_ops.safe_rollout.json.loads", wraps=json.loads) as loads:
            with self.assertRaisesRegex(SafetyError, "exceeded the byte limit"):
                query_vultr_inventory([row], api_key)
        loads.assert_not_called()
        with respond(b"[1, 2]"):
            with self.assertRaisesRegex(SafetyError, "did not contain an instance object"):
                query_vultr_inventory([row], api_key)
        with respond(b'{"instance": "not-an-object"}'):
            with self.assertRaisesRegex(SafetyError, "did not contain an instance object"):
                query_vultr_inventory([row], api_key)
        with respond(b"{not json"):
            with self.assertRaisesRegex(SafetyError, "was not valid JSON"):
                query_vultr_inventory([row], api_key)

    @patch("postfiat_ops.safe_rollout.query_vultr_inventory")
    @patch("postfiat_ops.safe_rollout.fleet_convergence")
    @patch("postfiat_ops.safe_rollout.remote_hashes")
    def test_preflight_is_read_only_and_writes_zero_deletion_plan(
        self, mock_remote_hashes, mock_convergence, mock_cloud
    ) -> None:
        mock_remote_hashes.return_value = {}
        mock_convergence.return_value = {"verified": True, "validator_count": 6}
        mock_cloud.return_value = [
            {"validator_id": f"validator-{index}"} for index in range(6)
        ]
        state_file = self.root / "rollout-state.json"
        args = argparse.Namespace(
            state_file=state_file,
            inventory_file=self.inventory,
            vultr_api_key_file=self.root / "api-key",
            stage_report=self.stage_report,
            canary_validator_id="validator-1",
            ssh_user="root",
        )
        state = preflight(args, FakeRunner())
        self.assertTrue(state["preflight"]["verified"])
        self.assertEqual(0, state["preflight"]["deletion_count"])
        self.assertEqual("validator-1", state["order"][0])
        self.assertEqual([], state["applied"])
        self.assertIsNone(state["rpc_tunnel_base_port"])

    def test_backup_is_mandatory_signed_and_verified_before_apply(self) -> None:
        state_file = self.root / "rollout-state.json"
        state_file.write_text(
            json.dumps(
                {
                    "schema": STATE_SCHEMA,
                    "release_id": self.release_id,
                    "stage_report": str(self.stage_report),
                    "stage_report_sha256": __import__("hashlib").sha256(
                        self.stage_report.read_bytes()
                    ).hexdigest(),
                    "inventory_file": str(self.inventory),
                    "inventory_file_sha256": __import__("hashlib").sha256(
                        self.inventory.read_bytes()
                    ).hexdigest(),
                    "ssh_user": "root",
                    "canary_validator_id": "validator-1",
                    "order": rollout_order("validator-1"),
                    "applied": [],
                    "preflight": {"verified": True},
                    "backup": {"verified": False},
                }
            ),
            encoding="utf-8",
        )
        publisher_private = self.root / "publisher.private.json"
        publisher_public = self.root / "publisher.public.json"
        publisher_private.write_text("private", encoding="utf-8")
        publisher_public.write_text("public", encoding="utf-8")
        args = argparse.Namespace(
            state_file=state_file,
            evidence_dir=self.root / "evidence",
            snapshot_publisher_key_file=publisher_private,
            snapshot_publisher_public_key_file=publisher_public,
        )
        runner = FakeRunner()
        state = create_backup(args, runner)
        self.assertTrue(state["backup"]["verified"])
        self.assertEqual("root-a", state["backup"]["state_root"])
        flattened = [argument for call, _ in runner.calls for argument in call]
        self.assertIn("snapshot-import-finalized-checkpoint", flattened)
        self.assertIn("snapshot-export-signed-finalized-checkpoint", flattened)
        self.assertIn("snapshot-import-signed-finalized-checkpoint", flattened)
        self.assertIn("verify-finalized-checkpoint", flattened)
        self.assertIn("status", flattened)
        remote_scripts = [
            script for call, script in runner.calls if call[0] == "ssh" and script
        ]
        self.assertEqual(1, len(remote_scripts))
        self.assertIn("systemctl show --property=MainPID", remote_scripts[0])
        self.assertIn('readlink -f "/proc/$active_pid/exe"', remote_scripts[0])
        self.assertIn(
            '"$active_binary" snapshot-export-finalized-checkpoint',
            remote_scripts[0],
        )
        self.assertIn(
            "mkdir /var/lib/postfiat/pre-rollout-snapshots/.release-safe-1-validator-1.lock",
            remote_scripts[0],
        )
        self.assertIn(
            "trap 'rmdir /var/lib/postfiat/pre-rollout-snapshots/.release-safe-1-validator-1.lock' EXIT",
            remote_scripts[0],
        )
        self.assertNotIn(
            f"/opt/postfiat/releases/{self.release_id}/postfiat-node",
            remote_scripts[0],
        )
        self.assertIn("snapshot-export-finalized-checkpoint", remote_scripts[0])
        self.assertEqual(
            "consensus-v2-finalized-checkpoint",
            state["backup"]["verification_basis"],
        )

    def test_backup_verification_can_resume_without_remote_mutation(self) -> None:
        state_file = self.root / "rollout-state.json"
        state_file.write_text(
            json.dumps(
                {
                    "schema": STATE_SCHEMA,
                    "release_id": self.release_id,
                    "stage_report": str(self.stage_report),
                    "stage_report_sha256": __import__("hashlib").sha256(
                        self.stage_report.read_bytes()
                    ).hexdigest(),
                    "inventory_file": str(self.inventory),
                    "inventory_file_sha256": __import__("hashlib").sha256(
                        self.inventory.read_bytes()
                    ).hexdigest(),
                    "ssh_user": "root",
                    "canary_validator_id": "validator-1",
                    "order": rollout_order("validator-1"),
                    "applied": [],
                    "preflight": {"verified": True},
                    "backup": {"verified": False},
                }
            ),
            encoding="utf-8",
        )
        evidence = self.root / "evidence"
        signed = evidence / "backup-signed"
        signed.mkdir(parents=True)
        (signed / "snapshot.signed-manifest.json").write_text(
            '{"schema":"test"}\n', encoding="utf-8"
        )
        publisher_public = self.root / "publisher.public.json"
        publisher_public.write_text("public", encoding="utf-8")
        args = argparse.Namespace(
            state_file=state_file,
            evidence_dir=evidence,
            snapshot_publisher_public_key_file=publisher_public,
        )
        runner = FakeRunner()
        state = resume_backup_verification(args, runner)
        self.assertTrue(state["backup"]["verified"])
        flattened = [argument for call, _ in runner.calls for argument in call]
        self.assertIn("snapshot-import-signed-finalized-checkpoint", flattened)
        self.assertIn("verify-finalized-checkpoint", flattened)
        self.assertIn("status", flattened)
        self.assertNotIn("snapshot-export-finalized-checkpoint", flattened)
        self.assertFalse(any(call[0] in {"ssh", "scp"} for call, _ in runner.calls))

    @patch("postfiat_ops.safe_rollout.fleet_convergence")
    @patch("postfiat_ops.safe_rollout.remote_hashes")
    def test_apply_next_selects_canary_and_never_invokes_rsync(
        self, mock_hashes, mock_convergence
    ) -> None:
        mock_hashes.return_value = {}
        mock_convergence.return_value = {"verified": True, "validator_count": 6}
        state_file = self.root / "rollout-state.json"
        state_file.write_text(
            json.dumps(
                {
                    "schema": STATE_SCHEMA,
                    "release_id": self.release_id,
                    "stage_report": str(self.stage_report),
                    "stage_report_sha256": __import__("hashlib").sha256(
                        self.stage_report.read_bytes()
                    ).hexdigest(),
                    "inventory_file": str(self.inventory),
                    "inventory_file_sha256": __import__("hashlib").sha256(
                        self.inventory.read_bytes()
                    ).hexdigest(),
                    "ssh_user": "root",
                    "canary_validator_id": "validator-1",
                    "order": rollout_order("validator-1"),
                    "applied": [],
                    "preflight": {"verified": True},
                    "backup": {"verified": True},
                }
            ),
            encoding="utf-8",
        )
        runner = FakeRunner()
        state = apply_next(argparse.Namespace(state_file=state_file), runner)
        self.assertEqual(["validator-1"], state["applied"])
        self.assertEqual(
            6,
            len(
                state["apply_reports"]["validator-1"]
                ["pre_mutation_committee_rosters"]
            ),
        )
        command_words = [word for call, _ in runner.calls for word in call]
        self.assertNotIn("rsync", command_words)
        self.assertFalse(any(word.startswith("--delete") for word in command_words))
        scp_destinations = [
            call[-1] for call, _ in runner.calls if call and call[0] == "scp" and "-r" not in call
        ]
        self.assertTrue(scp_destinations)
        self.assertTrue(
            all(destination.endswith(".incoming-safe-rollout") for destination in scp_destinations)
        )
        promotion_scripts = [
            script for call, script in runner.calls if call and call[0] == "ssh" and script and "mv -T" in script
        ]
        self.assertEqual(1, len(promotion_scripts))
        lifecycle_scripts = [
            script
            for call, script in runner.calls
            if call and call[0] == "ssh" and script and "storage-integrity-migrate-legacy" in script
        ]
        self.assertEqual(1, len(lifecycle_scripts))
        lifecycle = lifecycle_scripts[0]
        self.assertLess(lifecycle.index("systemctl stop"), lifecycle.index("storage-integrity-migrate-legacy"))
        self.assertIn("--offline-confirmed", lifecycle)
        self.assertIn("runuser -u postfiat --", lifecycle)
        self.assertIn("postfiat:postfiat:600", lifecycle)
        self.assertLess(lifecycle.index("storage-integrity-migrate-legacy"), lifecycle.index("verify-finalized-checkpoint"))
        self.assertLess(lifecycle.index("verify-finalized-checkpoint"), lifecycle.index("systemctl start"))
        self.assertNotIn("signer.service", lifecycle)

    def _enable_signer_for_validators(
        self,
        signer_validators: set[str],
        *,
        use_target_path: bool = False,
        stage_files: bool = True,
    ) -> None:
        report = json.loads(self.stage_report.read_text(encoding="utf-8"))
        for row in report["validators"]:
            validator = row["validator_id"]
            if validator not in signer_validators:
                row.pop("signer_unit_file", None)
                continue
            unit_target = f"/etc/systemd/system/postfiat-{validator}-signer.service"
            env_target = f"/etc/postfiat/releases/{self.release_id}/{validator}.signer.env"
            staged_unit = self.rootfs.joinpath(*PurePosixPath(unit_target).parts[1:])
            row["signer_unit_file"] = unit_target if use_target_path else str(staged_unit)
            if stage_files:
                self._write_target(unit_target, f"{validator}:signer-unit\n")
                self._write_target(env_target, f"{validator}:signer-env\n")
            binding_target = (
                f"/etc/postfiat/releases/{self.release_id}/{validator}.bindings.json"
            )
            binding = {
                "schema": "postfiat.deployment_validator_bindings.v1",
                "validators": [
                    {
                        "validator_id": validator,
                        "services": [
                            {
                                "service_id": "rpc",
                                "service_unit_file": f"/etc/systemd/system/postfiat-{validator}-rpc.service",
                                "environment_file": f"/etc/postfiat/releases/{self.release_id}/{validator}.rpc.env",
                            },
                            {
                                "service_id": "signer",
                                "service_unit_file": unit_target,
                                "environment_file": env_target,
                            },
                            {
                                "service_id": "transport",
                                "service_unit_file": f"/etc/systemd/system/postfiat-{validator}.service",
                                "environment_file": f"/etc/postfiat/releases/{self.release_id}/{validator}.transport.env",
                            },
                        ],
                    }
                ],
            }
            self._write_target(binding_target, json.dumps(binding))
        self.stage_report.write_text(json.dumps(report), encoding="utf-8")

    def _write_ready_state(
        self, state_file: Path, *, canary: str = "validator-1"
    ) -> None:
        state_file.write_text(
            json.dumps(
                {
                    "schema": STATE_SCHEMA,
                    "release_id": self.release_id,
                    "stage_report": str(self.stage_report),
                    "stage_report_sha256": __import__("hashlib").sha256(
                        self.stage_report.read_bytes()
                    ).hexdigest(),
                    "inventory_file": str(self.inventory),
                    "inventory_file_sha256": __import__("hashlib").sha256(
                        self.inventory.read_bytes()
                    ).hexdigest(),
                    "ssh_user": "root",
                    "canary_validator_id": canary,
                    "order": rollout_order(canary),
                    "applied": [],
                    "preflight": {"verified": True},
                    "backup": {"verified": True},
                }
            ),
            encoding="utf-8",
        )

    def test_copy_entries_stages_signer_unit_and_env_when_present(self) -> None:
        self._enable_signer_for_validators({"validator-1"})
        release, entries = copy_entries(self.stage_report, "validator-1")
        self.assertEqual(self.release_id, release)
        self.assertEqual(13, len(entries))
        targets = {entry.target for entry in entries}
        self.assertIn(
            PurePosixPath("/etc/systemd/system/postfiat-validator-1-signer.service"),
            targets,
        )
        self.assertIn(
            PurePosixPath(
                f"/etc/postfiat/releases/{self.release_id}/validator-1.signer.env"
            ),
            targets,
        )
        # Other validators without signer_unit_file keep the 11-entry key-file shape.
        _, key_file_entries = copy_entries(self.stage_report, "validator-0")
        self.assertEqual(11, len(key_file_entries))
        self.assertNotIn(
            PurePosixPath("/etc/systemd/system/postfiat-validator-0-signer.service"),
            {entry.target for entry in key_file_entries},
        )

    def test_copy_entries_accepts_target_path_and_empty_or_none_signer_unit_file(
        self,
    ) -> None:
        self._enable_signer_for_validators({"validator-1"}, use_target_path=True)
        _, entries = copy_entries(self.stage_report, "validator-1")
        self.assertEqual(13, len(entries))

        report = json.loads(self.stage_report.read_text(encoding="utf-8"))
        report["validators"][0]["signer_unit_file"] = None
        report["validators"][2]["signer_unit_file"] = ""
        self.stage_report.write_text(json.dumps(report), encoding="utf-8")
        self.assertEqual(11, len(copy_entries(self.stage_report, "validator-0")[1]))
        self.assertEqual(11, len(copy_entries(self.stage_report, "validator-2")[1]))

    def test_copy_entries_rejects_bad_signer_unit_file_and_missing_staged_files(
        self,
    ) -> None:
        bad_values = [
            f"{self.rootfs}/etc/systemd/system/postfiat-validator-2-signer.service",
            "/etc/systemd/system/postfiat-validator-2-signer.service",
            "/etc/systemd/system/postfiat-validator-1-extra.service",
            "etc/systemd/system/postfiat-validator-1-signer.service",
            f"{self.rootfs}/etc/systemd/system/../systemd/system/postfiat-validator-1-signer.service",
            123,
        ]
        for bad in bad_values:
            with self.subTest(bad=bad):
                report = json.loads(self.stage_report.read_text(encoding="utf-8"))
                report["validators"][1]["signer_unit_file"] = bad
                self.stage_report.write_text(json.dumps(report), encoding="utf-8")
                with self.assertRaises(SafetyError):
                    copy_entries(self.stage_report, "validator-1")

        # Missing signer unit or signer env file in rootfs fails closed.
        self._enable_signer_for_validators({"validator-1"}, stage_files=False)
        with self.assertRaisesRegex(SafetyError, "required staged file is missing"):
            copy_entries(self.stage_report, "validator-1")

        self._write_target(
            "/etc/systemd/system/postfiat-validator-1-signer.service", "unit\n"
        )
        with self.assertRaisesRegex(SafetyError, "required staged file is missing"):
            copy_entries(self.stage_report, "validator-1")

    def test_validate_copy_entries_allows_matching_signer_and_rejects_mismatches(
        self,
    ) -> None:
        source = self.root / "payload"
        source.write_text("payload", encoding="utf-8")
        signer_unit = PurePosixPath(
            "/etc/systemd/system/postfiat-validator-1-signer.service"
        )
        signer_env = PurePosixPath(
            f"/etc/postfiat/releases/{self.release_id}/validator-1.signer.env"
        )
        validate_copy_entries(
            [CopyEntry(source, signer_unit), CopyEntry(source, signer_env)],
            self.release_id,
            "validator-1",
        )
        with self.assertRaises(SafetyError):
            validate_copy_entries(
                [CopyEntry(source, signer_unit)],
                self.release_id,
                "validator-1",
                allow_signer_unit=False,
            )
        rejected_targets = [
            PurePosixPath("/etc/systemd/system/postfiat-validator-2-signer.service"),
            PurePosixPath("/etc/systemd/system/postfiat-validator-1-extra.service"),
            PurePosixPath(
                f"/etc/postfiat/releases/{self.release_id}/validator-2.signer.env"
            ),
            PurePosixPath(
                f"/etc/postfiat/releases/{self.release_id}/unexpected.env"
            ),
            PurePosixPath("/etc/postfiat/signer/validator-1.env"),
        ]
        for target in rejected_targets:
            with self.subTest(target=str(target)), self.assertRaises(SafetyError):
                validate_copy_entries(
                    [CopyEntry(source, target)],
                    self.release_id,
                    "validator-1",
                )

    @patch("postfiat_ops.safe_rollout.fleet_convergence")
    @patch("postfiat_ops.safe_rollout.remote_hashes")
    def test_apply_next_restarts_signer_before_transport_and_rpc(
        self, mock_hashes, mock_convergence
    ) -> None:
        mock_hashes.return_value = {}
        mock_convergence.return_value = {"verified": True, "validator_count": 6}
        self._enable_signer_for_validators({"validator-1"})
        state_file = self.root / "rollout-state.json"
        self._write_ready_state(state_file, canary="validator-1")
        runner = FakeRunner(two_user=frozenset({"validator-1"}))
        state = apply_next(argparse.Namespace(state_file=state_file), runner)
        self.assertEqual(["validator-1"], state["applied"])
        scp_destinations = [
            call[-1]
            for call, _ in runner.calls
            if call and call[0] == "scp" and "-r" not in call
        ]
        self.assertEqual(13, len(scp_destinations))
        self.assertIn(
            "root@192.0.2.2:/etc/systemd/system/postfiat-validator-1-signer.service.incoming-safe-rollout",
            scp_destinations,
        )
        self.assertIn(
            f"root@192.0.2.2:/etc/postfiat/releases/{self.release_id}/validator-1.signer.env.incoming-safe-rollout",
            scp_destinations,
        )
        lifecycle_scripts = [
            script
            for call, script in runner.calls
            if call
            and call[0] == "ssh"
            and script
            and "storage-integrity-migrate-legacy" in script
        ]
        self.assertEqual(1, len(lifecycle_scripts))
        lifecycle = lifecycle_scripts[0]
        self.assertIn(
            f"chmod 0644 /etc/postfiat/releases/{self.release_id}/* "
            "/etc/systemd/system/postfiat-validator-1-signer.service "
            "/etc/systemd/system/postfiat-validator-1.service "
            "/etc/systemd/system/postfiat-validator-1-rpc.service",
            lifecycle,
        )
        stop_nodes = lifecycle.index(
            "systemctl stop postfiat-validator-1-rpc.service postfiat-validator-1.service"
        )
        reload_idx = lifecycle.index("systemctl daemon-reload")
        stop_signer = lifecycle.index(
            "systemctl stop postfiat-validator-1-signer.service"
        )
        stop_signer_check = lifecycle.index(
            "! systemctl is-active --quiet postfiat-validator-1-signer.service"
        )
        migrate_idx = lifecycle.index("storage-integrity-migrate-legacy")
        checkpoint_idx = lifecycle.index("verify-finalized-checkpoint")
        enable_idx = lifecycle.index(
            "systemctl enable postfiat-validator-1-signer.service "
            "postfiat-validator-1.service postfiat-validator-1-rpc.service >/dev/null"
        )
        start_signer = lifecycle.index(
            "systemctl start postfiat-validator-1-signer.service"
        )
        signer_active = lifecycle.index(
            'test "$(systemctl is-active postfiat-validator-1-signer.service)" = active'
        )
        start_transport = lifecycle.index(
            "systemctl start postfiat-validator-1.service"
        )
        start_rpc = lifecycle.index(
            "systemctl start postfiat-validator-1-rpc.service"
        )
        transport_active = lifecycle.index(
            'test "$(systemctl is-active postfiat-validator-1.service)" = active'
        )
        rpc_active = lifecycle.index(
            'test "$(systemctl is-active postfiat-validator-1-rpc.service)" = active'
        )
        self.assertLess(stop_nodes, reload_idx)
        self.assertLess(reload_idx, stop_signer)
        self.assertLess(stop_signer, stop_signer_check)
        self.assertLess(stop_signer_check, migrate_idx)
        self.assertLess(migrate_idx, checkpoint_idx)
        self.assertLess(checkpoint_idx, enable_idx)
        self.assertLess(enable_idx, start_signer)
        self.assertLess(start_signer, signer_active)
        self.assertLess(signer_active, start_transport)
        self.assertLess(start_transport, start_rpc)
        self.assertLess(start_rpc, transport_active)
        self.assertLess(transport_active, rpc_active)

    @patch("postfiat_ops.safe_rollout.fleet_convergence")
    @patch("postfiat_ops.safe_rollout.remote_hashes")
    def test_apply_next_signer_start_failure_does_not_advance_state(
        self, mock_hashes, mock_convergence
    ) -> None:
        mock_hashes.return_value = {}
        mock_convergence.return_value = {"verified": True, "validator_count": 6}
        self._enable_signer_for_validators({"validator-1"})
        state_file = self.root / "rollout-state.json"
        self._write_ready_state(state_file, canary="validator-1")

        class FailingLifecycleRunner(FakeRunner):
            def run(self, argv, *, input_text=None, capture=True):
                if (
                    argv[0] == "ssh"
                    and input_text
                    and "systemctl start postfiat-validator-1-signer.service" in input_text
                ):
                    raise subprocess.CalledProcessError(1, list(argv))
                return super().run(argv, input_text=input_text, capture=capture)

        with self.assertRaises(subprocess.CalledProcessError):
            apply_next(
                argparse.Namespace(state_file=state_file),
                FailingLifecycleRunner(two_user=frozenset({"validator-1"})),
            )
        persisted = json.loads(state_file.read_text(encoding="utf-8"))
        self.assertEqual([], persisted["applied"])

    @patch("postfiat_ops.safe_rollout.query_vultr_inventory")
    @patch("postfiat_ops.safe_rollout.fleet_convergence")
    @patch("postfiat_ops.safe_rollout.remote_hashes")
    def test_mixed_stage_preflight_and_apply_next_handles_signer_and_key_file_hosts(
        self, mock_hashes, mock_convergence, mock_cloud
    ) -> None:
        mock_hashes.return_value = {}
        mock_convergence.return_value = {"verified": True, "validator_count": 6}
        mock_cloud.return_value = [
            {"validator_id": f"validator-{index}"} for index in range(6)
        ]
        # Mixed stage: validator-1 uses a separate signer; validator-0 stays key-file.
        self._enable_signer_for_validators({"validator-1"})
        state_file = self.root / "rollout-state.json"
        preflight_args = argparse.Namespace(
            state_file=state_file,
            inventory_file=self.inventory,
            vultr_api_key_file=self.root / "api-key",
            stage_report=self.stage_report,
            canary_validator_id="validator-1",
            ssh_user="root",
        )
        two_user = frozenset({"validator-1"})
        state = preflight(preflight_args, FakeRunner(two_user=two_user))
        self.assertEqual(13, len(state["preflight"]["diff"]["validator-1"]))
        self.assertEqual(11, len(state["preflight"]["diff"]["validator-0"]))

        state["backup"] = {"verified": True}
        state_file.write_text(json.dumps(state), encoding="utf-8")

        signer_runner = FakeRunner(two_user=two_user)
        state = apply_next(argparse.Namespace(state_file=state_file), signer_runner)
        self.assertEqual(["validator-1"], state["applied"])
        signer_lifecycle = next(
            script
            for call, script in signer_runner.calls
            if call[0] == "ssh"
            and script
            and "storage-integrity-migrate-legacy" in script
        )
        self.assertIn("systemctl start postfiat-validator-1-signer.service", signer_lifecycle)

        key_file_runner = FakeRunner(two_user=two_user)
        state = apply_next(argparse.Namespace(state_file=state_file), key_file_runner)
        self.assertEqual(["validator-1", "validator-0"], state["applied"])
        key_file_scp = [
            call[-1]
            for call, _ in key_file_runner.calls
            if call and call[0] == "scp" and "-r" not in call
        ]
        self.assertEqual(11, len(key_file_scp))
        key_file_lifecycle = next(
            script
            for call, script in key_file_runner.calls
            if call[0] == "ssh"
            and script
            and "storage-integrity-migrate-legacy" in script
        )
        self.assertNotIn("signer.service", key_file_lifecycle)
        self.assertIn("systemctl start postfiat-validator-0.service", key_file_lifecycle)

    def _assert_signer_shape_refused(
        self, runner: FakeRunner, pattern: str
    ) -> None:
        state_file = self.root / "rollout-state.json"
        args = argparse.Namespace(
            state_file=state_file,
            inventory_file=self.inventory,
            vultr_api_key_file=self.root / "api-key",
            stage_report=self.stage_report,
            canary_validator_id="validator-1",
            ssh_user="root",
        )
        with self.assertRaisesRegex(SafetyError, pattern):
            preflight(args, runner)
        self.assertFalse(state_file.exists())
        # A state written by an older preflight is refused before any mutation.
        self._write_ready_state(state_file, canary="validator-1")
        runner.calls.clear()
        with self.assertRaisesRegex(SafetyError, pattern):
            apply_next(argparse.Namespace(state_file=state_file), runner)
        self.assertFalse(any(call[0] == "scp" for call, _ in runner.calls))
        self.assertFalse(
            any(script and "systemctl stop" in script for _, script in runner.calls)
        )
        self.assertEqual(
            [], json.loads(state_file.read_text(encoding="utf-8"))["applied"]
        )

    @patch("postfiat_ops.safe_rollout.query_vultr_inventory")
    @patch("postfiat_ops.safe_rollout.fleet_convergence")
    @patch("postfiat_ops.safe_rollout.remote_hashes")
    def test_two_user_row_on_key_file_host_is_refused(
        self, mock_hashes, mock_convergence, mock_cloud
    ) -> None:
        mock_hashes.return_value = {}
        mock_convergence.return_value = {"verified": True, "validator_count": 6}
        mock_cloud.return_value = [
            {"validator_id": f"validator-{index}"} for index in range(6)
        ]
        # The runbook's default stage on the live key-file fleet.
        self._enable_signer_for_validators({"validator-1"})
        self._assert_signer_shape_refused(
            FakeRunner(), "validator-1.*two-user.*key-file"
        )

    @patch("postfiat_ops.safe_rollout.query_vultr_inventory")
    @patch("postfiat_ops.safe_rollout.fleet_convergence")
    @patch("postfiat_ops.safe_rollout.remote_hashes")
    def test_key_file_row_on_two_user_host_is_refused(
        self, mock_hashes, mock_convergence, mock_cloud
    ) -> None:
        mock_hashes.return_value = {}
        mock_convergence.return_value = {"verified": True, "validator_count": 6}
        mock_cloud.return_value = [
            {"validator_id": f"validator-{index}"} for index in range(6)
        ]
        self._assert_signer_shape_refused(
            FakeRunner(two_user=frozenset({"validator-1"})),
            "validator-1.*key-file.*two-user",
        )

    @patch("postfiat_ops.safe_rollout.query_vultr_inventory")
    @patch("postfiat_ops.safe_rollout.fleet_convergence")
    @patch("postfiat_ops.safe_rollout.remote_hashes")
    def test_matching_signer_shapes_pass_preflight(
        self, mock_hashes, mock_convergence, mock_cloud
    ) -> None:
        mock_hashes.return_value = {}
        mock_convergence.return_value = {"verified": True, "validator_count": 6}
        mock_cloud.return_value = [
            {"validator_id": f"validator-{index}"} for index in range(6)
        ]
        for two_user in (frozenset(), frozenset({"validator-1", "validator-4"})):
            with self.subTest(two_user=sorted(two_user)):
                self._enable_signer_for_validators(set(two_user))
                state_file = self.root / f"state-{len(two_user)}.json"
                args = argparse.Namespace(
                    state_file=state_file,
                    inventory_file=self.inventory,
                    vultr_api_key_file=self.root / "api-key",
                    stage_report=self.stage_report,
                    canary_validator_id="validator-1",
                    ssh_user="root",
                )
                state = preflight(args, FakeRunner(two_user=two_user))
                self.assertEqual(
                    {
                        f"validator-{index}": (
                            "two-user"
                            if f"validator-{index}" in two_user
                            else "key-file"
                        )
                        for index in range(6)
                    },
                    {
                        roster["node_id"]: roster["signer_mode"]
                        for roster in state["preflight"]["committee_rosters"]
                    },
                )


class _FakeSignerServer:
    """Minimal AF_UNIX server speaking the validator_signer describe wire frame."""

    def __init__(self, socket_path: Path, response: dict) -> None:
        self.socket_path = socket_path
        self.response = response
        self.requests: list[dict] = []
        self._stop = threading.Event()
        self._sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self._sock.bind(str(socket_path))
        os.chmod(socket_path, 0o660)
        self._sock.listen(5)
        self._sock.settimeout(0.05)
        self._thread = threading.Thread(target=self._serve, daemon=True)
        self._thread.start()

    def _serve(self) -> None:
        while not self._stop.is_set():
            try:
                conn, _ = self._sock.accept()
            except socket.timeout:
                continue
            except OSError:
                break
            with conn:
                conn.settimeout(2.0)
                hdr = b""
                while len(hdr) < 4:
                    chunk = conn.recv(4 - len(hdr))
                    if not chunk:
                        break
                    hdr += chunk
                if len(hdr) != 4:
                    continue
                length = struct.unpack(">I", hdr)[0]
                body = b""
                while len(body) < length:
                    chunk = conn.recv(length - len(body))
                    if not chunk:
                        break
                    body += chunk
                self.requests.append(json.loads(body.decode("utf-8")))
                payload = json.dumps(self.response).encode("utf-8")
                conn.sendall(struct.pack(">I", len(payload)) + payload)

    def close(self) -> None:
        self._stop.set()
        try:
            self._sock.close()
        except OSError:
            pass
        self._thread.join(timeout=2.0)


class CommitteeRosterProbeTests(unittest.TestCase):
    PRIVATE_KEY_SENTINEL = "deadbeef-secret-private-key-never-emit"

    def setUp(self) -> None:
        self.temporary = tempfile.TemporaryDirectory(prefix="pf-roster-")
        self.root = Path(self.temporary.name)
        self.servers: list[_FakeSignerServer] = []
        self.current_user = pwd.getpwuid(os.getuid()).pw_name
        self.current_uid = os.getuid()
        self.bin_dir = self.root / "bin"
        self.bin_dir.mkdir()
        self.fake_node = self.bin_dir / "postfiat-node"
        self._write_fake_node()
        self.fake_runuser = self.bin_dir / "runuser"
        self._write_fake_runuser()
        self.inventory_file = self.root / "fleet.txt"
        self.inventory_file.write_text(
            "\n".join(
                f"validator-{index} 192.0.2.{index + 1} p2p={26650 + index * 2} "
                f"rpc={27650 + index} region=ewr "
                f"vultr_instance=00000000-0000-0000-0000-00000000000{index}"
                for index in range(6)
            )
            + "\n",
            encoding="utf-8",
        )
        self.inventory = parse_inventory(self.inventory_file)

    def tearDown(self) -> None:
        for server in self.servers:
            server.close()
        self.temporary.cleanup()

    def _write_fake_node(self) -> None:
        script = f"""#!{sys.executable}
import json
import pathlib
import sys

args = sys.argv[1:]
cmd = args[0]
data_dir = pathlib.Path(args[args.index('--data-dir') + 1])

if cmd == 'rpc':
    method = args[args.index('--method') + 1]
    if method != 'validators':
        raise SystemExit(f'unexpected rpc method: {{method}}')
    registry = json.loads((data_dir / 'validator_registry.json').read_text(encoding='utf-8'))
    print(json.dumps({{'ok': True, 'result': registry}}))
elif cmd == 'status':
    node_state = json.loads((data_dir / 'node_state.json').read_text(encoding='utf-8'))
    print(json.dumps({{'node_id': node_state['node_id'], 'block_height': 600}}))
elif cmd == 'validate-local-keys':
    key_path = data_dir / 'validator_keys.json'
    if not key_path.is_file():
        raise SystemExit('validator_keys.json missing in data_dir')
    node_state = json.loads((data_dir / 'node_state.json').read_text(encoding='utf-8'))
    keys = json.loads(key_path.read_text(encoding='utf-8')).get('validators', [])
    mode_ok = (key_path.stat().st_mode & 0o777) == 0o600
    print(json.dumps({{
        'schema': 'postfiat-local-key-validation-v1',
        'node_id': node_state['node_id'],
        'validator_keys_valid': True,
        'validator_key_permissions_valid': mode_ok,
        'validator_key_count': len(keys),
        'required_validator_count': 1,
    }}))
else:
    raise SystemExit(f'unexpected subcommand: {{cmd}}')
"""
        self.fake_node.write_text(script, encoding="utf-8")
        os.chmod(self.fake_node, 0o755)

    def _write_fake_runuser(self) -> None:
        # Validates the exact `runuser -u postfiat -- <python> -c <code> <socket>` shape
        # and executes the Python snippet as the test user against the local AF_UNIX socket.
        script = f"""#!{sys.executable}
import os
import sys

args = sys.argv[1:]
if len(args) < 4 or args[0] != '-u' or args[2] != '--':
    raise SystemExit(f'unexpected runuser args: {{args!r}}')
os.execv(args[3], args[3:])
"""
        self.fake_runuser.write_text(script, encoding="utf-8")
        os.chmod(self.fake_runuser, 0o755)

    def _registry_payload(self, registry_root: str = "registry-root-1") -> dict:
        return {
            "schema": "postfiat-validators-v1",
            "registry_root": registry_root,
            "validator_count": 6,
            "validators": [
                {
                    "node_id": f"validator-{index}",
                    "algorithm_id": "ml-dsa-65",
                    "public_key_hex": f"pub-validator-{index}",
                }
                for index in range(6)
            ],
        }

    def _setup_host(
        self,
        validator_id: str,
        *,
        mode: str,
        key_public_hex: str | None = None,
        describe_public_hex: str | None = None,
        describe_override: dict | None = None,
        signer_active: int | None = None,
        signer_pid: int = 4242,
        signer_binary_ok: int = 1,
        registry_root: str = "registry-root-1",
        status_node_id: str | None = None,
    ) -> dict[str, object]:
        host_root = self.root / validator_id
        data_dir = host_root / "data"
        signer_dir = host_root / "signer"
        run_dir = host_root / "run"
        data_dir.mkdir(parents=True)
        run_dir.mkdir(parents=True)
        (data_dir / "node_state.json").write_text(
            json.dumps({"node_id": status_node_id or validator_id}),
            encoding="utf-8",
        )
        (data_dir / "validator_registry.json").write_text(
            json.dumps(self._registry_payload(registry_root)),
            encoding="utf-8",
        )
        pub_hex = key_public_hex or f"pub-{validator_id}"
        key_payload = {
            "validators": [
                {
                    "node_id": validator_id,
                    "algorithm_id": "ml-dsa-65",
                    "public_key_hex": pub_hex,
                    "private_key_hex": f"{self.PRIVATE_KEY_SENTINEL}-{validator_id}",
                }
            ]
        }
        signer_socket = run_dir / "signer.sock"
        server = None

        if mode in {"key-file", "both"}:
            data_key = data_dir / "validator_keys.json"
            data_key.write_text(json.dumps(key_payload), encoding="utf-8")
            os.chmod(data_key, 0o600)

        if mode in {"two-user", "both"}:
            signer_dir.mkdir(parents=True)
            os.chmod(signer_dir, 0o700)
            signer_key = signer_dir / "validator_keys.json"
            signer_key.write_text(json.dumps(key_payload), encoding="utf-8")
            os.chmod(signer_key, 0o600)
            desc_pub = describe_public_hex or pub_hex
            response = describe_override if describe_override is not None else {
                "schema": "postfiat.validator_signer.response.v1",
                "ok": True,
                "describe": {
                    "uid": self.current_uid,
                    "pid": signer_pid,
                    "vote_keys": [
                        {
                            "node_id": validator_id,
                            "algorithm_id": "ml-dsa-65",
                            "public_key_hex": desc_pub,
                        }
                    ],
                    "proposal_keys": [
                        {
                            "node_id": validator_id,
                            "algorithm_id": "ml-dsa-65",
                            "public_key_hex": desc_pub,
                        }
                    ],
                    "durable_double_sign_protection": True,
                    "fastpay_entries": 3,
                    "highest_signed_height": 600,
                },
            }
            server = _FakeSignerServer(signer_socket, response)
            self.servers.append(server)

        active_flag = (
            signer_active
            if signer_active is not None
            else (1 if mode in {"two-user", "both"} else 0)
        )
        return {
            "validator_id": validator_id,
            "data_dir": data_dir,
            "signer_dir": signer_dir,
            "signer_socket": signer_socket,
            "signer_active": active_flag,
            "signer_pid": signer_pid if active_flag else 0,
            "signer_binary_ok": signer_binary_ok if active_flag else 0,
            "server": server,
        }

    def _run_probe(self, host: dict[str, object]) -> subprocess.CompletedProcess[str]:
        env = dict(os.environ)
        env["PATH"] = f"{self.bin_dir}{os.pathsep}{env.get('PATH', '')}"
        result = subprocess.run(
            [
                sys.executable,
                "-c",
                _COMMITTEE_ROSTER_PROBE_PY,
                str(self.fake_node),
                str(host["data_dir"]),
                str(host["signer_dir"]),
                str(host["signer_socket"]),
                str(host["validator_id"]),
                "6",
                str(host["signer_active"]),
                str(host["signer_pid"]),
                str(host["signer_binary_ok"]),
                self.current_user,
                "postfiat",
            ],
            check=True,
            capture_output=True,
            text=True,
            env=env,
        )
        self.assertNotIn(self.PRIVATE_KEY_SENTINEL, result.stdout)
        self.assertNotIn(self.PRIVATE_KEY_SENTINEL, result.stderr)
        return result

    def _make_fleet_runner(self, hosts: dict[str, dict[str, object]]):
        test_case = self

        class ProbeFleetRunner:
            def run(self, argv, *, input_text=None, capture=True):
                args = list(argv)
                test_case.assertEqual("ssh", args[0])
                test_case.assertIsNotNone(input_text)
                test_case.assertIn("validate-local-keys", input_text)
                validator_id = f"validator-{int(args[3].rsplit('.', 1)[-1]) - 1}"
                proc = test_case._run_probe(hosts[validator_id])
                return completed(args, proc.stdout)

        return ProbeFleetRunner()

    def test_remote_script_checks_signer_service_paths_and_users(self) -> None:
        script = _committee_roster_remote_script("validator-3", 6)
        self.assertIn("postfiat-validator-3.service", script)
        self.assertIn("postfiat-validator-3-signer.service", script)
        self.assertIn("/var/lib/postfiat/validator-3", script)
        self.assertIn("/var/lib/postfiat-signer/validator-3", script)
        self.assertIn("/run/postfiat-signer/validator-3/signer.sock", script)
        self.assertIn("postfiat-signer postfiat", script)
        self.assertIn("validate-local-keys", script)
        self.assertIn("runuser", script)

    def test_probe_accepts_key_file_host(self) -> None:
        host = self._setup_host("validator-0", mode="key-file")
        report = json.loads(self._run_probe(host).stdout)
        self.assertEqual("key-file", report["signer_mode"])
        self.assertTrue(report["local_signer_valid"])
        self.assertTrue(report["local_signer_matches_registry"])
        self.assertEqual("registry-root-1", report["registry_root"])

    def test_probe_accepts_already_migrated_two_user_host(self) -> None:
        host = self._setup_host("validator-1", mode="two-user")
        report = json.loads(self._run_probe(host).stdout)
        self.assertEqual("two-user", report["signer_mode"])
        self.assertTrue(report["local_signer_valid"])
        self.assertTrue(report["local_signer_matches_registry"])
        self.assertEqual("registry-root-1", report["registry_root"])
        server = host["server"]
        self.assertIsNotNone(server)
        self.assertEqual(
            [{"schema": "postfiat.validator_signer.request.v1", "method": "describe"}],
            server.requests,
        )

    def test_verify_remote_committee_rosters_supports_mixed_fleet(self) -> None:
        hosts = {
            f"validator-{index}": self._setup_host(
                f"validator-{index}",
                mode="two-user" if index % 2 == 1 else "key-file",
            )
            for index in range(6)
        }
        reports = verify_remote_committee_rosters(
            self._make_fleet_runner(hosts), self.inventory, "root"
        )
        self.assertEqual(6, len(reports))
        self.assertEqual(
            ["key-file", "two-user", "key-file", "two-user", "key-file", "two-user"],
            [report["signer_mode"] for report in reports],
        )
        self.assertEqual(
            {"registry-root-1"}, {report["registry_root"] for report in reports}
        )

    def test_verify_remote_committee_rosters_fails_closed_when_neither_key_exists(
        self,
    ) -> None:
        hosts = {
            f"validator-{index}": self._setup_host(
                f"validator-{index}",
                mode="missing" if index == 2 else "two-user",
            )
            for index in range(6)
        }
        with self.assertRaisesRegex(
            SafetyError,
            "incomplete or invalid committee roster on validator-2.*neither data-dir nor signer-dir",
        ):
            verify_remote_committee_rosters(
                self._make_fleet_runner(hosts), self.inventory, "root"
            )

    def test_verify_remote_committee_rosters_fails_closed_when_both_key_files_exist(
        self,
    ) -> None:
        hosts = {
            f"validator-{index}": self._setup_host(
                f"validator-{index}",
                mode="both" if index == 1 else "two-user",
            )
            for index in range(6)
        }
        with self.assertRaisesRegex(
            SafetyError,
            "incomplete or invalid committee roster on validator-1.*both data-dir and signer-dir",
        ) as ctx:
            verify_remote_committee_rosters(
                self._make_fleet_runner(hosts), self.inventory, "root"
            )
        self.assertNotIn(self.PRIVATE_KEY_SENTINEL, str(ctx.exception))

    def test_two_user_host_fails_closed_on_nested_stray_data_dir_key(self) -> None:
        host = self._setup_host("validator-1", mode="two-user")
        nested = Path(host["data_dir"]) / "node"
        nested.mkdir()
        (nested / "validator_keys.json").write_text("{}", encoding="utf-8")
        report = json.loads(self._run_probe(host).stdout)
        self.assertEqual("ambiguous", report["signer_mode"])
        self.assertFalse(report["local_signer_valid"])
        self.assertFalse(report["local_signer_matches_registry"])

    def test_key_file_host_fails_closed_when_signer_service_is_active(self) -> None:
        host = self._setup_host("validator-0", mode="key-file", signer_active=1)
        report = json.loads(self._run_probe(host).stdout)
        self.assertEqual("ambiguous", report["signer_mode"])
        self.assertFalse(report["local_signer_valid"])
        self.assertIn("signer service is active", report["signer_check_error"])

    def test_two_user_host_fails_closed_on_registry_mismatch(self) -> None:
        hosts = {
            f"validator-{index}": self._setup_host(
                f"validator-{index}",
                mode="two-user",
                key_public_hex="pub-wrong-key" if index == 4 else None,
            )
            for index in range(6)
        }
        with self.assertRaisesRegex(
            SafetyError,
            "incomplete or invalid committee roster on validator-4.*does not match active validator registry",
        ):
            verify_remote_committee_rosters(
                self._make_fleet_runner(hosts), self.inventory, "root"
            )

    def test_two_user_host_fails_closed_on_live_signer_describe_mismatch_and_bad_permissions(
        self,
    ) -> None:
        # Live signer holds a different key than the on-disk signer key file.
        stale = self._setup_host(
            "validator-1", mode="two-user", describe_public_hex="pub-stale-in-memory"
        )
        stale_report = json.loads(self._run_probe(stale).stdout)
        self.assertFalse(stale_report["local_signer_valid"])
        self.assertFalse(stale_report["local_signer_matches_registry"])

        # Signer service inactive.
        inactive = self._setup_host("validator-2", mode="two-user", signer_active=0)
        inactive_report = json.loads(self._run_probe(inactive).stdout)
        self.assertFalse(inactive_report["local_signer_valid"])
        self.assertIn("not active", inactive_report["signer_check_error"])

        # Bad key file permissions (0644 instead of 0600).
        bad_mode = self._setup_host("validator-3", mode="two-user")
        os.chmod(Path(bad_mode["signer_dir"]) / "validator_keys.json", 0o644)
        bad_mode_report = json.loads(self._run_probe(bad_mode).stdout)
        self.assertFalse(bad_mode_report["local_signer_valid"])
        self.assertIn("permissions/ownership invalid", bad_mode_report["signer_check_error"])

        # Signer refuses peer or lacks durable double-sign protection.
        no_guard = self._setup_host(
            "validator-4",
            mode="two-user",
            describe_override={
                "schema": "postfiat.validator_signer.response.v1",
                "ok": True,
                "describe": {
                    "uid": self.current_uid,
                    "pid": 4242,
                    "vote_keys": [
                        {
                            "node_id": "validator-4",
                            "algorithm_id": "ml-dsa-65",
                            "public_key_hex": "pub-validator-4",
                        }
                    ],
                    "proposal_keys": [
                        {
                            "node_id": "validator-4",
                            "algorithm_id": "ml-dsa-65",
                            "public_key_hex": "pub-validator-4",
                        }
                    ],
                    "durable_double_sign_protection": False,
                },
            },
        )
        no_guard_report = json.loads(self._run_probe(no_guard).stdout)
        self.assertFalse(no_guard_report["local_signer_valid"])
        self.assertFalse(no_guard_report["local_signer_matches_registry"])

        # Data-dir node_id mismatch.
        wrong_node = self._setup_host(
            "validator-5", mode="two-user", status_node_id="validator-0"
        )
        wrong_node_report = json.loads(self._run_probe(wrong_node).stdout)
        self.assertFalse(wrong_node_report["local_signer_valid"])
        self.assertIn("node_id", wrong_node_report["signer_check_error"])

    def test_key_file_host_fails_closed_on_registry_mismatch(self) -> None:
        host = self._setup_host(
            "validator-0", mode="key-file", key_public_hex="pub-wrong-key"
        )
        report = json.loads(self._run_probe(host).stdout)
        self.assertEqual("key-file", report["signer_mode"])
        self.assertTrue(report["local_signer_valid"])
        self.assertFalse(report["local_signer_matches_registry"])


if __name__ == "__main__":
    unittest.main()
