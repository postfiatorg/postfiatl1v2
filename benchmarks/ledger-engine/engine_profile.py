"""Disposable engine genesis and per-validator credentials for local benchmarks."""
import json
from pathlib import Path
import shutil
import subprocess


def create_profile(binary: Path, root: Path, chain_id: str) -> Path:
    # The registration proofs bind the genesis descriptor, including the chain ID.
    # Pass it to the generator before signing and keep the generated JSON intact.
    generator = binary.parent / "examples" / "validator_profile_network"
    profile = root / "profile"
    subprocess.run([generator, profile, "--keyed-testnet", chain_id], check=True, timeout=1800)
    genesis = profile / "genesis.json"
    data = json.loads(genesis.read_text())
    if (data["chain_id"] != chain_id or not data["root_account_hash"]
            or len(data["validator_profile"]["validators"]) != 6
            or data["replicated_state_v2_activation_height"] != 0
            or data["ordered_history_v2_activation_height"] != 1
            or data["ledger_engine_activation_height"] != 1
            or data["ledger_engine_row_version"] != 1):
        raise ValueError("expected a registered six-validator root-key engine genesis")
    return genesis


def install_signer(genesis: Path, directory: Path):
    for role, filename in (("active", "validator_keys.json"), ("link", "validator_link_keys.json")):
        source = genesis.parent / f"{directory.name}-{role}.json"
        shutil.copy(source, directory / filename)


def prepare_payments(binary: Path, root: Path):
    """Appoint a disposable everyday key in the first certified block."""
    account = binary.parent / "postfiat-root-account"
    faucet_file = root / "faucet.json"
    faucet = json.loads(faucet_file.read_text())
    domain = [faucet["chain_id"], faucet["genesis_hex"], str(faucet["protocol_version"])]
    key = root / "everyday.json"
    consent = root / "consent.json"
    for args in [
        ["everyday", key, root / "everyday-public.json"],
        ["consent", *domain, faucet["address"], "0", key, consent],
        ["appoint", *domain, faucet_file, consent, "5000", root / "appointment.json"],
        ["create", *domain, root / "recipient.json"],
    ]:
        subprocess.run([account, *args], check=True, stdout=subprocess.DEVNULL, timeout=300)


def payment_batch(node, root, directory, height, batch):
    if height == 1:
        node("signed-asset-batch", "--data-dir", directory, "--batch-file", batch,
             "--signed-asset-transaction-files", root / "appointment.json")
        return
    faucet = json.loads((root / "faucet.json").read_text())
    recipient = json.loads((root / "recipient.json").read_text())["address"].lower()
    signed = node("wallet-sign-transfer", "--key-file", root / "everyday.json",
                  "--chain-id", faucet["chain_id"], "--genesis-hash", faucet["genesis_hex"],
                  "--protocol-version", faucet["protocol_version"], "--account", faucet["address"],
                  "--key-epoch", 1, "--to", recipient, "--amount", 100, "--fee", 100,
                  "--sequence", height - 1)
    transfer = root / "transfer.json"
    transfer.write_text(json.dumps(signed))
    node("mempool-submit-signed-transfer", "--data-dir", directory, "--transfer-file", transfer)
    node("mempool-batch", "--data-dir", directory, "--max-transactions", 1, "--batch-file", batch)
