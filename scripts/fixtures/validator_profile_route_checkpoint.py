"""Certify route receipts from a loopback Ethereum source using the active committee."""

import hashlib
import json

from eth_abi import encode
from eth_hash.auto import keccak

from .validator_profile_ethereum_source import receipt_source

CONTROLLER_CODE = b"local-route-controller"
WRAPPED_CODE = b"local-route-token"


def certified_event(run, dirs, fixtures, work, route, height, topics, data):
    controller = bytes.fromhex(route["handoff_controller"][2:])
    wrapped = bytes.fromhex(route["wrapped_navcoin_token"][2:])
    codes = {controller: CONTROLLER_CODE, wrapped: WRAPPED_CODE}
    cp = work / f"route-checkpoint-{height}.json"
    with receipt_source([(controller, topics, data)], codes, height) as (url, tx):
        source = ["--ethereum-rpc", url]
        run(
            "ethereum-checkpoint-observe",
            "--data-dir",
            dirs[0],
            "--route-id",
            route["route_id"],
            *source,
            "--block-number",
            height,
            "--checkpoint-file",
            cp,
        )
        votes = []
        for i in range(5):
            path = work / f"route-vote-{height}-{i}.json"
            run(
                "ethereum-checkpoint-vote-sign",
                "--data-dir",
                dirs[i],
                *source,
                "--checkpoint-file",
                cp,
                "--validator",
                f"validator-{i}",
                "--validator-key-file",
                fixtures / f"validator-{i}-checkpoint.json",
                "--vote-file",
                path,
            )
            votes.append(str(path))
        certificate = json.loads(
            run(
                "ethereum-checkpoint-certificate-assemble",
                "--data-dir",
                dirs[5],
                "--checkpoint-file",
                cp,
                "--vote-files",
                ",".join(votes),
                "--certificate-file",
                work / f"route-certificate-{height}.json",
            )
        )
        if len(certificate["votes"]) != 5 or any(
            len(v["signature"]) != 4627 for v in certificate["votes"]
        ):
            raise ValueError("route certificate signer count or width")
        witness = json.loads(
            run(
                "ethereum-receipt-proof-build",
                "--data-dir",
                dirs[5],
                "--route-id",
                route["route_id"],
                *source,
                "--transaction-hash",
                tx,
                "--proof-file",
                work / f"route-proof-{height}.json",
            )
        )
    return tx[2:], dict(
        checkpoint_certificate=certificate, receipt_proof=witness["proof"], log_index=0
    )


def checkpoint_operation(run, dirs, fixtures, work, ledger, route, owner, holder, step):
    controller, wrapped = route["handoff_controller"], route["wrapped_navcoin_token"]
    sender = "0x" + "55" * 20
    height = 2000 + step
    operation = dict(route_id=route["route_id"], operator=owner)
    if step in (26, 27):
        packet_hash = ("46" if step == 26 else "48") * 48
        packet = route["export_packets"][packet_hash]
        digest = bytes.fromhex(packet["ethereum_packet_digest"])
        binding = keccak(
            encode(
                ["bytes", "bytes"],
                [b"postfiat.pftl_uniswap.source_packet.v1", bytes.fromhex(packet_hash)],
            )
        )
        # Bind the event to the accepted source transaction receipt in the local history.
        records = (
            json.loads(line)["record"]
            for line in (dirs[0] / "blocks.append.jsonl").read_bytes().splitlines()
        )
        source = next(
            b for b in records if b["header"]["height"] == packet["source_height"]
        )
        receipt_hash = next(
            r["receipt_hash"]
            for r in ledger["pftl_uniswap_receipts"]
            if r["block_height"] == packet["source_height"]
            and r.get("packet_hash") == packet_hash
        )
        receipt_root = source["header"]["pftl_uniswap_receipt_root"]
        receipt_binding = keccak(
            encode(
                ["bytes", "bytes", "bytes"],
                [
                    b"postfiat.pftl_uniswap.source_receipt.v1",
                    bytes.fromhex(receipt_root),
                    bytes.fromhex(receipt_hash),
                ],
            )
        )
        if step == 26:
            topics = [
                keccak(b"PacketConsumed(bytes32,bytes32,bytes32,address,uint256)"),
                digest,
                binding,
                receipt_binding,
            ]
            data = encode(["address", "uint256"], [sender, packet["amount_atoms"]])
            operation.update(
                operation="pftl_uniswap_destination_consume",
                packet_hash=packet_hash,
                consumed_height=height,
                finalized_height=height + 100,
            )
        else:
            deadline = packet["destination_deadline_seconds"]
            topics = [
                keccak(b"PacketCancelled(bytes32,bytes32,bytes32,uint64,uint64)"),
                digest,
                binding,
                receipt_binding,
            ]
            data = encode(["uint64", "uint64"], [deadline, deadline + 1])
            commitment = f"route_id={route['route_id']}\npacket_hash={packet_hash}\nrefund_not_before_height={packet['refund_not_before_height']}\n".encode()
            operation.update(
                operation="pftl_uniswap_refund_source",
                packet_hash=packet_hash,
                non_consumption_proof_hash=hashlib.sha3_384(
                    b"postfiat.pftl_uniswap.non_consumption_commitment.v1\0"
                    + commitment
                ).hexdigest(),
            )
    else:
        nonce = bytes.fromhex("49" * 32)
        asset = bytes.fromhex(route["native_nav_asset_id"])
        amount = 2
        event = keccak(
            encode(
                [
                    "bytes",
                    "uint256",
                    "address",
                    "address",
                    "bytes",
                    "address",
                    "bytes",
                    "uint256",
                    "bytes32",
                    "uint256",
                ],
                [
                    b"postfiat.pftl_uniswap.return_burn.v1",
                    route["ethereum_chain_id"],
                    controller,
                    wrapped,
                    asset,
                    sender,
                    holder.encode(),
                    amount,
                    nonce,
                    height,
                ],
            )
        )
        topics = [
            keccak(b"ReturnBurned(bytes32,address,bytes32,string,uint256)"),
            event,
            encode(["address"], [sender]),
            nonce,
        ]
        data = encode(["string", "uint256"], [holder, amount])
        operation.update(
            operation="pftl_uniswap_return_import",
            burn_event_hash=event.hex(),
            ethereum_chain_id=route["ethereum_chain_id"],
            bridge_controller=controller,
            wrapped_navcoin_token=wrapped,
            native_nav_asset_id=asset.hex(),
            ethereum_sender=sender,
            pftl_recipient=holder,
            amount_atoms=amount,
            return_nonce=nonce.hex(),
            burn_height=height,
            finalized_height=height + 100,
        )
    tx, proof = certified_event(run, dirs, fixtures, work, route, height, topics, data)
    if step == 26:
        operation["ethereum_consume_tx_hash"] = tx
    return dict(**operation, external_event_proof=proof)
