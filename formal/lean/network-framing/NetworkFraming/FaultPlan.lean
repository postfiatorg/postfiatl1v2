/-
  Hand-written model of deterministic fault injection from `crates/network/src/lib.rs`
  (`FaultPlan`, `FaultDelivery`, `apply_fault_plan`, `checked_message_ids`,
  `checked_fault_ids`).

  This is a model, not verification of the Rust code. See `README.md` for scope limits.
-/

import NetworkFraming.Framing

namespace NetworkFraming

/-- Models `FaultPlan` in `crates/network/src/lib.rs`. -/
structure FaultPlan where
  dropIds : List String
  duplicateIds : List String
  delayIds : List String
  deriving DecidableEq, Repr

/-- Models `FaultDelivery` in `crates/network/src/lib.rs`. -/
structure FaultDelivery where
  delivered : List FramedMessage
  droppedIds : List String
  duplicatedIds : List String
  delayedIds : List String
  deriving DecidableEq, Repr

/-- Decidable check that all list elements are distinct. -/
def allUnique : List String → Bool
  | [] => true
  | x :: xs => !(x ∈ xs) && allUnique xs

/-- Decidable check that every string is nonempty after trimming. -/
def allNonEmpty (xs : List String) : Bool :=
  xs.all (fun s => !s.trim.isEmpty)

/-- Decidable check that every element of `xs` appears in `known`. -/
def allIn (xs known : List String) : Bool :=
  xs.all (fun s => s ∈ known)

/-- Decidable check that two lists have no common element. -/
def listsDisjoint (xs ys : List String) : Bool :=
  xs.all (fun s => !(s ∈ ys))

/-- Extracts message IDs from a message list. -/
def messageIds (messages : List FramedMessage) : List String :=
  messages.map (·.messageId)

/-- Models the validation phase of `apply_fault_plan` (`checked_message_ids`,
    `checked_fault_ids`, and drop/duplicate + drop/delay disjointness). -/
def validFaultPlan (messages : List FramedMessage) (plan : FaultPlan) : Bool :=
  let known := messageIds messages
  allNonEmpty known &&
  allUnique known &&
  allNonEmpty plan.dropIds &&
  allIn plan.dropIds known &&
  allUnique plan.dropIds &&
  allNonEmpty plan.duplicateIds &&
  allIn plan.duplicateIds known &&
  allUnique plan.duplicateIds &&
  allNonEmpty plan.delayIds &&
  allIn plan.delayIds known &&
  allUnique plan.delayIds &&
  listsDisjoint plan.dropIds plan.duplicateIds &&
  listsDisjoint plan.dropIds plan.delayIds

/-- Immediate (non-dropped, non-delayed) deliveries for a message list. -/
def immediateDeliveries (plan : FaultPlan) : List FramedMessage → List FramedMessage
  | [] => []
  | m :: ms =>
    if m.messageId ∈ plan.dropIds then
      immediateDeliveries plan ms
    else if m.messageId ∈ plan.delayIds then
      immediateDeliveries plan ms
    else if m.messageId ∈ plan.duplicateIds then
      m :: m :: immediateDeliveries plan ms
    else
      m :: immediateDeliveries plan ms

/-- Delayed (non-dropped, delayed) deliveries for a message list. -/
def delayedDeliveries (plan : FaultPlan) : List FramedMessage → List FramedMessage
  | [] => []
  | m :: ms =>
    if m.messageId ∈ plan.dropIds then
      delayedDeliveries plan ms
    else if m.messageId ∈ plan.delayIds then
      if m.messageId ∈ plan.duplicateIds then
        m :: m :: delayedDeliveries plan ms
      else
        m :: delayedDeliveries plan ms
    else
      delayedDeliveries plan ms

/-- Models `apply_fault_plan` in `crates/network/src/lib.rs`. -/
def applyFaultPlan (messages : List FramedMessage) (plan : FaultPlan) :
    Option FaultDelivery :=
  if validFaultPlan messages plan then
    let imm := immediateDeliveries plan messages
    let del := delayedDeliveries plan messages
    some {
      delivered := imm ++ del
      droppedIds := (messages.filter (fun m => m.messageId ∈ plan.dropIds)).map (·.messageId)
      duplicatedIds := (messages.filter (fun m => !(m.messageId ∈ plan.dropIds) && (m.messageId ∈ plan.duplicateIds))).map (·.messageId)
      delayedIds := (messages.filter (fun m => !(m.messageId ∈ plan.dropIds) && (m.messageId ∈ plan.delayIds))).map (·.messageId)
    }
  else
    none

/-- Number of messages with ID `id` in a list. -/
def countById (id : String) (ms : List FramedMessage) : Nat :=
  (ms.filter (fun m => m.messageId == id)).length

private theorem allUnique_iff_nodup : ∀ (xs : List String), allUnique xs = true ↔ xs.Nodup := by
  intro xs
  induction xs with
  | nil => simp [allUnique]
  | cons x tl ih =>
    simp [allUnique, ih, List.nodup_cons]

private theorem allIn_iff : ∀ (xs known : List String),
    allIn xs known = true ↔ ∀ s, s ∈ xs → s ∈ known := by
  intro xs known
  simp [allIn, List.all_eq_true]

private theorem listsDisjoint_iff : ∀ (xs ys : List String),
    listsDisjoint xs ys = true ↔ ∀ s, s ∈ xs → s ∉ ys := by
  intro xs ys
  simp [listsDisjoint, List.all_eq_true]

private theorem countById_append (id : String) (a b : List FramedMessage) :
    countById id (a ++ b) = countById id a + countById id b := by
  simp [countById, List.filter_append, List.length_append]

private theorem immediateDeliveries_subset (plan : FaultPlan) (ms : List FramedMessage) :
    ∀ m, m ∈ immediateDeliveries plan ms → m ∈ ms := by
  induction ms with
  | nil => intro m hm; cases hm
  | cons x tl ih =>
    intro m hm
    unfold immediateDeliveries at hm
    split at hm
    · exact List.mem_cons_of_mem _ (ih m hm)
    · split at hm
      · exact List.mem_cons_of_mem _ (ih m hm)
      · split at hm
        · simp only [List.mem_cons] at hm
          rcases hm with rfl | rfl | hm'
          · exact List.mem_cons_self ..
          · exact List.mem_cons_self ..
          · exact List.mem_cons_of_mem _ (ih m hm')
        · simp only [List.mem_cons] at hm
          rcases hm with rfl | hm'
          · exact List.mem_cons_self ..
          · exact List.mem_cons_of_mem _ (ih m hm')

private theorem delayedDeliveries_subset (plan : FaultPlan) (ms : List FramedMessage) :
    ∀ m, m ∈ delayedDeliveries plan ms → m ∈ ms := by
  induction ms with
  | nil => intro m hm; cases hm
  | cons x tl ih =>
    intro m hm
    unfold delayedDeliveries at hm
    split at hm
    · exact List.mem_cons_of_mem _ (ih m hm)
    · split at hm
      · split at hm
        · simp only [List.mem_cons] at hm
          rcases hm with rfl | rfl | hm'
          · exact List.mem_cons_self ..
          · exact List.mem_cons_self ..
          · exact List.mem_cons_of_mem _ (ih m hm')
        · simp only [List.mem_cons] at hm
          rcases hm with rfl | hm'
          · exact List.mem_cons_self ..
          · exact List.mem_cons_of_mem _ (ih m hm')
      · exact List.mem_cons_of_mem _ (ih m hm)

private theorem immediateDeliveries_not_delayed (plan : FaultPlan) (ms : List FramedMessage) :
    ∀ m, m ∈ immediateDeliveries plan ms → m.messageId ∉ plan.delayIds := by
  induction ms with
  | nil => intro m hm; cases hm
  | cons x tl ih =>
    intro m hm
    unfold immediateDeliveries at hm
    split at hm
    · exact ih m hm
    · split at hm
      · exact ih m hm
      · rename_i hNotDelay
        split at hm
        · simp only [List.mem_cons] at hm
          rcases hm with rfl | rfl | hm'
          · exact hNotDelay
          · exact hNotDelay
          · exact ih m hm'
        · simp only [List.mem_cons] at hm
          rcases hm with rfl | hm'
          · exact hNotDelay
          · exact ih m hm'

private theorem delayedDeliveries_all_delayed (plan : FaultPlan) (ms : List FramedMessage) :
    ∀ m, m ∈ delayedDeliveries plan ms → m.messageId ∈ plan.delayIds := by
  induction ms with
  | nil => intro m hm; cases hm
  | cons x tl ih =>
    intro m hm
    unfold delayedDeliveries at hm
    split at hm
    · exact ih m hm
    · split at hm
      · rename_i hDelay
        split at hm
        · simp only [List.mem_cons] at hm
          rcases hm with rfl | rfl | hm'
          · exact hDelay
          · exact hDelay
          · exact ih m hm'
        · simp only [List.mem_cons] at hm
          rcases hm with rfl | hm'
          · exact hDelay
          · exact ih m hm'
      · exact ih m hm

/-- Every message delivered by `applyFaultPlan` comes from the input list (no fabrication). -/
theorem applyFaultPlan_no_fabrication (messages : List FramedMessage) (plan : FaultPlan)
    (delivery : FaultDelivery)
    (h : applyFaultPlan messages plan = some delivery) :
    ∀ m, m ∈ delivery.delivered → m ∈ messages := by
  unfold applyFaultPlan at h
  split at h
  · injection h with hEq
    subst hEq
    intro m hm
    simp only [List.mem_append] at hm
    rcases hm with hImm | hDel
    · exact immediateDeliveries_subset plan messages m hImm
    · exact delayedDeliveries_subset plan messages m hDel
  · contradiction

/-- Delivered messages are partitioned into all non-delayed messages followed by all delayed messages. -/
theorem applyFaultPlan_delayed_partition (messages : List FramedMessage) (plan : FaultPlan)
    (delivery : FaultDelivery)
    (h : applyFaultPlan messages plan = some delivery) :
    ∃ imm del,
      delivery.delivered = imm ++ del ∧
      (∀ m ∈ imm, m.messageId ∉ plan.delayIds) ∧
      (∀ m ∈ del, m.messageId ∈ plan.delayIds) := by
  unfold applyFaultPlan at h
  split at h
  · injection h with hEq
    subst hEq
    exact ⟨immediateDeliveries plan messages, delayedDeliveries plan messages, rfl,
      immediateDeliveries_not_delayed plan messages, delayedDeliveries_all_delayed plan messages⟩
  · contradiction

/-- Conflicting drop + duplicate fault plans are always rejected. -/
theorem applyFaultPlan_rejects_drop_dup_conflict (messages : List FramedMessage) (plan : FaultPlan)
    (id : String) (hDrop : id ∈ plan.dropIds) (hDup : id ∈ plan.duplicateIds) :
    applyFaultPlan messages plan = none := by
  have hDisj : listsDisjoint plan.dropIds plan.duplicateIds = false := by
    cases h : listsDisjoint plan.dropIds plan.duplicateIds with
    | false => rfl
    | true =>
      have hContra := (listsDisjoint_iff plan.dropIds plan.duplicateIds).mp h id hDrop
      exact False.elim (hContra hDup)
  simp [applyFaultPlan, validFaultPlan, hDisj]

/-- Conflicting drop + delay fault plans are always rejected. -/
theorem applyFaultPlan_rejects_drop_delay_conflict (messages : List FramedMessage) (plan : FaultPlan)
    (id : String) (hDrop : id ∈ plan.dropIds) (hDelay : id ∈ plan.delayIds) :
    applyFaultPlan messages plan = none := by
  have hDisj : listsDisjoint plan.dropIds plan.delayIds = false := by
    cases h : listsDisjoint plan.dropIds plan.delayIds with
    | false => rfl
    | true =>
      have hContra := (listsDisjoint_iff plan.dropIds plan.delayIds).mp h id hDrop
      exact False.elim (hContra hDelay)
  simp [applyFaultPlan, validFaultPlan, hDisj]

/-- Fault plans referencing an unknown dropped message ID are always rejected. -/
theorem applyFaultPlan_rejects_unknown_drop (messages : List FramedMessage) (plan : FaultPlan)
    (id : String) (hDrop : id ∈ plan.dropIds) (hUnknown : id ∉ messageIds messages) :
    applyFaultPlan messages plan = none := by
  have hIn : allIn plan.dropIds (messageIds messages) = false := by
    cases h : allIn plan.dropIds (messageIds messages) with
    | false => rfl
    | true =>
      have hMem := (allIn_iff plan.dropIds (messageIds messages)).mp h id hDrop
      exact False.elim (hUnknown hMem)
  simp [applyFaultPlan, validFaultPlan, hIn]

private theorem countById_combined (plan : FaultPlan) (id : String) (ms : List FramedMessage) :
    countById id (immediateDeliveries plan ms) + countById id (delayedDeliveries plan ms) =
    if id ∈ plan.dropIds then 0
    else if id ∈ plan.duplicateIds then 2 * countById id ms
    else countById id ms := by
  induction ms with
  | nil =>
    simp [immediateDeliveries, delayedDeliveries, countById]
  | cons x tl ih =>
    unfold immediateDeliveries delayedDeliveries
    by_cases hEq : x.messageId = id
    · have hBeq : (x.messageId == id) = true := beq_iff_eq.mpr hEq
      have hCountCons : countById id (x :: tl) = countById id tl + 1 := by
        simp [countById, hBeq]
      rw [hEq]
      by_cases hDrop : id ∈ plan.dropIds
      · simp [hDrop, ih]
      · by_cases hDelay : id ∈ plan.delayIds
        · by_cases hDup : id ∈ plan.duplicateIds
          · simp [hDrop, hDelay, hDup, countById, hBeq, hEq, hCountCons] at ih ⊢
            omega
          · simp [hDrop, hDelay, hDup, countById, hBeq, hEq, hCountCons] at ih ⊢
            omega
        · by_cases hDup : id ∈ plan.duplicateIds
          · simp [hDrop, hDelay, hDup, countById, hBeq, hEq, hCountCons] at ih ⊢
            omega
          · simp [hDrop, hDelay, hDup, countById, hBeq, hEq, hCountCons] at ih ⊢
            omega
    · have hBeq : (x.messageId == id) = false := beq_false_of_ne hEq
      have hCountCons : countById id (x :: tl) = countById id tl := by
        simp [countById, hBeq]
      by_cases hDrop : x.messageId ∈ plan.dropIds
      · simp [hDrop, hCountCons, ih]
      · by_cases hDelay : x.messageId ∈ plan.delayIds
        · by_cases hDup : x.messageId ∈ plan.duplicateIds
          · simp [hDrop, hDelay, hDup, countById, hBeq, hCountCons] at ih ⊢
            exact ih
          · simp [hDrop, hDelay, hDup, countById, hBeq, hCountCons] at ih ⊢
            exact ih
        · by_cases hDup : x.messageId ∈ plan.duplicateIds
          · simp [hDrop, hDelay, hDup, countById, hBeq, hCountCons] at ih ⊢
            exact ih
          · simp [hDrop, hDelay, hDup, countById, hBeq, hCountCons] at ih ⊢
            exact ih

private theorem countById_eq_one_of_mem_nodup (ms : List FramedMessage) (m : FramedMessage)
    (hNodup : (messageIds ms).Nodup) (hMem : m ∈ ms) :
    countById m.messageId ms = 1 := by
  induction ms with
  | nil => cases hMem
  | cons x tl ih =>
    simp only [messageIds, List.map_cons, List.nodup_cons] at hNodup
    rcases hNodup with ⟨hNotInTl, hNodupTl⟩
    simp only [List.mem_cons] at hMem
    rcases hMem with rfl | hInTl
    · have hZero : countById m.messageId tl = 0 := by
        unfold countById
        rw [List.length_eq_zero_iff, List.filter_eq_nil_iff]
        intro y hy
        simp only [beq_iff_eq]
        intro hIdEq
        apply hNotInTl
        rw [← hIdEq]
        exact List.mem_map.mpr ⟨y, hy, rfl⟩
      simp only [countById, List.filter_cons, beq_self_eq_true, ↓reduceIte, List.length_cons]
      have hZero' : (List.filter (fun m' => m'.messageId == m.messageId) tl).length = 0 := hZero
      omega
    · have hNe : x.messageId ≠ m.messageId := by
        intro hEq
        apply hNotInTl
        rw [hEq]
        exact List.mem_map.mpr ⟨m, hInTl, rfl⟩
      have hBeq : (x.messageId == m.messageId) = false := beq_false_of_ne hNe
      have hSub := ih hNodupTl hInTl
      simpa [countById, hBeq] using hSub

/-- Exact per-message delivery multiplicity: 0 if dropped, 2 if duplicated, 1 otherwise. -/
theorem applyFaultPlan_exact_multiplicity (messages : List FramedMessage) (plan : FaultPlan)
    (delivery : FaultDelivery) (m : FramedMessage)
    (h : applyFaultPlan messages plan = some delivery)
    (hMem : m ∈ messages) :
    countById m.messageId delivery.delivered =
      if m.messageId ∈ plan.dropIds then 0
      else if m.messageId ∈ plan.duplicateIds then 2
      else 1 := by
  unfold applyFaultPlan at h
  split at h
  · rename_i hValid
    injection h with hEq
    subst hEq
    have hUniq : allUnique (messageIds messages) = true := by
      unfold validFaultPlan at hValid
      simp only [Bool.and_eq_true] at hValid
      exact hValid.1.1.1.1.1.1.1.1.1.1.1.2
    have hNodup : (messageIds messages).Nodup := (allUnique_iff_nodup _).mp hUniq
    have hOne := countById_eq_one_of_mem_nodup messages m hNodup hMem
    rw [countById_append, countById_combined, hOne]
  · contradiction

private theorem deliveries_length_conservation (plan : FaultPlan) (ms : List FramedMessage)
    (hDisj : ∀ s, s ∈ plan.dropIds → s ∉ plan.duplicateIds) :
    (immediateDeliveries plan ms).length + (delayedDeliveries plan ms).length +
      (ms.filter (fun m => m.messageId ∈ plan.dropIds)).length =
    ms.length + (ms.filter (fun m => m.messageId ∈ plan.duplicateIds)).length := by
  induction ms with
  | nil => simp [immediateDeliveries, delayedDeliveries]
  | cons x tl ih =>
    unfold immediateDeliveries delayedDeliveries
    by_cases hDrop : x.messageId ∈ plan.dropIds
    · have hNotDup : x.messageId ∉ plan.duplicateIds := hDisj x.messageId hDrop
      simp [hDrop, hNotDup] at ih ⊢
      omega
    · by_cases hDelay : x.messageId ∈ plan.delayIds
      · by_cases hDup : x.messageId ∈ plan.duplicateIds
        · simp [hDrop, hDelay, hDup] at ih ⊢
          omega
        · simp [hDrop, hDelay, hDup] at ih ⊢
          omega
      · by_cases hDup : x.messageId ∈ plan.duplicateIds
        · simp [hDrop, hDelay, hDup] at ih ⊢
          omega
        · simp [hDrop, hDelay, hDup] at ih ⊢
          omega

private theorem filter_length_eq_subset_length
    (ms : List FramedMessage) (ids : List String)
    (hNodupMs : (messageIds ms).Nodup)
    (hNodupIds : ids.Nodup)
    (hSub : ∀ s, s ∈ ids → s ∈ messageIds ms) :
    (ms.filter (fun m => m.messageId ∈ ids)).length = ids.length := by
  induction ids generalizing ms with
  | nil =>
    simp
  | cons a rest ih =>
    simp only [List.nodup_cons] at hNodupIds
    rcases hNodupIds with ⟨hANotInRest, hNodupRest⟩
    have hAInMs : a ∈ messageIds ms := hSub a (List.mem_cons_self ..)
    have hRestSub : ∀ s, s ∈ rest → s ∈ messageIds ms :=
      fun s hs => hSub s (List.mem_cons_of_mem _ hs)
    have hSplit :
        (ms.filter (fun m => m.messageId ∈ a :: rest)).length =
        countById a ms + (ms.filter (fun m => m.messageId ∈ rest)).length := by
      clear ih hNodupMs hAInMs hRestSub hSub hNodupRest
      induction ms with
      | nil => simp [countById]
      | cons x tl ihtl =>
        by_cases hEq : x.messageId = a
        · have hNotInRest : x.messageId ∉ rest := by rw [hEq]; exact hANotInRest
          have hBeq : (x.messageId == a) = true := beq_iff_eq.mpr hEq
          have hInCons : x.messageId ∈ a :: rest := by rw [hEq]; exact List.mem_cons_self ..
          simp only [List.filter_cons, hInCons, decide_true, List.length_cons,
            countById, hBeq, hNotInRest, decide_false, Bool.false_eq_true, ↓reduceIte]
          simp only [countById] at ihtl
          omega
        · have hBeq : (x.messageId == a) = false := beq_false_of_ne hEq
          by_cases hInRest : x.messageId ∈ rest
          · have hInCons : x.messageId ∈ a :: rest := List.mem_cons_of_mem _ hInRest
            simp only [List.filter_cons, hInCons, hInRest, decide_true,
              List.length_cons, countById, hBeq, Bool.false_eq_true, ↓reduceIte]
            simp only [countById] at ihtl
            omega
          · have hNotInCons : x.messageId ∉ a :: rest := by
              simp [List.mem_cons, hEq, hInRest]
            simp only [List.filter_cons, hNotInCons, hInRest, decide_false,
              countById, hBeq, Bool.false_eq_true, ↓reduceIte]
            simp only [countById] at ihtl
            omega
    rcases List.mem_map.mp hAInMs with ⟨m, hmMem, hmId⟩
    have hCountA : countById a ms = 1 := by
      rw [← hmId]
      exact countById_eq_one_of_mem_nodup ms m hNodupMs hmMem
    rw [hSplit, hCountA, ih ms hNodupMs hNodupRest hRestSub]
    simp [Nat.add_comm]

/-- Exact total delivered message count conservation:
    `delivered.length + dropIds.length = messages.length + duplicateIds.length`. -/
theorem applyFaultPlan_length_conservation (messages : List FramedMessage) (plan : FaultPlan)
    (delivery : FaultDelivery)
    (h : applyFaultPlan messages plan = some delivery) :
    delivery.delivered.length + plan.dropIds.length =
      messages.length + plan.duplicateIds.length := by
  unfold applyFaultPlan at h
  split at h
  · rename_i hValid
    injection h with hEq
    subst hEq
    unfold validFaultPlan at hValid
    simp only [Bool.and_eq_true] at hValid
    rcases hValid with ⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨_, hUniqMs⟩, _⟩, hInDrop⟩, hUniqDrop⟩, _⟩, hInDup⟩, hUniqDup⟩, _⟩, _⟩, _⟩, hDisjDD⟩, _⟩
    have hNodupMs := (allUnique_iff_nodup _).mp hUniqMs
    have hNodupDrop := (allUnique_iff_nodup _).mp hUniqDrop
    have hNodupDup := (allUnique_iff_nodup _).mp hUniqDup
    have hSubDrop := (allIn_iff _ _).mp hInDrop
    have hSubDup := (allIn_iff _ _).mp hInDup
    have hDisj := (listsDisjoint_iff _ _).mp hDisjDD
    have hCons := deliveries_length_conservation plan messages hDisj
    have hDropLen := filter_length_eq_subset_length messages plan.dropIds hNodupMs hNodupDrop hSubDrop
    have hDupLen := filter_length_eq_subset_length messages plan.duplicateIds hNodupMs hNodupDup hSubDup
    rw [List.length_append]
    omega
  · contradiction

end NetworkFraming
