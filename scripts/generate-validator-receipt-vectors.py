#!/usr/bin/env python3
"""Generate PUBLIC receipt vectors; fresh disposable secrets stay in memory only.

Run with PYTHONPATH=python and cryptography, dilithium-py==1.5.1, cbor2, base58.
Writes JSON to stdout; never prints or persists private material.
"""
import copy
import hashlib
import json

import base58
import cbor2
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ec, ed25519, utils
from dilithium_py.ml_dsa import ML_DSA_65
from postfiat_rpc.genesis_registry import receipt_hash

DOMAIN = "L1V2_IDENTITY_RECEIPT_V1"
CONTEXT = b"postfiat-l1-v2/validator-two-key-receipt/v1"
ALPHABET = b"rpshnaf39wBUDNEGHJKLM4PQRST7VWXYZ2bcdeCg65jkm8oFqi1tuvAxyz"
ORDER = 0xFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFEBAAEDCE6AF48A03BBFD25E8CD0364141


def master_public(key):
    if isinstance(key, ed25519.Ed25519PrivateKey):
        return b"\xed" + key.public_key().public_bytes_raw()
    return key.public_key().public_bytes(serialization.Encoding.X962, serialization.PublicFormat.CompressedPoint)


def token(key):
    return base58.b58encode_check(b"\x1c" + master_public(key), alphabet=ALPHABET).decode()


def identity_hash(body):
    return receipt_hash({
        "version": body["version"],
        "fork_master_key_hex": base58.b58decode_check(body["old_master_public_key"], alphabet=ALPHABET)[1:].hex(),
        "mldsa_public_key_hex": body["new_mldsa_public_key_hex"],
        **{k: body[k] for k in ("chain_id", "genesis_round_id", "deadline_ledger_hash_hex", "deadline_ledger_seq", "expiry_close_time")},
    })


def message(body):
    return (DOMAIN + ":" + cbor2.dumps([identity_hash(body), body["tasknode_account"], body["issued_at"]], canonical=True).hex()).encode()


def old_sign(key, msg):
    if isinstance(key, ed25519.Ed25519PrivateKey):
        return key.sign(msg)
    # Prehashed declares a 32-byte digest; it does not apply SHA-256 here.
    sig = key.sign(hashlib.sha512(msg).digest()[:32], ec.ECDSA(utils.Prehashed(hashes.SHA256())))
    r, s = utils.decode_dss_signature(sig)
    return utils.encode_dss_signature(r, min(s, ORDER-s))


def main():
    new_public, new_secret = ML_DSA_65.keygen()
    other_public, other_secret = ML_DSA_65.keygen()
    old_keys = [ed25519.Ed25519PrivateKey.generate(), ec.generate_private_key(ec.SECP256K1())]
    vectors = []
    for name, old in zip(("ed25519", "secp256k1"), old_keys):
        body = dict(domain=DOMAIN, version=1, chain_id="receipt-test-chain", old_master_public_key=token(old),
                    new_mldsa_public_key_hex=new_public.hex(), tasknode_account="acct_receipt_test", issued_at="2026-11-30",
                    genesis_round_id="test-round-1", deadline_ledger_hash_hex=hashlib.sha256(b"synthetic deadline").hexdigest(),
                    deadline_ledger_seq=100, expiry_close_time=900000000)
        msg = message(body)
        receipt = dict(schema="postfiat.validator_two_key_receipt.v1", body=body,
                       old_signature_hex=old_sign(old,msg).hex().upper(), new_signature_hex=ML_DSA_65.sign(new_secret,msg,ctx=CONTEXT).hex())
        vectors.append(dict(name="valid_"+name, receipt=receipt, expected_chain_id=body["chain_id"],
                            expected_old_public_key=body["old_master_public_key"], expected_genesis_round_id=body["genesis_round_id"], expected="accepted",
                            signing_message=msg.decode(), identity_receipt_digest=identity_hash(body).hex()))
    valid=vectors[0]
    def add(name, expected, mutate, source=None):
        v=copy.deepcopy(valid if source is None else source)
        v.pop("signing_message"); v.pop("identity_receipt_digest")
        v["name"]=name; v["expected"]=expected; mutate(v); vectors.append(v)
    mutations={"domain":("WRONG_DOMAIN","wrong_domain"), "version":(2,"unknown_version"),
        "chain_id":("other-chain","invalid_old_signature"),
        "old_master_public_key":(token(old_keys[1]),"invalid_old_signature"),
        "new_mldsa_public_key_hex":(other_public.hex(),"invalid_old_signature"),
        "tasknode_account":("acct_someone_else","invalid_old_signature"), "issued_at":("2026-12-01","invalid_old_signature"),
        "genesis_round_id":("test-round-2","invalid_old_signature"), "deadline_ledger_hash_hex":("01"*32,"invalid_old_signature"),
        "deadline_ledger_seq":(101,"invalid_old_signature"), "expiry_close_time":(900000001,"invalid_old_signature")}
    for field,(value,outcome) in mutations.items():
        def mutate(v,field=field,value=value):
            v["receipt"]["body"][field]=value
            if field=="chain_id": v["expected_chain_id"]=value
            if field=="old_master_public_key": v["expected_old_public_key"]=value
            if field=="genesis_round_id": v["expected_genesis_round_id"]=value
        add("tampered_"+field,outcome,mutate)
    add("wrong_old_signer","invalid_old_signature",lambda v:v["receipt"].update(old_signature_hex=old_sign(ed25519.Ed25519PrivateKey.generate(),message(v["receipt"]["body"])).hex()))
    add("wrong_new_signer","invalid_new_signature",lambda v:v["receipt"].update(new_signature_hex=ML_DSA_65.sign(other_secret,message(v["receipt"]["body"]),ctx=CONTEXT).hex()))
    add("wrong_expected_chain","chain_id_mismatch",lambda v:v.update(expected_chain_id="another-chain"))
    add("wrong_expected_old_key","old_master_key_mismatch",lambda v:v.update(expected_old_public_key=token(old_keys[1])))
    add("invalid_calendar_date","invalid_issued_at",lambda v:v["receipt"]["body"].update(issued_at="2026-02-29"))
    add("empty_account_changed_after_signing","invalid_old_signature",lambda v:v["receipt"]["body"].update(tasknode_account=""))
    add("short_new_signature","invalid_new_signature",lambda v:v["receipt"].update(new_signature_hex="00"))
    add("unknown_json_field","invalid_receipt_json",lambda v:v["receipt"].update(untrusted_field=True))
    # A legitimately empty account is supported, not equivalent to a changed label.
    empty=copy.deepcopy(valid); empty["name"]="valid_empty_account"; empty["receipt"]["body"]["tasknode_account"]=""
    msg=message(empty["receipt"]["body"])
    empty["signing_message"]=msg.decode()
    empty["receipt"]["old_signature_hex"]=old_sign(old_keys[0],msg).hex()
    empty["receipt"]["new_signature_hex"]=ML_DSA_65.sign(new_secret,msg,ctx=CONTEXT).hex()
    vectors.append(empty)
    add("wrong_expected_round", "genesis_round_id_mismatch",
        lambda v: v.update(expected_genesis_round_id="another-round"))
    expiry = valid["receipt"]["body"]["expiry_close_time"]
    for name, deadline in (("expiry_at_deadline", expiry), ("expiry_before_deadline", expiry + 1)):
        add(name, "receipt_expired", lambda v, deadline=deadline: v.update(deadline_close_time=deadline))
    before = copy.deepcopy(valid)
    before.update(name="valid_before_deadline", deadline_close_time=expiry - 1)
    vectors.append(before)

    secp = vectors[1]
    der = bytes.fromhex(secp["receipt"]["old_signature_hex"])
    r, s = utils.decode_dss_signature(der)
    add("secp_high_s", "invalid_old_signature",
        lambda v: v["receipt"].update(old_signature_hex=utils.encode_dss_signature(r, ORDER - s).hex()), secp)
    add("secp_trailing_der", "invalid_old_signature",
        lambda v: v["receipt"].update(old_signature_hex=(der + b"\x00").hex()), secp)
    # Insert an unnecessary zero before r, preserving the mathematical r/s.
    nonminimal = bytes([der[0], der[1] + 1, der[2], der[3] + 1, 0]) + der[4:]
    add("secp_nonminimal_der", "invalid_old_signature",
        lambda v: v["receipt"].update(old_signature_hex=nonminimal.hex()), secp)
    # Each refusal breaks one rule only: the same 33 key bytes, so the signatures
    # stay valid, and the expected key is the changed string, so it matches.
    def old_key_token(text):
        def mutate(v):
            v["receipt"]["body"]["old_master_public_key"] = text
            v["expected_old_public_key"] = text
        return mutate
    bad_token = bytearray(base58.b58decode(valid["receipt"]["body"]["old_master_public_key"], alphabet=ALPHABET))
    bad_token[-1] ^= 1
    add("bad_base58_checksum", "invalid_old_master_key",
        old_key_token(base58.b58encode(bad_token, alphabet=ALPHABET).decode()))
    account_token = base58.b58encode_check(b"\x00" + master_public(old_keys[0]), alphabet=ALPHABET).decode()
    add("wrong_token_type", "invalid_old_master_key", old_key_token(account_token))
    add("uppercase_new_key_hex", "invalid_new_public_key",
        lambda v: v["receipt"]["body"].update(new_mldsa_public_key_hex=new_public.hex().upper()))
    # receipt_json is the exact input, not a parse-and-reserialize approximation.
    # receipt remains a convenience object for message/crypto-only readers.
    add("duplicate_json_keys", "invalid_receipt_json",
        lambda v: v.update(receipt_json=json.dumps(v["receipt"]).replace(
            '"version": 1', '"version": 1, "version": 1', 1)))
    def float_seq(v):
        v["receipt"]["body"]["deadline_ledger_seq"] = 100.0
        # JSON.parse would turn 100.0 into 100; the raw text keeps the float.
        v["receipt_json"] = json.dumps(v["receipt"])
        assert '"deadline_ledger_seq": 100.0' in v["receipt_json"]
    add("float_for_integer", "invalid_receipt_json", float_seq)
    # Both halves sign M built with the refused account, so only the account rule fails.
    def resign_account(account):
        def mutate(v):
            body = v["receipt"]["body"]
            body["tasknode_account"] = account
            msg = message(body)
            v["receipt"]["old_signature_hex"] = old_sign(old_keys[0], msg).hex()
            v["receipt"]["new_signature_hex"] = ML_DSA_65.sign(new_secret, msg, ctx=CONTEXT).hex()
        return mutate
    for name, account in (("account_at_sign", "acct@test"), ("account_space", "acct test")):
        add(name, "invalid_tasknode_account", resign_account(account))
    add("new_signature_empty_context", "invalid_new_signature",
        lambda v: v["receipt"].update(new_signature_hex=ML_DSA_65.sign(
            new_secret, message(v["receipt"]["body"]), ctx=b"").hex()))
    def mixed(v):
        v["receipt"]["body"]["tasknode_account"] = "acct_changed"
        v["receipt"]["old_signature_hex"] = old_sign(old_keys[0], message(v["receipt"]["body"])).hex()
    add("changed_account_old_resigned_new_stale", "invalid_new_signature", mixed)
    print(json.dumps(dict(schema="postfiat.validator_two_key_receipt_vectors.v1", vectors=vectors),indent=2))

if __name__=="__main__":
    main()
