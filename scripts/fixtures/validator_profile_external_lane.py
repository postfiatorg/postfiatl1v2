"""Observe and certify one loopback Base receipt with five independent signers."""

from http.server import BaseHTTPRequestHandler, HTTPServer
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from threading import Thread


def release_operation(run, dirs, fixtures, work, owner):
    import rlp
    from eth_hash.auto import keccak

    def hex_data(data):
        return "0x" + data.hex()

    def word(value):
        return value.to_bytes(32, "big")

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
    receipt_bytes = rlp.encode([1, 21000, bytes(256), logs])
    block_hash = "0x" + "9a" * 32
    tx = "0x" + "b1" * 32
    receipt = dict(
        type="0x0",
        status="0x1",
        cumulativeGasUsed=hex(21000),
        logs=[
            dict(address=hex_data(a), topics=list(map(hex_data, t)), data=hex_data(d))
            for a, t, d in logs
        ],
        logsBloom=hex_data(bytes(256)),
        transactionHash=tx,
        transactionIndex="0x0",
        blockHash=block_hash,
        blockNumber=hex(1000),
    )
    block = dict(
        number=hex(1000),
        hash=block_hash,
        transactions=[tx],
        receiptsRoot=hex_data(
            keccak(rlp.encode([bytes.fromhex("2080"), receipt_bytes]))
        ),
    )
    codes = {
        hex_data(lock): hex_data(b"local-lock"),
        hex_data(token): hex_data(b"local-token"),
    }

    class Base(BaseHTTPRequestHandler):
        def do_POST(self):
            request = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            method = request["method"]
            params = request["params"]
            if method == "eth_getCode":
                result = codes.get(params[0].lower(), "0x")
            elif method == "eth_getBlockByNumber":
                result = block if params[0] in ("finalized", hex(1000)) else None
            elif method == "eth_getBlockByHash":
                result = block if params[0] == block_hash else None
            elif method == "eth_getTransactionReceipt":
                result = receipt if params[0] == tx else None
            elif method == "eth_getBlockReceipts":
                result = [receipt] if params[0] == hex(1000) else None
            else:
                result = {"eth_chainId": hex(84532), "eth_blockNumber": hex(1100)}[
                    method
                ]
            body = json.dumps(
                dict(jsonrpc="2.0", id=request["id"], result=result)
            ).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, fmt, *args):
            pass

    cp = work / "external-checkpoint.json"
    cert = work / "external-certificate.json"
    operation = work / "external-release.json"
    with HTTPServer(("127.0.0.1", 0), Base) as server:
        url = f"http://127.0.0.1:{server.server_port}"
        worker = Thread(target=server.serve_forever)
        worker.start()
        try:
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
        finally:
            server.shutdown()
            worker.join()
    signed = json.loads(cert.read_text())
    votes = signed["votes"]
    if len(votes) != 5 or any(len(v["signature"]) != 4627 for v in votes):
        raise ValueError("unexpected checkpoint signer count or signature width")
    print("Base receipt verified with five ML-DSA-87 committee votes", flush=True)
    return json.loads(operation.read_text())
