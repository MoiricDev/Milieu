/-
  MilieuFormal.lean — Unbounded Lean 4.24.0 formal model for Milieu stream projection,
  delta retract semantics, warrant compare-and-swap, modal LIFO focus ownership, and
  incremental streaming block memoization.

  Aligned to live implementation:
    - `applyEvent` rejects `seq = 0` via `Option` (matches `projection_apply.rs`).
    - `onHello` epoch change resets `headSeq := 0, accum := ""` (matches `StreamProjection::on_hello`).
    - `popModal` refuses out-of-order pops (matches `ui_machine.js`).

  Zero external packages, zero `sorry`, zero `axiom`.
-/

set_option warningAsError true

namespace CursorReplay

structure Event where
  seq : Nat
  epoch : Nat
  delta : String
  deriving DecidableEq, Repr

structure State where
  epoch : Nat
  headSeq : Nat
  accum : String
  volatile : String
  deriving DecidableEq, Repr

def resetVolatile (newEpoch : Nat) : State :=
  { epoch := newEpoch, headSeq := 0, accum := "", volatile := "" }

def onHello (s : State) (newEpoch : Nat) : State :=
  if newEpoch ≠ s.epoch then resetVolatile newEpoch else s

def applyEvent (s : State) (e : Event) : Option State :=
  if e.seq = 0 then
    none
  else if e.epoch ≠ s.epoch then
    none
  else if e.seq ≤ s.headSeq then
    some s
  else
    some { s with
      headSeq := e.seq,
      accum := s.accum ++ e.delta,
      volatile := s.volatile ++ e.delta }

def applyAll : State → List Event → Option State
  | s, [] => some s
  | s, e :: rest =>
    match applyEvent s e with
    | none => none
    | some s' => applyAll s' rest

def filterSuffix (epoch cursor : Nat) (es : List Event) : List Event :=
  es.filter (fun e => decide (e.epoch = epoch ∧ e.seq > cursor))

theorem apply_event_rejects_zero_seq (s : State) (e : Event) (hz : e.seq = 0) :
    applyEvent s e = none := by
  simp [applyEvent, hz]

theorem apply_events_idempotent_on_duplicates (s : State) (e : Event)
    (hpos : e.seq ≠ 0) (heq : e.epoch = s.epoch) (hdup : e.seq ≤ s.headSeq) :
    applyEvent s e = some s := by
  simp [applyEvent, hpos, heq, hdup]

theorem apply_all_duplicate_list_noop (s : State) (es : List Event)
    (hall : ∀ e ∈ es, e.seq ≠ 0 ∧ e.epoch = s.epoch ∧ e.seq ≤ s.headSeq) :
    applyAll s es = some s := by
  induction es with
  | nil => rfl
  | cons e rest ih =>
    have he := hall e (by simp)
    have hstep : applyEvent s e = some s :=
      apply_events_idempotent_on_duplicates s e he.1 he.2.1 he.2.2
    simp only [applyAll, hstep]
    exact ih (fun x hx => hall x (by simp [hx]))

theorem apply_suffix_le_equiv_full (es : List Event) (s : State) (k : Nat)
    (hvalid : ∀ e ∈ es, e.seq ≠ 0 ∧ e.epoch = s.epoch)
    (hk : k ≤ s.headSeq) :
    applyAll s (filterSuffix s.epoch k es) = applyAll s es := by
  induction es generalizing s with
  | nil => rfl
  | cons e rest ih =>
    have he := hvalid e (by simp)
    have hpos : e.seq ≠ 0 := he.1
    have he_epoch : e.epoch = s.epoch := he.2
    have hrest : ∀ x ∈ rest, x.seq ≠ 0 ∧ x.epoch = s.epoch := fun x hx => hvalid x (by simp [hx])
    by_cases hgt : e.seq > k
    · have hf : filterSuffix s.epoch k (e :: rest) = e :: filterSuffix s.epoch k rest := by
        unfold filterSuffix
        exact List.filter_cons_of_pos (by simp [he_epoch, hgt])
      rw [hf]
      simp only [applyAll]
      cases hstep : applyEvent s e with
      | none =>
        simp [applyEvent, hpos, he_epoch] at hstep
        by_cases hdup : e.seq ≤ s.headSeq
        · simp [hdup] at hstep
        · simp [hdup] at hstep
      | some s' =>
        have hs'_epoch : s'.epoch = s.epoch := by
          simp [applyEvent, hpos, he_epoch] at hstep
          by_cases hdup : e.seq ≤ s.headSeq
          · simp [hdup] at hstep; subst hstep; rfl
          · simp [hdup] at hstep; subst hstep; rfl
        have hk' : k ≤ s'.headSeq := by
          simp [applyEvent, hpos, he_epoch] at hstep
          by_cases hdup : e.seq ≤ s.headSeq
          · simp [hdup] at hstep; subst hstep; exact hk
          · simp [hdup] at hstep; subst hstep; dsimp; omega
        have hrest' : ∀ x ∈ rest, x.seq ≠ 0 ∧ x.epoch = s'.epoch := by
          intro x hx; exact ⟨(hrest x hx).1, by rw [hs'_epoch]; exact (hrest x hx).2⟩
        rw [← hs'_epoch]
        exact ih s' hrest' hk'
    · have hf : filterSuffix s.epoch k (e :: rest) = filterSuffix s.epoch k rest := by
        unfold filterSuffix
        exact List.filter_cons_of_neg (by simp [he_epoch, hgt])
      have hskip : e.seq ≤ s.headSeq := by omega
      have hnoop : applyEvent s e = some s :=
        apply_events_idempotent_on_duplicates s e hpos he_epoch hskip
      rw [hf]
      simp only [applyAll, hnoop]
      exact ih s hrest hk

theorem last_event_id_suffix_replay_equiv_full_stream (s : State) (es : List Event)
    (hvalid : ∀ e ∈ es, e.seq ≠ 0 ∧ e.epoch = s.epoch) :
    applyAll s es = applyAll s (filterSuffix s.epoch s.headSeq es) :=
  (apply_suffix_le_equiv_full es s s.headSeq hvalid (Nat.le_refl _)).symm

theorem epoch_change_clears_volatile_state (s : State) (newEpoch : Nat)
    (hne : newEpoch ≠ s.epoch) :
    (onHello s newEpoch).epoch = newEpoch ∧
    (onHello s newEpoch).headSeq = 0 ∧
    (onHello s newEpoch).accum = "" ∧
    (onHello s newEpoch).volatile = "" := by
  simp [onHello, hne, resetVolatile]

end CursorReplay

namespace DeltaRetract

structure DeltaEntry where
  turnId : Nat
  seq : Nat
  len : Nat
  deriving DecidableEq, Repr

structure Parked where
  turnId : Nat
  seq : Nat
  deriving DecidableEq, Repr

structure LogState where
  entries : List DeltaEntry
  parked : Option Parked
  deriving DecidableEq, Repr

def retractEntries (turnId toSeq : Nat) (entries : List DeltaEntry) : List DeltaEntry :=
  entries.filter (fun e => decide (¬ (e.turnId = turnId ∧ e.seq > toSeq)))

def retractParked (turnId toSeq : Nat) (p : Option Parked) : Option Parked :=
  match p with
  | none => none
  | some pk => if pk.turnId = turnId ∧ pk.seq > toSeq then none else some pk

def retract (s : LogState) (turnId toSeq : Nat) : LogState :=
  { entries := retractEntries turnId toSeq s.entries,
    parked := retractParked turnId toSeq s.parked }

theorem retract_restores_exact_prefix_at_seq (turnId toSeq : Nat) (e : DeltaEntry)
    (entries : List DeltaEntry) :
    e ∈ retractEntries turnId toSeq entries ↔
      e ∈ entries ∧ ¬ (e.turnId = turnId ∧ e.seq > toSeq) := by
  simp only [retractEntries, List.mem_filter, decide_eq_true_eq]

theorem retract_clears_superseded_park_iff_after_seq (turnId toSeq : Nat) (pk : Parked) :
    retractParked turnId toSeq (some pk) = none ↔
      (pk.turnId = turnId ∧ pk.seq > toSeq) := by
  unfold retractParked
  by_cases h : pk.turnId = turnId ∧ pk.seq > toSeq
  · simp [h]
  · simp [h]

theorem retract_preserves_other_turns (turnId otherTurn toSeq : Nat)
    (entries : List DeltaEntry) (hneq : otherTurn ≠ turnId) :
    (retractEntries turnId toSeq entries).filter (fun e => decide (e.turnId = otherTurn)) =
      entries.filter (fun e => decide (e.turnId = otherTurn)) := by
  induction entries with
  | nil => rfl
  | cons e rest ih =>
    unfold retractEntries at *
    by_cases ht : e.turnId = otherTurn
    · have hkeep : ¬ (e.turnId = turnId ∧ e.seq > toSeq) := by
        intro h; exact hneq (ht.symm.trans h.1)
      have h1 : (e :: rest).filter (fun e => decide (¬ (e.turnId = turnId ∧ e.seq > toSeq))) =
          e :: rest.filter (fun e => decide (¬ (e.turnId = turnId ∧ e.seq > toSeq))) :=
        List.filter_cons_of_pos (by simp [hkeep])
      have h2 : ∀ xs : List DeltaEntry,
          (e :: xs).filter (fun e => decide (e.turnId = otherTurn)) =
            e :: xs.filter (fun e => decide (e.turnId = otherTurn)) :=
        fun xs => List.filter_cons_of_pos (by simp [ht])
      rw [h1, h2, h2, ih]
    · have h2 : ∀ xs : List DeltaEntry,
          (e :: xs).filter (fun e => decide (e.turnId = otherTurn)) =
            xs.filter (fun e => decide (e.turnId = otherTurn)) :=
        fun xs => List.filter_cons_of_neg (by simp [ht])
      by_cases hr : e.turnId = turnId ∧ e.seq > toSeq
      · have h1 : (e :: rest).filter (fun e => decide (¬ (e.turnId = turnId ∧ e.seq > toSeq))) =
            rest.filter (fun e => decide (¬ (e.turnId = turnId ∧ e.seq > toSeq))) :=
          List.filter_cons_of_neg (by simp [hr])
        rw [h1, h2, ih]
      · have h1 : (e :: rest).filter (fun e => decide (¬ (e.turnId = turnId ∧ e.seq > toSeq))) =
            e :: rest.filter (fun e => decide (¬ (e.turnId = turnId ∧ e.seq > toSeq))) :=
          List.filter_cons_of_pos (by simp [hr])
        rw [h1, h2, h2, ih]

end DeltaRetract

namespace WarrantCas

inductive TurnStatus where
  | idle
  | active (turnId : Nat)
  | parked (turnId seq digest : Nat)
  deriving DecidableEq, Repr

inductive ResolveError where
  | notParked
  | stalePark
  | digestMismatch
  deriving DecidableEq, Repr

def resolvePark (s : TurnStatus) (expectedSeq providedDigest : Nat) :
    Except ResolveError TurnStatus :=
  match s with
  | TurnStatus.parked tid seq digest =>
    if expectedSeq ≠ seq then
      Except.error ResolveError.stalePark
    else if providedDigest ≠ digest then
      Except.error ResolveError.digestMismatch
    else
      Except.ok (TurnStatus.active tid)
  | _ => Except.error ResolveError.notParked

def detachClient (s : TurnStatus) : TurnStatus := s

theorem resolve_park_at_most_one_winner (s : TurnStatus)
    (seq1 dig1 seq2 dig2 : Nat) (s1 : TurnStatus)
    (hw1 : resolvePark s seq1 dig1 = Except.ok s1) :
    ∀ err_or_next,
      resolvePark s1 seq2 dig2 = err_or_next →
      err_or_next = Except.error ResolveError.notParked := by
  intro err_or_next h2
  cases s with
  | idle => simp [resolvePark] at hw1
  | active tid => simp [resolvePark] at hw1
  | parked tid seq digest =>
    unfold resolvePark at hw1
    by_cases hseq : seq1 ≠ seq
    · simp [hseq] at hw1
    · by_cases hdig : dig1 ≠ digest
      · simp [hseq, hdig] at hw1
      · simp [hseq, hdig] at hw1
        subst hw1
        rw [← h2]
        rfl

theorem stale_seq_or_bad_digest_rejected_unchanged (tid seq digest expectedSeq providedDigest : Nat)
    (hbad : expectedSeq ≠ seq ∨ providedDigest ≠ digest) :
    ∃ err, resolvePark (TurnStatus.parked tid seq digest) expectedSeq providedDigest =
      Except.error err := by
  unfold resolvePark
  cases hbad with
  | inl hseq =>
    refine ⟨ResolveError.stalePark, ?_⟩
    simp [hseq]
  | inr hdig =>
    by_cases hseq : expectedSeq = seq
    · refine ⟨ResolveError.digestMismatch, ?_⟩
      simp [hseq, hdig]
    · refine ⟨ResolveError.stalePark, ?_⟩
      simp [hseq]

theorem client_detach_preserves_active_turn (tid : Nat) :
    detachClient (TurnStatus.active tid) = TurnStatus.active tid := rfl

end WarrantCas

namespace UiInvariants

def pushModal (stack : List Nat) (id : Nat) : List Nat :=
  id :: stack.filter (fun x => decide (x ≠ id))

def popModal (stack : List Nat) (id : Nat) : List Nat :=
  match stack with
  | top :: rest => if top = id then rest else stack
  | [] => []

def topOwner (stack : List Nat) : Option Nat :=
  stack.head?

theorem lifo_modal_focus_top_owner_and_escape_restore (stack : List Nat) (id : Nat)
    (hfresh : id ∉ stack) :
    topOwner (pushModal stack id) = some id ∧
    popModal (pushModal stack id) id = stack := by
  have hfilt : stack.filter (fun x => decide (x ≠ id)) = stack := by
    induction stack with
    | nil => rfl
    | cons x xs ih =>
      have hx : x ≠ id := fun heq => hfresh (by simp [heq])
      have hxs : id ∉ xs := fun hin => hfresh (by simp [hin])
      have hstep : (x :: xs).filter (fun y => decide (y ≠ id)) =
          x :: xs.filter (fun y => decide (y ≠ id)) :=
        List.filter_cons_of_pos (by simp [hx])
      rw [hstep, ih hxs]
  constructor
  · simp [pushModal, topOwner]
  · unfold pushModal popModal
    simp only [ite_true]
    exact hfilt

theorem pop_modal_refuses_out_of_order (top id : Nat) (rest : List Nat) (hne : top ≠ id) :
    popModal (top :: rest) id = top :: rest := by
  simp [popModal, hne]

def fullSplit (sealed tail : List Nat) : List Nat :=
  sealed ++ tail

def memoAppend (sealed : List Nat) (tail : List Nat) (chunk : List Nat) : List Nat :=
  sealed ++ (tail ++ chunk)

theorem incremental_block_memo_equiv_full_split (sealed tail chunk : List Nat) :
    memoAppend sealed tail chunk = fullSplit sealed (tail ++ chunk) := rfl

end UiInvariants
