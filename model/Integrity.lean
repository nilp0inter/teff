/-! Compact offline-review integrity model (D6–D10).

`Bytes` and `Digest` are opaque. `Model.rootOf` recomputes a root from the
protected payload and the expected fragment digest; the current target
fragment is checked separately.
-/
namespace TeffModel

abbrev Id := Nat

structure Record (Bytes Digest : Type) where
  id : Id
  payload : Bytes
  root : Digest
  wellFormed : Bool
  markerOK : Bool
  expected : Digest
  actual : Option Digest
  unresolved : Bool

structure Model (Bytes Digest : Type) where
  rootOf : Bytes → Digest → Digest

variable {Bytes Digest : Type} [DecidableEq Digest]

def Record.intact (r : Record Bytes Digest) (m : Model Bytes Digest) : Bool :=
  r.wellFormed && r.markerOK &&
    (if r.root = m.rootOf r.payload r.expected then true else false)

def Record.synced (r : Record Bytes Digest) : Bool :=
  if r.actual = some r.expected then true else false

inductive Health
  | bad
  | clean
  | desync

def Record.health (r : Record Bytes Digest) (m : Model Bytes Digest) : Health :=
  if r.intact m then
    if r.synced then .clean else .desync
  else
    .bad

theorem intact_ignores_actual
    (m : Model Bytes Digest) (r : Record Bytes Digest) (a : Option Digest) :
    { r with actual := a }.intact m = r.intact m := by
  simp [Record.intact]

theorem health_bad_iff
    (m : Model Bytes Digest) (r : Record Bytes Digest) :
    r.health m = .bad ↔ r.intact m = false := by
  unfold Record.health
  cases h : r.intact m <;> cases s : r.synced <;> simp

-- `structureOK` abstracts structural validation of names/marker associations.
inductive Doc (Bytes Digest : Type) where
  | ambiguous (raw : Bytes)
  | parsed (records : List (Record Bytes Digest)) (structureOK : Bool)

def Doc.valid (m : Model Bytes Digest) : Doc Bytes Digest → Bool
  | .ambiguous _ => false
  | .parsed rs ok => ok && rs.all (fun r => r.intact m)

def Doc.hasStale (m : Model Bytes Digest) : Doc Bytes Digest → Bool
  | .ambiguous _ => false
  | .parsed rs _ => rs.any (fun r => r.intact m && !r.synced)

def Doc.holds (r : Record Bytes Digest) : Doc Bytes Digest → Prop
  | .ambiguous _ => False
  | .parsed rs _ => r ∈ rs

structure State (Bytes Digest : Type) where
  revision : Nat
  doc : Doc Bytes Digest

-- Replacing by `next.id` removes the possibility of a target/id mismatch.
def replace (next : Record Bytes Digest) (rs : List (Record Bytes Digest)) :=
  rs.map fun r => if r.id = next.id then next else r

-- Both the resulting record and (for apply) its synchronized fragment are
-- checked at the operation boundary.
def nextOK (m : Model Bytes Digest) (next : Record Bytes Digest)
    (syncOnly : Bool) : Bool :=
  next.intact m && (!syncOnly || next.synced)

def targetGate (m : Model Bytes Digest) (rs : List (Record Bytes Digest))
    (next : Record Bytes Digest) (syncOnly : Bool) : Bool :=
  let ok := fun r : Record Bytes Digest => r.intact m && (!syncOnly || r.synced)
  rs.any (fun r => decide (r.id = next.id) && ok r) &&
    rs.all (fun r => if r.id = next.id then ok r else true)

-- Mutations have no actor/channel-specific gate. Stale revisions are refused
-- unchanged, as are invalid next records and failed target gates.
def mutate (m : Model Bytes Digest) (rev : Nat) (s : State Bytes Digest)
    (next : Record Bytes Digest) (syncOnly : Bool) : State Bytes Digest :=
  match s.doc with
  | .ambiguous _ => s
  | .parsed rs ok =>
      if rev = s.revision then
        if ok && nextOK m next syncOnly then
          if targetGate m rs next syncOnly then
            { s with
                revision := s.revision + 1
                doc := Doc.parsed (replace next rs) ok }
          else
            s
        else
          s
      else
        s

def edit (m : Model Bytes Digest) (rev : Nat) (s : State Bytes Digest)
    (next : Record Bytes Digest) : State Bytes Digest :=
  mutate m rev s next false

def apply (m : Model Bytes Digest) (rev : Nat) (s : State Bytes Digest)
    (next : Record Bytes Digest) : State Bytes Digest :=
  mutate m rev s next true

def commit (m : Model Bytes Digest) (rev : Nat) (s : State Bytes Digest) :
    Option (State Bytes Digest) :=
  if rev = s.revision then
    if s.doc.valid m then
      some { s with revision := s.revision + 1 }
    else
      none
  else
    none

inductive Status
  | ok
  | invalid
  | unreadable

def Status.ofRank : Nat → Status
  | 0 => .ok
  | 1 => .invalid
  | _ => .unreadable

def Status.rank : Status → Nat
  | .ok => 0
  | .invalid => 1
  | .unreadable => 2

def Status.max (a b : Status) : Status :=
  Status.ofRank (Nat.max a.rank b.rank)

def aggregate (cs : List Status) : Status :=
  List.foldr Status.max .ok cs

theorem aggregate_cons (a : Status) (xs : List Status) :
    aggregate (a :: xs) = Status.max a (aggregate xs) :=
  rfl

def fileStatus (m : Model Bytes Digest) (strict : Bool)
    (doc : Doc Bytes Digest) : Status :=
  if doc.valid m then
    if strict && doc.hasStale m then .invalid else .ok
  else
    .invalid

inductive Input (Bytes Digest : Type)
  | unreadable
  | readable (doc : Doc Bytes Digest)

def itemStatus (m : Model Bytes Digest) (strict : Bool) :
    Input Bytes Digest → Status
  | .unreadable => .unreadable
  | .readable doc => fileStatus m strict doc

def ci (m : Model Bytes Digest) (strict : Bool)
    (items : List (Input Bytes Digest)) : Status :=
  if items.isEmpty then
    .unreadable
  else
    aggregate (items.map (itemStatus m strict))

def cleanRecord (m : Model Bytes Digest) (id : Id) (payload : Bytes)
    (expected : Digest) (unresolved : Bool) : Record Bytes Digest :=
  { id := id
    payload := payload
    root := m.rootOf payload expected
    wellFormed := true
    markerOK := true
    expected := expected
    actual := some expected
    unresolved := unresolved }

def badRootRecord (m : Model Bytes Digest) (id : Id) (payload : Bytes)
    (expected badRoot : Digest) : Record Bytes Digest :=
  { cleanRecord m id payload expected true with root := badRoot }

theorem cleanRecord_intact
    (m : Model Bytes Digest) (id : Id) (payload : Bytes) (expected : Digest)
    (u : Bool) :
    (cleanRecord m id payload expected u).intact m = true := by
  simp [Record.intact, cleanRecord]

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

theorem gate_false_of_failing_member
    (m : Model Bytes Digest) (rs : List (Record Bytes Digest))
    (next : Record Bytes Digest) (bad : Record Bytes Digest)
    (syncOnly : Bool) (hmem : bad ∈ rs)
    (hf : (if bad.id = next.id then
             bad.intact m && (!syncOnly || bad.synced)
           else
             true) = false) :
    targetGate m rs next syncOnly = false := by
  have h := all_false_of_mem
    (fun r : Record Bytes Digest =>
      if r.id = next.id then
        r.intact m && (!syncOnly || r.synced)
      else
        true)
    hmem hf
  unfold targetGate
  dsimp only
  rw [h]
  cases rs.any (fun r =>
    decide (r.id = next.id) && (r.intact m && (!syncOnly || r.synced))) <;> rfl

theorem Status.rank_max (a b : Status) :
    (Status.max a b).rank = Nat.max a.rank b.rank := by
  cases a <;> cases b <;> decide

theorem max_swap (a b c : Status) :
    Status.max a (Status.max b c) = Status.max b (Status.max a c) := by
  cases a <;> cases b <;> cases c <;> rfl

theorem max_mono {a a' b b' : Status}
    (ha : a.rank ≤ a'.rank) (hb : b.rank ≤ b'.rank) :
    (Status.max a b).rank ≤ (Status.max a' b').rank := by
  cases a <;> cases a' <;> cases b <;> cases b' <;>
    simp_all [Status.rank, Status.max, Status.ofRank]

theorem rank_le_max (a b : Status) :
    a.rank ≤ (Status.max a b).rank ∧ b.rank ≤ (Status.max a b).rank := by
  cases a <;> cases b <;> decide

theorem max_unreadable_left (b : Status) :
    Status.max .unreadable b = .unreadable := by
  cases b <;> rfl

theorem max_unreadable_right (a : Status) :
    Status.max a .unreadable = .unreadable := by
  cases a <;> rfl

theorem aggregate_top (cs : List Status)
    (h : Status.unreadable ∈ cs) :
    aggregate cs = .unreadable := by
  induction cs with
  | nil => cases h
  | cons x xs ih =>
      cases h with
      | head =>
          rw [aggregate_cons, max_unreadable_left]
      | tail _ ht =>
          rw [aggregate_cons, ih ht, max_unreadable_right]

theorem aggregate_perm {xs ys : List Status} (hp : xs.Perm ys) :
    aggregate xs = aggregate ys := by
  induction hp with
  | nil => rfl
  | cons a _ ih =>
      rw [aggregate_cons, aggregate_cons, ih]
  | swap a b =>
      simp only [aggregate_cons]
      rw [max_swap]
  | trans _ _ ih1 ih2 => exact ih1.trans ih2

theorem perm_isEmpty {α : Type} {xs ys : List α} (h : xs.Perm ys) :
    xs.isEmpty = ys.isEmpty := by
  induction h <;> simp_all

theorem aggregate_map_mono {α : Type} (f g : α → Status) (xs : List α)
    (h : ∀ x ∈ xs, (f x).rank ≤ (g x).rank) :
    (aggregate (xs.map f)).rank ≤ (aggregate (xs.map g)).rank := by
  induction xs with
  | nil => simp [aggregate, Status.rank]
  | cons x xs ih =>
      simp only [List.map, aggregate_cons]
      have hx := h x (by simp)
      have ht := ih (fun y hy => h y (by simp [hy]))
      exact max_mono hx ht

-- `List.all_eq_true` and `List.mem_map` prove validity of the updated records.
-- The replacement keeps the id of every list position:
-- either the old record (id unchanged) or `next` (whose id is the matched id).
theorem replace_all_intact
    (m : Model Bytes Digest) (next : Record Bytes Digest)
    (rs : List (Record Bytes Digest))
    (hnext : next.intact m = true)
    (hvalid : rs.all (fun r => r.intact m) = true) :
    (replace next rs).all (fun r => r.intact m) = true := by
  rw [List.all_eq_true]
  intro x hx
  unfold replace at hx
  obtain ⟨r, hmem, hrx⟩ := List.mem_map.mp hx
  rw [← hrx]
  by_cases hid : r.id = next.id
  · simp only [hid, ↓reduceIte]
    exact hnext
  · simp only [hid, ↓reduceIte]
    exact (List.all_eq_true.mp hvalid) r hmem

-- Stale revisions are refused unchanged.
theorem mutate_stale_unchanged
    (m : Model Bytes Digest) (rev : Nat) (s : State Bytes Digest)
    (next : Record Bytes Digest) (syncOnly : Bool)
    (hstale : rev ≠ s.revision) :
    mutate m rev s next syncOnly = s := by
  unfold mutate
  split
  · rfl
  · simp only [hstale, ↓reduceIte]

-- Refusal/copy behavior: unrelated records (bytes and roots) are preserved.
theorem mutate_preserves_unrelated
    (m : Model Bytes Digest) (rev rev0 : Nat)
    (next : Record Bytes Digest) (syncOnly : Bool)
    (rs : List (Record Bytes Digest)) (ok : Bool)
    (r : Record Bytes Digest) (hmem : r ∈ rs) (hne : r.id ≠ next.id) :
    (mutate m rev { revision := rev0, doc := Doc.parsed rs ok } next syncOnly).doc.holds r := by
  dsimp [mutate, Doc.holds]
  by_cases hrev : rev = rev0
  · simp only [hrev, ↓reduceIte]
    by_cases hnext : (ok && nextOK m next syncOnly) = true
    · simp only [hnext, ↓reduceIte]
      by_cases hgate : targetGate m rs next syncOnly = true
      · simp only [hgate, ↓reduceIte, Doc.holds]
        exact List.mem_map.mpr ⟨r, hmem, by simp [hne]⟩
      · simp only [hgate, ↓reduceIte, Doc.holds]
        exact hmem
    · simp only [hnext, ↓reduceIte, Doc.holds]
      exact hmem
  · simp only [hrev, ↓reduceIte, Doc.holds]
    exact hmem

theorem mutate_succeeds
    (m : Model Bytes Digest) (rev : Nat) (s : State Bytes Digest)
    (next : Record Bytes Digest) (syncOnly : Bool)
    (rs : List (Record Bytes Digest)) (ok : Bool)
    (hs : s.doc = Doc.parsed rs ok)
    (hrev : rev = s.revision)
    (hok : ok = true)
    (hnext : next.intact m = true)
    (hsyncNext : (!syncOnly || next.synced) = true)
    (hgate : targetGate m rs next syncOnly = true) :
    mutate m rev s next syncOnly =
      { s with
          revision := s.revision + 1
          doc := Doc.parsed (replace next rs) ok } := by
  have hnextOK : nextOK m next syncOnly = true := by
    simp [nextOK, hnext, hsyncNext]
  simp [mutate, hs, hrev, hok, hnextOK, hgate]

theorem edit_succeeds
    (m : Model Bytes Digest) (rev : Nat) (s : State Bytes Digest)
    (next : Record Bytes Digest)
    (rs : List (Record Bytes Digest)) (ok : Bool)
    (hs : s.doc = Doc.parsed rs ok)
    (hrev : rev = s.revision)
    (hok : ok = true)
    (hnext : next.intact m = true)
    (hgate : targetGate m rs next false = true) :
    edit m rev s next =
      { s with
          revision := s.revision + 1
          doc := Doc.parsed (replace next rs) ok } :=
  mutate_succeeds m rev s next false rs ok hs hrev hok hnext (by simp) hgate

-- A successful mutation preserves document validity.
theorem mutate_preserves_valid
    (m : Model Bytes Digest) (rev : Nat) (s : State Bytes Digest)
    (next : Record Bytes Digest) (syncOnly : Bool)
    (rs : List (Record Bytes Digest))
    (hs : s.doc = Doc.parsed rs true)
    (hrev : rev = s.revision)
    (hvalid : s.doc.valid m = true)
    (hnext : next.intact m = true)
    (hsyncNext : (!syncOnly || next.synced) = true)
    (hgate : targetGate m rs next syncOnly = true) :
    (mutate m rev s next syncOnly).doc.valid m = true := by
  have hAll : rs.all (fun r => r.intact m) = true := by
    simpa [Doc.valid, hs] using hvalid
  have hNew := replace_all_intact m next rs hnext hAll
  rw [mutate_succeeds m rev s next syncOnly rs true hs hrev rfl hnext hsyncNext hgate]
  simp [Doc.valid, hNew]

theorem corrupt_target_refused
    (m : Model Bytes Digest) (rev : Nat) (s : State Bytes Digest)
    (next : Record Bytes Digest)
    (rs : List (Record Bytes Digest)) (ok : Bool)
    (hs : s.doc = Doc.parsed rs ok)
    (bad : Record Bytes Digest) (hmem : bad ∈ rs)
    (hid : bad.id = next.id) (hbad : bad.intact m = false)
    (hrev : rev = s.revision) (hok : ok = true) :
    edit m rev s next = s ∧ apply m rev s next = s := by
  have hgE : targetGate m rs next false = false :=
    gate_false_of_failing_member m rs next bad false hmem
      (by simp [hid, hbad])
  have hgA : targetGate m rs next true = false :=
    gate_false_of_failing_member m rs next bad true hmem
      (by simp [hid, hbad])
  constructor
  · cases hnext : nextOK m next false <;>
      simp [edit, mutate, hs, hrev, hok, hnext, hgE]
  · cases hnext : nextOK m next true <;>
      simp [apply, mutate, hs, hrev, hok, hnext, hgA]

theorem apply_refuses_unsynced
    (m : Model Bytes Digest) (rev : Nat) (s : State Bytes Digest)
    (next : Record Bytes Digest)
    (rs : List (Record Bytes Digest)) (ok : Bool)
    (hs : s.doc = Doc.parsed rs ok)
    (bad : Record Bytes Digest) (hmem : bad ∈ rs)
    (hid : bad.id = next.id) (hintact : bad.intact m = true)
    (hnot : bad.synced = false)
    (hrev : rev = s.revision) (hok : ok = true) :
    apply m rev s next = s := by
  have hg : targetGate m rs next true = false :=
    gate_false_of_failing_member m rs next bad true hmem
      (by simp [hid, hintact, hnot])
  cases hnext : nextOK m next true <;>
    simp [apply, mutate, hs, hrev, hok, hnext, hg]

theorem root_mismatch_refused
    (m : Model Bytes Digest) (rev : Nat) (s : State Bytes Digest)
    (next : Record Bytes Digest)
    (rs : List (Record Bytes Digest)) (ok : Bool)
    (hs : s.doc = Doc.parsed rs ok)
    (bad : Record Bytes Digest) (hmem : bad ∈ rs)
    (hid : bad.id = next.id)
    (hmis : bad.root ≠ m.rootOf bad.payload bad.expected)
    (hrev : rev = s.revision) (hok : ok = true) :
    edit m rev s next = s ∧ apply m rev s next = s := by
  have hbad : bad.intact m = false := by
    simp [Record.intact, hmis]
  exact corrupt_target_refused m rev s next rs ok hs bad hmem hid hbad hrev hok

theorem commit_some_iff
    (m : Model Bytes Digest) (rev : Nat) (s : State Bytes Digest) :
    commit m rev s ≠ none ↔ rev = s.revision ∧ s.doc.valid m = true := by
  by_cases hrev : rev = s.revision <;>
    cases hv : s.doc.valid m <;>
    simp [commit, hrev, hv]

theorem commit_refuses_corrupt
    (m : Model Bytes Digest) (rev : Nat) (s : State Bytes Digest)
    (rs : List (Record Bytes Digest)) (ok : Bool)
    (hs : s.doc = Doc.parsed rs ok)
    (bad : Record Bytes Digest) (hmem : bad ∈ rs)
    (hbad : bad.intact m = false) :
    commit m rev s = none := by
  have hall := all_false_of_mem (fun r => r.intact m) hmem hbad
  by_cases hrev : rev = s.revision <;>
    simp [commit, hs, hrev, Doc.valid, hall]

theorem ambiguous_read_only
    (m : Model Bytes Digest) (rev : Nat) (s : State Bytes Digest)
    (raw : Bytes) (next : Record Bytes Digest)
    (hs : s.doc = Doc.ambiguous raw) :
    edit m rev s next = s ∧ apply m rev s next = s ∧
    commit m rev s = none ∧
    fileStatus m false (Doc.ambiguous raw) = .invalid ∧
    fileStatus m true (Doc.ambiguous raw) = .invalid := by
  by_cases hrev : rev = s.revision <;>
    simp [edit, apply, mutate, commit, hs, hrev, Doc.valid, fileStatus]

theorem structure_failure_refused
    (m : Model Bytes Digest) (rev : Nat) (s : State Bytes Digest)
    (rs : List (Record Bytes Digest))
    (hs : s.doc = Doc.parsed rs false) :
    commit m rev s = none ∧
    fileStatus m false (Doc.parsed rs false) = .invalid ∧
    fileStatus m true (Doc.parsed rs false) = .invalid := by
  by_cases hrev : rev = s.revision <;>
    simp [commit, hs, hrev, Doc.valid, fileStatus]

theorem fileStatus_false_iff
    (m : Model Bytes Digest) (doc : Doc Bytes Digest) :
    fileStatus m false doc = .ok ↔ doc.valid m = true := by
  cases hv : doc.valid m <;> simp [fileStatus, hv]

theorem fileStatus_true_iff
    (m : Model Bytes Digest) (doc : Doc Bytes Digest) :
    fileStatus m true doc = .ok ↔
      doc.valid m = true ∧ doc.hasStale m = false := by
  cases hv : doc.valid m <;>
    cases hs : doc.hasStale m <;>
    simp [fileStatus, hv, hs]

theorem stale_only_warns
    (m : Model Bytes Digest) (doc : Doc Bytes Digest)
    (hv : doc.valid m = true) (hs : doc.hasStale m = true) :
    fileStatus m false doc = .ok ∧
    fileStatus m true doc = .invalid := by
  simp [fileStatus, hv, hs]

theorem clean_passes
    (m : Model Bytes Digest) (doc : Doc Bytes Digest)
    (hv : doc.valid m = true) (hs : doc.hasStale m = false) :
    fileStatus m false doc = .ok ∧
    fileStatus m true doc = .ok := by
  simp [fileStatus, hv, hs]

theorem ci_empty (m : Model Bytes Digest) (strict : Bool) :
    ci m strict [] = .unreadable := by
  simp [ci]

theorem ci_perm
    (m : Model Bytes Digest) (strict : Bool)
    {items items' : List (Input Bytes Digest)}
    (hp : items.Perm items') :
    ci m strict items = ci m strict items' := by
  have he := perm_isEmpty hp
  have hm := aggregate_perm (hp.map (itemStatus m strict))
  unfold ci
  cases h1 : items.isEmpty <;>
    cases h2 : items'.isEmpty <;>
    simp_all

theorem ci_unreadable_forces_top
    (m : Model Bytes Digest) (strict : Bool)
    (items : List (Input Bytes Digest)) (x : Input Bytes Digest)
    (hx : x ∈ items) (hu : itemStatus m strict x = .unreadable) :
    ci m strict items = .unreadable := by
  cases items with
  | nil => cases hx
  | cons y ys =>
      have hm : Status.unreadable ∈
          (y :: ys).map (itemStatus m strict) :=
        List.mem_map.mpr ⟨x, hx, hu⟩
      simpa [ci] using
        aggregate_top ((y :: ys).map (itemStatus m strict)) hm

theorem itemStatus_strict_mono (m : Model Bytes Digest) :
    ∀ x : Input Bytes Digest,
      (itemStatus m false x).rank ≤ (itemStatus m true x).rank
  | .unreadable => by simp [itemStatus, Status.rank]
  | .readable doc => by
      unfold itemStatus
      unfold fileStatus
      cases hv : doc.valid m <;>
        cases hs : doc.hasStale m <;>
        simp [hv, hs, Status.rank]

theorem ci_strict_mono (m : Model Bytes Digest) :
    ∀ items : List (Input Bytes Digest),
      (ci m false items).rank ≤ (ci m true items).rank
  | [] => by simp [ci, Status.rank]
  | x :: xs => by
      have hmap := aggregate_map_mono
        (itemStatus m false) (itemStatus m true) (x :: xs)
        (fun y _ => itemStatus_strict_mono m y)
      simpa [ci] using hmap

theorem clean_examples_pass
    (m : Model Bytes Digest) (id : Id) (payload : Bytes)
    (expected : Digest) :
    (fileStatus m false
        (Doc.parsed [cleanRecord m id payload expected true] true) = .ok ∧
     fileStatus m true
        (Doc.parsed [cleanRecord m id payload expected true] true) = .ok) ∧
    (fileStatus m false (Doc.parsed [] true) = .ok ∧
     fileStatus m true (Doc.parsed [] true) = .ok) := by
  have h :
      (Doc.parsed [cleanRecord m id payload expected true] true).valid m = true ∧
      (Doc.parsed [cleanRecord m id payload expected true] true).hasStale m = false := by
    simp [Doc.valid, Doc.hasStale, Record.synced, Record.intact, cleanRecord]
  exact
    ⟨⟨by simp [fileStatus, h.1], by simp [fileStatus, h.1, h.2]⟩,
     by simp [fileStatus, Doc.valid, Doc.hasStale]⟩

-- Reachable witness: the concrete edit increments the revision and replaces
-- only the clean discussion; the original bad record remains in the list.
theorem edit_succeeds_beside_corrupt
    (m : Model Bytes Digest) (payload newPayload : Bytes)
    (expected newExpected badRoot : Digest)
    (hneq : badRoot ≠ m.rootOf payload expected) :
    (edit m 0
      { revision := 0
        doc := Doc.parsed
          [cleanRecord m 0 payload expected true,
           badRootRecord m 1 payload expected badRoot] true }
      (cleanRecord m 0 newPayload newExpected false)).revision = 1 ∧
    (edit m 0
      { revision := 0
        doc := Doc.parsed
          [cleanRecord m 0 payload expected true,
           badRootRecord m 1 payload expected badRoot] true }
      (cleanRecord m 0 newPayload newExpected false)).doc =
      Doc.parsed
        [cleanRecord m 0 newPayload newExpected false,
         badRootRecord m 1 payload expected badRoot] true ∧
    (cleanRecord m 0 newPayload newExpected false).intact m = true ∧
    (badRootRecord m 1 payload expected badRoot).intact m = false := by
  have hnext :
      (cleanRecord m 0 newPayload newExpected false).intact m = true :=
    cleanRecord_intact m 0 newPayload newExpected false
  have hbad :
      (badRootRecord m 1 payload expected badRoot).intact m = false := by
    simp [Record.intact, badRootRecord, cleanRecord, hneq]
  have hgate :
      targetGate m
        [cleanRecord m 0 payload expected true,
         badRootRecord m 1 payload expected badRoot]
        (cleanRecord m 0 newPayload newExpected false) false = true := by
    simp [targetGate, List.any, List.all, Record.intact, cleanRecord,
      badRootRecord]
  have hEd :
      edit m 0
        { revision := 0
          doc := Doc.parsed
            [cleanRecord m 0 payload expected true,
             badRootRecord m 1 payload expected badRoot] true }
        (cleanRecord m 0 newPayload newExpected false) =
      { revision := 1
        doc := Doc.parsed
          [cleanRecord m 0 newPayload newExpected false,
           badRootRecord m 1 payload expected badRoot] true } := by
    have h := edit_succeeds m 0
      { revision := 0
        doc := Doc.parsed
          [cleanRecord m 0 payload expected true,
           badRootRecord m 1 payload expected badRoot] true }
      (cleanRecord m 0 newPayload newExpected false)
      [cleanRecord m 0 payload expected true,
       badRootRecord m 1 payload expected badRoot]
      true rfl rfl rfl hnext hgate
    simpa [replace, cleanRecord, badRootRecord, List.map] using h
  refine ⟨?_, ?_, hnext, hbad⟩
  · simp [hEd]
  · simp [hEd]

end TeffModel
