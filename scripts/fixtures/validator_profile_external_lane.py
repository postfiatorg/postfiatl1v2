"""Observe and certify one loopback Base receipt with five independent signers."""

import json
from pathlib import Path
from tempfile import TemporaryDirectory
from .validator_profile_ethereum_source import receipt_source, word


def release_operation(run, dirs, fixtures, work, owner):
    from eth_hash.auto import keccak

    amount = 100000
    recipient = owner.encode()
    holder = bytes.fromhex("11" * 20)
    lock = bytes.fromhex("1a" * 20)
    token = bytes.fromhex("2b" * 20)
    data = word(64) + word(amount) + word(len(recipient)) + recipient
    data += bytes(-len(data) % 32)
    logs = [
        [
            lock,
            [
                keccak(b"Locked(uint64,address,bytes32,bytes,uint64)"),
                word(7),
                holder.rjust(32, b"\0"),
                keccak(recipient),
            ],
            data,
        ],
        [
            token,
            [
                keccak(b"Transfer(address,address,uint256)"),
                holder.rjust(32, b"\0"),
                lock.rjust(32, b"\0"),
            ],
            word(amount),
        ],
    ]
    cp = work / "external-checkpoint.json"
    cert = work / "external-certificate.json"
    operation = work / "external-release.json"
    with receipt_source(logs, {lock: b"local-lock", token: b"local-token"}, 1000) as (
        url,
        tx,
    ):
        run(
            "external-lane-checkpoint-observe",
            "--data-dir",
            dirs[0],
            "--base-rpc",
            url,
            "--lane-id",
            "base-erc20",
            "--block-number",
            1000,
            "--checkpoint-file",
            cp,
        )
        votes = []
        for i in range(5):
            vote = work / f"checkpoint-vote-{i}.json"
            run(
                "external-lane-checkpoint-sign",
                "--data-dir",
                dirs[i],
                "--base-rpc",
                url,
                "--validator",
                f"validator-{i}",
                "--validator-key-file",
                fixtures / f"validator-{i}-checkpoint.json",
                "--checkpoint-file",
                cp,
                "--vote-file",
                vote,
            )
            votes.append(str(vote))

        def require_refusal(code, *command):
            try:
                run(*command)
            except RuntimeError as error:
                if code not in str(error):
                    raise
            else:
                raise ValueError(f"expected {code}")

        with TemporaryDirectory(dir=work) as key_dir:
            legacy = Path(key_dir) / "checkpoint-legacy-key.json"
            run(
                "operator-onboarding-keygen",
                "--validator-id",
                "validator-0",
                "--master-key-file",
                Path(key_dir) / "checkpoint-legacy-master.json",
                "--validator-key-file",
                legacy,
            )
            for key in [
                legacy,
                fixtures / "validator-0-active.json",
                fixtures / "validator-0-link.json",
            ]:
                require_refusal(
                    "checkpoint_signing_key_mismatch",
                    "external-lane-checkpoint-sign",
                    "--data-dir",
                    dirs[0],
                    "--base-rpc",
                    url,
                    "--validator",
                    "validator-0",
                    "--validator-key-file",
                    key,
                    "--checkpoint-file",
                    cp,
                    "--vote-file",
                    work / "unused-checkpoint-vote.json",
                )
        for code, subset in [
            ("checkpoint_votes_below_quorum", votes[:4]),
            ("checkpoint_vote_duplicate", [votes[0], *votes[:4]]),
        ]:
            require_refusal(
                code,
                "external-lane-checkpoint-assemble",
                "--data-dir",
                dirs[5],
                "--checkpoint-file",
                cp,
                "--vote-files",
                ",".join(subset),
                "--certificate-file",
                work / "unused-checkpoint-certificate.json",
            )
        print(
            "Checkpoint refused the legacy key, voting key, link key, four votes and a repeated signer",
            flush=True,
        )
        run(
            "external-lane-checkpoint-assemble",
            "--data-dir",
            dirs[5],
            "--checkpoint-file",
            cp,
            "--vote-files",
            ",".join(votes),
            "--certificate-file",
            cert,
        )
        run(
            "external-lane-lock-proof",
            "--data-dir",
            dirs[5],
            "--base-rpc",
            url,
            "--lane-id",
            "base-erc20",
            "--transaction-hash",
            tx,
            "--certificate-file",
            cert,
            "--submitter",
            owner,
            "--operation-file",
            operation,
        )
    signed = json.loads(cert.read_text())
    votes = signed["votes"]
    if len(votes) != 5 or any(len(v["signature"]) != 4627 for v in votes):
        raise ValueError("unexpected checkpoint signer count or signature width")
    print("Base receipt verified with five ML-DSA-87 committee votes", flush=True)
    return json.loads(operation.read_text())
