use super::*;

pub const PAGE_ROWS: usize = 8;
pub const PAGE_BYTES: usize = 128 * 1024;
pub const MAX_ROWS: usize = 4096;
const MAX_BYTES: usize = 2 * 1024 * 1024;

pub fn serialize<T: Serialize, S: serde::Serializer>(rows: &[T], s: S) -> Result<S::Ok, S::Error> {
    s.collect_seq(rows.chunks(PAGE_ROWS))
}
pub fn deserialize<'de, T: Deserialize<'de> + Serialize, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Vec<T>, D::Error> {
    struct Pages<T>(std::marker::PhantomData<T>);
    impl<'de, T: Deserialize<'de> + Serialize> serde::de::Visitor<'de> for Pages<T> {
        type Value = Vec<T>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("bounded handoff pages")
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut seq: A,
        ) -> Result<Self::Value, A::Error> {
            let mut rows = Vec::new();
            let mut total = 0;
            while let Some(page) = seq.next_element::<Vec<T>>()? {
                if rows.len() % PAGE_ROWS != 0
                    || rows.len() >= MAX_ROWS
                    || page.is_empty()
                    || page.len() > PAGE_ROWS
                {
                    return Err(serde::de::Error::custom("invalid handoff page"));
                }
                let bytes = serde_json::to_vec(&page)
                    .map_err(serde::de::Error::custom)?
                    .len();
                total += bytes;
                if bytes > PAGE_BYTES || total > MAX_BYTES {
                    return Err(serde::de::Error::custom("handoff byte limit"));
                }
                rows.extend(page);
            }
            Ok(rows)
        }
    }
    d.deserialize_seq(Pages(std::marker::PhantomData))
}

impl FastLaneHandoffV1 {
    /// Merkle leaves commit section, index, cardinality and exact typed rows.
    /// The final node commits leaf count so odd-level padding is unambiguous.
    pub fn page_root(&self) -> Result<[u8; 48], FastSwapCodecError> {
        let invalid = FastSwapCodecError::LengthExceeded("handoff pages");
        let mut level = Vec::<[u8; 48]>::new();
        let mut total = 0;
        macro_rules! section {
            ($tag:expr,$rows:expr) => {
                if $rows.len() > MAX_ROWS {
                    return Err(invalid);
                }
                for (index, page) in $rows.chunks(PAGE_ROWS).enumerate() {
                    let bytes =
                        serde_json::to_vec(&($tag, index, page)).map_err(|_| invalid.clone())?;
                    total += bytes.len();
                    if bytes.len() > PAGE_BYTES || total > MAX_BYTES {
                        return Err(invalid);
                    }
                    level.push(hash48(b"fastlane.page.v2", &bytes));
                }
            };
        }
        section!(0, self.objects);
        section!(1, self.exit_claims);
        section!(2, self.terminals);
        section!(3, self.imported_deposits);
        section!(4, self.reservations);
        section!(5, self.pending);
        let mut root = (level.len() as u32).to_be_bytes().to_vec();
        while level.len() > 1 {
            level = level
                .chunks(2)
                .map(|pair| {
                    let mut data = pair[0].to_vec();
                    data.extend_from_slice(pair.last().unwrap());
                    hash48(b"fastlane.branch.v2", &data)
                })
                .collect();
        }
        if let Some(top) = level.first() {
            root.extend_from_slice(top)
        }
        Ok(hash48(b"fastlane.manifest.v2", &root))
    }
    pub fn check_locks(&self) -> Result<(), FastSwapCodecError> {
        if !self.reservations.windows(2).all(|p| p[0].0 < p[1].0)
            || !self.pending.windows(2).all(|p| p[0].swap_id < p[1].swap_id)
            || self.reservations.iter().any(|(k, r)| {
                self.objects.binary_search_by_key(k, |o| o.key).is_err()
                    || !self
                        .pending
                        .binary_search_by_key(&r.swap_id, |s| s.swap_id)
                        .is_ok_and(|i| {
                            self.pending[i].intent_id == r.intent_id
                                && self.pending[i].effects_digest == r.effects_digest
                        })
            })
        {
            return Err(FastSwapCodecError::NonCanonical("handoff locks"));
        }
        let locked = self
            .reservations
            .iter()
            .map(|(_, r)| r.swap_id)
            .collect::<std::collections::BTreeSet<_>>();
        if self.pending.iter().any(|s| {
            !locked.contains(&s.swap_id)
                || self
                    .terminals
                    .binary_search_by_key(&s.swap_id, |t| t.swap_id)
                    .is_ok()
                || !matches!(
                    s.status,
                    FastSwapLocalStatusV1::Prepared
                        | FastSwapLocalStatusV1::DecisionLocked
                        | FastSwapLocalStatusV1::DecidedConfirm
                        | FastSwapLocalStatusV1::DecidedCancel
                )
        }) {
            return Err(FastSwapCodecError::NonCanonical("handoff pending"));
        }
        Ok(())
    }
}

// Encode a common handoff once, regardless of the quorum size.
impl Serialize for FastLaneCheckpointCertificateV1 {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let shared = self.votes.first().filter(|v| {
            v.checkpoint.handoff.is_some()
                && self.votes.iter().all(|w| w.checkpoint == v.checkpoint)
        });
        let mut out = s.serialize_struct(
            "FastLaneCheckpointCertificateV1",
            if shared.is_some() { 2 } else { 1 },
        )?;
        if let Some(v) = shared {
            out.serialize_field("checkpoint", &v.checkpoint)?;
            out.serialize_field(
                "signers",
                &self
                    .votes
                    .iter()
                    .map(|v| (&v.validator_id, &v.signature))
                    .collect::<Vec<_>>(),
            )?;
        } else {
            out.serialize_field("votes", &self.votes)?
        }
        out.end()
    }
}
impl<'de> Deserialize<'de> for FastLaneCheckpointCertificateV1 {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Wire {
            checkpoint: Option<FastLaneCheckpointV1>,
            signers: Option<Vec<(String, Vec<u8>)>>,
            votes: Option<Vec<FastLaneCheckpointVoteV1>>,
        }
        let w = Wire::deserialize(d)?;
        let votes = match (w.checkpoint, w.signers, w.votes) {
            (None, None, Some(v))
                if v.len() <= FASTSWAP_MAX_VALIDATORS
                    && v.iter().all(|x| x.checkpoint.handoff.is_none()) =>
            {
                v
            }
            (Some(c), Some(signers), None)
                if c.handoff.is_some()
                    && signers.len() <= FASTSWAP_MAX_VALIDATORS
                    && c.canonical_bytes().is_ok() =>
            {
                signers
                    .into_iter()
                    .map(|(validator_id, signature)| FastLaneCheckpointVoteV1 {
                        validator_id,
                        signature,
                        checkpoint: c.clone(),
                    })
                    .collect()
            }
            _ => return Err(serde::de::Error::custom("invalid checkpoint certificate")),
        };
        Ok(Self { votes })
    }
}

#[test]
fn text_fastpay_roster_must_fit_the_filing_limit() {
    let roster = |n| {
        FastPayRecoveryCommitteeV1::from_public_keys(
            "pft".into(),
            "ab".repeat(48),
            1,
            1,
            1,
            100,
            (0..n)
                .map(|i| (format!("{i:0255}"), format!("{:03904x}", i + 1)))
                .collect(),
        )
    };
    assert!(roster(7).is_ok());
    assert!(roster(8).is_err());
    assert!(roster(64).is_err());
}
