#!/usr/bin/env python3
"""Unit tests for ops/withdraw/faucet_service.py Option D 64-hex & legacy 40-hex addresses."""
import importlib
import json
import os
import tempfile
import threading
import unittest
import urllib.error
import urllib.request
from http.server import ThreadingHTTPServer
from pathlib import Path


class FaucetServiceAddressTest(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self._prev_coord = os.environ.get("FAUCET_COORD_DIR")
        os.environ["FAUCET_COORD_DIR"] = self._tmp.name
        import sys

        ops_dir = str(Path(__file__).resolve().parent)
        if ops_dir not in sys.path:
            sys.path.insert(0, ops_dir)
        import faucet_service

        self.faucet = importlib.reload(faucet_service)
        self.server = ThreadingHTTPServer(("127.0.0.1", 0), self.faucet.Handler)
        self.port = self.server.server_address[1]
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)
        self.thread.start()

    def tearDown(self):
        self.server.shutdown()
        self.server.server_close()
        if self._prev_coord is None:
            os.environ.pop("FAUCET_COORD_DIR", None)
        else:
            os.environ["FAUCET_COORD_DIR"] = self._prev_coord
        self._tmp.cleanup()

    def _post(self, payload):
        req = urllib.request.Request(
            f"http://127.0.0.1:{self.port}/api/bridge/faucet",
            data=json.dumps(payload).encode("utf-8"),
            headers={"Content-Type": "application/json"},
            method="POST",
        )
        try:
            with urllib.request.urlopen(req, timeout=5) as resp:
                return resp.status, json.loads(resp.read().decode("utf-8"))
        except urllib.error.HTTPError as err:
            return err.code, json.loads(err.read().decode("utf-8"))

    def test_accepts_canonical_64_hex_option_d_address(self):
        addr = "pf" + "ab" * 32
        status, body = self._post({"address": addr, "account": "acct-option-d"})
        self.assertEqual(status, 200)
        self.assertTrue(body["ok"])
        self.assertEqual(body["address"], addr)
        self.assertEqual(body["stage"], "queued")

    def test_accepts_legacy_40_hex_address(self):
        addr = "pf" + "cd" * 20
        status, body = self._post({"address": addr, "account": "acct-legacy"})
        self.assertEqual(status, 200)
        self.assertTrue(body["ok"])
        self.assertEqual(body["address"], addr)
        self.assertEqual(body["stage"], "queued")

    def test_rejects_malformed_addresses(self):
        invalid = [
            "",
            "pf" + "a" * 39,
            "pf" + "a" * 41,
            "pf" + "a" * 63,
            "pf" + "a" * 65,
            "pf" + "A" * 64,
            "0x" + "a" * 64,
            "pf" + "g" * 64,
        ]
        for addr in invalid:
            status, body = self._post({"address": addr, "account": "acct-bad"})
            self.assertEqual(status, 400, f"expected 400 for {addr!r}, got {status} {body}")
            self.assertFalse(body["ok"])
            self.assertEqual(body["code"], "invalid_faucet_request")

    def test_rejects_invalid_or_oversized_content_length(self):
        import socket

        for header_val, raw_body in [("-1", b""), ("abc", b""), ("5000", b"{}")]:
            with socket.create_connection(("127.0.0.1", self.port), timeout=5) as sock:
                req = (
                    "POST /api/bridge/faucet HTTP/1.1\r\n"
                    f"Host: 127.0.0.1:{self.port}\r\n"
                    "Content-Type: application/json\r\n"
                    f"Content-Length: {header_val}\r\n"
                    "Connection: close\r\n\r\n"
                ).encode("ascii") + raw_body
                sock.sendall(req)
                resp = b""
                while True:
                    chunk = sock.recv(4096)
                    if not chunk:
                        break
                    resp += chunk
            head, _, payload = resp.partition(b"\r\n\r\n")
            status_line = head.split(b"\r\n", 1)[0].decode("ascii")
            self.assertIn("400", status_line, f"expected 400 for Content-Length={header_val}: {status_line}")
            parsed = json.loads(payload.decode("utf-8"))
            self.assertEqual(parsed["code"], "invalid_faucet_request")


if __name__ == "__main__":
    unittest.main()
