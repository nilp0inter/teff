/-! Compact explicit-recovery model for quarantined discussions.

Ordinary edits never touch corrupt records. Recovery is a separate, explicit
operation requiring a target, one of `restore`/`remove`/`accept`, a non-empty
actor, and a non-empty reason. Ambiguous documents are unrecoverable.
-/

namespace TeffRecovery

abbrev Id := Nat

inductive Mode
  | restore
  | remove
  | accept

structure Request where
  target : Id
  mode : Option Mode
  actor : String
  reason : String

def Request.valid (req : Request) : Bool :=
  match req.mode with
  | none => false
  | some _ => decide (req.actor ≠ "") && decide (req.reason ≠ "")

structure Model (Bytes Digest : Type) where
  rootOf : Bytes → Digest → Digest

structure Record (Bytes Digest : Type) where
  id : Id
  payload : Bytes
  expected : Digest
  root : Digest
  accepted : Bool

variable {Bytes Digest : Type} [DecidableEq Digest]

def Record.intact (m : Model Bytes Digest) (r : Record Bytes Digest) : Bool :=
  decide (r.root = m.rootOf r.payload r.expected)

def Record.valid (m : Model Bytes Digest) (r : Record Bytes Digest) : Bool :=
  r.intact m || r.accepted

inductive Doc (Bytes Digest : Type)
  | ambiguous (raw : Bytes)
  | parsed (records : List (Record Bytes Digest)) (structureOK : Bool)

def Doc.valid (m : Model Bytes Digest) : Doc Bytes Digest → Bool
  | .ambiguous _ => false
  | .parsed rs ok => ok && rs.all (Record.valid m)

structure State (Bytes Digest : Type) where
  revision : Nat
  doc : Doc Bytes Digest

def commit (m : Model Bytes Digest) (rev : Nat)
    (s : State Bytes Digest) : Option (State Bytes Digest) :=
  if rev = s.revision then
    if s.doc.valid m then
      some { s with revision := s.revision + 1 }
    else
      none
  else
    none

-- Ordinary edits replace only an intact existing record.
def replaceRecord (target : Id) (replacement : Record Bytes Digest)
    (rs : List (Record Bytes Digest)) : List (Record Bytes Digest) :=
  rs.map fun r => if r.id = target then replacement else r

def targetGate (m : Model Bytes Digest)
    (rs : List (Record Bytes Digest)) (next : Record Bytes Digest) : Bool :=
  rs.any (fun r => decide (r.id = next.id)) &&
    rs.all (fun r => if r.id = next.id then r.intact m else true)

def edit (m : Model Bytes Digest) (rev : Nat) (s : State Bytes Digest)
    (next : Record Bytes Digest) : State Bytes Digest :=
  match s.doc with
  | .ambiguous _ => s
  | .parsed rs ok =>
      if rev = s.revision then
        if ok then
          if next.intact m then
            if targetGate m rs next then
              { s with
                  revision := s.revision + 1
                  doc := Doc.parsed (replaceRecord next.id next rs) ok }
            else
              s
          else
            s
        else
          s
      else
        s

omit [DecidableEq Digest] in
theorem mem_replaceRecord_of_ne (target : Id)
    (replacement r : Record Bytes Digest)
    (rs : List (Record Bytes Digest))
    (hmem : r ∈ rs) (hne : r.id ≠ target) :
    r ∈ replaceRecord target replacement rs := by
  unfold replaceRecord
  exact List.mem_map.mpr ⟨r, hmem, by simp [hne]⟩

theorem all_false_of_mem {α : Type} (p : α → Bool) {a : α} {l : List α}
    (hmem : a ∈ l) (hfa : p a = false) :
    l.all p = false := by
  induction l with
  | nil => cases hmem
  | cons x xs ih =>
      cases hmem with
      | head => simp [List.all, hfa]
      | tail _ ht =>
          have ihx := ih ht
          simp [List.all, ihx]

theorem targetGate_false_of_corrupt
    (m : Model Bytes Digest) (rs : List (Record Bytes Digest))
    (next bad : Record Bytes Digest)
    (hmem : bad ∈ rs) (hid : bad.id = next.id)
    (hbad : bad.intact m = false) :
    targetGate m rs next = false := by
  have hall := all_false_of_mem
    (fun r : Record Bytes Digest =>
      if r.id = next.id then r.intact m else true)
    hmem (by simp [hid, hbad])
  unfold targetGate
  rw [hall]
  simp

theorem ordinary_edit_never_repairs_corrupt
    (m : Model Bytes Digest) (rev : Nat) (s : State Bytes Digest)
    (next bad : Record Bytes Digest)
    (rs : List (Record Bytes Digest)) (ok : Bool)
    (hs : s.doc = Doc.parsed rs ok)
    (hmem : bad ∈ rs) (hbad : bad.intact m = false) :
    ∃ rs', (edit m rev s next).doc = Doc.parsed rs' ok ∧
      bad ∈ rs' ∧ bad.intact m = false := by
  unfold edit
  rw [hs]
  by_cases hrev : rev = s.revision
  · simp only [hrev, ↓reduceIte]
    cases ok with
    | false => exact ⟨rs, by simp [hs], hmem, hbad⟩
    | true =>
        cases hnext : next.intact m with
        | false => exact ⟨rs, by simp [hs], hmem, hbad⟩
        | true =>
            cases hgate : targetGate m rs next with
            | false => exact ⟨rs, by simp [hs], hmem, hbad⟩
            | true =>
                have hne : bad.id ≠ next.id := by
                  intro hid
                  have hfalse :=
                    targetGate_false_of_corrupt m rs next bad hmem hid hbad
                  rw [hgate] at hfalse
                  cases hfalse
                exact ⟨replaceRecord next.id next rs, by simp,
                  mem_replaceRecord_of_ne next.id next bad rs hmem hne, hbad⟩
  · simp only [hrev, ↓reduceIte]
    exact ⟨rs, by simp [hs], hmem, hbad⟩

-- Explicit recovery.
def hasCorrupt (m : Model Bytes Digest) (target : Id) :
    List (Record Bytes Digest) → Bool
  | [] => false
  | r :: rs =>
      (decide (r.id = target) && !r.intact m) ||
        hasCorrupt m target rs

theorem hasCorrupt_true_of_mem
    (m : Model Bytes Digest) (target : Id)
    (rs : List (Record Bytes Digest)) (bad : Record Bytes Digest)
    (hmem : bad ∈ rs) (hid : bad.id = target)
    (hbad : bad.intact m = false) :
    hasCorrupt m target rs = true := by
  induction rs with
  | nil => cases hmem
  | cons y ys ih =>
      cases hmem with
      | head => simp [hasCorrupt, hid, hbad]
      | tail _ ht => simp [hasCorrupt, ih ht]

def restoreRecords (m : Model Bytes Digest) (target : Id)
    (rs : List (Record Bytes Digest)) : List (Record Bytes Digest) :=
  rs.map fun r =>
    if r.id = target then
      { r with root := m.rootOf r.payload r.expected, accepted := false }
    else
      r

def acceptRecords (target : Id) (rs : List (Record Bytes Digest)) :
    List (Record Bytes Digest) :=
  rs.map fun r => if r.id = target then { r with accepted := true } else r

def removeTarget (target : Id) :
    List (Record Bytes Digest) → List (Record Bytes Digest)
  | [] => []
  | r :: rs =>
      if r.id = target then removeTarget target rs
      else r :: removeTarget target rs

def recoverRecords (m : Model Bytes Digest) (target : Id) (mode : Mode)
    (rs : List (Record Bytes Digest)) : List (Record Bytes Digest) :=
  match mode with
  | .restore => restoreRecords m target rs
  | .remove => removeTarget target rs
  | .accept => acceptRecords target rs

def recover (m : Model Bytes Digest) (rev : Nat) (s : State Bytes Digest)
    (req : Request) : Option (State Bytes Digest) :=
  match s.doc with
  | .ambiguous _ => none
  | .parsed rs ok =>
      if rev = s.revision then
        if ok then
          if req.valid then
            match req.mode with
            | none => none
            | some mode =>
                if hasCorrupt m req.target rs then
                  some { s with
                    revision := s.revision + 1
                    doc := Doc.parsed (recoverRecords m req.target mode rs) ok }
                else
                  none
          else
            none
        else
          none
      else
        none

theorem ambiguous_cannot_be_recovered
    (m : Model Bytes Digest) (rev : Nat) (s : State Bytes Digest)
    (raw : Bytes) (req : Request)
    (hs : s.doc = Doc.ambiguous raw) :
    recover m rev s req = none := by
  simp [recover, hs]

theorem missing_actor_refuses
    (m : Model Bytes Digest) (rev : Nat) (s : State Bytes Digest)
    (target : Id) (mode : Mode) (reason : String) :
    recover m rev s
      { target := target, mode := some mode, actor := "", reason := reason } =
      none := by
  cases hdoc : s.doc with
  | ambiguous raw => simp [recover, hdoc]
  | parsed rs ok => simp [recover, hdoc, Request.valid]

theorem missing_reason_refuses
    (m : Model Bytes Digest) (rev : Nat) (s : State Bytes Digest)
    (target : Id) (mode : Mode) (actor : String) :
    recover m rev s
      { target := target, mode := some mode, actor := actor, reason := "" } =
      none := by
  cases hdoc : s.doc with
  | ambiguous raw => simp [recover, hdoc]
  | parsed rs ok => simp [recover, hdoc, Request.valid]

theorem no_default_mode
    (m : Model Bytes Digest) (rev : Nat) (s : State Bytes Digest)
    (target : Id) (actor reason : String) :
    recover m rev s
      { target := target, mode := none, actor := actor, reason := reason } =
      none := by
  cases hdoc : s.doc with
  | ambiguous raw => simp [recover, hdoc]
  | parsed rs ok => simp [recover, hdoc, Request.valid]

theorem valid_request_requires_mode (req : Request)
    (hvalid : req.valid = true) :
    ∃ mode : Mode, req.mode = some mode := by
  cases hmode : req.mode with
  | none => simp [Request.valid, hmode] at hvalid
  | some mode => exact ⟨mode, rfl⟩

theorem mode_exhaustion (mode : Mode) :
    mode = .restore ∨ mode = .remove ∨ mode = .accept := by
  cases mode <;> simp

omit [DecidableEq Digest] in
theorem mem_restoreRecords_of_ne
    (m : Model Bytes Digest) (target : Id)
    (rs : List (Record Bytes Digest)) (r : Record Bytes Digest)
    (hmem : r ∈ rs) (hne : r.id ≠ target) :
    r ∈ restoreRecords m target rs := by
  unfold restoreRecords
  exact List.mem_map.mpr ⟨r, hmem, by simp [hne]⟩

omit [DecidableEq Digest] in
theorem mem_acceptRecords_of_ne
    (target : Id) (rs : List (Record Bytes Digest)) (r : Record Bytes Digest)
    (hmem : r ∈ rs) (hne : r.id ≠ target) :
    r ∈ acceptRecords target rs := by
  unfold acceptRecords
  exact List.mem_map.mpr ⟨r, hmem, by simp [hne]⟩

omit [DecidableEq Digest] in
theorem mem_removeTarget_of_ne
    (target : Id) (rs : List (Record Bytes Digest)) (r : Record Bytes Digest)
    (hmem : r ∈ rs) (hne : r.id ≠ target) :
    r ∈ removeTarget target rs := by
  induction rs with
  | nil => cases hmem
  | cons y ys ih =>
      cases hmem with
      | head => simp [removeTarget, hne]
      | tail _ ht =>
          simp only [removeTarget]
          by_cases hy : y.id = target
          · simp only [hy, ↓reduceIte]
            exact ih ht
          · simp only [hy, ↓reduceIte]
            simp [ih ht]

omit [DecidableEq Digest] in
theorem removeTarget_spec
    (target : Id) (rs : List (Record Bytes Digest)) (r : Record Bytes Digest)
    (hmem : r ∈ removeTarget target rs) :
    r ∈ rs ∧ r.id ≠ target := by
  induction rs with
  | nil => cases hmem
  | cons y ys ih =>
      simp only [removeTarget] at hmem
      by_cases hy : y.id = target
      · simp only [hy, ↓reduceIte] at hmem
        obtain ⟨hmem', hne⟩ := ih hmem
        exact ⟨by simp [hmem'], hne⟩
      · simp only [hy, ↓reduceIte] at hmem
        cases hmem with
        | head => exact ⟨by simp, hy⟩
        | tail _ ht =>
            obtain ⟨hmem', hne⟩ := ih ht
            exact ⟨by simp [hmem'], hne⟩

theorem restoreRecords_all_valid
    (m : Model Bytes Digest) (target : Id)
    (rs : List (Record Bytes Digest))
    (hother : ∀ r ∈ rs, r.id ≠ target → Record.valid m r = true) :
    (restoreRecords m target rs).all (Record.valid m) = true := by
  rw [List.all_eq_true]
  intro x hx
  unfold restoreRecords at hx
  obtain ⟨r, hmem, hrx⟩ := List.mem_map.mp hx
  rw [← hrx]
  by_cases ht : r.id = target
  · simp [Record.valid, Record.intact, ht]
  · simpa [ht] using hother r hmem ht

theorem acceptRecords_all_valid
    (m : Model Bytes Digest) (target : Id)
    (rs : List (Record Bytes Digest))
    (hother : ∀ r ∈ rs, r.id ≠ target → Record.valid m r = true) :
    (acceptRecords target rs).all (Record.valid m) = true := by
  rw [List.all_eq_true]
  intro x hx
  unfold acceptRecords at hx
  obtain ⟨r, hmem, hrx⟩ := List.mem_map.mp hx
  rw [← hrx]
  by_cases ht : r.id = target
  · simp [Record.valid, ht]
  · simpa [ht] using hother r hmem ht

theorem removeTarget_all_valid
    (m : Model Bytes Digest) (target : Id)
    (rs : List (Record Bytes Digest))
    (hother : ∀ r ∈ rs, r.id ≠ target → Record.valid m r = true) :
    (removeTarget target rs).all (Record.valid m) = true := by
  rw [List.all_eq_true]
  intro x hx
  obtain ⟨hmem, hne⟩ := removeTarget_spec target rs x hx
  exact hother x hmem hne

theorem recoverRecords_all_valid
    (m : Model Bytes Digest) (target : Id) (mode : Mode)
    (rs : List (Record Bytes Digest))
    (hother : ∀ r ∈ rs, r.id ≠ target → Record.valid m r = true) :
    (recoverRecords m target mode rs).all (Record.valid m) = true := by
  cases mode with
  | restore => exact restoreRecords_all_valid m target rs hother
  | remove => exact removeTarget_all_valid m target rs hother
  | accept => exact acceptRecords_all_valid m target rs hother

theorem recover_some_shape
    (m : Model Bytes Digest) (rev : Nat) (s : State Bytes Digest)
    (req : Request) (rs : List (Record Bytes Digest)) (ok : Bool)
    (next : State Bytes Digest)
    (hs : s.doc = Doc.parsed rs ok)
    (hrec : recover m rev s req = some next) :
    ∃ mode : Mode,
      rev = s.revision ∧ ok = true ∧ req.valid = true ∧
      req.mode = some mode ∧ hasCorrupt m req.target rs = true ∧
      next.revision = s.revision + 1 ∧
      next.doc = Doc.parsed (recoverRecords m req.target mode rs) ok := by
  unfold recover at hrec
  rw [hs] at hrec
  by_cases hrev : rev = s.revision
  · simp only [hrev, ↓reduceIte] at hrec
    by_cases hok : ok = true
    · simp only [hok, ↓reduceIte] at hrec
      by_cases hvalid : req.valid = true
      · simp only [hvalid, ↓reduceIte] at hrec
        cases hmode : req.mode with
        | none => simp [hmode] at hrec
        | some mode =>
            simp only [hmode] at hrec
            cases hcorrupt : hasCorrupt m req.target rs with
            | false => simp [hcorrupt] at hrec
            | true =>
                simp only [hcorrupt, ↓reduceIte] at hrec
                cases hrec
                exact ⟨mode, hrev, hok, hvalid, rfl, rfl, rfl, by simp [hok]⟩
      · simp [hvalid] at hrec
    · simp [hok] at hrec
  · simp [hrev] at hrec

theorem isolated_recovery_preserves_unrelated
    (m : Model Bytes Digest) (rev : Nat) (s : State Bytes Digest)
    (req : Request) (rs : List (Record Bytes Digest)) (ok : Bool)
    (next : State Bytes Digest) (r : Record Bytes Digest)
    (hs : s.doc = Doc.parsed rs ok)
    (hrec : recover m rev s req = some next)
    (hmem : r ∈ rs) (hne : r.id ≠ req.target) :
    ∃ rs', next.doc = Doc.parsed rs' ok ∧
      next.revision = s.revision + 1 ∧ r ∈ rs' := by
  obtain ⟨mode, _, _, _, _, _, hrev, hdoc⟩ :=
    recover_some_shape m rev s req rs ok next hs hrec
  refine ⟨recoverRecords m req.target mode rs, hdoc, hrev, ?_⟩
  cases mode with
  | restore => exact mem_restoreRecords_of_ne m req.target rs r hmem hne
  | remove => exact mem_removeTarget_of_ne req.target rs r hmem hne
  | accept => exact mem_acceptRecords_of_ne req.target rs r hmem hne

theorem successful_recovery_of_only_corrupt_valid_commits
    (m : Model Bytes Digest) (rev : Nat) (s : State Bytes Digest)
    (req : Request) (rs : List (Record Bytes Digest)) (ok : Bool)
    (next : State Bytes Digest)
    (hs : s.doc = Doc.parsed rs ok)
    (hrec : recover m rev s req = some next)
    (hother : ∀ r ∈ rs, r.id ≠ req.target → Record.valid m r = true) :
    next.doc.valid m = true ∧ commit m next.revision next ≠ none := by
  obtain ⟨mode, _, hok, _, _, _, hrev, hdoc⟩ :=
    recover_some_shape m rev s req rs ok next hs hrec
  have hdocValid : next.doc.valid m = true := by
    rw [hdoc]
    simp [Doc.valid, hok, recoverRecords_all_valid m req.target mode rs hother]
  constructor
  · exact hdocValid
  · rw [commit]
    simp [hdocValid]

theorem recovery_of_only_corrupt_yields_valid_and_commits
    (m : Model Bytes Digest) (rev : Nat) (s : State Bytes Digest)
    (req : Request) (rs : List (Record Bytes Digest)) (ok : Bool)
    (bad : Record Bytes Digest)
    (hs : s.doc = Doc.parsed rs ok)
    (hrev : rev = s.revision) (hok : ok = true)
    (hvalid : req.valid = true)
    (hbadmem : bad ∈ rs) (hbadid : bad.id = req.target)
    (hbad : bad.intact m = false)
    (hother : ∀ r ∈ rs, r.id ≠ req.target → Record.valid m r = true) :
    ∃ next : State Bytes Digest,
      recover m rev s req = some next ∧
      next.doc.valid m = true ∧
      commit m next.revision next ≠ none := by
  have hcorrupt : hasCorrupt m req.target rs = true :=
    hasCorrupt_true_of_mem m req.target rs bad hbadmem hbadid hbad
  cases hmode : req.mode with
  | none => simp [Request.valid, hmode] at hvalid
  | some mode =>
      let next : State Bytes Digest :=
        { s with
            revision := s.revision + 1
            doc := Doc.parsed (recoverRecords m req.target mode rs) ok }
      have hrec : recover m rev s req = some next := by
        unfold recover
        rw [hs]
        simp [hrev, hok, hvalid, hmode, hcorrupt, next]
      refine ⟨next, hrec, ?_, ?_⟩
      · have hdoc := successful_recovery_of_only_corrupt_valid_commits
          m rev s req rs ok next hs hrec hother
        exact hdoc.1
      · have hdoc := successful_recovery_of_only_corrupt_valid_commits
          m rev s req rs ok next hs hrec hother
        exact hdoc.2

end TeffRecovery
