/-
  Hand-written model of validator port assignment and collision checking from
  `crates/network/src/lib.rs` (`local_topology`, `remote_topology`, `topology_from_hosts`).

  This is a model, not verification of the Rust code. See `README.md` for scope limits.
-/

namespace NetworkFraming

/-- Maximum 16-bit port number (`u16::MAX`). -/
def maxPort : Nat := 65535

/-- Local P2P port assigned to validator `index` (`base_port + 2 * index`). -/
def localP2pPort (basePort index : Nat) : Nat := basePort + 2 * index

/-- Local RPC port assigned to validator `index` (`base_port + 2 * index + 1`). -/
def localRpcPort (basePort index : Nat) : Nat := localP2pPort basePort index + 1

/-- Port subset of `PeerInfo` in `crates/network/src/lib.rs` (omits formatted
    `node_id` strings and `p2p_address` multiaddrs). -/
structure PeerPorts where
  nodeIndex : Nat
  host : String
  p2pPort : Nat
  rpcPort : Nat
  deriving DecidableEq, Repr

/-- Checked addition bounded by `u16::MAX`, modelling Rust's `u16::checked_add`. -/
def checkedAddU16 (a b : Nat) : Option Nat :=
  let s := a + b
  if s ≤ maxPort then some s else none

/-- Checked multiplication by 2 bounded by `u16::MAX`. -/
def checkedMulTwoU16 (a : Nat) : Option Nat :=
  let p := 2 * a
  if p ≤ maxPort then some p else none

/-- All `(host, port)` bindings occupied by a peer list. -/
def hostPortBindings : List PeerPorts → List (String × Nat)
  | [] => []
  | p :: ps => (p.host, p.p2pPort) :: (p.host, p.rpcPort) :: hostPortBindings ps

/-- RPC port lookup helper modelling `rpc_base_port` branching in `topology_from_hosts`. -/
def rpcPortFor (rpcBasePort : Option Nat) (p2pPort idx : Nat) : Option Nat :=
  match rpcBasePort with
  | some rBase => checkedAddU16 rBase idx
  | none => checkedAddU16 p2pPort 1

/-- Step-by-step builder modelling the loop in `topology_from_hosts` with `used_host_ports`. -/
def buildPeersAux (basePort : Nat) (rpcBasePort : Option Nat) :
    Nat → List String → List (String × Nat) → Option (List PeerPorts)
  | _, [], _ => some []
  | idx, host :: rest, used =>
    if idx > maxPort then none
    else
      match checkedMulTwoU16 idx with
      | none => none
      | some p2pOffset =>
        match checkedAddU16 basePort p2pOffset with
        | none => none
        | some p2pPort =>
          match rpcPortFor rpcBasePort p2pPort idx with
          | none => none
          | some rpcPort =>
            if (host, p2pPort) ∈ used then none
            else
              let used1 := (host, p2pPort) :: used
              if (host, rpcPort) ∈ used1 then none
              else
                let used2 := (host, rpcPort) :: used1
                match buildPeersAux basePort rpcBasePort (idx + 1) rest used2 with
                | none => none
                | some tail =>
                  some ({ nodeIndex := idx, host := host, p2pPort := p2pPort, rpcPort := rpcPort } :: tail)

/-- Models `topology_from_hosts`: rejects an empty host list and builds collision-free peers. -/
def buildPeers (hosts : List String) (basePort : Nat) (rpcBasePort : Option Nat) :
    Option (List PeerPorts) :=
  match hosts with
  | [] => none
  | _ => buildPeersAux basePort rpcBasePort 0 hosts []

theorem local_p2p_rpc_distinct (basePort index : Nat) :
    localP2pPort basePort index ≠ localRpcPort basePort index := by
  simp [localP2pPort, localRpcPort]

theorem local_ports_disjoint_across_peers (basePort i j : Nat) (hne : i ≠ j) :
    localP2pPort basePort i ≠ localP2pPort basePort j ∧
    localRpcPort basePort i ≠ localRpcPort basePort j ∧
    localP2pPort basePort i ≠ localRpcPort basePort j := by
  simp only [localRpcPort, localP2pPort]
  omega

theorem buildPeers_rejects_empty (basePort : Nat) (rpcBasePort : Option Nat) :
    buildPeers [] basePort rpcBasePort = none := rfl

private theorem buildPeersAux_bindings_fresh
    (basePort : Nat) (rpcBasePort : Option Nat) :
    ∀ (idx : Nat) (hosts : List String) (used : List (String × Nat)) (peers : List PeerPorts),
      buildPeersAux basePort rpcBasePort idx hosts used = some peers →
      (∀ hp, hp ∈ hostPortBindings peers → hp ∉ used) ∧
      (hostPortBindings peers).Nodup := by
  intro idx hosts
  induction hosts generalizing idx with
  | nil =>
    intro used peers h
    simp [buildPeersAux] at h
    subst h
    simp [hostPortBindings]
  | cons host rest ih =>
    intro used peers h
    unfold buildPeersAux at h
    split at h
    · contradiction
    · split at h
      · contradiction
      · rename_i p2pOffset _
        split at h
        · contradiction
        · rename_i p2pPort _
          split at h
          · contradiction
          · rename_i rpcPort _
            split at h
            · contradiction
            · rename_i hP2pNotUsed
              dsimp only at h
              split at h
              · contradiction
              · rename_i hRpcNotUsed1
                split at h
                · contradiction
                · rename_i tail hTail
                  injection h with hPeers
                  subst hPeers
                  have ⟨hFreshTail, hNodupTail⟩ := ih (idx + 1) _ tail hTail
                  have hP2pNeRpc : (host, p2pPort) ≠ (host, rpcPort) := by
                    intro heq
                    apply hRpcNotUsed1
                    rw [← heq]
                    exact List.mem_cons_self ..
                  have hRpcNotUsed : (host, rpcPort) ∉ used := by
                    intro hmem
                    apply hRpcNotUsed1
                    exact List.mem_cons_of_mem _ hmem
                  constructor
                  · intro hp hmem
                    simp only [hostPortBindings, List.mem_cons] at hmem
                    rcases hmem with rfl | rfl | hmemTail
                    · exact hP2pNotUsed
                    · exact hRpcNotUsed
                    · have hNotInUsed2 := hFreshTail hp hmemTail
                      intro hInUsed
                      apply hNotInUsed2
                      exact List.mem_cons_of_mem _ (List.mem_cons_of_mem _ hInUsed)
                  · simp only [hostPortBindings, List.nodup_cons, List.mem_cons, not_or]
                    refine ⟨⟨hP2pNeRpc, ?_⟩, ?_, hNodupTail⟩
                    · intro hInTail
                      have hNotInUsed2 := hFreshTail (host, p2pPort) hInTail
                      apply hNotInUsed2
                      exact List.mem_cons_of_mem _ (List.mem_cons_self ..)
                    · intro hInTail
                      have hNotInUsed2 := hFreshTail (host, rpcPort) hInTail
                      apply hNotInUsed2
                      exact List.mem_cons_self ..

/-- Any accepted peer topology has no duplicate `(host, port)` assignment across all P2P and RPC ports. -/
theorem buildPeers_nodup_host_ports
    (hosts : List String) (basePort : Nat) (rpcBasePort : Option Nat) (peers : List PeerPorts)
    (h : buildPeers hosts basePort rpcBasePort = some peers) :
    (hostPortBindings peers).Nodup := by
  cases hosts with
  | nil => simp [buildPeers] at h
  | cons hd tl =>
    simp only [buildPeers] at h
    exact (buildPeersAux_bindings_fresh basePort rpcBasePort 0 (hd :: tl) [] peers h).2

/-- Every peer produced by `buildPeers` has a valid `u16` port (`≤ 65535`). -/
theorem buildPeersAux_ports_in_u16
    (basePort : Nat) (rpcBasePort : Option Nat) :
    ∀ (idx : Nat) (hosts : List String) (used : List (String × Nat)) (peers : List PeerPorts),
      buildPeersAux basePort rpcBasePort idx hosts used = some peers →
      ∀ p ∈ peers, p.p2pPort ≤ maxPort ∧ p.rpcPort ≤ maxPort := by
  intro idx hosts
  induction hosts generalizing idx with
  | nil =>
    intro used peers h
    simp [buildPeersAux] at h
    subst h
    intro p hp
    cases hp
  | cons host rest ih =>
    intro used peers h
    unfold buildPeersAux at h
    split at h
    · contradiction
    · split at h
      · contradiction
      · rename_i p2pOffset _
        split at h
        · contradiction
        · rename_i p2pPort hP2p
          split at h
          · contradiction
          · rename_i rpcPort hRpc
            split at h
            · contradiction
            · dsimp only at h
              split at h
              · contradiction
              · split at h
                · contradiction
                · rename_i tail hTail
                  injection h with hPeers
                  subst hPeers
                  have hP2pLe : p2pPort ≤ maxPort := by
                    simp only [checkedAddU16] at hP2p
                    split at hP2p
                    · injection hP2p with hEq; subst hEq; assumption
                    · contradiction
                  have hRpcLe : rpcPort ≤ maxPort := by
                    cases rpcBasePort with
                    | none =>
                      simp only [rpcPortFor, checkedAddU16] at hRpc
                      split at hRpc
                      · injection hRpc with hEq; subst hEq; assumption
                      · contradiction
                    | some rBase =>
                      simp only [rpcPortFor, checkedAddU16] at hRpc
                      split at hRpc
                      · injection hRpc with hEq; subst hEq; assumption
                      · contradiction
                  intro p hp
                  simp only [List.mem_cons] at hp
                  rcases hp with rfl | hmemTail
                  · exact ⟨hP2pLe, hRpcLe⟩
                  · exact ih (idx + 1) _ tail hTail p hmemTail

theorem buildPeers_ports_in_u16
    (hosts : List String) (basePort : Nat) (rpcBasePort : Option Nat) (peers : List PeerPorts)
    (h : buildPeers hosts basePort rpcBasePort = some peers) :
    ∀ p ∈ peers, p.p2pPort ≤ maxPort ∧ p.rpcPort ≤ maxPort := by
  cases hosts with
  | nil => simp [buildPeers] at h
  | cons hd tl =>
    simp only [buildPeers] at h
    exact buildPeersAux_ports_in_u16 basePort rpcBasePort 0 (hd :: tl) [] peers h

private theorem buildPeersAux_local_ports (basePort : Nat) :
    ∀ (idx : Nat) (hosts : List String) (used : List (String × Nat)) (peers : List PeerPorts),
      buildPeersAux basePort none idx hosts used = some peers →
      ∀ p ∈ peers,
        p.p2pPort = localP2pPort basePort p.nodeIndex ∧
        p.rpcPort = localRpcPort basePort p.nodeIndex := by
  intro idx hosts
  induction hosts generalizing idx with
  | nil =>
    intro used peers h
    simp [buildPeersAux] at h
    subst h
    intro p hp
    cases hp
  | cons host rest ih =>
    intro used peers h
    unfold buildPeersAux at h
    split at h
    · contradiction
    · split at h
      · contradiction
      · rename_i p2pOffset hMul
        split at h
        · contradiction
        · rename_i p2pPort hP2p
          split at h
          · contradiction
          · rename_i rpcPort hRpc
            split at h
            · contradiction
            · dsimp only at h
              split at h
              · contradiction
              · split at h
                · contradiction
                · rename_i tail hTail
                  injection h with hPeers
                  subst hPeers
                  have hMulEq : p2pOffset = 2 * idx := by
                    simp only [checkedMulTwoU16] at hMul
                    split at hMul
                    · injection hMul with heq; exact heq.symm
                    · contradiction
                  have hP2pEq : p2pPort = localP2pPort basePort idx := by
                    simp only [checkedAddU16] at hP2p
                    split at hP2p
                    · injection hP2p with heq
                      simp only [localP2pPort]
                      omega
                    · contradiction
                  have hRpcEq : rpcPort = localRpcPort basePort idx := by
                    simp only [rpcPortFor, checkedAddU16] at hRpc
                    split at hRpc
                    · injection hRpc with heq
                      simp only [localRpcPort]
                      omega
                    · contradiction
                  intro p hp
                  simp only [List.mem_cons] at hp
                  rcases hp with rfl | hmemTail
                  · exact ⟨hP2pEq, hRpcEq⟩
                  · exact ih (idx + 1) _ tail hTail p hmemTail

/-- Connects `localP2pPort` and `localRpcPort` to `buildPeers` in local mode (`rpcBasePort = none`). -/
theorem buildPeers_local_ports
    (hosts : List String) (basePort : Nat) (peers : List PeerPorts)
    (h : buildPeers hosts basePort none = some peers) :
    ∀ p ∈ peers,
      p.p2pPort = localP2pPort basePort p.nodeIndex ∧
      p.rpcPort = localRpcPort basePort p.nodeIndex := by
  cases hosts with
  | nil => simp [buildPeers] at h
  | cons hd tl =>
    simp only [buildPeers] at h
    exact buildPeersAux_local_ports basePort 0 (hd :: tl) [] peers h

end NetworkFraming
