use super::*;
use crate::{fastpay_transfer_lock_preimage_v1, fastpay_unwrap_lock_preimage_v1};
use proptest::prelude::*;

thread_local! {
    /// Decodes that reached the tag 6/7 canonical expansion.
    pub(super) static EXPANSIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Small deterministic generator; proptest supplies the seed.
struct Gen(u64);

impl Gen {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, bound: u64) -> u64 {
        self.next() % bound
    }
    fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }
    fn raw(&mut self, length: usize) -> Vec<u8> {
        (0..length).map(|_| self.next() as u8).collect()
    }
    fn lower(&mut self, bytes: usize) -> String {
        lower_hex(&self.raw(bytes))
    }
    /// Every shape of text today's acceptance lets through somewhere.
    fn hexish(&mut self, expected: Option<usize>) -> String {
        let size = expected.unwrap_or_else(|| self.below(40) as usize);
        match self.below(9) {
            0..=2 => self.lower(size),
            3 => {
                let size = self.below(40) as usize;
                self.lower(size)
            }
            4 => self.lower(size).to_uppercase(),
            5 => {
                let mut value = self.lower(size.max(1)).into_bytes();
                let at = self.below(value.len() as u64) as usize;
                value[at] = b'A' + (self.below(6) as u8);
                String::from_utf8(value).unwrap()
            }
            6 => {
                let mut value = self.lower(size.max(1));
                value.pop();
                value
            }
            7 => self.text(),
            _ => String::new(),
        }
    }
    /// Without the root profile feature a signature above 8,192 hex
    /// characters is refused, so half are short.
    fn attestation_signature(&mut self) -> String {
        match self.below(10) {
            0..=4 => self.lower(signature_bytes()),
            5..=8 => {
                let size = 1 + self.below(64) as usize;
                self.lower(size)
            }
            _ => self.hexish(Some(signature_bytes())),
        }
    }
    fn text(&mut self) -> String {
        const POOL: &[&str] = &[
            "",
            "PFT",
            "héllo-✓",
            "0x12",
            "zz",
            "ab cd",
            "ABCDEF",
            "abc",
            "00",
        ];
        if self.chance(50) {
            POOL[self.below(POOL.len() as u64) as usize].to_string()
        } else {
            (0..self.below(20))
                .map(|_| char::from(32 + self.below(95) as u8))
                .collect()
        }
    }
    fn validator_id(&mut self) -> String {
        match self.below(12) {
            0 => "v".repeat(255),
            1 => "w".repeat(256),
            2 => "x".repeat(300),
            3 => "välidator-ü".to_string(),
            4 => String::new(),
            _ => format!("validator-{}", self.below(40)),
        }
    }
    fn constant(&mut self, constant: &str) -> String {
        if self.chance(90) {
            constant.to_string()
        } else {
            self.text()
        }
    }
    fn domain(&mut self) -> OwnedCertificateDomain {
        OwnedCertificateDomain {
            schema: self.constant(OWNED_CERTIFICATE_DOMAIN_SCHEMA_V3),
            chain_id: self.text(),
            genesis_hash: self.hexish(Some(48)),
            protocol_version: self.next() as u32,
            registry_id: self.hexish(Some(48)),
        }
    }
    fn inputs(&mut self) -> Vec<OwnedObjectRef> {
        let count = if self.chance(5) {
            0
        } else {
            1 + self.below(20)
        };
        (0..count)
            .map(|_| OwnedObjectRef {
                id: self.hexish(Some(48)),
                version: self.next(),
            })
            .collect()
    }
    fn memos(&mut self) -> Vec<PaymentMemo> {
        (0..self.below(4))
            .map(|_| PaymentMemo {
                memo_type: self.hexish(None),
                memo_format: self.hexish(None),
                memo_data: self.hexish(None),
            })
            .collect()
    }
    fn recovery(&mut self) -> FastPayOrderRecoveryV1 {
        FastPayOrderRecoveryV1 {
            owner_key_epoch: if self.chance(70) {
                Some(self.next())
            } else {
                None
            },
            schema: self.constant(FASTPAY_ORDER_RECOVERY_SCHEMA_V1),
            committee_epoch: self.below(4),
            lock_id: String::new(),
            valid_from_height: self.next(),
            expires_at_height: self.next(),
            recovery_closes_at_height: self.next(),
        }
    }
    fn lock_id(&mut self, computed: String) -> String {
        match self.below(10) {
            0 => self.lower(48),
            1 => self.hexish(Some(48)),
            _ => computed,
        }
    }
    fn signed_order(&mut self) -> FastPaySignedOrderV1 {
        let owner_pubkey_hex = self.hexish(Some(key_bytes()));
        let owner_signature_hex = self.hexish(Some(signature_bytes()));
        if self.chance(60) {
            let mut order = OwnedTransferOrderV3 {
                domain: self.domain(),
                recovery: self.recovery(),
                inputs: self.inputs(),
                outputs: (0..self.below(4))
                    .map(|_| OwnedOutputSpec {
                        owner_pubkey_hex: self.hexish(Some(key_bytes())),
                        value: self.next(),
                        asset: self.text(),
                    })
                    .collect(),
                fee: self.next(),
                nonce: self.next(),
                memos: self.memos(),
            };
            order.recovery.lock_id = self.lock_id(fastpay_transfer_lock_id_v1(&order));
            FastPaySignedOrderV1::Transfer(SignedOwnedTransferOrderV3 {
                order,
                owner_pubkey_hex,
                owner_signature_hex,
            })
        } else {
            let mut order = OwnedUnwrapOrderV3 {
                domain: self.domain(),
                recovery: self.recovery(),
                inputs: self.inputs(),
                to_address: self.text(),
                amount: self.next(),
                asset: self.text(),
                fee: self.next(),
                nonce: self.next(),
                memos: self.memos(),
            };
            order.recovery.lock_id = self.lock_id(fastpay_unwrap_lock_id_v1(&order));
            FastPaySignedOrderV1::Unwrap(SignedOwnedUnwrapOrderV3 {
                order,
                owner_pubkey_hex,
                owner_signature_hex,
            })
        }
    }
    fn voters(&mut self) -> Vec<String> {
        let mut ids: Vec<_> = (0..1 + self.below(8))
            .map(|_| self.validator_id())
            .collect();
        if self.chance(95) {
            ids.sort();
            ids.dedup();
        }
        ids
    }
    fn reveal(&mut self) -> FastLanePrimaryTransactionV1 {
        let votes: Vec<_> = self
            .voters()
            .into_iter()
            .map(|id| (id, self.hexish(Some(signature_bytes()))))
            .collect();
        let certificate = match self.signed_order() {
            FastPaySignedOrderV1::Transfer(s) => {
                FastPayCertificateV1::Transfer(OwnedTransferCertificateV3 {
                    order: s.order,
                    owner_pubkey_hex: s.owner_pubkey_hex,
                    owner_signature_hex: s.owner_signature_hex,
                    votes: votes
                        .into_iter()
                        .map(|(validator_id, signature_hex)| OwnedTransferVote {
                            validator_id,
                            signature_hex,
                        })
                        .collect(),
                })
            }
            FastPaySignedOrderV1::Unwrap(s) => {
                FastPayCertificateV1::Unwrap(OwnedUnwrapCertificateV3 {
                    order: s.order,
                    owner_pubkey_hex: s.owner_pubkey_hex,
                    owner_signature_hex: s.owner_signature_hex,
                    votes: votes
                        .into_iter()
                        .map(|(validator_id, signature_hex)| OwnedUnwrapVote {
                            validator_id,
                            signature_hex,
                        })
                        .collect(),
                })
            }
        };
        FastLanePrimaryTransactionV1 {
            operation: FastLanePrimaryOperationV1::FastPayRecoveryReveal { certificate },
        }
    }
    fn cancel(&mut self) -> FastLanePrimaryTransactionV1 {
        let signed_order = self.signed_order();
        let mut header_domain = if self.chance(50) {
            signed_order.domain().clone()
        } else {
            self.domain()
        };
        if self.chance(90) {
            header_domain.schema = OWNED_CERTIFICATE_DOMAIN_SCHEMA_V3.to_string();
        }
        let header_epoch = if self.chance(50) {
            signed_order.recovery().committee_epoch
        } else {
            self.below(4)
        };
        let count = if self.chance(10) {
            0
        } else {
            self.voters().len()
        };
        let cancel_attestations = (0..count)
            .map(|_| FastPayCancelAttestationV1 {
                schema: if self.chance(97) {
                    FASTPAY_CANCEL_ATTESTATION_SCHEMA_V1.to_string()
                } else {
                    self.text()
                },
                domain: if self.chance(85) {
                    header_domain.clone()
                } else {
                    self.domain()
                },
                committee_epoch: if self.chance(85) {
                    header_epoch
                } else {
                    self.below(4)
                },
                lock_id: if self.chance(85) {
                    signed_order.recovery().lock_id.clone()
                } else {
                    self.lower(48)
                },
                inputs: if self.chance(85) {
                    signed_order.inputs().to_vec()
                } else {
                    self.inputs()
                },
                validator_id: self.validator_id(),
                signature_hex: self.attestation_signature(),
            })
            .collect();
        FastLanePrimaryTransactionV1 {
            operation: FastLanePrimaryOperationV1::FastPayRecoveryDecision {
                request: FastPayRecoveryDecisionRequestV1 {
                    schema: if self.chance(98) {
                        FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1.to_string()
                    } else {
                        self.text()
                    },
                    submitted_at_height: self.below(8),
                    signed_order,
                    cancel_attestations,
                },
            },
        }
    }
}

/// Inner tag 6/7 bytes and every signed string derived from a filing.
fn signed_strings(transaction: &FastLanePrimaryTransactionV1) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let order = match &transaction.operation {
        FastLanePrimaryOperationV1::FastPayRecoveryReveal { certificate } => {
            out.push(certificate.canonical_bytes().unwrap());
            match certificate {
                FastPayCertificateV1::Transfer(c) => {
                    FastPaySignedOrderV1::Transfer(SignedOwnedTransferOrderV3 {
                        order: c.order.clone(),
                        owner_pubkey_hex: c.owner_pubkey_hex.clone(),
                        owner_signature_hex: c.owner_signature_hex.clone(),
                    })
                }
                FastPayCertificateV1::Unwrap(c) => {
                    FastPaySignedOrderV1::Unwrap(SignedOwnedUnwrapOrderV3 {
                        order: c.order.clone(),
                        owner_pubkey_hex: c.owner_pubkey_hex.clone(),
                        owner_signature_hex: c.owner_signature_hex.clone(),
                    })
                }
            }
        }
        FastLanePrimaryOperationV1::FastPayRecoveryDecision { request } => {
            out.push(request.canonical_bytes_compact().unwrap());
            for attestation in &request.cancel_attestations {
                out.push(attestation.signing_bytes().unwrap());
            }
            request.signed_order.clone()
        }
        _ => unreachable!(),
    };
    out.push(order.canonical_bytes().unwrap());
    // Owner and vote signing bytes are the lock preimage followed by the lock id.
    match &order {
        FastPaySignedOrderV1::Transfer(s) => out.push(fastpay_transfer_lock_preimage_v1(&s.order)),
        FastPaySignedOrderV1::Unwrap(s) => out.push(fastpay_unwrap_lock_preimage_v1(&s.order)),
    }
    out.push(order.recovery().lock_id.as_bytes().to_vec());
    out
}

/// What the compact form accepts: a root-key profile filing within the
/// bounds of `FastPayProfileRules::COMPACT` whose tag 6/7 inner bytes exist.
/// Every cancel attestation, an extra unused one too, takes the compact
/// input cap, which the tag 7 form does not require.
fn inner_ok(transaction: &FastLanePrimaryTransactionV1) -> bool {
    let order_ok = |order: &FastPaySignedOrderV1| {
        let (outputs, memos) = match order {
            FastPaySignedOrderV1::Transfer(s) => (s.order.outputs.len(), s.order.memos.len()),
            FastPaySignedOrderV1::Unwrap(s) => (0, s.order.memos.len()),
        };
        order.recovery().owner_key_epoch.is_some()
            && order.inputs().len() <= crate::FASTPAY_COMPACT_INPUT_CAP
            && outputs <= MAX_OWNED_OUTPUTS_PER_TRANSFER
            && memos <= MAX_PAYMENT_MEMOS
    };
    match &transaction.operation {
        FastLanePrimaryOperationV1::FastPayRecoveryReveal { certificate } => {
            let order = match certificate {
                FastPayCertificateV1::Transfer(c) => {
                    FastPaySignedOrderV1::Transfer(SignedOwnedTransferOrderV3 {
                        order: c.order.clone(),
                        owner_pubkey_hex: String::new(),
                        owner_signature_hex: String::new(),
                    })
                }
                FastPayCertificateV1::Unwrap(c) => {
                    FastPaySignedOrderV1::Unwrap(SignedOwnedUnwrapOrderV3 {
                        order: c.order.clone(),
                        owner_pubkey_hex: String::new(),
                        owner_signature_hex: String::new(),
                    })
                }
            };
            order_ok(&order)
                && certificate
                    .canonical_bytes_for(FastPayProfileRules::COMPACT)
                    .is_ok()
        }
        FastLanePrimaryOperationV1::FastPayRecoveryDecision { request } => {
            order_ok(&request.signed_order)
                && request
                    .cancel_attestations
                    .iter()
                    .all(|a| a.inputs.len() <= crate::FASTPAY_COMPACT_INPUT_CAP)
                && request.canonical_bytes_compact().is_ok()
        }
        _ => false,
    }
}

/// Returns whether the filing was representable.
fn check_round_trip(original: &FastLanePrimaryTransactionV1) -> bool {
    let encoded = encode_compact_fastpay_filing(original);
    // The compact form refuses the filings tag 6/7 cannot encode, and one
    // more (a stated narrowing): an attestation above the compact input cap,
    // which tag 7 encodes (`compact_form_refuses_an_attestation_above_the_input_cap`).
    assert_eq!(encoded.is_ok(), inner_ok(original), "{encoded:?}");
    let Ok(encoded) = encoded else { return false };
    let decoded = decode_compact_fastpay_filing(&encoded).expect("decode");
    assert_eq!(&decoded, original);
    assert_eq!(
        decoded.canonical_bytes().ok(),
        original.canonical_bytes().ok()
    );
    assert_eq!(signed_strings(&decoded), signed_strings(original));
    assert_eq!(encode_compact_fastpay_filing(&decoded).unwrap(), encoded);
    true
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4_000))]

    #[test]
    fn compact_reveal_round_trips_generated_filings(seed in 1u64..) {
        let mut generator = Gen(seed);
        check_round_trip(&generator.reveal());
    }


    /// Any mutated buffer that still decodes re-encodes to itself, so a
    /// filing has exactly one compact encoding.
    #[test]
    fn compact_mutations_decode_only_to_their_own_encoding(seed in 1u64..) {
        let mut generator = Gen(seed);
        let filing = if generator.chance(50) { generator.reveal() } else { generator.cancel() };
        let Ok(encoded) = encode_compact_fastpay_filing(&filing) else { return Ok(()) };
        for _ in 0..8 {
            let mut mutated = encoded.clone();
            let at = generator.below(mutated.len() as u64) as usize;
            match generator.below(3) {
                0 => mutated[at] ^= 1 << generator.below(8),
                1 => mutated[at] = generator.below(4) as u8,
                _ => mutated.truncate(at),
            }
            if let Ok(decoded) = decode_compact_fastpay_filing(&mutated) {
                prop_assert_eq!(encode_compact_fastpay_filing(&decoded).unwrap(), mutated);
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(10_000))]

    #[test]
    fn compact_cancel_round_trips_generated_filings(seed in 1u64..) {
        let mut generator = Gen(seed);
        check_round_trip(&generator.cancel());
    }
}

/// Counts the representable share of generated filings, so the property
/// tests above are not vacuous.
#[test]
fn compact_generated_filings_cover_every_text_shape() {
    let (mut reveals, mut cancels, mut odd_text) = (0, 0, 0);
    for seed in 1..=3_000u64 {
        let mut generator = Gen(seed);
        let reveal = generator.reveal();
        let cancel = generator.cancel();
        if check_round_trip(&reveal) {
            reveals += 1;
            let FastLanePrimaryOperationV1::FastPayRecoveryReveal { certificate } =
                &reveal.operation
            else {
                unreachable!()
            };
            let (signature, genesis) = match certificate {
                FastPayCertificateV1::Transfer(c) => {
                    (&c.owner_signature_hex, &c.order.domain.genesis_hash)
                }
                FastPayCertificateV1::Unwrap(c) => {
                    (&c.owner_signature_hex, &c.order.domain.genesis_hash)
                }
            };
            if !is_lower_hex(signature) || !is_lower_hex(genesis) {
                odd_text += 1;
            }
        }
        if check_round_trip(&cancel) {
            cancels += 1;
        }
    }
    println!("compact generated filings: {reveals} reveals, {cancels} cancels representable of 3000 each; {odd_text} with non-hex text");
    assert!(reveals > 1_500 && cancels > 250 && odd_text > 300);
}

fn sample() -> (FastLanePrimaryTransactionV1, Vec<u8>) {
    for seed in 1.. {
        let mut generator = Gen(seed);
        let filing = generator.cancel();
        let FastLanePrimaryOperationV1::FastPayRecoveryDecision { request } = &filing.operation
        else {
            unreachable!()
        };
        let lock_rebuilt = match &request.signed_order {
            FastPaySignedOrderV1::Transfer(s) => {
                s.order.recovery.lock_id == fastpay_transfer_lock_id_v1(&s.order)
            }
            FastPaySignedOrderV1::Unwrap(s) => {
                s.order.recovery.lock_id == fastpay_unwrap_lock_id_v1(&s.order)
            }
        };
        if request.cancel_attestations.len() >= 2
            && request.signed_order.recovery().owner_key_epoch.is_some()
            && lock_rebuilt
        {
            if let Ok(encoded) = encode_compact_fastpay_filing(&filing) {
                return (filing, encoded);
            }
        }
    }
    unreachable!()
}

#[test]
fn compact_decoding_refuses_trailing_short_and_unknown_forms() {
    let (_, encoded) = sample();
    let mut trailing = encoded.clone();
    trailing.push(0);
    assert_eq!(
        decode_compact_fastpay_filing(&trailing),
        Err(bad("trailing bytes"))
    );
    for length in 0..encoded.len() {
        assert!(
            decode_compact_fastpay_filing(&encoded[..length]).is_err(),
            "prefix {length}"
        );
    }
    let mut tag = encoded.clone();
    tag[MAGIC.len()] = 6;
    assert_eq!(
        decode_compact_fastpay_filing(&tag),
        Err(bad("compact primary tag"))
    );
    // Byte after tag + height is the order kind.
    let mut kind = encoded.clone();
    kind[MAGIC.len() + 9] = 3;
    assert_eq!(
        decode_compact_fastpay_filing(&kind),
        Err(bad("compact order kind"))
    );
    // Domain schema flag follows the kind.
    let mut flag = encoded.clone();
    flag[MAGIC.len() + 10] = 2;
    assert_eq!(
        decode_compact_fastpay_filing(&flag),
        Err(bad("compact flag"))
    );
    let mut big = encoded;
    big.resize(FASTSWAP_MAX_INTENT_BYTES + 1, 0);
    assert!(matches!(
        decode_compact_fastpay_filing(&big),
        Err(FastSwapCodecError::LengthExceeded(_))
    ));
}

#[test]
fn compact_decoding_refuses_non_minimal_forms() {
    let read = |bytes: &[u8]| -> Result<String> {
        let mut reader = Reader { bytes, offset: 0 };
        reader.hex(Some(2))
    };
    assert_eq!(read(&[HEX_EXPECTED, 0xab, 0xcd]), Ok("abcd".into()));
    assert_eq!(
        read(&[HEX_PACKED, 0, 0, 0, 2, 0xab, 0xcd]),
        Err(bad("compact hex length"))
    );
    assert_eq!(read(&[HEX_PACKED, 0, 0, 0, 1, 0xab]), Ok("ab".into()));
    assert_eq!(
        read(&[HEX_TEXT, 0, 0, 0, 2, b'a', b'b']),
        Err(bad("compact hex text"))
    );
    assert_eq!(read(&[HEX_TEXT, 0, 0, 0, 0]), Err(bad("compact hex text")));
    assert_eq!(read(&[HEX_TEXT, 0, 0, 0, 2, b'A', b'B']), Ok("AB".into()));
    assert_eq!(read(&[3]), Err(bad("compact hex form")));
    let mut reader = Reader {
        bytes: &[0, 0, 0, 0, 1, b'v'],
        offset: 0,
    };
    assert_eq!(
        reader.validator_id(),
        Err(bad("compact validator id length"))
    );
    let mut reader = Reader {
        bytes: &[1, 0, 0, 0, 3, b'a', b'b', b'c'],
        offset: 0,
    };
    assert_eq!(reader.constant("abc"), Err(bad("compact constant")));

    // A lock id written out although it equals the rebuilt one is refused.
    let (filing, encoded) = sample();
    let FastLanePrimaryOperationV1::FastPayRecoveryDecision { request } = &filing.operation else {
        unreachable!()
    };
    let recovery = request.signed_order.recovery();
    let mut probe = Writer(encoded[..MAGIC.len() + 10].to_vec());
    probe.domain(request.signed_order.domain()).unwrap();
    probe.u8(1);
    probe.u64(recovery.owner_key_epoch.unwrap());
    probe
        .constant(&recovery.schema, FASTPAY_ORDER_RECOVERY_SCHEMA_V1)
        .unwrap();
    probe.u64(recovery.committee_epoch);
    let lock_at = probe.0.len();
    assert_eq!(&encoded[..lock_at], &probe.0[..]);
    assert_eq!(encoded[lock_at], 0, "sample lock id is rebuilt");
    let mut explicit = encoded[..lock_at].to_vec();
    explicit.extend_from_slice(&[1, HEX_EXPECTED]);
    explicit.extend_from_slice(&unhex(&recovery.lock_id));
    explicit.extend_from_slice(&encoded[lock_at + 1..]);
    assert_eq!(
        decode_compact_fastpay_filing(&explicit),
        Err(bad("compact lock id"))
    );
}

#[test]
fn compact_decoding_refuses_explicit_attestation_forms() {
    let (filing, _) = sample();
    let FastLanePrimaryOperationV1::FastPayRecoveryDecision { request } = &filing.operation else {
        unreachable!()
    };
    let order_part = {
        let mut writer = Writer::default();
        writer.signed_order(&request.signed_order).unwrap();
        writer.0
    };
    let mut header = MAGIC.to_vec();
    header.push(FASTLANE_PRIMARY_COMPACT_DECISION_TAG);
    header.extend_from_slice(&request.submitted_at_height.to_be_bytes());
    header.extend_from_slice(&order_part);
    let attestation = FastPayCancelAttestationV1 {
        schema: FASTPAY_CANCEL_ATTESTATION_SCHEMA_V1.into(),
        domain: request.signed_order.domain().clone(),
        committee_epoch: request.signed_order.recovery().committee_epoch,
        lock_id: request.signed_order.recovery().lock_id.clone(),
        inputs: request.signed_order.inputs().to_vec(),
        validator_id: "v".into(),
        signature_hex: "ab".into(),
    };
    let tail = |writer: &mut Writer| {
        writer.validator_id("v").unwrap();
        writer.hex("ab", Some(signature_bytes())).unwrap();
    };
    // Compact form decodes when the order domain is valid for attestations.
    let mut compact = Writer(header.clone());
    compact.u16(1).unwrap();
    compact.u8(0);
    compact.u8(0);
    compact.u8(0);
    tail(&mut compact);
    let mut explicit = Writer(header.clone());
    explicit.u16(1).unwrap();
    explicit.u8(0);
    explicit.u8(0);
    explicit.u8(1);
    explicit.domain(&attestation.domain).unwrap();
    explicit.u64(attestation.committee_epoch);
    explicit
        .hex(&attestation.lock_id, Some(HASH_BYTES))
        .unwrap();
    explicit.inputs(&attestation.inputs).unwrap();
    tail(&mut explicit);
    assert_eq!(
        decode_compact_fastpay_filing(&explicit.0),
        Err(bad("compact attestation form"))
    );
    let mut header_domain = Writer(header.clone());
    header_domain.u16(1).unwrap();
    header_domain.u8(1);
    header_domain.domain(&attestation.domain).unwrap();
    header_domain.u8(0);
    header_domain.u8(0);
    tail(&mut header_domain);
    assert_eq!(
        decode_compact_fastpay_filing(&header_domain.0),
        Err(bad("compact attestation domain"))
    );
    let mut header_epoch = Writer(header);
    header_epoch.u16(1).unwrap();
    header_epoch.u8(0);
    header_epoch.u8(1);
    header_epoch.u64(attestation.committee_epoch);
    header_epoch.u8(0);
    tail(&mut header_epoch);
    assert_eq!(
        decode_compact_fastpay_filing(&header_epoch.0),
        Err(bad("compact attestation epoch"))
    );
    let decoded = decode_compact_fastpay_filing(&compact.0);
    assert!(
        decoded.is_ok() || decoded == Err(bad("FastPay recovery decision")),
        "{decoded:?}"
    );
}

#[test]
fn compact_variants_carry_base64_and_take_their_id_from_the_compact_bytes() {
    let (filing, encoded) = sample();
    let old_id = filing.tx_id().ok();
    let compact = filing.compacted().unwrap();
    let FastLanePrimaryOperationV1::FastPayCompactRecoveryDecision { compact: bytes } =
        &compact.operation
    else {
        panic!("not compact")
    };
    assert_eq!(bytes, &encoded);
    assert_eq!(compact.canonical_bytes().unwrap(), encoded);
    assert_eq!(
        compact.tx_id().unwrap().0,
        crate::hash48(b"postfiat.fastlane.primary_transaction.v1", &encoded)
    );
    assert_ne!(compact.tx_id().ok(), old_id);
    assert_eq!(compact.expanded().unwrap().as_ref(), &filing);
    // The old form keeps its own id.
    assert_eq!(filing.tx_id().ok(), old_id);
    let json = serde_json::to_string(&compact).unwrap();
    let text = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &encoded);
    assert_eq!(
        json,
        format!(
            r#"{{"operation":{{"kind":"fast_pay_compact_recovery_decision","compact":"{text}"}}}}"#
        )
    );
    assert_eq!(
        serde_json::from_str::<FastLanePrimaryTransactionV1>(&json).unwrap(),
        compact
    );
    // Not exactly standard padded base64.
    let unpadded = json.replace('=', "");
    if unpadded != json {
        assert!(serde_json::from_str::<FastLanePrimaryTransactionV1>(&unpadded).is_err());
    }
    let url = json.replace('+', "-").replace('/', "_");
    if url != json {
        assert!(serde_json::from_str::<FastLanePrimaryTransactionV1>(&url).is_err());
    }
    // The variant must match the compact tag, and malformed bytes have no id.
    let swapped = FastLanePrimaryTransactionV1 {
        operation: FastLanePrimaryOperationV1::FastPayCompactRecoveryReveal {
            compact: encoded.clone(),
        },
    };
    assert_eq!(
        swapped.canonical_bytes(),
        Err(FastSwapCodecError::NonCanonical("compact primary tag"))
    );
    let mut trailing = encoded;
    trailing.push(0);
    let malformed = FastLanePrimaryTransactionV1 {
        operation: FastLanePrimaryOperationV1::FastPayCompactRecoveryDecision { compact: trailing },
    };
    assert!(malformed.tx_id().is_err() && malformed.expanded().is_err());
    // Compacting twice is the identity.
    assert_eq!(compact.compacted().unwrap(), compact);
}

/// A valid compact reveal with at least two votes, its bytes, and the offset
/// of its vote section (the last section of a reveal).
fn sample_reveal() -> (FastLanePrimaryTransactionV1, Vec<u8>, usize) {
    for seed in 1.. {
        let filing = Gen(seed).reveal();
        let FastLanePrimaryOperationV1::FastPayRecoveryReveal { certificate } = &filing.operation
        else {
            unreachable!()
        };
        if certificate.vote_count() < 2 {
            continue;
        }
        if let Ok(encoded) = encode_compact_fastpay_filing(&filing) {
            let mut reader = Reader {
                bytes: &encoded,
                offset: MAGIC.len() + 1,
            };
            reader.signed_order().unwrap();
            let offset = reader.offset;
            return (filing, encoded, offset);
        }
    }
    unreachable!()
}

fn votes_of(filing: &FastLanePrimaryTransactionV1) -> Vec<(String, String)> {
    let FastLanePrimaryOperationV1::FastPayRecoveryReveal { certificate } = &filing.operation
    else {
        unreachable!()
    };
    match certificate {
        FastPayCertificateV1::Transfer(c) => c
            .votes
            .iter()
            .map(|v| (v.validator_id.clone(), v.signature_hex.clone()))
            .collect(),
        FastPayCertificateV1::Unwrap(c) => c
            .votes
            .iter()
            .map(|v| (v.validator_id.clone(), v.signature_hex.clone()))
            .collect(),
    }
}

fn with_votes(encoded: &[u8], offset: usize, votes: &[(String, String)]) -> Vec<u8> {
    let mut writer = Writer(encoded[..offset].to_vec());
    writer
        .votes(votes.iter().map(|(id, sig)| (id.as_str(), sig.as_str())))
        .unwrap();
    writer.0
}

/// R3: a count above the ceiling, or above what the remaining bytes could
/// hold, is refused when it is read: the buffer ends right after the count,
/// so any per-item read would have failed with `UnexpectedEnd` instead.
#[test]
fn compact_counts_are_refused_when_read_before_any_item() {
    let (_, encoded, offset) = sample_reveal();
    for count in [26usize, 65_535] {
        let mut bytes = encoded[..offset].to_vec();
        bytes.extend_from_slice(&(count as u16).to_be_bytes());
        assert_eq!(
            decode_compact_fastpay_filing(&bytes),
            Err(bad("compact vote count"))
        );
    }
    // Within the ceiling but more than the remaining bytes could carry.
    let mut bytes = encoded[..offset].to_vec();
    bytes.extend_from_slice(&3u16.to_be_bytes());
    bytes.extend_from_slice(&[0; 11]);
    assert_eq!(
        decode_compact_fastpay_filing(&bytes),
        Err(bad("compact vote count"))
    );
    // The same for the attestations of a cancel.
    let (_, cancel) = sample();
    let mut reader = Reader {
        bytes: &cancel,
        offset: MAGIC.len() + 1,
    };
    reader.u64().unwrap();
    reader.signed_order().unwrap();
    for count in [26usize, 65_535] {
        let mut bytes = cancel[..reader.offset].to_vec();
        bytes.extend_from_slice(&(count as u16).to_be_bytes());
        assert_eq!(
            decode_compact_fastpay_filing(&bytes),
            Err(bad("compact attestation count"))
        );
    }
    // And for inputs (65 > 64) at the order's input count.
    let mut probe = Reader {
        bytes: &[0, 65],
        offset: 0,
    };
    assert_eq!(probe.inputs(), Err(bad("compact input count")));
}

/// F5: a compact reveal that decodes but whose certificate is invalid is
/// refused: unsorted or duplicate voters, no voters, more than the ceiling.
#[test]
fn compact_reveal_with_an_invalid_expanded_certificate_is_refused() {
    let (filing, encoded, offset) = sample_reveal();
    let votes = votes_of(&filing);
    assert_eq!(
        decode_compact_fastpay_filing(&with_votes(&encoded, offset, &votes)).unwrap(),
        filing
    );
    let certificate = Err(bad("FastPay recovery certificate"));
    let mut unsorted = votes.clone();
    unsorted.reverse();
    assert_eq!(
        decode_compact_fastpay_filing(&with_votes(&encoded, offset, &unsorted)),
        certificate
    );
    let duplicate = vec![votes[0].clone(), votes[0].clone()];
    assert_eq!(
        decode_compact_fastpay_filing(&with_votes(&encoded, offset, &duplicate)),
        certificate
    );
    assert_eq!(
        decode_compact_fastpay_filing(&with_votes(&encoded, offset, &[])),
        certificate
    );
    let many: Vec<_> = (0..26)
        .map(|i| (format!("v{i:02}"), "00".to_string()))
        .collect();
    assert_eq!(
        decode_compact_fastpay_filing(&with_votes(&encoded, offset, &many)),
        Err(bad("compact vote count"))
    );
    let ceiling: Vec<_> = many[..25].to_vec();
    assert!(decode_compact_fastpay_filing(&with_votes(&encoded, offset, &ceiling)).is_ok());
}

/// F5: invalid UTF-8 in text and in validator ids, and the memo hex flag.
#[test]
fn compact_text_ids_and_memo_hex_forms_are_checked() {
    let mut text = Reader {
        bytes: &[0, 0, 0, 2, 0xff, 0xfe],
        offset: 0,
    };
    assert_eq!(text.text(), Err(bad("compact text")));
    let mut id = Reader {
        bytes: &[2, 0xff, 0xfe],
        offset: 0,
    };
    assert_eq!(id.validator_id(), Err(bad("compact text")));
    // A memo field has no fixed length, so the raw-without-length form is
    // refused, raw lower-case hex is packed, and lower-case hex as text is
    // not a minimal form.
    let mut expected = Reader {
        bytes: &[HEX_EXPECTED, 0xab],
        offset: 0,
    };
    assert_eq!(expected.hex(None), Err(bad("compact hex form")));
    let mut packed = Reader {
        bytes: &[HEX_PACKED, 0, 0, 0, 1, 0xab],
        offset: 0,
    };
    assert_eq!(packed.hex(None).unwrap(), "ab");
    let mut as_text = Reader {
        bytes: &[HEX_TEXT, 0, 0, 0, 2, b'a', b'b'],
        offset: 0,
    };
    assert_eq!(as_text.hex(None), Err(bad("compact hex text")));
    let mut upper = Reader {
        bytes: &[HEX_TEXT, 0, 0, 0, 2, b'A', b'B'],
        offset: 0,
    };
    assert_eq!(upper.hex(None).unwrap(), "AB");
    let mut unknown = Reader {
        bytes: &[3],
        offset: 0,
    };
    assert_eq!(unknown.hex(None), Err(bad("compact hex form")));
}

/// F3/decision 4: the compact form exists only on the root-key profile.
#[test]
fn compact_form_is_refused_outside_the_root_key_profile() {
    let (filing, encoded, _) = sample_reveal();
    let mut default_profile = filing.clone();
    if let FastLanePrimaryOperationV1::FastPayRecoveryReveal { certificate } =
        &mut default_profile.operation
    {
        match certificate {
            FastPayCertificateV1::Transfer(c) => c.order.recovery.owner_key_epoch = None,
            FastPayCertificateV1::Unwrap(c) => c.order.recovery.owner_key_epoch = None,
        }
    }
    assert!(encode_compact_fastpay_filing(&default_profile).is_err());
    // The owner key epoch flag is the first byte of the recovery block.
    let mut reader = Reader {
        bytes: &encoded,
        offset: MAGIC.len() + 2,
    };
    reader.domain().unwrap();
    let mut cleared = encoded.clone();
    cleared[reader.offset] = 0;
    assert_eq!(
        decode_compact_fastpay_filing(&cleared),
        Err(bad("compact filing outside the root-key profile"))
    );
    let rules = FastPayProfileRules::COMPACT;
    let compact = filing.compacted().unwrap();
    assert!(compact.check_fastpay_filing_form(false, rules).is_err());
    assert!(compact
        .check_fastpay_filing_form(true, FastPayProfileRules::LEGACY)
        .is_err());
    assert!(compact.check_fastpay_filing_form(true, rules).is_ok());
    assert!(filing.check_fastpay_filing_form(true, rules).is_err());
    assert!(filing.check_fastpay_filing_form(false, rules).is_ok());
    assert!(filing
        .check_fastpay_filing_form(true, FastPayProfileRules::LEGACY)
        .is_ok());
}

/// P7: the decoded base64 length is bounded at deserialization: 131,072
/// bytes parse, 131,073 (whose text passes the encoded-length bound) do not.
#[test]
fn compact_base64_bounds_the_decoded_length() {
    let json = |length: usize| {
        let text = base64::Engine::encode(
            &base64::engine::general_purpose::STANDARD,
            vec![0u8; length],
        );
        format!(
            r#"{{"operation":{{"kind":"fast_pay_compact_recovery_decision","compact":"{text}"}}}}"#
        )
    };
    let cap = crate::FASTSWAP_MAX_INTENT_BYTES;
    assert_eq!(cap, 131_072);
    assert!(serde_json::from_str::<FastLanePrimaryTransactionV1>(&json(cap)).is_ok());
    let Err(error) = serde_json::from_str::<FastLanePrimaryTransactionV1>(&json(cap + 1)) else {
        panic!("131,073 decoded bytes parsed");
    };
    assert!(
        error.to_string().contains("exceeds the byte limit"),
        "{error}"
    );
}

/// P7: trailing bytes are refused before the canonical expansion.
#[test]
fn compact_trailing_bytes_are_refused_before_expansion() {
    let (filing, encoded) = sample();
    let expansions = || EXPANSIONS.with(std::cell::Cell::get);
    let before = expansions();
    assert_eq!(decode_compact_fastpay_filing(&encoded).unwrap(), filing);
    assert_eq!(expansions(), before + 1);
    let mut trailing = encoded.clone();
    trailing.push(0);
    assert_eq!(
        decode_compact_fastpay_filing(&trailing),
        Err(bad("trailing bytes"))
    );
    assert_eq!(expansions(), before + 1, "expanded before refusing");
}

/// P8 (a stated narrowing): a decision whose extra, unused cancel
/// attestation carries more than 64 inputs has no compact form, while its
/// text form (tag 7, before the activation height) encodes.
#[test]
fn compact_form_refuses_an_attestation_above_the_input_cap() {
    // A generated decision whose text form encodes too.
    let mut filing = (1..)
        .map(|seed| Gen(seed).cancel())
        .find(|filing| {
            let FastLanePrimaryOperationV1::FastPayRecoveryDecision { request } = &filing.operation
            else {
                return false;
            };
            request.cancel_attestations.len() >= 2
                && filing.tx_id().is_ok()
                && encode_compact_fastpay_filing(filing).is_ok()
        })
        .unwrap();
    let FastLanePrimaryOperationV1::FastPayRecoveryDecision { request } = &mut filing.operation
    else {
        unreachable!()
    };
    let extra = request.cancel_attestations.last_mut().unwrap();
    extra.inputs = (0..=crate::FASTPAY_COMPACT_INPUT_CAP as u64)
        .map(|version| OwnedObjectRef {
            id: "ab".repeat(48),
            version,
        })
        .collect();
    assert_eq!(extra.inputs.len(), 65);
    assert!(filing.tx_id().is_ok(), "the text form encodes");
    assert!(filing
        .check_fastpay_filing_form(true, crate::FastPayProfileRules::LEGACY)
        .is_ok());
    assert_eq!(
        encode_compact_fastpay_filing(&filing),
        Err(bad("compact input count"))
    );
}
