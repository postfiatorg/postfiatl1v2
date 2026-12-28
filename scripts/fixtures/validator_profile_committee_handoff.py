"""Rotate the loopback route committee through its native checkpoint and control paths."""

import json
import subprocess


def handoff_step(
    step,
    ledger,
    owner,
    submit,
    rpc,
    committee_rpc,
    install,
    run,
    work,
    dirs,
    fixtures,
    fixture_tool,
):
    def primary(kind, certificate):
        transaction = {"operation": {"kind": kind, "certificate": certificate}}
        rpc(
            "mempool_submit_fastlane_primary",
            fastlane_primary_json=json.dumps(transaction, separators=(",", ":")),
        )

    if step == 1:
        votes = []
        for index in range(6):
            install(index, "checkpoint", "committee_keys.json")
            state = committee_rpc(index, "fastswap_checkpoint_status")
            if not state["drain_ready"] or not state["rotation_ready"]:
                raise ValueError(
                    f"validator {index} still has open FastLane obligations"
                )
            vote = state["vote"]
            if vote["validator_id"] != f"validator-{index}" or (
                votes and vote["checkpoint"] != votes[0]["checkpoint"]
            ):
                raise ValueError(f"validator {index} returned a different checkpoint")
            votes.append(vote)
        primary("anchor_checkpoint", {"votes": votes[:5]})
    elif step == 2:
        root = subprocess.check_output(
            [fixture_tool, "next-committee-root", dirs[0]], text=True
        ).strip()
        control = work / "committee-control.json"
        run(
            "fastswap-control-prepare",
            "--data-dir",
            dirs[0],
            "--kind",
            "activate-committee",
            "--epoch",
            2,
            "--committee-root",
            root,
            "--control-file",
            control,
        )
        votes = []
        for index in range(5):
            vote = work / f"committee-control-vote-{index}.json"
            run(
                "fastswap-control-vote-sign",
                "--data-dir",
                dirs[index],
                "--control-file",
                control,
                "--validator",
                f"validator-{index}",
                "--validator-key-file",
                fixtures / f"validator-{index}-checkpoint.json",
                "--vote-file",
                vote,
            )
            votes.append(str(vote))
        certificate = work / "committee-control-certificate.json"
        run(
            "fastswap-control-assemble",
            "--data-dir",
            dirs[0],
            "--control-file",
            control,
            "--vote-files",
            ",".join(votes),
            "--certificate-file",
            certificate,
        )
        primary("control", json.loads(certificate.read_text()))
    elif step == 3:
        domain = ledger["fastswap_committees"][-1]["domain"]
        route = next(
            row
            for row in ledger["pftl_uniswap_routes"]
            if row["route_id"] == "profile-checkpoint-route"
        )
        policy = route["ethereum_verification_policy"]
        submit(
            dict(
                operation="pftl_uniswap_route_bridge_policy_update",
                issuer=owner,
                route_id=route["route_id"],
                authority_epoch=domain["committee_epoch"],
                committee_root=bytes(domain["committee_root"]).hex(),
                minimum_confirmations=policy["minimum_confirmations"],
                handoff_controller_code_hash=bytes(
                    policy["handoff_controller_code_hash"]
                ).hex(),
                wrapped_navcoin_code_hash=bytes(
                    policy["wrapped_navcoin_code_hash"]
                ).hex(),
            )
        )
    else:
        raise ValueError("unknown committee transition")
