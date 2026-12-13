import NavcoinVault.OptionDAndFeeSchedule

/-!
N4a, at the decoded SP1 statement boundary. A Key names the actual governed
key after index resolution. A valid signature authenticates its signed digest
under that key. Digest equality, signature verification and the off-chain TLS
handshake are cryptographic inputs. Consensus checks the binding and quorum.
-/
namespace NavcoinVault.Provenance

inductive Key where
  | ed25519 (id : Nat)
  | mlDsa65 (id : Nat)
  deriving DecidableEq

structure Policy where
  account : Nat
  custodians : List Key
  attestors : List Key
  threshold : Nat
  deriving DecidableEq

structure Route where
  asset : String
  issuer : String
  sources : List Policy
  deriving DecidableEq

-- The issuer is resolved from the asset. Neither issuer nor query aliases
-- participate in the uniqueness key at genesis.
def pledges (routes : List Route) : List (Nat × String) :=
  routes.flatMap fun r => r.sources.map fun p => (p.account, r.issuer)

def uniqueAccounts (routes : List Route) : Bool :=
  decide ((pledges routes).map Prod.fst).Nodup

private theorem unique_owner (xs : List (Nat × String)) (a : Nat) (i j : String)
    (h : (xs.map Prod.fst).Nodup) (hi : (a, i) ∈ xs) (hj : (a, j) ∈ xs) : i = j := by
  induction xs with
  | nil => simp at hi
  | cons x xs ih =>
    simp only [List.map_cons, List.nodup_cons] at h
    rcases List.mem_cons.mp hi with rfl | htail <;> rcases List.mem_cons.mp hj with he | hj
    · exact (congrArg Prod.snd he).symm
    · exact False.elim (h.1 (List.mem_map.mpr ⟨_, hj, rfl⟩))
    · subst x
      exact False.elim (h.1 (List.mem_map.mpr ⟨_, htail, rfl⟩))
    · exact ih h.2 htail hj

theorem no_cross_issuer_double_pledge {routes : List Route} {r s : Route} {p q : Policy}
    (h : uniqueAccounts routes = true) (hr : r ∈ routes) (hs : s ∈ routes)
    (hp : p ∈ r.sources) (hq : q ∈ s.sources) (same : p.account = q.account) :
    r.issuer = s.issuer := by
  apply unique_owner (pledges routes) p.account _ _ (of_decide_eq_true h)
  · exact List.mem_flatMap.mpr ⟨r, hr, List.mem_map.mpr ⟨p, hp, rfl⟩⟩
  · rw [same]
    exact List.mem_flatMap.mpr ⟨s, hs, List.mem_map.mpr ⟨q, hq, rfl⟩⟩

-- Opaque public-values and canonical response hashes include the governed
-- query, observation window, unit and timestamp after the context checks.
structure Digest where
  issuer : String
  statement : Nat
  account : Nat
  response : Nat
  value : Nat
  transcript : Option Nat
  deriving DecidableEq

structure Signature where
  key : Key
  transcript : Option Nat
  signed : Digest
  valid : Bool

structure Evidence where
  response : Nat
  value : Nat
  signatures : List Signature

def bound (issuer : String) (statement : Nat) (p : Policy) (e : Evidence) (s : Signature) : Bool :=
  s.valid && decide (s.signed =
    ⟨issuer, statement, p.account, e.response, e.value, s.transcript⟩)

def authenticate (issuer : String) (statement : Nat) (p : Policy) (e : Evidence) : Bool :=
  let sigs := e.signatures
  sigs.all (bound issuer statement p e) &&
    ((sigs.length == 1 && sigs.all (fun s => s.transcript.isNone && decide (s.key ∈ p.custodians))) ||
     (decide (2 ≤ p.threshold) && decide (p.threshold ≤ sigs.length) &&
      decide (sigs.map Signature.key).Nodup &&
      sigs.all (fun s => s.transcript.isSome && decide (s.key ∈ p.attestors))))

def Authenticated (issuer : String) (statement : Nat) (p : Policy) (e : Evidence) : Prop :=
  (∀ s ∈ e.signatures, s.valid = true ∧
    s.signed = ⟨issuer, statement, p.account, e.response, e.value, s.transcript⟩) ∧
  ((e.signatures.length = 1 ∧
    ∀ s ∈ e.signatures, s.transcript = none ∧ s.key ∈ p.custodians) ∨
   (2 ≤ p.threshold ∧ p.threshold ≤ e.signatures.length ∧
    (e.signatures.map Signature.key).Nodup ∧
    ∀ s ∈ e.signatures, s.transcript.isSome = true ∧ s.key ∈ p.attestors))

theorem authentication_sound {i : String} {v : Nat} {p : Policy} {e : Evidence}
    (h : authenticate i v p e = true) : Authenticated i v p e := by
  simpa [authenticate, Authenticated, bound, and_assoc] using h

structure Submission where
  asset : NavAssetGovernance
  submitter : String
  epoch : Nat
  nav : Nat
  packetHash : String
  statement : Nat
  net : Nat
  evidence : List Evidence

-- Governed routes only. The legacy empty-registry path has no N4a guarantee.
-- The statement is already decoded and checked for profile and zero controls.
def submit (routes : List Route) (r : Route) (x : Submission) : Except String NavReservePacket :=
  if uniqueAccounts routes && decide (r ∈ routes) && r.asset == x.asset.assetId &&
     r.issuer == x.asset.issuer && !r.sources.isEmpty &&
     r.sources.length == x.evidence.length &&
     (r.sources.zip x.evidence).all (fun (p,e) => authenticate r.issuer x.statement p e) &&
     (x.evidence.map Evidence.value).sum == x.net then
    navReserveSubmit x.asset x.submitter x.epoch x.nav x.packetHash 0 0 0
  else .error "nav_source_rejected"

theorem no_unauthenticated_reserve {routes : List Route} {r : Route} {x : Submission}
    {packet : NavReservePacket} (h : submit routes r x = .ok packet) :
    uniqueAccounts routes = true ∧ r ∈ routes ∧ r.issuer = x.asset.issuer ∧
    r.sources ≠ [] ∧ (x.evidence.map Evidence.value).sum = x.net ∧
    ∀ p ∈ r.sources, ∃ e ∈ x.evidence, Authenticated x.asset.issuer x.statement p e := by
  unfold submit at h
  split at h
  · rename_i checks
    simp only [Bool.and_eq_true, decide_eq_true_eq, beq_iff_eq, Bool.not_eq_true,
      List.isEmpty_eq_false_iff, List.all_eq_true] at checks
    obtain ⟨⟨⟨⟨⟨⟨⟨hu, hr⟩, _⟩, hi⟩, hn⟩, hl⟩, ha⟩, hv⟩ := checks
    refine ⟨hu, hr, hi, by simpa using hn, hv, ?_⟩
    intro p hp
    rw [← List.map_fst_zip (Nat.le_of_eq hl)] at hp
    obtain ⟨⟨p', e⟩, he, eq⟩ := List.mem_map.mp hp
    change p' = p at eq
    subst p'
    refine ⟨e, ?_, ?_⟩
    · rw [← List.map_snd_zip (Nat.le_of_eq hl.symm)]
      exact List.mem_map.mpr ⟨_, he, rfl⟩
    · rw [← hi]
      exact authentication_sound (ha _ he)
  · contradiction

end NavcoinVault.Provenance
