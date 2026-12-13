import ConsensusV2.Types
import ConsensusV2.Quorum
import ConsensusV2.StateMachine
import ConsensusV2.Safety

/-!
# Compact Consensus Vote Sets & Height-Gated Verification

Hand-written Lean 4 model of Post Fiat's compact consensus vote codec, committee slot checks,
height-gated certificate verification, and composition with BFT commit agreement.

Modeled Rust sources:
- `crates/types/src/compact_vote.rs` (`CompactVoteSet`, `CompactVote`, `CompactVoteSetKind`,
  `CompactVoteSetError`, `validate`, `encode`, `decode`, `from_signatures`, `check_slot`)
- `crates/ordering_fast/src/consensus_v2/compact.rs` (`qc_kind`, `compact_at`, `pack`,
  `check_compact`, `resolve_signature`, `set_proposal_signature`)
- `crates/ordering_fast/src/consensus_v2.rs` (`verify_consensus_v2_qc`,
  `verify_consensus_v2_proposal`, `verify_consensus_v2_commit`, `ConsensusV2ValidatorSet`)

## Main Theorems
1. `CompactVoteSet.decode_encode_eq` / `CompactVoteSet.encode_decode_eq`: exact byte-level
   canonical codec roundtrip for `CompactVoteSet` header + vote records.
2. `compact_roundtrip_eq`: packing valid canonical signed votes into a `CompactVoteSet`,
   encoding to bytes, decoding back, and unpacking recovers the exact vote list.
3. `compact_rejects_wrong_committee_root`: wrong `committee_root` is refused before any
   key lookup or signature verification (`#579`).
4. `compact_rejects_duplicate_or_oob_position`: duplicate, out-of-order, or out-of-bounds
   `signer_position` is refused before any key lookup or signature verification (`#579`).
5. `compact_rejects_mismatched_scheme`: any vote whose `scheme ≠ committee.vote_scheme()`
   (including reserved SLH-DSA tags or ML-DSA-87 on an ML-DSA-65 committee) is refused before
   signature verification (`#579`).
6. `compact_activation_equivalence`: at `h ≥ compact_vote_activation_height`, height-gated
   compact QC verification accepts iff legacy `verifyQC` accepts.
7. `bft_commit_agreement_compact`: composing with `ConsensusV2.Safety.bft_commit_agreement`,
   no two distinct blocks can commit at the same height under compact votes for any committee
   size `n ≥ 1` and up to `f` Byzantine validators (`2 * q > n + f`).
-/

namespace ConsensusV2

/-! ## Format Constants, Vote Set Kinds, and Signature Schemes (`compact_vote.rs`) -/

/-- Wire format version byte (`COMPACT_VOTE_SET_VERSION = 0x01`). -/
def compactVoteSetVersion : UInt8 := 0x01

/-- Length in bytes of a committee or registry root (`COMPACT_VOTE_COMMITTEE_ROOT_BYTES = 48`). -/
def compactVoteCommitteeRootBytes : Nat := 48

/-- Byte length of the fixed header: version (1) + kind (1) + root (48) + n (2) + k (2) = 54. -/
def compactVoteSetHeaderBytes : Nat := 1 + 1 + compactVoteCommitteeRootBytes + 2 + 2

/-- Overhead bytes per vote record: position (2) + scheme tag (1) + sig len (2) = 5. -/
def compactVoteRecordOverheadBytes : Nat := 2 + 1 + 2

/-- Maximum committee size accepted by the codec (`COMPACT_VOTE_SET_MAX_COMMITTEE = 1024`). -/
def compactVoteSetMaxCommittee : Nat := 1024

/-- Models `postfiat_types::compact_vote::CompactVoteSetKind` (byte 1 of header). -/
inductive CompactVoteSetKind where
  | blockCertificate
  | prepare
  | precommit
  | timeoutCertificate
  | proposalSignature
  deriving DecidableEq, Repr, Inhabited

namespace CompactVoteSetKind

/-- Models `CompactVoteSetKind::tag`. -/
def tag : CompactVoteSetKind → UInt8
  | .blockCertificate => 0x01
  | .prepare => 0x02
  | .precommit => 0x03
  | .timeoutCertificate => 0x04
  | .proposalSignature => 0x05

/-- Models `CompactVoteSetKind::from_tag`. -/
def fromTag (b : UInt8) : Option CompactVoteSetKind :=
  if b == 0x01 then some .blockCertificate
  else if b == 0x02 then some .prepare
  else if b == 0x03 then some .precommit
  else if b == 0x04 then some .timeoutCertificate
  else if b == 0x05 then some .proposalSignature
  else none

theorem fromTag_tag (k : CompactVoteSetKind) : fromTag k.tag = some k := by
  cases k <;> rfl

theorem tag_of_fromTag_eq_some {b : UInt8} {k : CompactVoteSetKind} (h : fromTag b = some k) :
    k.tag = b := by
  unfold fromTag at h
  split at h
  · rename_i h1
    simp only [Option.some.injEq] at h
    subst h
    exact (beq_iff_eq.mp h1).symm
  · split at h
    · rename_i h2
      simp only [Option.some.injEq] at h
      subst h
      exact (beq_iff_eq.mp h2).symm
    · split at h
      · rename_i h3
        simp only [Option.some.injEq] at h
        subst h
        exact (beq_iff_eq.mp h3).symm
      · split at h
        · rename_i h4
          simp only [Option.some.injEq] at h
          subst h
          exact (beq_iff_eq.mp h4).symm
        · split at h
          · rename_i h5
            simp only [Option.some.injEq] at h
            subst h
            exact (beq_iff_eq.mp h5).symm
          · cases h

end CompactVoteSetKind

/-- Models `qc_kind` in `crates/ordering_fast/src/consensus_v2/compact.rs`. -/
def qcKind : Phase → CompactVoteSetKind
  | .prepare => .prepare
  | .precommit => .precommit

/-- Models `postfiat_crypto_provider::signature::SignatureScheme`. -/
inductive SignatureScheme where
  | mlDsa65
  | mlDsa87
  | slhDsaSha2_256s
  | slhDsaShake256s
  deriving DecidableEq, Repr, Inhabited

namespace SignatureScheme

/-- Models `compact_scheme_tag` (`compact_vote.rs`). -/
def tag : SignatureScheme → UInt8
  | .mlDsa65 => 0x01
  | .mlDsa87 => 0x02
  | .slhDsaSha2_256s => 0x03
  | .slhDsaShake256s => 0x04

/-- Models `compact_scheme_from_tag` (`compact_vote.rs`). -/
def fromTag (b : UInt8) : Option SignatureScheme :=
  if b == 0x01 then some .mlDsa65
  else if b == 0x02 then some .mlDsa87
  else if b == 0x03 then some .slhDsaSha2_256s
  else if b == 0x04 then some .slhDsaShake256s
  else none

/-- Exact signature byte length (`SignatureScheme::signature_len`, FIPS 204 / FIPS 205). -/
def signatureLen : SignatureScheme → Nat
  | .mlDsa65 => 3309
  | .mlDsa87 => 4627
  | .slhDsaSha2_256s => 29792
  | .slhDsaShake256s => 29792

theorem fromTag_tag (s : SignatureScheme) : fromTag s.tag = some s := by
  cases s <;> rfl

theorem tag_of_fromTag_eq_some {b : UInt8} {s : SignatureScheme} (h : fromTag b = some s) :
    s.tag = b := by
  unfold fromTag at h
  split at h
  · rename_i h1
    simp only [Option.some.injEq] at h
    subst h
    exact (beq_iff_eq.mp h1).symm
  · split at h
    · rename_i h2
      simp only [Option.some.injEq] at h
      subst h
      exact (beq_iff_eq.mp h2).symm
    · split at h
      · rename_i h3
        simp only [Option.some.injEq] at h
        subst h
        exact (beq_iff_eq.mp h3).symm
      · split at h
        · rename_i h4
          simp only [Option.some.injEq] at h
          subst h
          exact (beq_iff_eq.mp h4).symm
        · cases h

theorem signatureLen_lt_u16 (s : SignatureScheme) : s.signatureLen < 65536 := by
  cases s <;> decide

end SignatureScheme

/-! ## Compact Vote Structures & Codec (`compact_vote.rs`) -/

/-- Models `postfiat_types::compact_vote::CompactVote`. -/
structure CompactVote where
  signerPosition : Nat
  scheme : SignatureScheme
  signature : List UInt8
  deriving DecidableEq, Repr, Inhabited

/-- Models `postfiat_types::compact_vote::CompactVoteSet`. -/
structure CompactVoteSet where
  kind : CompactVoteSetKind
  committeeRoot : List UInt8
  committeeSize : Nat
  votes : List CompactVote
  deriving DecidableEq, Repr, Inhabited

/-- Models `postfiat_types::compact_vote::CompactVoteSetError`. -/
inductive CompactVoteSetError where
  | tooShort (len : Nat)
  | unsupportedVersion (version : UInt8)
  | unknownKind (tag : UInt8)
  | invalidCommitteeRootLen (found : Nat)
  | committeeSize (size : Nat)
  | voteCount (count committeeSize : Nat)
  | proposalVoteCount (count : Nat)
  | signerOutsideCommittee (position committeeSize : Nat)
  | signerNotAscending (position previous : Nat)
  | unknownSchemeTag (tag : UInt8)
  | signatureLength (scheme : SignatureScheme) (expected found : Nat)
  | truncated
  | trailingBytes (count : Nat)
  deriving DecidableEq, Repr, Inhabited

/-- Big-endian 16-bit unsigned integer encoding. -/
def u16ToBeBytes (n : Nat) : List UInt8 :=
  [UInt8.ofNat (n / 256), UInt8.ofNat (n % 256)]

/-- Big-endian 16-bit unsigned integer decoding. -/
def u16FromBeBytes (hi lo : UInt8) : Nat :=
  hi.toNat * 256 + lo.toNat

theorem u16FromBeBytes_toBeBytes {n : Nat} (hn : n < 65536) :
    u16FromBeBytes (UInt8.ofNat (n / 256)) (UInt8.ofNat (n % 256)) = n := by
  unfold u16FromBeBytes
  have hhi : (UInt8.ofNat (n / 256)).toNat = n / 256 :=
    UInt8.toNat_ofNat_of_lt (show n / 256 < 256 by omega)
  have hlo : (UInt8.ofNat (n % 256)).toNat = n % 256 :=
    UInt8.toNat_ofNat_of_lt (show n % 256 < 256 from Nat.mod_lt n (by decide))
  rw [hhi, hlo]
  omega

theorem u16ToBeBytes_fromBeBytes (hi lo : UInt8) :
    u16ToBeBytes (u16FromBeBytes hi lo) = [hi, lo] := by
  unfold u16ToBeBytes u16FromBeBytes
  have hhi : hi.toNat < 256 := UInt8.toNat_lt hi
  have hlo : lo.toNat < 256 := UInt8.toNat_lt lo
  have hdiv : (hi.toNat * 256 + lo.toNat) / 256 = hi.toNat := by omega
  have hmod : (hi.toNat * 256 + lo.toNat) % 256 = lo.toNat := by omega
  rw [hdiv, hmod, UInt8.ofNat_toNat, UInt8.ofNat_toNat]

/-- Per-record validation loop matching `CompactVoteSet::validate` (`compact_vote.rs`). -/
def validateVotes (committeeSize : Nat) :
    Option Nat → List CompactVote → Except CompactVoteSetError Unit
  | _, [] => .ok ()
  | prev, v :: rest =>
    if v.signerPosition ≥ committeeSize then
      .error (.signerOutsideCommittee v.signerPosition committeeSize)
    else
      match prev with
      | some p =>
        if v.signerPosition ≤ p then
          .error (.signerNotAscending v.signerPosition p)
        else if v.signature.length != v.scheme.signatureLen then
          .error (.signatureLength v.scheme v.scheme.signatureLen v.signature.length)
        else
          validateVotes committeeSize (some v.signerPosition) rest
      | none =>
        if v.signature.length != v.scheme.signatureLen then
          .error (.signatureLength v.scheme v.scheme.signatureLen v.signature.length)
        else
          validateVotes committeeSize (some v.signerPosition) rest

/-- Models `CompactVoteSet::validate` (`compact_vote.rs`). -/
def CompactVoteSet.validate (s : CompactVoteSet) : Except CompactVoteSetError Unit :=
  if s.committeeRoot.length != compactVoteCommitteeRootBytes then
    .error (.invalidCommitteeRootLen s.committeeRoot.length)
  else if s.committeeSize == 0 || s.committeeSize > compactVoteSetMaxCommittee then
    .error (.committeeSize s.committeeSize)
  else if s.votes.length == 0 || s.votes.length > s.committeeSize then
    .error (.voteCount s.votes.length s.committeeSize)
  else if s.kind == .proposalSignature && s.votes.length != 1 then
    .error (.proposalVoteCount s.votes.length)
  else
    validateVotes s.committeeSize none s.votes

/-- Encodes a single `CompactVote` record (`2 + 1 + 2 + signature.length` bytes). -/
def encodeVote (v : CompactVote) : List UInt8 :=
  u16ToBeBytes v.signerPosition ++ [v.scheme.tag] ++ u16ToBeBytes v.signature.length ++ v.signature

/-- Encodes a list of `CompactVote` records in order. -/
def encodeVotes : List CompactVote → List UInt8
  | [] => []
  | v :: rest => encodeVote v ++ encodeVotes rest

/-- Exact encoded byte length of a list of vote records. -/
def encodedVotesLen : List CompactVote → Nat
  | [] => 0
  | v :: rest => compactVoteRecordOverheadBytes + v.signature.length + encodedVotesLen rest

/-- Models `CompactVoteSet::encoded_len` (`compact_vote.rs`). -/
def CompactVoteSet.encodedLen (s : CompactVoteSet) : Nat :=
  compactVoteSetHeaderBytes + encodedVotesLen s.votes

/-- Models `CompactVoteSet::encode` (`compact_vote.rs`). -/
def CompactVoteSet.encode (s : CompactVoteSet) : Except CompactVoteSetError (List UInt8) :=
  match s.validate with
  | .error e => .error e
  | .ok () =>
    .ok ([compactVoteSetVersion, s.kind.tag] ++ s.committeeRoot ++
      u16ToBeBytes s.committeeSize ++ u16ToBeBytes s.votes.length ++ encodeVotes s.votes)

/-- Decodes `count` vote records from `rest`, refusing OOB, non-ascending/duplicate,
    unknown scheme tags, mismatched signature lengths, or truncated records. -/
def decodeVotes (committeeSize : Nat) :
    Nat → Option Nat → List UInt8 → Except CompactVoteSetError (List CompactVote × List UInt8)
  | 0, _, rest => .ok ([], rest)
  | count + 1, prev, rest =>
    match rest with
    | b0 :: b1 :: b2 :: b3 :: b4 :: afterHead =>
      let pos := u16FromBeBytes b0 b1
      if pos ≥ committeeSize then
        .error (.signerOutsideCommittee pos committeeSize)
      else
        match prev with
        | some p =>
          if pos ≤ p then
            .error (.signerNotAscending pos p)
          else
            match SignatureScheme.fromTag b2 with
            | none => .error (.unknownSchemeTag b2)
            | some scheme =>
              let sigLen := u16FromBeBytes b3 b4
              let expected := scheme.signatureLen
              if sigLen != expected then
                .error (.signatureLength scheme expected sigLen)
              else if afterHead.length < sigLen then
                .error .truncated
              else
                let sig := afterHead.take sigLen
                let afterSig := afterHead.drop sigLen
                match decodeVotes committeeSize count (some pos) afterSig with
                | .error e => .error e
                | .ok (more, tail) =>
                  .ok ({ signerPosition := pos, scheme := scheme, signature := sig } :: more, tail)
        | none =>
          match SignatureScheme.fromTag b2 with
          | none => .error (.unknownSchemeTag b2)
          | some scheme =>
            let sigLen := u16FromBeBytes b3 b4
            let expected := scheme.signatureLen
            if sigLen != expected then
              .error (.signatureLength scheme expected sigLen)
            else if afterHead.length < sigLen then
              .error .truncated
            else
              let sig := afterHead.take sigLen
              let afterSig := afterHead.drop sigLen
              match decodeVotes committeeSize count (some pos) afterSig with
              | .error e => .error e
              | .ok (more, tail) =>
                .ok ({ signerPosition := pos, scheme := scheme, signature := sig } :: more, tail)
    | _ => .error .truncated

/-- Models `CompactVoteSet::decode` (`compact_vote.rs`). -/
def CompactVoteSet.decode (bytes : List UInt8) : Except CompactVoteSetError CompactVoteSet :=
  if bytes.length < compactVoteSetHeaderBytes then
    .error (.tooShort bytes.length)
  else
    match bytes with
    | ver :: kindByte :: afterPrefix =>
      if ver != compactVoteSetVersion then
        .error (.unsupportedVersion ver)
      else
        match CompactVoteSetKind.fromTag kindByte with
        | none => .error (.unknownKind kindByte)
        | some kind =>
          let root := afterPrefix.take compactVoteCommitteeRootBytes
          let afterRoot := afterPrefix.drop compactVoteCommitteeRootBytes
          match afterRoot with
          | csHi :: csLo :: cntHi :: cntLo :: body =>
            let committeeSize := u16FromBeBytes csHi csLo
            let count := u16FromBeBytes cntHi cntLo
            if committeeSize == 0 || committeeSize > compactVoteSetMaxCommittee then
              .error (.committeeSize committeeSize)
            else if count == 0 || count > committeeSize then
              .error (.voteCount count committeeSize)
            else if kind == .proposalSignature && count != 1 then
              .error (.proposalVoteCount count)
            else
              match decodeVotes committeeSize count none body with
              | .error e => .error e
              | .ok (votes, rest) =>
                if !rest.isEmpty then
                  .error (.trailingBytes rest.length)
                else
                  .ok {
                    kind := kind
                    committeeRoot := root
                    committeeSize := committeeSize
                    votes := votes
                  }
          | _ => .error (.tooShort bytes.length)
    | _ => .error (.tooShort bytes.length)

/-! ## Binary Codec Roundtrip & Canonicality Proofs -/

private theorem encodeVotes_length (votes : List CompactVote) :
    (encodeVotes votes).length = encodedVotesLen votes := by
  induction votes with
  | nil => rfl
  | cons v rest ih =>
    simp only [encodeVotes, encodeVote, u16ToBeBytes, encodedVotesLen,
      compactVoteRecordOverheadBytes, List.length_append, List.length_cons, List.length_nil, ih]

theorem CompactVoteSet.encodedLen_eq {s : CompactVoteSet} {bytes : List UInt8}
    (h : s.encode = .ok bytes) : bytes.length = s.encodedLen := by
  unfold CompactVoteSet.encode at h
  cases hv : s.validate with
  | error e => rw [hv] at h; cases h
  | ok u =>
    rw [hv] at h
    simp only [Except.ok.injEq] at h
    unfold CompactVoteSet.validate at hv
    split at hv
    · cases hv
    rename_i hroot
    have hrootLen : s.committeeRoot.length = compactVoteCommitteeRootBytes := by
      simpa using hroot
    subst h
    simp only [CompactVoteSet.encodedLen, compactVoteSetHeaderBytes, u16ToBeBytes,
      List.length_append, List.length_cons, List.length_nil, hrootLen, encodeVotes_length]

private theorem decodeVotes_encodeVotes {committeeSize : Nat}
    (hcs : committeeSize ≤ compactVoteSetMaxCommittee)
    (votes : List CompactVote) (prev : Option Nat) (tail : List UInt8)
    (hval : validateVotes committeeSize prev votes = .ok ()) :
    decodeVotes committeeSize votes.length prev (encodeVotes votes ++ tail) = .ok (votes, tail) := by
  induction votes generalizing prev with
  | nil => rfl
  | cons v rest ih =>
    unfold validateVotes at hval
    split at hval
    · cases hval
    rename_i hpos_lt
    have hpos_u16 : v.signerPosition < 65536 := by
      unfold compactVoteSetMaxCommittee at hcs
      omega
    have hpos_dec : u16FromBeBytes (UInt8.ofNat (v.signerPosition / 256))
        (UInt8.ofNat (v.signerPosition % 256)) = v.signerPosition :=
      u16FromBeBytes_toBeBytes hpos_u16
    have hcons : encodeVotes (v :: rest) ++ tail =
        UInt8.ofNat (v.signerPosition / 256) :: UInt8.ofNat (v.signerPosition % 256) ::
        v.scheme.tag :: UInt8.ofNat (v.signature.length / 256) ::
        UInt8.ofNat (v.signature.length % 256) :: (v.signature ++ (encodeVotes rest ++ tail)) := by
      simp [encodeVotes, encodeVote, u16ToBeBytes, List.append_assoc]
    rw [List.length_cons, hcons]
    cases prev with
    | none =>
      simp only at hval
      split at hval
      · cases hval
      rename_i hsiglen_eq
      have hsig_eq : v.signature.length = v.scheme.signatureLen := by simpa using hsiglen_eq
      have hsig_dec : u16FromBeBytes (UInt8.ofNat (v.scheme.signatureLen / 256))
          (UInt8.ofNat (v.scheme.signatureLen % 256)) = v.scheme.signatureLen :=
        u16FromBeBytes_toBeBytes v.scheme.signatureLen_lt_u16
      have hlen_ge : ¬ (v.signature ++ (encodeVotes rest ++ tail)).length < v.scheme.signatureLen := by
        simp [List.length_append, hsig_eq]
      have htake : (v.signature ++ (encodeVotes rest ++ tail)).take v.scheme.signatureLen = v.signature :=
        List.take_left' hsig_eq
      have hdrop : (v.signature ++ (encodeVotes rest ++ tail)).drop v.scheme.signatureLen =
          encodeVotes rest ++ tail :=
        List.drop_left' hsig_eq
      unfold decodeVotes
      simp only [hpos_dec, hpos_lt, ↓reduceIte, SignatureScheme.fromTag_tag, hsig_eq, hsig_dec,
        bne_self_eq_false, Bool.false_eq_true, hlen_ge, htake, hdrop]
      rw [ih (some v.signerPosition) hval]
    | some p =>
      simp only at hval
      split at hval
      · cases hval
      rename_i hpos_gt
      split at hval
      · cases hval
      rename_i hsiglen_eq
      have hsig_eq : v.signature.length = v.scheme.signatureLen := by simpa using hsiglen_eq
      have hsig_dec : u16FromBeBytes (UInt8.ofNat (v.scheme.signatureLen / 256))
          (UInt8.ofNat (v.scheme.signatureLen % 256)) = v.scheme.signatureLen :=
        u16FromBeBytes_toBeBytes v.scheme.signatureLen_lt_u16
      have hlen_ge : ¬ (v.signature ++ (encodeVotes rest ++ tail)).length < v.scheme.signatureLen := by
        simp [List.length_append, hsig_eq]
      have htake : (v.signature ++ (encodeVotes rest ++ tail)).take v.scheme.signatureLen = v.signature :=
        List.take_left' hsig_eq
      have hdrop : (v.signature ++ (encodeVotes rest ++ tail)).drop v.scheme.signatureLen =
          encodeVotes rest ++ tail :=
        List.drop_left' hsig_eq
      unfold decodeVotes
      simp only [hpos_dec, hpos_lt, hpos_gt, ↓reduceIte, SignatureScheme.fromTag_tag, hsig_eq, hsig_dec,
        bne_self_eq_false, Bool.false_eq_true, hlen_ge, htake, hdrop]
      rw [ih (some v.signerPosition) hval]

/-- **Binary Codec Roundtrip (Encode → Decode):**
    Encoding any valid `CompactVoteSet` and decoding the resulting bytes recovers `s` exactly. -/
theorem CompactVoteSet.decode_encode_eq {s : CompactVoteSet} {bytes : List UInt8}
    (henc : s.encode = .ok bytes) :
    CompactVoteSet.decode bytes = .ok s := by
  have hlen := CompactVoteSet.encodedLen_eq henc
  unfold CompactVoteSet.encode at henc
  cases hv : s.validate with
  | error e => rw [hv] at henc; cases henc
  | ok u =>
    rw [hv] at henc
    simp only [Except.ok.injEq] at henc
    unfold CompactVoteSet.validate at hv
    split at hv
    · cases hv
    rename_i hroot_not
    split at hv
    · cases hv
    rename_i hcs_not
    split at hv
    · cases hv
    rename_i hcnt_not
    split at hv
    · cases hv
    rename_i hprop_not
    have hrootLen : s.committeeRoot.length = compactVoteCommitteeRootBytes := by
      simpa using hroot_not
    have hcs_le : s.committeeSize ≤ compactVoteSetMaxCommittee := by
      simp only [Bool.or_eq_true, beq_iff_eq, decide_eq_true_eq, not_or] at hcs_not
      omega
    have hcs_u16 : s.committeeSize < 65536 := by
      unfold compactVoteSetMaxCommittee at hcs_le; omega
    have hcnt_le : s.votes.length ≤ s.committeeSize := by
      simp only [Bool.or_eq_true, beq_iff_eq, decide_eq_true_eq, not_or] at hcnt_not
      omega
    have hcnt_u16 : s.votes.length < 65536 := by omega
    have hbytes_ge : ¬ bytes.length < compactVoteSetHeaderBytes := by
      rw [hlen]
      unfold CompactVoteSet.encodedLen
      omega
    have hbytes_eq : bytes =
        compactVoteSetVersion :: s.kind.tag ::
        (s.committeeRoot ++
          (UInt8.ofNat (s.committeeSize / 256) :: UInt8.ofNat (s.committeeSize % 256) ::
           UInt8.ofNat (s.votes.length / 256) :: UInt8.ofNat (s.votes.length % 256) ::
           encodeVotes s.votes)) := by
      rw [← henc]
      simp [u16ToBeBytes, List.append_assoc]
    have htake_root : (s.committeeRoot ++
        (UInt8.ofNat (s.committeeSize / 256) :: UInt8.ofNat (s.committeeSize % 256) ::
         UInt8.ofNat (s.votes.length / 256) :: UInt8.ofNat (s.votes.length % 256) ::
         encodeVotes s.votes)).take compactVoteCommitteeRootBytes = s.committeeRoot := by
      rw [List.take_left' hrootLen]
    have hdrop_root : (s.committeeRoot ++
        (UInt8.ofNat (s.committeeSize / 256) :: UInt8.ofNat (s.committeeSize % 256) ::
         UInt8.ofNat (s.votes.length / 256) :: UInt8.ofNat (s.votes.length % 256) ::
         encodeVotes s.votes)).drop compactVoteCommitteeRootBytes =
        (UInt8.ofNat (s.committeeSize / 256) :: UInt8.ofNat (s.committeeSize % 256) ::
         UInt8.ofNat (s.votes.length / 256) :: UInt8.ofNat (s.votes.length % 256) ::
         encodeVotes s.votes) := by
      rw [List.drop_left' hrootLen]
    have hdec_votes : decodeVotes s.committeeSize s.votes.length none (encodeVotes s.votes) =
        .ok (s.votes, []) := by
      have h := decodeVotes_encodeVotes hcs_le s.votes none [] hv
      simpa using h
    unfold CompactVoteSet.decode
    rw [if_neg hbytes_ge]
    rw [hbytes_eq]
    simp only [bne_self_eq_false, Bool.false_eq_true, ↓reduceIte,
      CompactVoteSetKind.fromTag_tag, htake_root, hdrop_root,
      u16FromBeBytes_toBeBytes hcs_u16, u16FromBeBytes_toBeBytes hcnt_u16,
      hcs_not, hcnt_not, hprop_not, hdec_votes, List.isEmpty_nil, Bool.not_true]

private theorem decodeVotes_spec {committeeSize count : Nat} {prev : Option Nat}
    {bytes tail : List UInt8} {votes : List CompactVote}
    (h : decodeVotes committeeSize count prev bytes = .ok (votes, tail)) :
    votes.length = count ∧
    validateVotes committeeSize prev votes = .ok () ∧
    encodeVotes votes ++ tail = bytes := by
  induction count generalizing prev bytes votes tail with
  | zero =>
    unfold decodeVotes at h
    simp only [Except.ok.injEq, Prod.mk.injEq] at h
    rcases h with ⟨rfl, rfl⟩
    exact ⟨rfl, rfl, rfl⟩
  | succ c ih =>
    unfold decodeVotes at h
    match bytes with
    | [] | [_] | [_, _] | [_, _, _] | [_, _, _, _] => cases h
    | b0 :: b1 :: b2 :: b3 :: b4 :: afterHead =>
      dsimp only at h
      split at h
      · cases h
      rename_i hpos_lt
      cases prev with
      | none =>
        dsimp only at h
        cases hsch : SignatureScheme.fromTag b2 with
        | none => rw [hsch] at h; cases h
        | some scheme =>
          rw [hsch] at h
          dsimp only at h
          split at h
          · cases h
          rename_i hlen_eq
          split at h
          · cases h
          rename_i htrunc
          cases hrec : decodeVotes committeeSize c (some (u16FromBeBytes b0 b1))
              (afterHead.drop (u16FromBeBytes b3 b4)) with
          | error e => rw [hrec] at h; cases h
          | ok res =>
            rcases res with ⟨more, tail'⟩
            rw [hrec] at h
            simp only [Except.ok.injEq, Prod.mk.injEq] at h
            rcases h with ⟨rfl, rfl⟩
            rcases ih hrec with ⟨hlen_more, hval_more, henc_more⟩
            have hsiglen_eq : u16FromBeBytes b3 b4 = scheme.signatureLen := by simpa using hlen_eq
            have htake_len : (afterHead.take (u16FromBeBytes b3 b4)).length = u16FromBeBytes b3 b4 := by
              rw [List.length_take]
              omega
            refine ⟨by simp [hlen_more], ?_, ?_⟩
            · unfold validateVotes
              simp only [hpos_lt, ↓reduceIte]
              rw [htake_len, hsiglen_eq]
              simp only [bne_self_eq_false, Bool.false_eq_true, ↓reduceIte]
              exact hval_more
            · have htag : scheme.tag = b2 := SignatureScheme.tag_of_fromTag_eq_some hsch
              simp only [encodeVotes, encodeVote, htake_len,
                u16ToBeBytes_fromBeBytes, htag, List.append_assoc]
              simp only [List.cons_append, List.nil_append]
              rw [henc_more, List.take_append_drop]
      | some p =>
        dsimp only at h
        split at h
        · cases h
        rename_i hpos_gt
        cases hsch : SignatureScheme.fromTag b2 with
        | none => rw [hsch] at h; cases h
        | some scheme =>
          rw [hsch] at h
          dsimp only at h
          split at h
          · cases h
          rename_i hlen_eq
          split at h
          · cases h
          rename_i htrunc
          cases hrec : decodeVotes committeeSize c (some (u16FromBeBytes b0 b1))
              (afterHead.drop (u16FromBeBytes b3 b4)) with
          | error e => rw [hrec] at h; cases h
          | ok res =>
            rcases res with ⟨more, tail'⟩
            rw [hrec] at h
            simp only [Except.ok.injEq, Prod.mk.injEq] at h
            rcases h with ⟨rfl, rfl⟩
            rcases ih hrec with ⟨hlen_more, hval_more, henc_more⟩
            have hsiglen_eq : u16FromBeBytes b3 b4 = scheme.signatureLen := by simpa using hlen_eq
            have htake_len : (afterHead.take (u16FromBeBytes b3 b4)).length = u16FromBeBytes b3 b4 := by
              rw [List.length_take]
              omega
            refine ⟨by simp [hlen_more], ?_, ?_⟩
            · unfold validateVotes
              simp only [hpos_lt, hpos_gt, ↓reduceIte]
              rw [htake_len, hsiglen_eq]
              simp only [bne_self_eq_false, Bool.false_eq_true, ↓reduceIte]
              exact hval_more
            · have htag : scheme.tag = b2 := SignatureScheme.tag_of_fromTag_eq_some hsch
              simp only [encodeVotes, encodeVote, htake_len,
                u16ToBeBytes_fromBeBytes, htag, List.append_assoc]
              simp only [List.cons_append, List.nil_append]
              rw [henc_more, List.take_append_drop]

/-- **Canonical Encoding Uniqueness (Decode → Encode):**
    Every byte sequence that decodes to `s` re-encodes to the exact same bytes (spec Section 4.3). -/
theorem CompactVoteSet.encode_decode_eq {bytes : List UInt8} {s : CompactVoteSet}
    (hdec : CompactVoteSet.decode bytes = .ok s) :
    s.encode = .ok bytes := by
  unfold CompactVoteSet.decode at hdec
  split at hdec
  · cases hdec
  rename_i hlen_ge
  match bytes with
  | [] | [_] => cases hdec
  | ver :: kindByte :: afterPrefix =>
    dsimp only at hdec
    split at hdec
    · cases hdec
    rename_i hver
    have hver_eq : ver = compactVoteSetVersion := by simpa using hver
    cases hkind : CompactVoteSetKind.fromTag kindByte with
    | none => rw [hkind] at hdec; cases hdec
    | some kind =>
      rw [hkind] at hdec
      dsimp only at hdec
      have hroot_le : compactVoteCommitteeRootBytes ≤ afterPrefix.length := by
        simp only [List.length_cons, compactVoteSetHeaderBytes, compactVoteCommitteeRootBytes] at hlen_ge ⊢
        omega
      have hroot_len : (afterPrefix.take compactVoteCommitteeRootBytes).length =
          compactVoteCommitteeRootBytes := by
        rw [List.length_take]; omega
      cases hdrop : afterPrefix.drop compactVoteCommitteeRootBytes with
      | nil => rw [hdrop] at hdec; cases hdec
      | cons csHi r1 =>
        cases r1 with
        | nil => rw [hdrop] at hdec; cases hdec
        | cons csLo r2 =>
          cases r2 with
          | nil => rw [hdrop] at hdec; cases hdec
          | cons cntHi r3 =>
            cases r3 with
            | nil => rw [hdrop] at hdec; cases hdec
            | cons cntLo body =>
              rw [hdrop] at hdec
              dsimp only at hdec
              split at hdec
              · cases hdec
              rename_i hcs_ok
              split at hdec
              · cases hdec
              rename_i hcnt_ok
              split at hdec
              · cases hdec
              rename_i hprop_ok
              cases hdv : decodeVotes (u16FromBeBytes csHi csLo) (u16FromBeBytes cntHi cntLo) none body with
              | error e => rw [hdv] at hdec; cases hdec
              | ok res =>
                rcases res with ⟨votes, rest⟩
                rw [hdv] at hdec
                dsimp only at hdec
                split at hdec
                · cases hdec
                rename_i hrest_empty
                simp only [Except.ok.injEq] at hdec
                subst hdec
                rcases decodeVotes_spec hdv with ⟨hvlen, hval, henc_body⟩
                have hrest_nil : rest = [] := by
                  cases rest with
                  | nil => rfl
                  | cons _ _ => simp at hrest_empty
                subst hrest_nil
                simp only [List.append_nil] at henc_body
                have hval_set : CompactVoteSet.validate {
                    kind := kind
                    committeeRoot := afterPrefix.take compactVoteCommitteeRootBytes
                    committeeSize := u16FromBeBytes csHi csLo
                    votes := votes
                  } = .ok () := by
                  unfold CompactVoteSet.validate
                  simp only [hroot_len, bne_self_eq_false, Bool.false_eq_true, ↓reduceIte,
                    hcs_ok, hvlen, hcnt_ok, hprop_ok]
                  exact hval
                unfold CompactVoteSet.encode
                rw [hval_set]
                have hkind_tag : kind.tag = kindByte :=
                  CompactVoteSetKind.tag_of_fromTag_eq_some hkind
                simp only [hvlen, u16ToBeBytes_fromBeBytes, hkind_tag, hver_eq, henc_body]
                have happ : afterPrefix.take compactVoteCommitteeRootBytes ++
                    (csHi :: csLo :: cntHi :: cntLo :: body) = afterPrefix := by
                  rw [← hdrop, List.take_append_drop]
                simp only [List.append_assoc, List.cons_append, List.nil_append, Except.ok.injEq]
                exact congrArg (fun tl => compactVoteSetVersion :: kindByte :: tl) (by simpa [List.append_assoc] using happ)

/-! ## Validation Extraction Lemmas (`validateVotes`) -/

private theorem validateVotes_spec {committeeSize : Nat} {prev : Option Nat}
    {votes : List CompactVote}
    (h : validateVotes committeeSize prev votes = .ok ()) :
    (∀ v ∈ votes, v.signerPosition < committeeSize ∧ v.signature.length = v.scheme.signatureLen) ∧
    (∀ p, prev = some p → ∀ v ∈ votes, p < v.signerPosition) ∧
    isStrictlyAscending (votes.map (·.signerPosition)) = true := by
  induction votes generalizing prev with
  | nil =>
    exact ⟨(fun _ hv => by cases hv), (fun _ _ _ hv => by cases hv), rfl⟩
  | cons v rest ih =>
    unfold validateVotes at h
    split at h
    · cases h
    rename_i hpos_lt
    have hlt : v.signerPosition < committeeSize := Nat.lt_of_not_le hpos_lt
    cases prev with
    | none =>
      dsimp only at h
      split at h
      · cases h
      rename_i hsig
      have hsig_eq : v.signature.length = v.scheme.signatureLen := by simpa using hsig
      rcases ih h with ⟨hrest_mem, hrest_gt, hrest_asc⟩
      refine ⟨?_, (fun _ hp => by cases hp), ?_⟩
      · intro w hw
        simp only [List.mem_cons] at hw
        rcases hw with rfl | hwr
        · exact ⟨hlt, hsig_eq⟩
        · exact hrest_mem w hwr
      · cases rest with
        | nil => rfl
        | cons w ws =>
          simp only [List.map_cons, isStrictlyAscending, Bool.and_eq_true, decide_eq_true_eq]
          exact ⟨hrest_gt v.signerPosition rfl w (List.mem_cons_self ..), hrest_asc⟩
    | some p =>
      dsimp only at h
      split at h
      · cases h
      rename_i hp_lt
      split at h
      · cases h
      rename_i hsig
      have hsig_eq : v.signature.length = v.scheme.signatureLen := by simpa using hsig
      have hp_lt_v : p < v.signerPosition := Nat.lt_of_not_le hp_lt
      rcases ih h with ⟨hrest_mem, hrest_gt, hrest_asc⟩
      refine ⟨?_, ?_, ?_⟩
      · intro w hw
        simp only [List.mem_cons] at hw
        rcases hw with rfl | hwr
        · exact ⟨hlt, hsig_eq⟩
        · exact hrest_mem w hwr
      · intro p' hp' w hw
        simp only [Option.some.injEq] at hp'
        subst hp'
        simp only [List.mem_cons] at hw
        rcases hw with rfl | hwr
        · exact hp_lt_v
        · exact Nat.lt_trans hp_lt_v (hrest_gt v.signerPosition rfl w hwr)
      · cases rest with
        | nil => rfl
        | cons w ws =>
          simp only [List.map_cons, isStrictlyAscending, Bool.and_eq_true, decide_eq_true_eq]
          exact ⟨hrest_gt v.signerPosition rfl w (List.mem_cons_self ..), hrest_asc⟩

private theorem validateVotes_ok_of_spec {committeeSize : Nat} {prev : Option Nat}
    {votes : List CompactVote}
    (hmem : ∀ v ∈ votes, v.signerPosition < committeeSize ∧ v.signature.length = v.scheme.signatureLen)
    (hgt : ∀ p, prev = some p → ∀ v ∈ votes, p < v.signerPosition)
    (hasc : isStrictlyAscending (votes.map (·.signerPosition)) = true) :
    validateVotes committeeSize prev votes = .ok () := by
  induction votes generalizing prev with
  | nil => rfl
  | cons v rest ih =>
    have hv := hmem v (List.mem_cons_self ..)
    have hnot_ge : ¬ (v.signerPosition ≥ committeeSize) := Nat.not_le.mpr hv.1
    have hsig_bne : (v.signature.length != v.scheme.signatureLen) = false := by
      simp [hv.2]
    have hrest_mem : ∀ w ∈ rest, w.signerPosition < committeeSize ∧ w.signature.length = w.scheme.signatureLen :=
      fun w hw => hmem w (List.mem_cons_of_mem _ hw)
    have hrest_asc : isStrictlyAscending (rest.map (·.signerPosition)) = true :=
      isStrictlyAscending_tail (a := v.signerPosition) hasc
    have hrest_gt : ∀ p, some v.signerPosition = some p → ∀ w ∈ rest, p < w.signerPosition := by
      intro p hp w hw
      simp only [Option.some.injEq] at hp
      subst hp
      exact isStrictlyAscending_lt_of_mem hasc (List.mem_map_of_mem hw)
    unfold validateVotes
    rw [if_neg hnot_ge]
    cases prev with
    | none =>
      simp only [hsig_bne, Bool.false_eq_true, ↓reduceIte]
      exact ih hrest_mem hrest_gt hrest_asc
    | some p =>
      have hpv : p < v.signerPosition := hgt p rfl v (List.mem_cons_self ..)
      have hnot_le : ¬ (v.signerPosition ≤ p) := Nat.not_le.mpr hpv
      simp only [hnot_le, ↓reduceIte, hsig_bne, Bool.false_eq_true]
      exact ih hrest_mem hrest_gt hrest_asc

theorem CompactVoteSet.validate_spec {s : CompactVoteSet} (h : s.validate = .ok ()) :
    s.committeeRoot.length = compactVoteCommitteeRootBytes ∧
    0 < s.committeeSize ∧
    s.committeeSize ≤ compactVoteSetMaxCommittee ∧
    0 < s.votes.length ∧
    s.votes.length ≤ s.committeeSize ∧
    (s.kind = .proposalSignature → s.votes.length = 1) ∧
    (∀ v ∈ s.votes, v.signerPosition < s.committeeSize ∧ v.signature.length = v.scheme.signatureLen) ∧
    isStrictlyAscending (s.votes.map (·.signerPosition)) = true := by
  unfold CompactVoteSet.validate at h
  split at h
  · cases h
  rename_i hroot
  split at h
  · cases h
  rename_i hcs
  split at h
  · cases h
  rename_i hcnt
  split at h
  · cases h
  rename_i hprop
  rcases validateVotes_spec h with ⟨hmem, _, hasc⟩
  have hroot_eq : s.committeeRoot.length = compactVoteCommitteeRootBytes := by simpa using hroot
  simp only [Bool.or_eq_true, beq_iff_eq, decide_eq_true_eq, not_or] at hcs hcnt
  refine ⟨hroot_eq, Nat.pos_of_ne_zero hcs.1, Nat.le_of_not_lt hcs.2,
    Nat.pos_of_ne_zero hcnt.1, Nat.le_of_not_lt hcnt.2, ?_, hmem, hasc⟩
  intro hk
  by_cases h1 : s.votes.length = 1
  · exact h1
  · exfalso
    apply hprop
    simp [hk, bne_iff_ne.mpr h1]

/-! ## Committee Binding, Slot Checks, and Pre-Verification Refusals (`compact.rs`, `#579`) -/

/-- Models `ConsensusV2ValidatorSet` with compact-vote metadata (`consensus_v2.rs`, `compact.rs`). -/
structure CompactCommittee where
  base : Committee
  committeeRoot : List UInt8
  voteScheme : SignatureScheme
  compactVoteActivationHeight : Option Height
  deriving DecidableEq, Repr, Inhabited

/-- Well-formedness of a `CompactCommittee` as constructed by `ConsensusV2ValidatorSet::try_new`
    or `for_profile`: 48-byte root, nonempty committee within codec cap, strictly ascending
    canonical validator list, and BFT quorum threshold `(2 * n) / 3 + 1`. -/
structure CompactCommittee.WellFormed (cc : CompactCommittee) : Prop where
  root_len : cc.committeeRoot.length = compactVoteCommitteeRootBytes
  nonempty : 0 < cc.base.validators.length
  max_size : cc.base.validators.length ≤ compactVoteSetMaxCommittee
  ascending : isStrictlyAscending cc.base.validators = true
  quorum_eq : cc.base.quorum = bftQuorumThreshold cc.base.validators.length

/-- Models `ConsensusV2ValidatorSet::compact_at` (`compact.rs`). -/
def CompactCommittee.compactAt (cc : CompactCommittee) (h : Height) : Bool :=
  match cc.compactVoteActivationHeight with
  | none => false
  | some start => decide (start ≤ h)

/-- Models `CompactVoteSet::check_slot_header` (`compact_vote.rs`). -/
def CompactVoteSet.checkSlotHeader (s : CompactVoteSet) (kind : CompactVoteSetKind)
    (root : List UInt8) : Except String Unit :=
  match s.validate with
  | .error _ => .error "invalid compact vote set"
  | .ok () =>
    if s.kind != kind || s.committeeRoot != root then
      .error "compact vote slot or committee mismatch"
    else
      .ok ()

/-- Models `CompactVoteSet::check_slot` (`compact_vote.rs`): validates every structural rule,
    slot kind, committee root, committee size, ascending validator list, and quorum minimum
    before any key is resolved or signature checked. -/
def CompactVoteSet.checkSlot (s : CompactVoteSet) (kind : CompactVoteSetKind)
    (root : List UInt8) (validators : List ValidatorId) : Except String Unit :=
  match s.checkSlotHeader kind root with
  | .error e => .error e
  | .ok () =>
    if s.committeeSize != validators.length || !isStrictlyAscending validators then
      .error "compact vote slot or committee mismatch"
    else if kind != .proposalSignature && s.votes.length < bftQuorumThreshold validators.length then
      .error "compact vote set below quorum"
    else
      .ok ()

/-- Models `ConsensusV2ValidatorSet::check_compact` (`compact.rs`): runs `checkSlot` and
    enforces `v.scheme == committee.vote_scheme()` on every vote record before resolving any key
    or checking any signature (rules B2, B4, B6, B12, B14-B18). -/
def CompactCommittee.checkCompact (cc : CompactCommittee) (s : CompactVoteSet)
    (kind : CompactVoteSetKind) : Except String Unit :=
  match s.checkSlot kind cc.committeeRoot cc.base.validators with
  | .error e => .error e
  | .ok () =>
    if s.votes.any (fun v => v.scheme != cc.voteScheme) then
      .error "compact signature scheme differs from committee"
    else
      .ok ()

theorem CompactCommittee.checkCompact_spec {cc : CompactCommittee} {s : CompactVoteSet}
    {kind : CompactVoteSetKind} (hok : cc.checkCompact s kind = .ok ()) :
    s.validate = .ok () ∧
    s.kind = kind ∧
    s.committeeRoot = cc.committeeRoot ∧
    s.committeeSize = cc.base.validators.length ∧
    isStrictlyAscending cc.base.validators = true ∧
    (kind ≠ .proposalSignature → s.votes.length ≥ bftQuorumThreshold cc.base.validators.length) ∧
    (∀ v ∈ s.votes, v.scheme = cc.voteScheme) := by
  unfold CompactCommittee.checkCompact at hok
  cases hslot : s.checkSlot kind cc.committeeRoot cc.base.validators with
  | error e => rw [hslot] at hok; cases hok
  | ok u =>
    rw [hslot] at hok
    dsimp only at hok
    split at hok
    · cases hok
    rename_i hsch_not
    unfold CompactVoteSet.checkSlot at hslot
    cases hhdr : s.checkSlotHeader kind cc.committeeRoot with
    | error e => rw [hhdr] at hslot; cases hslot
    | ok u' =>
      rw [hhdr] at hslot
      dsimp only at hslot
      split at hslot
      · cases hslot
      rename_i hcs_not
      split at hslot
      · cases hslot
      rename_i hq_not
      unfold CompactVoteSet.checkSlotHeader at hhdr
      cases hval : s.validate with
      | error e => rw [hval] at hhdr; cases hhdr
      | ok u'' =>
        cases u''
        rw [hval] at hhdr
        dsimp only at hhdr
        split at hhdr
        · cases hhdr
        rename_i hk_not
        have hk_eq : s.kind = kind := by
          by_cases h : s.kind = kind
          · exact h
          · exfalso; apply hk_not; simp [bne_iff_ne.mpr h]
        have hroot_eq : s.committeeRoot = cc.committeeRoot := by
          by_cases h : s.committeeRoot = cc.committeeRoot
          · exact h
          · exfalso; apply hk_not; simp [bne_iff_ne.mpr h]
        have hcs_eq : s.committeeSize = cc.base.validators.length := by
          by_cases h : s.committeeSize = cc.base.validators.length
          · exact h
          · exfalso; apply hcs_not; simp [bne_iff_ne.mpr h]
        have hasc : isStrictlyAscending cc.base.validators = true := by
          cases h : isStrictlyAscending cc.base.validators
          · exfalso; apply hcs_not; simp [h]
          · rfl
        refine ⟨rfl, hk_eq, hroot_eq, hcs_eq, hasc, ?_, ?_⟩
        · intro hne
          by_cases hge : s.votes.length ≥ bftQuorumThreshold cc.base.validators.length
          · exact hge
          · exfalso
            apply hq_not
            simp [bne_iff_ne.mpr hne, Nat.lt_of_not_le hge]
        · intro v hv
          by_cases hsch : v.scheme = cc.voteScheme
          · exact hsch
          · exfalso
            apply hsch_not
            rw [List.any_eq_true]
            exact ⟨v, hv, bne_iff_ne.mpr hsch⟩

/-- **Pre-Verification Refusal: Wrong Committee Root (`#579`, rule B2).**
    Any `CompactVoteSet` whose `committeeRoot` differs from the verifier's `cc.committeeRoot`
    is rejected by `checkCompact` before any key resolution or signature verification. -/
theorem compact_rejects_wrong_committee_root
    {cc : CompactCommittee} {s : CompactVoteSet} {kind : CompactVoteSetKind}
    (hroot : s.committeeRoot ≠ cc.committeeRoot) :
    ∃ msg, cc.checkCompact s kind = .error msg := by
  cases h : cc.checkCompact s kind with
  | error e => exact ⟨e, rfl⟩
  | ok u =>
    exfalso
    exact hroot (CompactCommittee.checkCompact_spec h).2.2.1

/-- **Pre-Verification Refusal: Duplicate, Out-of-Order, or Out-of-Bounds Signer (`#579`, rule B6).**
    Any `CompactVoteSet` with a signer position `≥ cc.base.validators.length` or with
    non-strictly-ascending signer positions (including any duplicate position) is rejected by
    `checkCompact` before any key resolution or signature verification. -/
theorem compact_rejects_duplicate_or_oob_position
    {cc : CompactCommittee} {s : CompactVoteSet} {kind : CompactVoteSetKind}
    (hbad : (∃ v ∈ s.votes, v.signerPosition ≥ cc.base.validators.length) ∨
            isStrictlyAscending (s.votes.map (·.signerPosition)) = false) :
    ∃ msg, cc.checkCompact s kind = .error msg := by
  cases h : cc.checkCompact s kind with
  | error e => exact ⟨e, rfl⟩
  | ok u =>
    exfalso
    have hsp := CompactCommittee.checkCompact_spec h
    have hvsp := CompactVoteSet.validate_spec hsp.1
    rcases hbad with ⟨v, hv_mem, hv_oob⟩ | hnot_asc
    · have hlt := (hvsp.2.2.2.2.2.2.1 v hv_mem).1
      rw [hsp.2.2.2.1] at hlt
      omega
    · rw [hvsp.2.2.2.2.2.2.2] at hnot_asc
      cases hnot_asc

/-- Corollary: duplicate signer positions (`¬ Nodup`) are always refused by `checkCompact`. -/
theorem compact_rejects_duplicate_position
    {cc : CompactCommittee} {s : CompactVoteSet} {kind : CompactVoteSetKind}
    (hdup : ¬ (s.votes.map (·.signerPosition)).Nodup) :
    ∃ msg, cc.checkCompact s kind = .error msg := by
  apply compact_rejects_duplicate_or_oob_position
  right
  cases hasc : isStrictlyAscending (s.votes.map (·.signerPosition))
  · rfl
  · exact absurd (nodup_of_isStrictlyAscending hasc) hdup

/-- **Pre-Verification Refusal: Mismatched Signature Scheme (`#579`, rules B4 and B12).**
    Any `CompactVoteSet` containing a vote whose scheme differs from `cc.voteScheme` (including
    reserved SLH-DSA tags `0x03`/`0x04` or ML-DSA-87 on an ML-DSA-65 committee) is rejected
    before signature verification. -/
theorem compact_rejects_mismatched_scheme
    {cc : CompactCommittee} {s : CompactVoteSet} {kind : CompactVoteSetKind}
    (hbad : ∃ v ∈ s.votes, v.scheme ≠ cc.voteScheme) :
    ∃ msg, cc.checkCompact s kind = .error msg := by
  cases h : cc.checkCompact s kind with
  | error e => exact ⟨e, rfl⟩
  | ok u =>
    exfalso
    rcases hbad with ⟨v, hv_mem, hv_ne⟩
    exact hv_ne ((CompactCommittee.checkCompact_spec h).2.2.2.2.2.2 v hv_mem)

/-- Pre-verification refusal: wrong slot kind (`#579`, rule B15). -/
theorem compact_rejects_wrong_kind
    {cc : CompactCommittee} {s : CompactVoteSet} {kind : CompactVoteSetKind}
    (hkind : s.kind ≠ kind) :
    ∃ msg, cc.checkCompact s kind = .error msg := by
  cases h : cc.checkCompact s kind with
  | error e => exact ⟨e, rfl⟩
  | ok u =>
    exfalso
    exact hkind (CompactCommittee.checkCompact_spec h).2.1

/-- Pre-verification refusal: mismatched committee size (`#579`, rule B2). -/
theorem compact_rejects_wrong_committee_size
    {cc : CompactCommittee} {s : CompactVoteSet} {kind : CompactVoteSetKind}
    (hsize : s.committeeSize ≠ cc.base.validators.length) :
    ∃ msg, cc.checkCompact s kind = .error msg := by
  cases h : cc.checkCompact s kind with
  | error e => exact ⟨e, rfl⟩
  | ok u =>
    exfalso
    exact hsize (CompactCommittee.checkCompact_spec h).2.2.2.1

/-- Pre-verification refusal: non-proposal vote set below BFT quorum (`#579`, rule B16). -/
theorem compact_rejects_below_quorum
    {cc : CompactCommittee} {s : CompactVoteSet} {kind : CompactVoteSetKind}
    (hne : kind ≠ .proposalSignature)
    (hlt : s.votes.length < bftQuorumThreshold cc.base.validators.length) :
    ∃ msg, cc.checkCompact s kind = .error msg := by
  cases h : cc.checkCompact s kind with
  | error e => exact ⟨e, rfl⟩
  | ok u =>
    exfalso
    have hge := (CompactCommittee.checkCompact_spec h).2.2.2.2.2.1 hne
    omega

/-- Pre-verification refusal: vote signature byte length differs from its scheme's exact length
    (`#579`, Section 4.3). -/
theorem compact_rejects_wrong_signature_len
    {cc : CompactCommittee} {s : CompactVoteSet} {kind : CompactVoteSetKind}
    (hbad : ∃ v ∈ s.votes, v.signature.length ≠ v.scheme.signatureLen) :
    ∃ msg, cc.checkCompact s kind = .error msg := by
  cases h : cc.checkCompact s kind with
  | error e => exact ⟨e, rfl⟩
  | ok u =>
    exfalso
    have hvsp := CompactVoteSet.validate_spec (CompactCommittee.checkCompact_spec h).1
    rcases hbad with ⟨v, hv_mem, hv_len⟩
    exact hv_len (hvsp.2.2.2.2.2.2.1 v hv_mem).2

/-- Pre-verification refusal: proposal signature vote set does not hold exactly 1 vote
    (`#579`, rule B18). -/
theorem compact_rejects_proposal_wrong_count
    {cc : CompactCommittee} {s : CompactVoteSet}
    (hcnt : s.votes.length ≠ 1) :
    ∃ msg, cc.checkCompact s .proposalSignature = .error msg := by
  cases h : cc.checkCompact s .proposalSignature with
  | error e => exact ⟨e, rfl⟩
  | ok u =>
    exfalso
    have hsp := CompactCommittee.checkCompact_spec h
    have hvsp := CompactVoteSet.validate_spec hsp.1
    exact hcnt (hvsp.2.2.2.2.2.1 hsp.2.1)

/-! ## Committee Position Resolution, Packing, and Unpacking Roundtrip -/

/-- Looks up a validator's 0-based position in a canonical committee list. -/
def findValidatorPos : List ValidatorId → ValidatorId → Option Nat
  | [], _ => none
  | a :: rest, v =>
    if a == v then some 0
    else (findValidatorPos rest v).map (· + 1)

private theorem getElem?_lt_of_isStrictlyAscending {l : List ValidatorId}
    (hasc : isStrictlyAscending l = true) {i j : Nat} {a b : ValidatorId}
    (hi : l[i]? = some a) (hj : l[j]? = some b) (hij : i < j) : a < b := by
  induction l generalizing i j with
  | nil => simp at hi
  | cons x rest ih =>
    cases i with
    | zero =>
      cases j with
      | zero => omega
      | succ j' =>
        simp only [List.getElem?_cons_zero, Option.some.injEq] at hi
        simp only [List.getElem?_cons_succ] at hj
        subst hi
        have hmem : b ∈ rest := List.mem_of_getElem? hj
        exact isStrictlyAscending_lt_of_mem hasc hmem
    | succ i' =>
      cases j with
      | zero => omega
      | succ j' =>
        simp only [List.getElem?_cons_succ] at hi hj
        exact ih (isStrictlyAscending_tail hasc) hi hj (Nat.lt_of_succ_lt_succ hij)

private theorem lt_of_getElem?_lt_of_isStrictlyAscending {l : List ValidatorId}
    (hasc : isStrictlyAscending l = true) {i j : Nat} {a b : ValidatorId}
    (hi : l[i]? = some a) (hj : l[j]? = some b) (hab : a < b) : i < j := by
  by_cases h : i < j
  · exact h
  · exfalso
    have hle : j ≤ i := Nat.le_of_not_lt h
    rcases Nat.lt_or_eq_of_le hle with hlt | heq
    · have hba := getElem?_lt_of_isStrictlyAscending hasc hj hi hlt
      exact Nat.lt_irrefl a (Nat.lt_trans hab hba)
    · subst heq
      rw [hi] at hj
      simp only [Option.some.injEq] at hj
      subst hj
      exact Nat.lt_irrefl a hab

private theorem findValidatorPos_getElem? {l : List ValidatorId} {v : ValidatorId} {pos : Nat}
    (h : findValidatorPos l v = some pos) : l[pos]? = some v := by
  induction l generalizing pos with
  | nil => cases h
  | cons a rest ih =>
    unfold findValidatorPos at h
    split at h
    · rename_i heq
      simp only [Option.some.injEq] at h
      subst h
      simp [beq_iff_eq.mp heq]
    · cases hrec : findValidatorPos rest v with
      | none => rw [hrec] at h; cases h
      | some p =>
        rw [hrec] at h
        simp only [Option.map_some, Option.some.injEq] at h
        subst h
        simpa using ih hrec

private theorem findValidatorPos_some_of_mem {l : List ValidatorId} {v : ValidatorId}
    (hmem : v ∈ l) : ∃ pos, findValidatorPos l v = some pos := by
  induction l with
  | nil => cases hmem
  | cons a rest ih =>
    unfold findValidatorPos
    by_cases h : a = v
    · exact ⟨0, by simp [h]⟩
    · simp only [List.mem_cons] at hmem
      rcases hmem with rfl | hrest
      · exact absurd rfl h
      · rcases ih hrest with ⟨p, hp⟩
        refine ⟨p + 1, ?_⟩
        simp [beq_false_of_ne h, hp]

/-- A consensus v2 vote paired with its signature scheme and signature bytes (modeling
    `ConsensusV2Vote` with its `ConsensusV2Signature` before packing into `CompactVoteSet`). -/
structure SignedVote where
  vote : Vote
  scheme : SignatureScheme
  signature : List UInt8
  deriving DecidableEq, Repr, Inhabited

/-- Canonical validity predicate for a list of `SignedVote`s targeting `(round, phase, block)`
    under committee `cc`. -/
structure CanonicalSignedVotes (cc : CompactCommittee) (round : Round) (phase : Phase)
    (block : Option BlockId) (votes : List SignedVote) : Prop where
  quorum_ge : votes.length ≥ cc.base.quorum
  ascending : isStrictlyAscending (votes.map (fun sv => sv.vote.validator)) = true
  members : ∀ sv ∈ votes, sv.vote.validator ∈ cc.base.validators
  target : ∀ sv ∈ votes, sv.vote.round = round ∧ sv.vote.phase = phase ∧ sv.vote.block = block
  scheme_ok : ∀ sv ∈ votes, sv.scheme = cc.voteScheme
  siglen_ok : ∀ sv ∈ votes, sv.signature.length = sv.scheme.signatureLen

/-- Converts signed votes to `CompactVote` records by resolving each validator's position. -/
def packVoteList (validators : List ValidatorId) :
    List SignedVote → Except String (List CompactVote)
  | [] => .ok []
  | sv :: rest =>
    match findValidatorPos validators sv.vote.validator with
    | none => .error "compact signer outside committee"
    | some pos =>
      match packVoteList validators rest with
      | .error e => .error e
      | .ok more =>
        .ok ({ signerPosition := pos, scheme := sv.scheme, signature := sv.signature } :: more)

/-- Models `ConsensusV2ValidatorSet::pack` (`compact.rs`) for a QC vote set. -/
def packQcVotes (cc : CompactCommittee) (phase : Phase) (votes : List SignedVote) :
    Except String CompactVoteSet :=
  match packVoteList cc.base.validators votes with
  | .error e => .error e
  | .ok compactVotes =>
    let set : CompactVoteSet := {
      kind := qcKind phase
      committeeRoot := cc.committeeRoot
      committeeSize := cc.base.validators.length
      votes := compactVotes
    }
    match cc.checkCompact set (qcKind phase) with
    | .error e => .error e
    | .ok () => .ok set

/-- Resolves compact vote records back into `SignedVote`s using the verifier's committee list. -/
def unpackVoteList (validators : List ValidatorId) (round : Round) (phase : Phase)
    (block : Option BlockId) : List CompactVote → Except String (List SignedVote)
  | [] => .ok []
  | cv :: rest =>
    match validators[cv.signerPosition]? with
    | none => .error "compact signer outside committee"
    | some val =>
      match unpackVoteList validators round phase block rest with
      | .error e => .error e
      | .ok more =>
        .ok ({
          vote := { round := round, phase := phase, block := block, validator := val }
          scheme := cv.scheme
          signature := cv.signature
        } :: more)

/-- Models compact QC vote set validation + resolution in `verify_consensus_v2_qc`
    (`consensus_v2.rs`, `compact.rs`). -/
def unpackQcVotes (cc : CompactCommittee) (round : Round) (phase : Phase)
    (block : Option BlockId) (s : CompactVoteSet) : Except String (List SignedVote) :=
  match cc.checkCompact s (qcKind phase) with
  | .error e => .error e
  | .ok () => unpackVoteList cc.base.validators round phase block s.votes

/-- Pointwise binary relation on two lists of equal length (Mathlib-free `Forall₂`). -/
inductive ListRel {α β : Type} (R : α → β → Prop) : List α → List β → Prop where
  | nil : ListRel R [] []
  | cons {a b l1 l2} : R a b → ListRel R l1 l2 → ListRel R (a :: l1) (b :: l2)

private theorem ListRel.length_eq {α β : Type} {R : α → β → Prop} {l1 : List α} {l2 : List β}
    (h : ListRel R l1 l2) : l1.length = l2.length := by
  induction h with
  | nil => rfl
  | cons _ _ ih => simp [ih]

private theorem ListRel.imp {α β : Type} {R S : α → β → Prop}
    (himp : ∀ a b, R a b → S a b) {l1 : List α} {l2 : List β}
    (h : ListRel R l1 l2) : ListRel S l1 l2 := by
  induction h with
  | nil => exact .nil
  | cons hh _ ih => exact .cons (himp _ _ hh) ih

private theorem ListRel.exists_right_of_mem_left {α β : Type} {R : α → β → Prop}
    {l1 : List α} {l2 : List β} (h : ListRel R l1 l2) {a : α} (ha : a ∈ l1) :
    ∃ b ∈ l2, R a b := by
  induction h with
  | nil => cases ha
  | @cons x y xs ys hxy _ ih =>
    simp only [List.mem_cons] at ha
    rcases ha with rfl | hrest
    · exact ⟨y, List.mem_cons_self .., hxy⟩
    · rcases ih hrest with ⟨b, hb, hrel⟩
      exact ⟨b, List.mem_cons_of_mem _ hb, hrel⟩

private theorem ListRel.map_right {α β γ : Type} {R : α → β → Prop} {S : α → γ → Prop}
    (f : β → γ) (hf : ∀ a b, R a b → S a (f b)) {l1 : List α} {l2 : List β}
    (h : ListRel R l1 l2) : ListRel S l1 (l2.map f) := by
  induction h with
  | nil => exact .nil
  | cons hh _ ih => exact .cons (hf _ _ hh) ih

private theorem packVoteList_spec {validators : List ValidatorId} {votes : List SignedVote}
    (hmem : ∀ sv ∈ votes, sv.vote.validator ∈ validators) :
    ∃ cvs, packVoteList validators votes = .ok cvs ∧
      ListRel (fun cv sv =>
        validators[cv.signerPosition]? = some sv.vote.validator ∧
        cv.scheme = sv.scheme ∧
        cv.signature = sv.signature) cvs votes := by
  induction votes with
  | nil => exact ⟨[], rfl, .nil⟩
  | cons sv rest ih =>
    rcases findValidatorPos_some_of_mem (hmem sv (List.mem_cons_self ..)) with ⟨pos, hpos⟩
    rcases ih (fun w hw => hmem w (List.mem_cons_of_mem _ hw)) with ⟨more, hmore, hrel⟩
    refine ⟨{ signerPosition := pos, scheme := sv.scheme, signature := sv.signature } :: more, ?_, ?_⟩
    · unfold packVoteList
      rw [hpos, hmore]
    · exact .cons ⟨findValidatorPos_getElem? hpos, rfl, rfl⟩ hrel

private theorem isStrictlyAscending_of_listRel_pos {validators : List ValidatorId}
    (hval_asc : isStrictlyAscending validators = true)
    {cvs : List CompactVote} {vs : List ValidatorId}
    (hrel : ListRel (fun cv v => validators[cv.signerPosition]? = some v) cvs vs) :
    isStrictlyAscending (cvs.map (·.signerPosition)) = isStrictlyAscending vs := by
  induction hrel with
  | nil => rfl
  | @cons cv v cvs' vs' hhead htail ih =>
    cases htail with
    | nil => rfl
    | @cons cv2 v2 cvs2 vs2 hhead2 htail2 =>
      simp only [List.map_cons, isStrictlyAscending]
      have hcmp : decide (cv.signerPosition < cv2.signerPosition) = decide (v < v2) := by
        by_cases h : cv.signerPosition < cv2.signerPosition
        · have hv : v < v2 := getElem?_lt_of_isStrictlyAscending hval_asc hhead hhead2 h
          simp [h, hv]
        · have hv : ¬ (v < v2) := fun hlt =>
            h (lt_of_getElem?_lt_of_isStrictlyAscending hval_asc hhead hhead2 hlt)
          simp [h, hv]
      simp only [List.map_cons] at ih
      rw [hcmp, ih]

private theorem unpackVoteList_of_listRel {validators : List ValidatorId}
    {round : Round} {phase : Phase} {block : Option BlockId}
    {cvs : List CompactVote} {votes : List SignedVote}
    (htarget : ∀ sv ∈ votes, sv.vote.round = round ∧ sv.vote.phase = phase ∧ sv.vote.block = block)
    (hrel : ListRel (fun cv sv =>
      validators[cv.signerPosition]? = some sv.vote.validator ∧
      cv.scheme = sv.scheme ∧
      cv.signature = sv.signature) cvs votes) :
    unpackVoteList validators round phase block cvs = .ok votes := by
  induction hrel with
  | nil => rfl
  | @cons cv sv cvs' vs' hhead htail ih =>
    rcases hhead with ⟨hget, hsch, hsig⟩
    have htv := htarget sv (List.mem_cons_self ..)
    have hrest := ih (fun w hw => htarget w (List.mem_cons_of_mem _ hw))
    unfold unpackVoteList
    rw [hget, hrest]
    congr 1
    cases sv with
    | mk vt sc sg =>
      cases vt with
      | mk r p b val =>
        dsimp only at htv hsch hsig
        rcases htv with ⟨rfl, rfl, rfl⟩
        rw [hsch, hsig]

private theorem checkCompact_ok_of_spec {cc : CompactCommittee} {s : CompactVoteSet}
    {kind : CompactVoteSetKind}
    (hwf : cc.WellFormed)
    (hkind : s.kind = kind)
    (hroot : s.committeeRoot = cc.committeeRoot)
    (hsize : s.committeeSize = cc.base.validators.length)
    (hcnt_pos : 0 < s.votes.length)
    (hcnt_le : s.votes.length ≤ cc.base.validators.length)
    (hprop : kind = .proposalSignature → s.votes.length = 1)
    (hquorum : kind ≠ .proposalSignature → s.votes.length ≥ bftQuorumThreshold cc.base.validators.length)
    (hpos : ∀ v ∈ s.votes, v.signerPosition < cc.base.validators.length)
    (hasc : isStrictlyAscending (s.votes.map (·.signerPosition)) = true)
    (hsch : ∀ v ∈ s.votes, v.scheme = cc.voteScheme)
    (hsiglen : ∀ v ∈ s.votes, v.signature.length = v.scheme.signatureLen) :
    cc.checkCompact s kind = .ok () := by
  have hval : s.validate = .ok () := by
    unfold CompactVoteSet.validate
    have h1 : (s.committeeRoot.length != compactVoteCommitteeRootBytes) = false := by
      simp [hroot, hwf.root_len]
    have h2 : (s.committeeSize == 0 || s.committeeSize > compactVoteSetMaxCommittee) = false := by
      have hne0 : s.committeeSize ≠ 0 := by rw [hsize]; exact Nat.ne_of_gt hwf.nonempty
      have hle : ¬ (s.committeeSize > compactVoteSetMaxCommittee) := by
        rw [hsize]; exact Nat.not_lt.mpr hwf.max_size
      simp [bne_iff_ne, hne0, hle]
    have h3 : (s.votes.length == 0 || s.votes.length > s.committeeSize) = false := by
      have hne0 : s.votes.length ≠ 0 := Nat.ne_of_gt hcnt_pos
      have hle : ¬ (s.votes.length > s.committeeSize) := by
        rw [hsize]; exact Nat.not_lt.mpr hcnt_le
      simp [hne0, hle]
    have h4 : (s.kind == .proposalSignature && s.votes.length != 1) = false := by
      by_cases hk : s.kind = .proposalSignature
      · have h1len : s.votes.length = 1 := hprop (hkind ▸ hk)
        simp [hk, h1len]
      · simp [beq_false_of_ne hk]
    rw [h1, h2, h3, h4]
    simp only [Bool.false_eq_true, ↓reduceIte]
    exact validateVotes_ok_of_spec
      (fun v hv => ⟨hsize ▸ hpos v hv, hsiglen v hv⟩)
      (fun _ hp => by cases hp)
      hasc
  have hhdr : s.checkSlotHeader kind cc.committeeRoot = .ok () := by
    unfold CompactVoteSet.checkSlotHeader
    rw [hval]
    simp [hkind, hroot]
  have hslot : s.checkSlot kind cc.committeeRoot cc.base.validators = .ok () := by
    unfold CompactVoteSet.checkSlot
    rw [hhdr]
    have hq_bool : (kind != .proposalSignature &&
        decide (s.votes.length < bftQuorumThreshold cc.base.validators.length)) = false := by
      by_cases hk : kind = .proposalSignature
      · simp [hk]
      · have hge := hquorum hk
        have hnotlt : ¬ (s.votes.length < bftQuorumThreshold cc.base.validators.length) :=
          Nat.not_lt.mpr hge
        simp [hnotlt]
    simp only [hsize, bne_self_eq_false, hwf.ascending, Bool.not_true, Bool.or_self,
      Bool.false_eq_true, ↓reduceIte]
    split
    · rename_i hbad
      have hq_true : (kind != .proposalSignature &&
          decide (s.votes.length < bftQuorumThreshold cc.base.validators.length)) = true := by
        simpa using hbad
      rw [hq_bool] at hq_true
      cases hq_true
    · rfl
  unfold CompactCommittee.checkCompact
  rw [hslot]
  have hany : s.votes.any (fun v => v.scheme != cc.voteScheme) = false := by
    cases h : s.votes.any (fun v => v.scheme != cc.voteScheme)
    · rfl
    · rw [List.any_eq_true] at h
      rcases h with ⟨v, hv, hne⟩
      exact absurd (hsch v hv) (bne_iff_ne.mp hne)
  simp [hany]

/-- **Pack/Encode/Decode/Unpack Roundtrip (`compact_roundtrip_eq`):**
    Packing any valid canonical list of signed votes into a `CompactVoteSet`, encoding to
    wire bytes, decoding back, and unpacking under the committee recovers the exact vote list. -/
theorem compact_roundtrip_eq
    {cc : CompactCommittee} {round : Round} {phase : Phase} {block : Option BlockId}
    {votes : List SignedVote}
    (hwf : cc.WellFormed)
    (hcanon : CanonicalSignedVotes cc round phase block votes) :
    ∃ set bytes,
      packQcVotes cc phase votes = .ok set ∧
      set.encode = .ok bytes ∧
      CompactVoteSet.decode bytes = .ok set ∧
      unpackQcVotes cc round phase block set = .ok votes := by
  rcases packVoteList_spec hcanon.members with ⟨cvs, hpack_list, hrel⟩
  have hlen_eq : cvs.length = votes.length := ListRel.length_eq hrel
  have hrel_pos : ListRel (fun cv v => cc.base.validators[cv.signerPosition]? = some v)
      cvs (votes.map (fun sv => sv.vote.validator)) :=
    ListRel.map_right (fun sv => sv.vote.validator) (fun _ _ h => h.1) hrel
  have hasc_pos : isStrictlyAscending (cvs.map (·.signerPosition)) = true := by
    rw [isStrictlyAscending_of_listRel_pos hwf.ascending hrel_pos]
    exact hcanon.ascending
  have hnd_vals : (votes.map (fun sv => sv.vote.validator)).Nodup :=
    nodup_of_isStrictlyAscending hcanon.ascending
  have hsub_vals : ∀ x ∈ votes.map (fun sv => sv.vote.validator), x ∈ cc.base.validators := by
    intro x hx
    rw [List.mem_map] at hx
    rcases hx with ⟨sv, hsv, rfl⟩
    exact hcanon.members sv hsv
  have hcnt_le : cvs.length ≤ cc.base.validators.length := by
    have hle := nodup_subset_length_le hnd_vals hsub_vals
    simp only [List.length_map] at hle
    omega
  have hq_pos : 0 < bftQuorumThreshold cc.base.validators.length := by
    unfold bftQuorumThreshold; omega
  have hcnt_q : cvs.length ≥ bftQuorumThreshold cc.base.validators.length := by
    rw [hlen_eq, ← hwf.quorum_eq]
    exact hcanon.quorum_ge
  have hcnt_pos : 0 < cvs.length := Nat.lt_of_lt_of_le hq_pos hcnt_q
  have hqc_ne_prop : qcKind phase ≠ .proposalSignature := by
    cases phase <;> decide
  have hcv_props : ∀ cv ∈ cvs,
      cv.signerPosition < cc.base.validators.length ∧
      cv.scheme = cc.voteScheme ∧
      cv.signature.length = cv.scheme.signatureLen := by
    intro cv hcv
    rcases ListRel.exists_right_of_mem_left hrel hcv with ⟨sv, hsv_mem, hget, hsch, hsig⟩
    have hlt : cv.signerPosition < cc.base.validators.length := by
      cases h : cc.base.validators[cv.signerPosition]? with
      | none => rw [h] at hget; cases hget
      | some _ => exact (List.getElem?_eq_some_iff.mp h).1
    refine ⟨hlt, hsch.trans (hcanon.scheme_ok sv hsv_mem), ?_⟩
    rw [hsig, hsch]
    exact hcanon.siglen_ok sv hsv_mem
  let set : CompactVoteSet := {
    kind := qcKind phase
    committeeRoot := cc.committeeRoot
    committeeSize := cc.base.validators.length
    votes := cvs
  }
  have hchk : cc.checkCompact set (qcKind phase) = .ok () :=
    checkCompact_ok_of_spec hwf rfl rfl rfl hcnt_pos hcnt_le
      (fun hk => absurd hk hqc_ne_prop)
      (fun _ => hcnt_q)
      (fun cv hcv => (hcv_props cv hcv).1)
      hasc_pos
      (fun cv hcv => (hcv_props cv hcv).2.1)
      (fun cv hcv => (hcv_props cv hcv).2.2)
  have hval : set.validate = .ok () := (CompactCommittee.checkCompact_spec hchk).1
  let bytes : List UInt8 :=
    [compactVoteSetVersion, set.kind.tag] ++ set.committeeRoot ++
    u16ToBeBytes set.committeeSize ++ u16ToBeBytes set.votes.length ++ encodeVotes set.votes
  have henc : set.encode = .ok bytes := by
    unfold CompactVoteSet.encode
    rw [hval]
  have hdec : CompactVoteSet.decode bytes = .ok set :=
    CompactVoteSet.decode_encode_eq henc
  have hpack : packQcVotes cc phase votes = .ok set := by
    unfold packQcVotes
    rw [hpack_list]
    dsimp only
    rw [hchk]
  have hunpack : unpackQcVotes cc round phase block set = .ok votes := by
    unfold unpackQcVotes
    rw [hchk]
    exact unpackVoteList_of_listRel hcanon.target hrel
  exact ⟨set, bytes, hpack, henc, hdec, hunpack⟩

/-! ## Height-Gated QC Verification & Activation Equivalence (`consensus_v2.rs`, B10/B11) -/

/-- Models `postfiat_types::CertificateVotes` (legacy full votes vs compact vote set). -/
inductive CertificateVotes where
  | legacy (votes : List Vote)
  | compact (voteSet : CompactVoteSet)
  deriving DecidableEq, Repr, Inhabited

/-- Models `ConsensusV2QuorumCertificate` carrying either legacy or compact votes. -/
structure HeightGatedQC where
  round : Round
  phase : Phase
  block : Option BlockId
  votes : CertificateVotes
  certId : CertId
  deriving DecidableEq, Repr, Inhabited

/-- Constructs a compact `HeightGatedQC` from a `QC`'s header fields and a `CompactVoteSet`. -/
def HeightGatedQC.ofCompact (qc : QC) (voteSet : CompactVoteSet) : HeightGatedQC :=
  { round := qc.round, phase := qc.phase, block := qc.block,
    votes := .compact voteSet, certId := qc.certId }

/-- Constructs a legacy `HeightGatedQC` from a `QC`. -/
def HeightGatedQC.ofLegacy (qc : QC) : HeightGatedQC :=
  { round := qc.round, phase := qc.phase, block := qc.block,
    votes := .legacy qc.votes, certId := qc.certId }

/-- Resolves a `HeightGatedQC` into a plain `QC` under the height-gating rule
    (`verify_consensus_v2_qc`, `consensus_v2.rs`). -/
def unpackHeightGatedQC (cc : CompactCommittee) (hqc : HeightGatedQC) : Except String QC :=
  match hqc.votes with
  | .legacy votes =>
    if !cc.compactAt hqc.round.height then
      .ok { round := hqc.round, phase := hqc.phase, block := hqc.block,
            votes := votes, certId := hqc.certId }
    else
      .error "certificate format differs from activation height"
  | .compact voteSet =>
    if cc.compactAt hqc.round.height then
      match unpackQcVotes cc hqc.round hqc.phase hqc.block voteSet with
      | .error e => .error e
      | .ok signedVotes =>
        .ok { round := hqc.round, phase := hqc.phase, block := hqc.block,
              votes := signedVotes.map (·.vote), certId := hqc.certId }
    else
      .error "certificate format differs from activation height"

/-- Models height-gated `verify_consensus_v2_qc` (`consensus_v2.rs`):
    unpacks according to `compactAt hqc.round.height` and runs `verifyQC cc.base`. -/
def verifyHeightGatedQC (cc : CompactCommittee) (hqc : HeightGatedQC) : Except String Unit :=
  match unpackHeightGatedQC cc hqc with
  | .error e => .error e
  | .ok qc => verifyQC cc.base qc

/-- States that `voteSet` is the header- and scheme-aligned compact vote set corresponding
    position-by-position to `qc.votes` under committee `cc` (without assuming `qc` passes
    quorum, height, or canonical-ordering checks). -/
structure CompactMatchesQC (cc : CompactCommittee) (qc : QC) (voteSet : CompactVoteSet) : Prop where
  kind_eq : voteSet.kind = qcKind qc.phase
  root_eq : voteSet.committeeRoot = cc.committeeRoot
  size_eq : voteSet.committeeSize = cc.base.validators.length
  votes_match : ListRel (fun cv v =>
    cv.scheme = cc.voteScheme ∧
    cv.signature.length = cc.voteScheme.signatureLen ∧
    cc.base.validators[cv.signerPosition]? = some v.validator) voteSet.votes qc.votes

private theorem unpackVoteList_map_vote {validators : List ValidatorId}
    {round : Round} {phase : Phase} {block : Option BlockId}
    {cvs : List CompactVote} {votes : List Vote}
    (htarget : ∀ v ∈ votes, v.round = round ∧ v.phase = phase ∧ v.block = block)
    (hrel : ListRel (fun cv v => validators[cv.signerPosition]? = some v.validator) cvs votes) :
    ∃ svs, unpackVoteList validators round phase block cvs = .ok svs ∧ svs.map (·.vote) = votes := by
  induction hrel with
  | nil => exact ⟨[], rfl, rfl⟩
  | @cons cv v cvs' vs' hhead htail ih =>
    rcases ih (fun w hw => htarget w (List.mem_cons_of_mem _ hw)) with ⟨more, hmore, hmap⟩
    have htv := htarget v (List.mem_cons_self ..)
    refine ⟨{ vote := { round := round, phase := phase, block := block, validator := v.validator },
              scheme := cv.scheme, signature := cv.signature } :: more, ?_, ?_⟩
    · unfold unpackVoteList
      rw [hhead, hmore]
    · simp only [List.map_cons, hmap]
      congr 1
      cases v with
      | mk r p b val =>
        dsimp only at htv
        rcases htv with ⟨rfl, rfl, rfl⟩
        rfl

/-- **Height-Gated Activation Equivalence (`compact_activation_equivalence`):**
    At any height `h ≥ compact_vote_activation_height`, height-gated compact QC verification
    accepts `HeightGatedQC.ofCompact qc voteSet` if and only if legacy `verifyQC cc.base qc`
    accepts `qc` (for any target-consistent `qc` and matching `voteSet`). -/
theorem compact_activation_equivalence
    {cc : CompactCommittee} {start : Height} {qc : QC} {voteSet : CompactVoteSet}
    (hwf : cc.WellFormed)
    (hact : cc.compactVoteActivationHeight = some start)
    (hge : start ≤ qc.round.height)
    (htarget : ∀ v ∈ qc.votes, v.round = qc.round ∧ v.phase = qc.phase ∧ v.block = qc.block)
    (henc : CompactMatchesQC cc qc voteSet) :
    verifyHeightGatedQC cc (HeightGatedQC.ofCompact qc voteSet) = .ok () ↔
    verifyQC cc.base qc = .ok () := by
  have hcomp_true : cc.compactAt qc.round.height = true := by
    unfold CompactCommittee.compactAt
    rw [hact]
    exact decide_eq_true hge
  have hrel_pos : ListRel (fun cv v => cc.base.validators[cv.signerPosition]? = some v.validator)
      voteSet.votes qc.votes :=
    ListRel.imp (fun _ _ h => h.2.2) henc.votes_match
  rcases unpackVoteList_map_vote htarget hrel_pos with ⟨svs, hunpack_list, hmap_eq⟩
  constructor
  · intro hok
    unfold verifyHeightGatedQC unpackHeightGatedQC HeightGatedQC.ofCompact at hok
    simp only [hcomp_true, ↓reduceIte] at hok
    unfold unpackQcVotes at hok
    cases hchk : cc.checkCompact voteSet (qcKind qc.phase) with
    | error e => rw [hchk] at hok; cases hok
    | ok u =>
      rw [hchk, hunpack_list] at hok
      dsimp only at hok
      rw [hmap_eq] at hok
      cases qc; exact hok
  · intro hleg
    have hsp := verifyQC_spec hleg
    have hlen_eq : voteSet.votes.length = qc.votes.length :=
      ListRel.length_eq henc.votes_match
    have hcnt_q : voteSet.votes.length ≥ bftQuorumThreshold cc.base.validators.length := by
      rw [hlen_eq, ← hwf.quorum_eq]
      simpa using hsp.2.2.1
    have hcnt_pos : 0 < voteSet.votes.length := by
      have : 0 < bftQuorumThreshold cc.base.validators.length := by
        unfold bftQuorumThreshold; omega
      omega
    have hcnt_le : voteSet.votes.length ≤ cc.base.validators.length := by
      have hle := nodup_subset_length_le hsp.2.1 hsp.2.2.2.1
      simp only [List.length_map] at hle
      omega
    have hrel_ids : ListRel (fun cv v => cc.base.validators[cv.signerPosition]? = some v)
        voteSet.votes (qc.votes.map (·.validator)) :=
      ListRel.map_right (fun (v : Vote) => v.validator) (fun _ _ h => h) hrel_pos
    have hleg_asc : isStrictlyAscending (qc.votes.map (·.validator)) = true := by
      unfold verifyQC at hleg
      split at hleg
      · cases hleg
      split at hleg
      · cases hleg
      split at hleg
      · cases hleg
      rename_i hasc_not
      cases h : isStrictlyAscending (qc.votes.map (·.validator))
      · exfalso; exact hasc_not (by simp [h])
      · rfl
    have hasc_pos : isStrictlyAscending (voteSet.votes.map (·.signerPosition)) = true := by
      rw [isStrictlyAscending_of_listRel_pos hwf.ascending hrel_ids]
      exact hleg_asc
    have hqc_ne_prop : qcKind qc.phase ≠ .proposalSignature := by
      cases qc.phase <;> decide
    have hcv_props : ∀ cv ∈ voteSet.votes,
        cv.signerPosition < cc.base.validators.length ∧
        cv.scheme = cc.voteScheme ∧
        cv.signature.length = cv.scheme.signatureLen := by
      intro cv hcv
      rcases ListRel.exists_right_of_mem_left henc.votes_match hcv with
        ⟨_, _, hsch, hsig, hget⟩
      have hlt : cv.signerPosition < cc.base.validators.length := by
        cases h : cc.base.validators[cv.signerPosition]? with
        | none => rw [h] at hget; cases hget
        | some _ => exact (List.getElem?_eq_some_iff.mp h).1
      refine ⟨hlt, hsch, ?_⟩
      rw [hsch]; exact hsig
    have hchk : cc.checkCompact voteSet (qcKind qc.phase) = .ok () :=
      checkCompact_ok_of_spec hwf henc.kind_eq henc.root_eq henc.size_eq
        hcnt_pos hcnt_le
        (fun hk => absurd hk hqc_ne_prop)
        (fun _ => hcnt_q)
        (fun cv hcv => (hcv_props cv hcv).1)
        hasc_pos
        (fun cv hcv => (hcv_props cv hcv).2.1)
        (fun cv hcv => (hcv_props cv hcv).2.2)
    unfold verifyHeightGatedQC unpackHeightGatedQC HeightGatedQC.ofCompact
    simp only [hcomp_true, ↓reduceIte]
    unfold unpackQcVotes
    rw [hchk, hunpack_list]
    dsimp only
    rw [hmap_eq]
    cases qc; exact hleg

/-- Below the activation height (or when activation is unset), legacy QCs verify identically to
    `verifyQC` while compact QCs are refused (rules B10, B11, Section 7). -/
theorem compact_activation_pre_gate
    {cc : CompactCommittee} {qc : QC} {voteSet : CompactVoteSet}
    (hpre : cc.compactAt qc.round.height = false) :
    verifyHeightGatedQC cc (HeightGatedQC.ofLegacy qc) = verifyQC cc.base qc ∧
    ∃ msg, verifyHeightGatedQC cc (HeightGatedQC.ofCompact qc voteSet) = .error msg := by
  constructor
  · unfold verifyHeightGatedQC unpackHeightGatedQC HeightGatedQC.ofLegacy
    simp only [hpre, Bool.not_false, ↓reduceIte]
  · refine ⟨"certificate format differs from activation height", ?_⟩
    unfold verifyHeightGatedQC unpackHeightGatedQC HeightGatedQC.ofCompact
    simp only [hpre, Bool.false_eq_true, ↓reduceIte]

/-- At or above the activation height, legacy QCs are refused (Section 7). -/
theorem compact_activation_rejects_legacy_after_gate
    {cc : CompactCommittee} {qc : QC}
    (hpost : cc.compactAt qc.round.height = true) :
    ∃ msg, verifyHeightGatedQC cc (HeightGatedQC.ofLegacy qc) = .error msg := by
  refine ⟨"certificate format differs from activation height", ?_⟩
  unfold verifyHeightGatedQC unpackHeightGatedQC HeightGatedQC.ofLegacy
  simp only [hpost, Bool.not_true, Bool.false_eq_true, ↓reduceIte]

/-! ## Compact Commits & Composition with BFT Commit Agreement (`Safety.lean`) -/

/-- Models `ConsensusV2Proposal` compact signature verification (`consensus_v2.rs`, rule B18):
    validates a kind `0x05` single-vote `CompactVoteSet` and requires the resolved committee
    signer to equal `proposal.proposer`. -/
def verifyCompactProposalSignature (cc : CompactCommittee) (proposal : Proposal)
    (sigSet : CompactVoteSet) : Except String Unit :=
  if !cc.compactAt proposal.round.height then
    .error "proposal format differs from activation height"
  else
    match cc.checkCompact sigSet .proposalSignature with
    | .error e => .error e
    | .ok () =>
      match sigSet.votes with
      | [v] =>
        match cc.base.validators[v.signerPosition]? with
        | none => .error "compact signer outside committee"
        | some signer =>
          if signer != proposal.proposer then
            .error "consensus v2 signature identity mismatch"
          else
            .ok ()
      | _ => .error "a proposal signature holds one vote"

/-- Models `ConsensusV2Commit` with compact/height-gated certificates and compact proposal
    signature set. -/
structure CompactCommit where
  proposal : Proposal
  proposalSigSet : CompactVoteSet
  priorQcs : List HeightGatedQC
  tc : Option TimeoutCertificate
  prepareQc : HeightGatedQC
  precommitQc : HeightGatedQC
  deriving DecidableEq, Repr, Inhabited

/-- Models `consensus_v2_commit_from_precommit_qc` over a `HeightGatedQC`. -/
def commitFromHeightGatedPrecommitQC (cc : CompactCommittee) (hqc : HeightGatedQC) :
    Except String BlockId :=
  match unpackHeightGatedQC cc hqc with
  | .error e => .error e
  | .ok qc => commitFromPrecommitQC cc.base qc

/-- Models `verify_consensus_v2_commit` over compact certificates (`consensus_v2.rs`). -/
def verifyCompactCommit (cc : CompactCommittee) (priorGraph : QcGraph) (commit : CompactCommit) :
    Except String BlockId := do
  if commit.priorQcs.length > cc.base.validators.length then
    throw "consensus v2 commit contains excessive prior QC ancestry"
  let mut commitQcs := priorGraph
  let mut seenIds : List CertId := []
  for hcert in commit.priorQcs do
    let cert ← unpackHeightGatedQC cc hcert
    if cert.round.height != commit.proposal.round.height
        || decide (commit.proposal.round ≤ cert.round)
        || cert.phase != .prepare
        || cert.certId ∈ seenIds then
      throw "consensus v2 commit prior QC ancestry is duplicate or out of scope"
    verifyQC cc.base cert
    seenIds := cert.certId :: seenIds
    commitQcs := cert :: commitQcs
  verifyCompactProposalSignature cc commit.proposal commit.proposalSigSet
  verifyProposal cc.base commitQcs commit.proposal commit.tc
  verifyHeightGatedQC cc commit.prepareQc
  verifyHeightGatedQC cc commit.precommitQc
  if commit.prepareQc.round != commit.proposal.round
      || commit.prepareQc.phase != .prepare
      || commit.prepareQc.block != some commit.proposal.block
      || commit.precommitQc.round != commit.proposal.round
      || commit.precommitQc.phase != .precommit
      || commit.precommitQc.block != some commit.proposal.block then
    throw "consensus v2 commit phases do not certify the proposal"
  commitFromHeightGatedPrecommitQC cc commit.precommitQc

/-- Extracts `commitFromHeightGatedPrecommitQC` from a passing `verifyCompactCommit` call. -/
theorem verifyCompactCommit_implies_commitFromHeightGatedPrecommitQC
    {cc : CompactCommittee} {priorGraph : QcGraph} {commit : CompactCommit} {B : BlockId}
    (hok : verifyCompactCommit cc priorGraph commit = .ok B) :
    commitFromHeightGatedPrecommitQC cc commit.precommitQc = .ok B := by
  unfold verifyCompactCommit at hok
  simp only [bind, Except.bind, pure, Except.pure] at hok
  split at hok
  · cases hok
  · split at hok
    · cases hok
    · split at hok
      · cases hok
      · split at hok
        · cases hok
        · split at hok
          · cases hok
          · split at hok
            · cases hok
            · split at hok
              · cases hok
              · exact hok

/-- Authenticity of a height-gated/compact QC in a `SystemExecution`: it unpacks under `cc`
    to a plain `QC` that is authentic (`exec.AuthenticQC`) in `exec`. -/
def AuthenticCompactQC (exec : SystemExecution) (cc : CompactCommittee) (hqc : HeightGatedQC) :
    Prop :=
  ∃ qc : QC, unpackHeightGatedQC cc hqc = .ok qc ∧ exec.AuthenticQC qc

private theorem unpackHeightGatedQC_round {cc : CompactCommittee} {hqc : HeightGatedQC} {qc : QC}
    (h : unpackHeightGatedQC cc hqc = .ok qc) :
    qc.round = hqc.round ∧ qc.phase = hqc.phase ∧ qc.block = hqc.block := by
  cases hqc with
  | mk r p b votes cid =>
    unfold unpackHeightGatedQC at h
    cases votes with
    | legacy vs =>
      dsimp only at h
      split at h
      · simp only [Except.ok.injEq] at h; rw [← h]; exact ⟨rfl, rfl, rfl⟩
      · cases h
    | compact vs =>
      dsimp only at h
      split at h
      · cases hu : unpackQcVotes cc r p b vs with
        | error e => rw [hu] at h; cases h
        | ok svs =>
          rw [hu] at h
          simp only [Except.ok.injEq] at h
          rw [← h]
          exact ⟨rfl, rfl, rfl⟩
      · cases h

/-- **BFT Precommit Agreement Under Compact Votes:**
    Composes directly with `Safety.bft_precommit_qc_agreement`: no two conflicting blocks can
    commit from authentic height-gated/compact precommit QCs at the same height `exec.H`. -/
theorem bft_precommit_agreement_compact (exec : SystemExecution) (cc : CompactCommittee)
    (hc : exec.c = cc.base)
    {hqc1 hqc2 : HeightGatedQC} {v1 v2 : View} {B1 B2 : BlockId}
    (hauth1 : AuthenticCompactQC exec cc hqc1)
    (hauth2 : AuthenticCompactQC exec cc hqc2)
    (hr1 : hqc1.round = ⟨exec.H, v1⟩)
    (hr2 : hqc2.round = ⟨exec.H, v2⟩)
    (hcom1 : commitFromHeightGatedPrecommitQC cc hqc1 = .ok B1)
    (hcom2 : commitFromHeightGatedPrecommitQC cc hqc2 = .ok B2) :
    B1 = B2 := by
  rcases hauth1 with ⟨qc1, hunp1, ha1⟩
  rcases hauth2 with ⟨qc2, hunp2, ha2⟩
  unfold commitFromHeightGatedPrecommitQC at hcom1 hcom2
  rw [hunp1] at hcom1
  rw [hunp2] at hcom2
  rw [← hc] at hcom1 hcom2
  have hs1 := commitFromPrecommitQC_spec hcom1
  have hs2 := commitFromPrecommitQC_spec hcom2
  have hf1 := unpackHeightGatedQC_round hunp1
  have hf2 := unpackHeightGatedQC_round hunp2
  exact bft_precommit_qc_agreement exec ha1 ha2 (hf1.1.trans hr1) (hf2.1.trans hr2)
    hs1.2.1 hs2.2.1 hs1.2.2 hs2.2.2

/-- **MAIN BFT SAFETY THEOREM UNDER COMPACT VOTES (`bft_commit_agreement_compact`):**
    Composes with `ConsensusV2.Safety.bft_commit_agreement`: if two compact commits `c1` and
    `c2` pass `verifyCompactCommit` at height `exec.H` (any views `v1, v2`) with authentic
    compact precommit QCs under committee `cc` (`exec.c = cc.base`), then **`B1 = B2`**.
    Holds for arbitrary committee size `n ≥ 1` and up to `f` Byzantine validators (`2 * q > n + f`). -/
theorem bft_commit_agreement_compact (exec : SystemExecution) (cc : CompactCommittee)
    (hc : exec.c = cc.base)
    {g1 g2 : QcGraph} {c1 c2 : CompactCommit} {v1 v2 : View} {B1 B2 : BlockId}
    (hauth1 : AuthenticCompactQC exec cc c1.precommitQc)
    (hauth2 : AuthenticCompactQC exec cc c2.precommitQc)
    (hr1 : c1.precommitQc.round = ⟨exec.H, v1⟩)
    (hr2 : c2.precommitQc.round = ⟨exec.H, v2⟩)
    (hcom1 : verifyCompactCommit cc g1 c1 = .ok B1)
    (hcom2 : verifyCompactCommit cc g2 c2 = .ok B2) :
    B1 = B2 :=
  bft_precommit_agreement_compact exec cc hc hauth1 hauth2 hr1 hr2
    (verifyCompactCommit_implies_commitFromHeightGatedPrecommitQC hcom1)
    (verifyCompactCommit_implies_commitFromHeightGatedPrecommitQC hcom2)

end ConsensusV2

namespace ConsensusV2

/-- CompactVoteDecodePolicy::for_profile selects the legacy V1 codec before
    V2 activation. V2 uses a 55-byte header and the same records as V1. -/
def v2CommitteeCap (rootProfile : Bool) : Nat := if rootProfile then 35 else 64

def CompactVoteSet.encodeV2 (s : CompactVoteSet) (rootProfile : Bool) : Option (List UInt8) :=
  if s.committeeSize > v2CommitteeCap rootProfile then none
  else match s.encode with
    | .ok (_ :: body) => some (0x02 :: 0x01 :: body)
    | _ => none

def CompactVoteSet.decodeV2 (rootProfile : Bool) : List UInt8 → Option CompactVoteSet
  | version :: profile :: body =>
    if version != 0x02 || profile != 0x01 then none
    else match CompactVoteSet.decode (compactVoteSetVersion :: body) with
      | .ok s => if s.committeeSize > v2CommitteeCap rootProfile then none else some s
      | .error _ => none
  | _ => none

theorem CompactVoteSet.decodeV2_encodeV2 {root : Bool} {s : CompactVoteSet} {bytes : List UInt8}
    (h : s.encodeV2 root = some bytes) :
    CompactVoteSet.decodeV2 root bytes = some s ∧ bytes.length = s.encodedLen + 1 := by
  unfold CompactVoteSet.encodeV2 at h
  split at h
  · cases h
  next cap =>
    cases enc : s.encode with
    | error e => simp [enc] at h
    | ok bs =>
      have dec := CompactVoteSet.decode_encode_eq enc
      have len := CompactVoteSet.encodedLen_eq enc
      have head : ∃ body, bs = compactVoteSetVersion :: body := by
        unfold CompactVoteSet.encode at enc
        cases v : s.validate with
        | error e => simp [v] at enc
        | ok u =>
          simp only [v, Except.ok.injEq, List.cons_append] at enc
          exact ⟨_, enc.symm⟩
      obtain ⟨body, rfl⟩ := head
      simp only [enc, Option.some.injEq] at h
      subst bytes
      simp only [List.length_cons] at len
      exact ⟨by simp [CompactVoteSet.decodeV2, dec, cap], congrArg Nat.succ len⟩

theorem CompactVoteSet.decodeV2_cap {root : Bool} {s : CompactVoteSet} {bytes : List UInt8}
    (h : CompactVoteSet.decodeV2 root bytes = some s) :
    s.committeeSize ≤ v2CommitteeCap root := by
  unfold CompactVoteSet.decodeV2 at h
  split at h
  · split at h
    · cases h
    · split at h
      · split at h
        · cases h
        next cap => cases h; exact Nat.le_of_not_gt cap
      · cases h
  · cases h

end ConsensusV2
