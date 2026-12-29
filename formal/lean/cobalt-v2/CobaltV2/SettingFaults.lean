/-!
COB-15: why a setting waits for every rule switch of a lower slot, and not only for those on which
its program knows it to depend. A small example.

Slot 5 ratifies a rule switch that widens the range of a setting. Slot 6 sets it to 150, which only
the wide range allows, and slot 7 to 50. All have been listed. During the time for installing, some
validators run the new program and some still the old one, which does not know the switch.
-/

namespace CobaltV2.SettingFaults

/-- The change of a setting, by slot: its value. The switch of slot 5 is due at the time 100. -/
def changes : List (Nat × Nat) := [(6, 150), (7, 50)]

/-- The value at the time `X`, from the first one, if a setting waits for the switch exactly when
`waits` says so. -/
def value (waits : Nat → Bool) (X : Nat) : Nat :=
  (changes.filter fun e => !waits e.1 || 100 ≤ X).foldl (fun _ e => e.2) 80

/-- A program that knows the switch lets both wait. One that does not know it can not know that slot
7 has to wait. So the two have different states until the switch is due, and blocks that depend on
the setting split them. -/
theorem waiting_by_knowledge_splits :
    let updated := fun _ => true
    let old := fun k => k == 6
    value updated 50 = 80 ∧ value old 50 = 50 := by decide

/-- If nothing waits, the state of slot 6 is in force without the switch that allows it. -/
theorem no_waiting_is_too_early : value (fun k => k == 7) 50 = 150 := by decide

/-- If every setting waits for every switch of a lower slot, the kinds of the amendments and their
times decide, and every program knows these. In the end slot 7 has the last word. -/
theorem all_wait : value (fun _ => true) 50 = 80 ∧ value (fun _ => true) 100 = 50 := by decide

end CobaltV2.SettingFaults
