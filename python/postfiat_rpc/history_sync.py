"""Resume bounded public block reads from a portable last-completed checkpoint."""
from __future__ import annotations

import json
import os
import tempfile
from dataclasses import asdict, dataclass
from pathlib import Path
from typing import Any, Iterator

from .client import PostFiatRpcClient, RpcProtocolError

SCHEMA = "postfiat-ledger-history-checkpoint-v1"


@dataclass(frozen=True)
class LedgerCheckpoint:
    chain_id: str
    genesis_hash: str
    protocol_version: int
    height: int
    block_hash: str
    state_root: str
    schema: str = SCHEMA

    def __post_init__(self) -> None:
        if self.schema != SCHEMA or not all(
            isinstance(v, str) and v for v in
            (self.chain_id, self.genesis_hash, self.block_hash, self.state_root)
        ):
            raise ValueError("invalid history checkpoint schema or identity")
        if type(self.height) is not int or not 1 <= self.height < 2**64:
            raise ValueError("invalid history checkpoint height")
        if type(self.protocol_version) is not int or not 0 <= self.protocol_version < 2**32:
            raise ValueError("invalid history checkpoint protocol version")

    @classmethod
    def load(cls, path: Path | str) -> LedgerCheckpoint | None:
        try:
            record = Path(path).read_text(encoding="utf-8")
        except FileNotFoundError:
            return None
        fields = json.loads(record)
        if not isinstance(fields, dict) or fields.get("schema") != SCHEMA:
            raise ValueError("invalid history checkpoint schema")
        return cls(**fields)

    def save(self, path: Path | str) -> None:
        """Atomically replace a single writer's cursor after processing the block."""
        path = Path(path)
        with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as tmp:
            try:
                tmp.write(json.dumps(asdict(self), sort_keys=True).encode())
                tmp.flush()
                os.fsync(tmp.fileno())
                tmp.close()
                os.replace(tmp.name, path)
                if os.name == "posix":
                    directory = os.open(path.parent, os.O_RDONLY)
                    try:
                        os.fsync(directory)
                    finally:
                        os.close(directory)
            finally:
                Path(tmp.name).unlink(missing_ok=True)


def iter_ledger_history(
    client: PostFiatRpcClient, checkpoint: LedgerCheckpoint | None = None, *, page_size: int = 64
) -> Iterator[tuple[dict[str, Any], LedgerCheckpoint]]:
    """Yield blocks and candidate checkpoints through the tip seen on entry."""
    if type(page_size) is not int or page_size < 1:
        raise ValueError("page_size must be positive")
    tip = client.status()
    domain = (tip["chain_id"], tip["genesis_hash"], tip["protocol_version"])
    end = tip["block_height"]
    if type(end) is not int or not 0 <= end < 2**64:
        raise RpcProtocolError("invalid source block height")
    height, parent = 0, "genesis"
    if checkpoint is not None:
        if domain != (checkpoint.chain_id, checkpoint.genesis_hash, checkpoint.protocol_version):
            raise RpcProtocolError("history checkpoint domain mismatch")
        height, parent = checkpoint.height, checkpoint.block_hash
        if height > end:
            raise RpcProtocolError("source behind history checkpoint")
        if height == end:
            anchor = (tip["block_tip_hash"], tip["state_root"])
        else:
            boundary = client.blocks(from_height=height, limit=1)
            if len(boundary) != 1 or boundary[0]["header"]["height"] != height:
                raise RpcProtocolError("history checkpoint boundary unavailable")
            header = boundary[0]["header"]
            anchor = (header["block_hash"], header["state_root"])
        if anchor != (parent, checkpoint.state_root):
            raise RpcProtocolError("history checkpoint differs from source")
    while height < end:
        limit = min(page_size, end - height)
        page = client.blocks(from_height=height + 1, limit=limit)
        if not 0 < len(page) <= limit:
            raise RpcProtocolError("missing or oversized history page")
        for block in page:
            header = block["header"]
            cursor = LedgerCheckpoint(*domain, header["height"], header["block_hash"], header["state_root"])
            if cursor.height != height + 1 or header["parent_hash"] != parent:
                raise RpcProtocolError("discontinuous ledger history")
            if cursor.height == end and (cursor.block_hash, cursor.state_root) != (
                tip["block_tip_hash"], tip["state_root"]
            ):
                raise RpcProtocolError("history differs from pinned source tip")
            height, parent = cursor.height, cursor.block_hash
            yield block, cursor


def main() -> None:
    import argparse

    parser = argparse.ArgumentParser(description="Stream ledger blocks as JSON lines, resuming a local checkpoint.")
    parser.add_argument("--endpoint", required=True, help="trusted public-read RPC host:port")
    parser.add_argument("--checkpoint", type=Path, required=True, help="single reader's checkpoint file")
    parser.add_argument("--page-size", type=int, default=64)
    args = parser.parse_args()
    client = PostFiatRpcClient(args.endpoint)
    cursor = LedgerCheckpoint.load(args.checkpoint)
    for block, next_cursor in iter_ledger_history(client, cursor, page_size=args.page_size):
        print(json.dumps(block, separators=(",", ":")), flush=True)
        next_cursor.save(args.checkpoint)


if __name__ == "__main__":
    main()
