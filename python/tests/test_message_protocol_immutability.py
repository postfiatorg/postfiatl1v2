"""Retained buffers and callbacks must not alter validated/signed message bytes."""
from array import array
import ctypes
from dataclasses import MISSING, fields, is_dataclass
import hashlib
import hmac

import pytest

from postfiat_rpc import message_protocol as mp


def buffer_fixture(kind):
    if kind == "array-B":
        owner = array("B", b"x" * 48)
        return owner, owner
    if kind == "array-H":
        owner = array("H", [0x7878] * 24)
        return owner, owner
    if kind == "ctypes":
        owner = (ctypes.c_ubyte * 48)(*([120] * 48))
        return owner, owner
    if kind == "strided-view":
        owner = bytearray(b"x_" * 48)
        return owner, memoryview(owner)[::2]
    owner = bytearray(b"x" * 48)
    return owner, owner if kind == "bytearray" else memoryview(owner).toreadonly()


@pytest.mark.parametrize("kind", ["array-B", "array-H", "ctypes", "strided-view", "bytearray", "readonly-view"])
def test_all_declared_bytes_fields_own_buffer_protocol_snapshots(kind):
    count = 0
    for cls in vars(mp).values():
        if not isinstance(cls, type) or not is_dataclass(cls):
            continue
        byte_fields = [f.name for f in fields(cls) if f.type == "bytes"]
        if not byte_fields:
            continue
        buffers = {name: buffer_fixture(kind) for name in byte_fields}
        required = {f.name: None for f in fields(cls)
                    if f.default is MISSING and f.default_factory is MISSING and f.name not in buffers}
        obj = cls(**required, **{name: value for name, (_, value) in buffers.items()})
        for name, (owner, _) in buffers.items():
            owner[0] = 121
            assert type(getattr(obj, name)) is bytes, (cls.__name__, name, kind)
            assert getattr(obj, name) == b"x" * 48, (cls.__name__, name, kind)
        count += len(byte_fields)
    assert count == 35  # Includes optional-context cek_commitment and result objects.


@pytest.mark.parametrize("cls,field", [(mp.FastPayPaymentRef, "order_hash"), (mp.X402PaymentSignature, "tx_hash")])
def test_array_payment_hash_same_length_mutation_cannot_change_encoding(cls, field):
    raw = array("B", b"x" * 48)
    reference = cls(**{field: raw})
    encoded = reference.encode()
    raw[0] = 121
    assert reference.encode() == encoded
    # Keep the original patch's defensive 48-byte checks at encoding too.
    object.__setattr__(reference, field, b"x" * 32)
    with pytest.raises(mp.MessageProtocolError, match="48 bytes"):
        reference.encode()


@pytest.mark.parametrize("invalid", [48, [120] * 48, "x" * 48])
def test_bytes_fields_refuse_non_buffer_inputs(invalid):
    with pytest.raises(mp.MessageProtocolError, match="bytes-like"):
        mp.X402PaymentRequired(nonce=invalid)


def test_public_seal_snapshots_body_and_sender_before_signing_callback():
    body = bytearray(b"approved")
    sender = bytearray(b"s" * mp.ML_DSA_65_PUBKEY_BYTES)
    original_sender = bytes(sender)
    signed = []

    def sign(data):
        signed.append(data)
        body[:] = b"changed!"
        sender[0] ^= 1
        return hmac.digest(b"test signer", data, "sha256")

    header = mp.MessageHeader(chain_id="test", sender_account=mp.derive_account_address(sender),
                              visibility=mp.Visibility.PUBLIC, cipher_suite=mp.CipherSuite.NONE)
    sealed = mp.seal_envelope(header=header, body_plaintext=body, sender_pubkey=sender, sign_fn=sign)
    assert sealed.envelope.body_bytes == b"approved"
    assert sealed.envelope.sender_pubkey == original_sender
    assert sealed.envelope.signing_preimage() == signed[0]
    opened = mp.open_envelope(sealed.envelope_bytes, verify_signature_fn=lambda data, sig, pub:
                             pub == original_sender and sig == hmac.digest(b"test signer", data, "sha256"))
    assert opened.plaintext_body == b"approved"


@pytest.mark.parametrize("changed", ["xwing", "account"])
def test_key_binding_snapshots_keys_before_signing_callback(changed):
    xwing = bytearray(b"k" * mp.XWING_PUBKEY_BYTES)
    account_key = bytearray(b"a" * mp.ML_DSA_65_PUBKEY_BYTES)
    original_xwing, original_account = bytes(xwing), bytes(account_key)
    signed = []

    def sign(data):
        signed.append(data)
        (xwing if changed == "xwing" else account_key)[0] ^= 1
        return hmac.digest(b"test signer", data, "sha256")

    binding = mp.create_message_key_binding(chain_id="test", account=mp.derive_account_address(account_key),
        xwing_public_key=xwing, created_at_unix_ms=0, key_epoch=0, account_pubkey=account_key, sign_fn=sign)
    assert binding.xwing_public_key == original_xwing
    assert binding.account_pubkey == original_account
    assert binding.signing_preimage() == signed[0]
    assert mp.verify_message_key_binding(binding, now_ms=1, verify_signature_fn=lambda data, sig, pub:
        pub == original_account and sig == hmac.digest(b"test signer", data, "sha256")) == binding


@pytest.mark.parametrize("visibility", [mp.Visibility.PRIVATE, mp.Visibility.SEALED])
def test_encrypted_seal_snapshots_all_inputs_before_encapsulation_callback(visibility):
    sender = bytearray(b"s" * mp.ML_DSA_65_PUBKEY_BYTES)
    original_sender = bytes(sender)
    body, cek, nonce = bytearray(b"approved"), bytearray(b"c" * 32), bytearray(b"n" * 24)
    recipients = [mp.RecipientSpec(xwing_public_key=bytes([i]) * mp.XWING_PUBKEY_BYTES) for i in (1, 2)]
    originals = tuple(recipients)
    calls = []

    def encap(public):
        calls.append(public)
        body[:] = b"changed!"
        cek[0] ^= 1
        nonce[0] ^= 1
        sender[0] ^= 1
        recipients.clear()
        # Full-size deterministic KEM adapter; this test concerns ownership, not X-Wing cryptography.
        ct = hashlib.shake_256(public).digest(mp.XWING_CIPHERTEXT_BYTES)
        return ct, hashlib.sha256(ct).digest()

    header = mp.MessageHeader(chain_id="test", sender_account=mp.derive_account_address(sender),
        visibility=visibility, cipher_suite=mp.CipherSuite.XWING_XCHACHA20_POLY1305)
    sealed = mp.seal_envelope(header=header, body_plaintext=body, sender_pubkey=sender,
        recipients=recipients, cek=cek, aead_nonce=nonce, xwing_encap_fn=encap,
        wrap_nonce_fn=lambda: b"w" * 24, sign_fn=lambda data: hmac.digest(b"test signer", data, "sha256"))
    assert calls == [r.xwing_public_key for r in originals]
    assert sealed.envelope.sender_pubkey == original_sender
    encryption = mp.XWingEncryptionHeader.decode(sealed.envelope.encryption_header_bytes)
    assert len(encryption.recipients) == 2 and encryption.aead_nonce == b"n" * 24
    for recipient in originals:
        opened = mp.open_envelope(sealed.envelope_bytes, require_cek_commitment=True,
            recipient_key_id=mp.compute_recipient_key_id(recipient.xwing_public_key),
            verify_signature_fn=lambda data, sig, pub:
                pub == original_sender and sig == hmac.digest(b"test signer", data, "sha256"),
            xwing_decap_fn=lambda ct: hashlib.sha256(ct).digest())
        assert opened.plaintext_body == b"approved"


def test_encapsulation_output_is_snapshotted_before_next_callback():
    ciphertext = bytearray(b"t" * mp.XWING_CIPHERTEXT_BYTES)

    def wrap_nonce():
        ciphertext[0] ^= 1
        return b"n" * 24

    sender = b"s" * mp.ML_DSA_65_PUBKEY_BYTES
    header = mp.MessageHeader(chain_id="test", sender_account=mp.derive_account_address(sender),
        visibility=mp.Visibility.PRIVATE, cipher_suite=mp.CipherSuite.XWING_XCHACHA20_POLY1305)
    sealed = mp.seal_envelope(header=header, body_plaintext=b"body", sender_pubkey=sender,
        sign_fn=lambda data: hmac.digest(b"test signer", data, "sha256"),
        recipients=[mp.RecipientSpec(xwing_public_key=b"k" * mp.XWING_PUBKEY_BYTES)],
        xwing_encap_fn=lambda _: (ciphertext, bytearray(b"s" * 32)), wrap_nonce_fn=wrap_nonce)
    encryption = mp.XWingEncryptionHeader.decode(sealed.envelope.encryption_header_bytes)
    assert encryption.recipients[0].xwing_ciphertext == b"t" * mp.XWING_CIPHERTEXT_BYTES


@pytest.mark.parametrize("kind", ["recipients", "chunks", "attachments"])
def test_repeated_fields_snapshot_lists_and_nested_buffers(kind):
    cid, _ = mp.cidv1_raw_from_bytes(b"chunk")
    nested = bytearray(cid)
    reference = mp.IpfsCidRef(cid_bin=nested, byte_length=5)
    if kind == "recipients":
        nested = bytearray(b"k" * 32)
        items = [mp.RecipientWrap(recipient_key_id=nested)]
        obj = mp.XWingEncryptionHeader(recipients=items)
    elif kind == "chunks":
        items = [mp.ManifestChunk(cid=reference)]
        obj = mp.Manifest(chunks=items, total_plaintext_bytes=5)
        obj.validate()
    else:
        items = [reference]
        obj = mp.TextMessage(attachments=items)
    encoded = obj.encode()
    nested[0] ^= 1
    items.clear()
    assert type(getattr(obj, kind)) is tuple
    assert len(getattr(obj, kind)) == 1
    assert obj.encode() == encoded


def test_manifest_chunker_snapshots_inputs_before_nonce_callback():
    payload, cek, header = b"p" * 9000, b"c" * 32, b"header"
    split = lambda data, key, head, nonce_fn=lambda i: bytes([i]) * 24: mp.split_manifest_chunks(
        data, chain_id="test", header_bytes=head, media_type="application/octet-stream",
        inner_schema_name="pf.document.bundle.v1", cek=key, chunk_size_bytes=4096, nonce_fn=nonce_fn)
    expected = split(payload, cek, header)
    owned = bytearray(payload), bytearray(cek), bytearray(header)

    def changing_nonce(i):
        owned[0].extend(b"z" * 51000)
        owned[1][0] ^= 1
        owned[2][0] ^= 1
        return bytes([i]) * 24

    manifest, blocks = split(*owned, nonce_fn=changing_nonce)
    assert (manifest, blocks) == expected and all(type(b) is bytes for b in blocks)
    assert mp.reassemble_manifest_chunks(manifest, blocks, chain_id="test", header_bytes=header, cek=cek) == payload

    owner = bytearray(payload)
    manifest, blocks = mp.split_manifest_chunks(memoryview(owner), chain_id="test", header_bytes=header,
        media_type="text/plain", inner_schema_name="pf.document.bundle.v1", cipher_suite=mp.CipherSuite.NONE)
    owner[0] ^= 1
    assert all(type(b) is bytes for b in blocks)
    assert mp.reassemble_manifest_chunks(manifest, blocks, chain_id="test", header_bytes=header) == payload


def test_fips203_both_coefficients_lengths_and_hash():
    public = bytes(1184)
    valid = bytes(1152) + public + hashlib.sha3_256(public).digest() + bytes(32)
    mp.validate_mlkem768_private(valid)
    for bad in (valid[1:], valid + b"x", valid[:2336] + bytes(64)):
        with pytest.raises(mp.MessageProtocolError):
            mp.validate_mlkem768_private(bad)
    for bad in (public[:-1], b"\x01\x0d\0" + public[3:], b"\0\x10\xd0" + public[3:]):
        with pytest.raises(mp.MessageProtocolError):
            mp.validate_mlkem768_public(bad)


def test_binding_lifetime_before_pin_and_private_recipient_domain():
    owner = bytes(mp.ML_DSA_65_PUBKEY_BYTES)
    b = mp.create_message_key_binding(chain_id="clock", account=mp.derive_account_address(owner),
        xwing_public_key=bytes(1216), created_at_unix_ms=10, key_epoch=1,
        account_pubkey=owner, sign_fn=lambda data: hashlib.sha256(data).digest())
    pins = {}
    def verify(now):
        return mp.verify_message_key_binding(b, now_ms=now, binding_pins=pins,
            verify_signature_fn=lambda data, sig, pub: hashlib.sha256(data).digest() == sig)
    for now in (9, 10 + mp.MAX_MESSAGE_KEY_LIFETIME_MS):
        with pytest.raises(mp.MessageProtocolError, match="expired"):
            verify(now)
        assert not pins
    assert verify(9 + mp.MAX_MESSAGE_KEY_LIFETIME_MS) == b
    def kek(name):
        return mp.derive_xwing_wrap_kek(bytes(32), bytes(32), b.key_id,
            kdf_info=mp._wrap_info(mp.PRIVATE_WRAP_V2, name))
    assert kek("alice") != kek("bob")
