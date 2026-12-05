"""Offline inventory coverage and dispatch checks for --list-read-only."""
import contextlib
import io
import json
import unittest
from pathlib import Path
from unittest import mock

from postfiat_rpc import PostFiatRpcClient, __main__ as cli


class DiscoveryTests(unittest.TestCase):
    def test_offline_listing_matches_every_canonical_read_in_order(self):
        inventory = Path(__file__).resolve().parents[2] / "docs/runbooks/rpc-method-inventory.json"
        reads = sorted(row["method"] for row in json.loads(inventory.read_text())["methods"]
                       if row["posture"] == "read_only_public")
        output = io.StringIO()
        with mock.patch("socket.socket", side_effect=AssertionError("unexpected network I/O")), \
                contextlib.redirect_stdout(output):
            self.assertEqual(cli.main(["--list-read-only"]), 0)

        header, *lines = output.getvalue().splitlines()
        self.assertEqual(header, "method\tstatus\treason")
        rows = [line.split("\t") for line in lines]
        self.assertEqual([row[0] for row in rows], reads)
        parser = cli.build_parser()
        client = mock.create_autospec(PostFiatRpcClient, instance=True)
        for name, status, reason in rows:
            with self.subTest(method=name):
                if status == "gap":
                    self.assertNotIn(name, cli.CLI_METHODS)
                    self.assertTrue(reason.strip())
                    continue
                self.assertEqual(status, "callable")
                # Use real parser options and dispatch, binding calls against
                # the SDK signatures. Supply sample inputs for required flags.
                argv = ["--method", name, "--endpoint", "127.0.0.1:1"]
                for option in parser._actions:
                    if option.dest in {"method", "endpoint"} or option.nargs == 0 or option.default is not None:
                        continue
                    value = next(iter(option.choices)) if option.choices else "1"
                    argv.extend([option.option_strings[0], value])
                args = parser.parse_args(argv)
                cli.validate_args(args)
                client.reset_mock()
                cli.call_method(client, args)
                self.assertEqual([call[0] for call in client.method_calls], [name])

    def test_new_inventory_read_without_cli_dispatch_appears_as_gap(self):
        new_read = {"method": "future_example_read", "posture": "read_only_public"}
        inventory = json.dumps({"methods": [new_read]})
        output = io.StringIO()
        with mock.patch.object(Path, "read_text", return_value=inventory), contextlib.redirect_stdout(output):
            self.assertEqual(cli.main(["--list-read-only"]), 0)
        self.assertEqual(output.getvalue().splitlines()[1:], [
            "future_example_read\tgap\tNo --method dispatch or same-name SDK wrapper"
        ])

    def test_query_mode_still_requires_an_endpoint(self):
        with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit) as error:
            cli.main(["--method", "fee"])
        self.assertEqual(error.exception.code, 2)
