"""Compute the Post Fiat Solana vault binding from public deployment inputs."""
import argparse
from hashlib import sha256

from solders.hash import Hash
from solders.pubkey import Pubkey


DOMAIN = b"postfiat.pfusdc.solana.route_binding.v1"
CHAIN = b"postfiat-wan-devnet-2"
PFTL_GENESIS = bytes.fromhex(
    "ce22ca8c932da0998b484483a09647138a30e0bf44408dd4"
    "9a8d6d452787ad25521aff3ed334da07e150a7233a3e90a9"
)
PUBLIC_ROUTES = {
    "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d": b"solana-mainnet-usdc-v1",
    "EtWTRABZaYq6iMfeYKouRu166VU2xqa1wcaWoxPkrZBG": b"solana-devnet-usdc-v1",
}


def route_binding(
    genesis,
    vault,
    *,
    local=False,
    test_route="local",
    chain_id=None,
    pftl_genesis=None,
    route_id=None,
):
    chain_bytes = (
        CHAIN
        if chain_id is None
        else (chain_id.encode() if isinstance(chain_id, str) else bytes(chain_id))
    )
    if pftl_genesis is None:
        pftl_genesis_bytes = PFTL_GENESIS
    elif isinstance(pftl_genesis, str):
        pftl_genesis_bytes = bytes.fromhex(pftl_genesis.removeprefix("0x"))
    else:
        pftl_genesis_bytes = bytes(pftl_genesis)
    if len(pftl_genesis_bytes) != 48:
        raise ValueError("Post Fiat genesis hash must be 48 bytes (96 hex chars)")
    public_route = PUBLIC_ROUTES.get(genesis)
    if route_id is not None:
        route = route_id.encode() if isinstance(route_id, str) else bytes(route_id)
        if route not in (
            b"solana-mainnet-usdc-v1",
            b"solana-devnet-usdc-v1",
            b"solana-local-usdc-v1",
        ):
            raise ValueError("invalid Solana route ID")
        if public_route is not None:
            if route != public_route:
                raise ValueError("Solana genesis differs from route ID")
        elif route not in (b"solana-local-usdc-v1", b"solana-devnet-usdc-v1"):
            raise ValueError("Solana genesis differs from route ID")
    else:
        route = public_route
        if local and route is None:
            if test_route not in ("local", "devnet"):
                raise ValueError("invalid private test cluster route")
            route = f"solana-{test_route}-usdc-v1".encode()
        elif local or route is None:
            raise ValueError("cluster genesis does not match the requested route")
    return sha256(
        DOMAIN
        + chain_bytes
        + pftl_genesis_bytes
        + route
        + bytes(Hash.from_string(genesis))
        + bytes(vault)
    ).digest()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("genesis", help="base58 Solana genesis hash")
    parser.add_argument("vault", type=Pubkey.from_string, help="base58 vault program ID")
    parser.add_argument("--local", action="store_true", help="select the local test route")
    parser.add_argument("--chain-id", help="destination Post Fiat chain ID")
    parser.add_argument("--pftl-genesis", help="destination Post Fiat genesis hash (96 hex chars)")
    parser.add_argument("--route-id", help="override Solana route ID")
    args = parser.parse_args()
    print(
        route_binding(
            args.genesis,
            args.vault,
            local=args.local,
            chain_id=args.chain_id,
            pftl_genesis=args.pftl_genesis,
            route_id=args.route_id,
        ).hex()
    )
