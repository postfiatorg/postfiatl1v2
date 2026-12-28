from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
from threading import Thread


def hex_data(data):
    return "0x" + data.hex()


def word(value):
    return value.to_bytes(32, "big")


@contextmanager
def receipt_source(logs, codes, height):
    """Serve one synthetic block and its verifiable receipt trie on loopback."""
    import rlp
    from eth_hash.auto import keccak

    receipt_bytes = rlp.encode([1, 21000, bytes(256), logs])
    block_hash = hex_data(keccak(word(height) + receipt_bytes))
    tx = hex_data(keccak(receipt_bytes))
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
        blockNumber=hex(height),
    )
    block = dict(
        number=hex(height),
        hash=block_hash,
        transactions=[tx],
        receiptsRoot=hex_data(
            keccak(rlp.encode([bytes.fromhex("2080"), receipt_bytes]))
        ),
    )
    codes = {hex_data(addr): hex_data(code) for addr, code in codes.items()}

    class Base(BaseHTTPRequestHandler):
        def do_POST(self):
            request = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            method = request["method"]
            params = request["params"]
            if method == "eth_getCode":
                result = codes.get(params[0].lower(), "0x")
            elif method == "eth_getBlockByNumber":
                result = block if params[0] in ("finalized", hex(height)) else None
            elif method == "eth_getBlockByHash":
                result = block if params[0] == block_hash else None
            elif method == "eth_getTransactionReceipt":
                result = receipt if params[0] == tx else None
            elif method == "eth_getBlockReceipts":
                result = [receipt] if params[0] == hex(height) else None
            else:
                result = {
                    "eth_chainId": hex(84532),
                    "eth_blockNumber": hex(height + 100),
                }[method]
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

    with HTTPServer(("127.0.0.1", 0), Base) as server:
        url = f"http://127.0.0.1:{server.server_port}"
        worker = Thread(target=server.serve_forever)
        worker.start()
        try:
            yield url, tx
        finally:
            server.shutdown()
            worker.join()
