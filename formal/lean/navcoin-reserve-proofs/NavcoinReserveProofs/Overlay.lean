/-!
# Subscription overlay arithmetic

Hand-written model of the arithmetic in
`nav_reserve_subscription_composite_source_root_v1`
(`crates/nav_reserve_protocol/src/lib.rs`) and of the subtraction its validator
caller performs first (`crates/execution/src/nft_escrow_asset_execution.rs`,
code `nav_subscription_overlay_exceeds_assets`).

Amounts are natural numbers. The Rust uses `u64`; `u64Max` is the largest value
a `u64` holds. Hashing, hex validation and `NavReservePublicValuesV1::validate`
are not modelled.
-/

namespace NavcoinReserveProofs

/-- Largest value of a Rust `u64`: `2^64 - 1`. -/
def u64Max : Nat := 18446744073709551615

/-- `total = verified_net_assets.checked_add(overlay_value)` behind the
`overlay_value == 0` refusal. `none` is a refusal. -/
def overlayTotal (proofNetAssets overlayValue : Nat) : Option Nat :=
  if overlayValue = 0 then none
  else if proofNetAssets + overlayValue ≤ u64Max then some (proofNetAssets + overlayValue)
  else none

/-- The validator's `operation.verified_net_assets.checked_sub(overlay)`: the
net assets the SP1 proof must show when the packet claims `packetNetAssets`. -/
def packetProofNetAssets (packetNetAssets overlayValue : Nat) : Option Nat :=
  if overlayValue ≤ packetNetAssets then some (packetNetAssets - overlayValue) else none

/-- A zero overlay is refused. -/
theorem overlayTotal_zero_refused (proofNetAssets : Nat) :
    overlayTotal proofNetAssets 0 = none := by
  simp [overlayTotal]

/-- A sum above `u64::MAX` is refused. -/
theorem overlayTotal_overflow_refused (proofNetAssets overlayValue : Nat)
    (h : u64Max < proofNetAssets + overlayValue) :
    overlayTotal proofNetAssets overlayValue = none := by
  unfold overlayTotal
  by_cases h0 : overlayValue = 0
  · simp [h0]
  · have hn : ¬ (proofNetAssets + overlayValue ≤ u64Max) := by omega
    simp [h0, hn]

/-- The function succeeds exactly when the overlay is nonzero and the sum fits
in a `u64`, and then the total is the exact sum. -/
theorem overlayTotal_eq_some_iff (proofNetAssets overlayValue total : Nat) :
    overlayTotal proofNetAssets overlayValue = some total ↔
      overlayValue ≠ 0 ∧ proofNetAssets + overlayValue ≤ u64Max ∧
        total = proofNetAssets + overlayValue := by
  unfold overlayTotal
  by_cases h0 : overlayValue = 0
  · simp [h0]
  · by_cases hfit : proofNetAssets + overlayValue ≤ u64Max
    · simp [h0, hfit]
      omega
    · simp [h0, hfit]

/-- An accepted total fits in a `u64` and is strictly above the proved net assets. -/
theorem overlayTotal_bounds (proofNetAssets overlayValue total : Nat)
    (h : overlayTotal proofNetAssets overlayValue = some total) :
    proofNetAssets < total ∧ overlayValue ≤ total ∧ total ≤ u64Max := by
  have h' := (overlayTotal_eq_some_iff proofNetAssets overlayValue total).mp h
  omega

/-- An overlay above the packet's net assets is refused by the validator. -/
theorem packetProofNetAssets_refuses_excess (packetNetAssets overlayValue : Nat)
    (h : packetNetAssets < overlayValue) :
    packetProofNetAssets packetNetAssets overlayValue = none := by
  unfold packetProofNetAssets
  have hn : ¬ (overlayValue ≤ packetNetAssets) := by omega
  simp [hn]

/-- On the validator path the total is the packet's own figure and the addition
cannot overflow: subtracting a nonzero overlay from a `u64` packet figure and
adding it back returns that figure. -/
theorem overlay_roundtrip_from_packet (packetNetAssets overlayValue proofNetAssets : Nat)
    (hfit : packetNetAssets ≤ u64Max) (hpos : overlayValue ≠ 0)
    (hsub : packetProofNetAssets packetNetAssets overlayValue = some proofNetAssets) :
    overlayTotal proofNetAssets overlayValue = some packetNetAssets := by
  unfold packetProofNetAssets at hsub
  by_cases hle : overlayValue ≤ packetNetAssets
  · simp [hle] at hsub
    apply (overlayTotal_eq_some_iff proofNetAssets overlayValue packetNetAssets).mpr
    omega
  · simp [hle] at hsub

/-- The reverse direction: an accepted total, minus the overlay, is the proved
net assets. -/
theorem packet_roundtrip_from_overlay (proofNetAssets overlayValue total : Nat)
    (h : overlayTotal proofNetAssets overlayValue = some total) :
    packetProofNetAssets total overlayValue = some proofNetAssets := by
  have h' := (overlayTotal_eq_some_iff proofNetAssets overlayValue total).mp h
  unfold packetProofNetAssets
  have hle : overlayValue ≤ total := by omega
  simp [hle]
  omega

/-- The total is strictly monotone in the overlay: a larger accepted overlay on
the same proof gives a larger total. -/
theorem overlayTotal_strict_mono (proofNetAssets o₁ o₂ t₁ t₂ : Nat)
    (h₁ : overlayTotal proofNetAssets o₁ = some t₁)
    (h₂ : overlayTotal proofNetAssets o₂ = some t₂) (hlt : o₁ < o₂) : t₁ < t₂ := by
  have a := (overlayTotal_eq_some_iff proofNetAssets o₁ t₁).mp h₁
  have b := (overlayTotal_eq_some_iff proofNetAssets o₂ t₂).mp h₂
  omega

end NavcoinReserveProofs
