import Std
namespace Selection
/-- D1: document is a sequence of decoded elements. -/
inductive Elem (Meta : Type) where
  | byte (b : UInt8)
  | marker
  | footnote (summary : List UInt8) (hidden : Meta)
inductive Pub where
  | byte (b : UInt8)
  | marker
  | summary (s : List UInt8)
variable {Meta Digest : Type}
/-- B erases only Teff elements; ordinary bytes remain. -/
def B : List (Elem Meta) → List UInt8
  | [] => []
  | .byte b :: xs => b :: B xs
  | .marker :: xs => B xs
  | .footnote _ _ :: xs => B xs
/-- Public projection retains summaries, not hidden metadata. -/
def publicView : List (Elem Meta) → List Pub
  | [] => []
  | .byte b :: xs => .byte b :: publicView xs
  | .marker :: xs => .marker :: publicView xs
  | .footnote s _ :: xs => .summary s :: publicView xs
def mapMeta (f : Meta → Meta) : List (Elem Meta) → List (Elem Meta)
  | [] => []
  | .byte b :: xs => .byte b :: mapMeta f xs
  | .marker :: xs => .marker :: mapMeta f xs
  | .footnote s h :: xs => .footnote s (f h) :: mapMeta f xs
theorem publicView_mapMeta (f : Meta → Meta) (doc : List (Elem Meta)) :
    publicView (mapMeta f doc) = publicView doc := by
  induction doc with
  | nil => rfl
  | cons e xs ih => cases e <;> simp [mapMeta, publicView, ih]
theorem B_marker_insert (pre suf : List (Elem Meta)) :
    B (pre ++ (.marker :: suf)) = B (pre ++ suf) := by
  induction pre with
  | nil => rfl
  | cons e pre ih => cases e <;> simp [B, ih]
theorem B_append (xs ys : List (Elem Meta)) :
    B (xs ++ ys) = B xs ++ B ys := by
  induction xs with
  | nil => rfl
  | cons e xs ih => cases e <;> simp [B, ih]
def bytesDoc : List UInt8 → List (Elem Meta)
  | [] => []
  | b :: bs => .byte b :: bytesDoc bs
theorem B_bytesDoc (bs : List UInt8) :
    B (bytesDoc bs : List (Elem Meta)) = bs := by
  induction bs with
  | nil => rfl
  | cons b bs ih => simp [bytesDoc, B, ih]
theorem drop_append_length (xs ys : List UInt8) :
    (xs ++ ys).drop xs.length = ys := by
  induction xs with
  | nil => rfl
  | cons x xs ih => simpa using ih
theorem take_drop_regroup (bytes : List UInt8) (n : Nat) :
    bytes.take (bytes.length - n) ++ bytes.drop (bytes.length - n) = bytes := by
  simp [List.take_append_drop]
/-- Abstract UTF-8 boundary; n = 0 is always accepted. -/
def guard (boundary : List UInt8 → Nat → Bool)
    (bytes : List UInt8) (n : Nat) : Bool :=
  decide (n = 0) ||
    (decide (n ≤ bytes.length) &&
      (boundary bytes (bytes.length - n) && boundary bytes bytes.length))
def selectLast (boundary : List UInt8 → Nat → Bool)
    (bytes : List UInt8) (n : Nat) : Option (List UInt8) :=
  match guard boundary bytes n with
  | true => some (bytes.drop (bytes.length - n))
  | false => none
theorem selectLast_of_guard (boundary : List UInt8 → Nat → Bool)
    (bytes : List UInt8) (n : Nat) (h : guard boundary bytes n = true) :
    selectLast boundary bytes n =
      some (bytes.drop (bytes.length - n)) := by
  simp [selectLast, h]
theorem selectLast_zero (boundary : List UInt8 → Nat → Bool)
    (bytes : List UInt8) :
    selectLast boundary bytes 0 = some [] := by
  simp [selectLast, guard]
def selectPrefix (boundary : List UInt8 → Nat → Bool)
    (pre : List (Elem Meta)) (n : Nat) : Option (List UInt8) :=
  selectLast boundary (B pre) n
/-- Exact target after any prefix; internal Teff markers are erased by B. -/
theorem selectPrefix_target (boundary : List UInt8 → Nat → Bool)
    (pre : List (Elem Meta)) (target : List UInt8) :
    guard boundary
      (B (pre ++ (bytesDoc target : List (Elem Meta)))) target.length = true →
    selectPrefix boundary
      (pre ++ (bytesDoc target : List (Elem Meta))) target.length = some target := by
  intro hguard
  have hbytes :
      B (pre ++ (bytesDoc target : List (Elem Meta))) = B pre ++ target := by
    rw [B_append, B_bytesDoc]
  unfold selectPrefix
  rw [hbytes]
  have hg : guard boundary (B pre ++ target) target.length = true := by
    rw [← hbytes]; exact hguard
  rw [selectLast_of_guard boundary (B pre ++ target) target.length hg]
  congr
  rw [List.length_append, Nat.add_sub_cancel]
  exact drop_append_length (B pre) target
variable [DecidableEq Digest]
/-- Replace selected suffix only on expected digest match. -/
def replaceLast (boundary : List UInt8 → Nat → Bool)
    (digest : List UInt8 → Digest) (expected : Digest)
    (bytes : List UInt8) (n : Nat) (replacement : List UInt8) :
    Option (List UInt8) :=
  match selectLast boundary bytes n with
  | none => none
  | some old =>
      if digest old = expected then
        some (bytes.take (bytes.length - n) ++ replacement)
      else
        none
theorem replaceLast_match (boundary : List UInt8 → Nat → Bool)
    (digest : List UInt8 → Digest) (expected : Digest)
    (bytes : List UInt8) (n : Nat) (replacement : List UInt8)
    {old : List UInt8} (hsel : selectLast boundary bytes n = some old)
    (hmatch : digest old = expected) :
    bytes = bytes.take (bytes.length - n) ++ old ∧
    replaceLast boundary digest expected bytes n replacement =
      some (bytes.take (bytes.length - n) ++ replacement) := by
  have hold : old = bytes.drop (bytes.length - n) := by
    cases hg : guard boundary bytes n with
    | false => unfold selectLast at hsel; rw [hg] at hsel; cases hsel
    | true =>
        unfold selectLast at hsel; rw [hg] at hsel
        injection hsel with h; exact h.symm
  have hdecomp : bytes = bytes.take (bytes.length - n) ++ old := by
    rw [hold]
    exact (take_drop_regroup bytes n).symm
  exact ⟨hdecomp, by simp [replaceLast, hsel, hmatch]⟩
theorem replaceLast_stale (boundary : List UInt8 → Nat → Bool)
    (digest : List UInt8 → Digest) (expected : Digest)
    (bytes : List UInt8) (n : Nat) (replacement : List UInt8)
    {old : List UInt8} (hsel : selectLast boundary bytes n = some old)
    (hstale : digest old ≠ expected) :
    replaceLast boundary digest expected bytes n replacement = none := by
  simp [replaceLast, hsel, hstale]
theorem replaceLast_none (boundary : List UInt8 → Nat → Bool)
    (digest : List UInt8 → Digest) (expected : Digest)
    (bytes : List UInt8) (n : Nat) (replacement : List UInt8)
    (h : selectLast boundary bytes n = none) :
    replaceLast boundary digest expected bytes n replacement = none := by
  simp [replaceLast, h]

/-- SEL-02: Disjoint edit preservation for pending markers.
    Given a body decomposed as `pre ++ target ++ suf` with marker endpoint
    `|pre| + |target|`, a pair of disjoint edits replacing `pre ↦ pre'` and
    `suf ↦ suf'` shifts the endpoint to `|pre'| + |target|` and leaves the
    selected fragment and its digest invariant. -/
def endpointAfterDisjoint (pre' target : List UInt8) : Nat :=
  pre'.length + target.length

def takeEndpoint (bytes : List UInt8) (endpoint : Nat) : List UInt8 :=
  bytes.take endpoint

theorem takeEndpoint_disjoint (pre' target suf' : List UInt8) :
    takeEndpoint (pre' ++ target ++ suf') (endpointAfterDisjoint pre' target) =
      pre' ++ target := by
  unfold takeEndpoint endpointAfterDisjoint
  rw [show pre' ++ target ++ suf' = (pre' ++ target) ++ suf' by simp [List.append_assoc]]
  rw [show pre'.length + target.length = (pre' ++ target).length by simp]
  exact List.take_left

theorem disjoint_edits_preserve_target
    (boundary : List UInt8 → Nat → Bool)
    (pre' target suf' : List UInt8)
    (hguard : guard boundary (pre' ++ target) target.length = true) :
    selectLast boundary
      (takeEndpoint (pre' ++ target ++ suf') (endpointAfterDisjoint pre' target))
      target.length = some target := by
  rw [takeEndpoint_disjoint]
  rw [selectLast_of_guard boundary (pre' ++ target) target.length hguard]
  congr
  rw [List.length_append, Nat.add_sub_cancel]
  exact drop_append_length pre' target

omit [DecidableEq Digest] in
theorem disjoint_edits_preserve_digest
    (boundary : List UInt8 → Nat → Bool)
    (digest : List UInt8 → Digest) (expected : Digest)
    (pre' target suf' : List UInt8)
    (hguard : guard boundary (pre' ++ target) target.length = true)
    (hmatch : digest target = expected) :
    ∃ selected,
      selectLast boundary
        (takeEndpoint (pre' ++ target ++ suf') (endpointAfterDisjoint pre' target))
        target.length = some selected ∧
      digest selected = expected := by
  refine ⟨target, disjoint_edits_preserve_target boundary pre' target suf' hguard, hmatch⟩

theorem disjoint_edits_apply_target
    (boundary : List UInt8 → Nat → Bool)
    (digest : List UInt8 → Digest) (expected : Digest)
    (pre' target suf' replacement : List UInt8)
    (hguard : guard boundary (pre' ++ target) target.length = true)
    (hmatch : digest target = expected) :
    replaceLast boundary digest expected
      (takeEndpoint (pre' ++ target ++ suf') (endpointAfterDisjoint pre' target))
      target.length replacement = some (pre' ++ replacement) ∧
    (pre' ++ replacement) ++ suf' = pre' ++ replacement ++ suf' := by
  have hsel := disjoint_edits_preserve_target boundary pre' target suf' hguard
  have hrep := replaceLast_match boundary digest expected
    (takeEndpoint (pre' ++ target ++ suf') (endpointAfterDisjoint pre' target))
    target.length replacement hsel hmatch
  refine ⟨?_, by simp [List.append_assoc]⟩
  rw [hrep.2, takeEndpoint_disjoint]
  simp [List.length_append, Nat.add_sub_cancel]

/-- A single coalesced replacement spanning `target` and a non-empty changed
    suffix pushes the marker past `target`, violating the framed endpoint. -/
theorem coalesced_edit_misplaces_marker
    (pre' target newSuf : List UInt8) (hne : newSuf ≠ []) :
    pre'.length + target.length + newSuf.length ≠ endpointAfterDisjoint pre' target := by
  unfold endpointAfterDisjoint
  cases newSuf with
  | nil => contradiction
  | cons _ _ => simp

/-- General frame theorem: applying any edit whose byte range does not overlap
    `[|pre|, |pre| + |target|]` preserves the selected fragment when the marker
    shifts by `delta_before`. Specifically, replacing `pre ↦ pre'` after any
    prefix of Teff markers still selects `target` after erasing markers via `B`. -/
theorem disjoint_edits_preserve_target_with_markers
    (boundary : List UInt8 → Nat → Bool)
    (pre' target : List (Elem Meta))
    (hpre : B target = targetBytes)
    (hguard : guard boundary (B pre' ++ targetBytes) targetBytes.length = true) :
    selectPrefix boundary (pre' ++ target) targetBytes.length = some targetBytes := by
  unfold selectPrefix
  rw [B_append, hpre]
  rw [selectLast_of_guard boundary (B pre' ++ targetBytes) targetBytes.length hguard]
  congr
  rw [List.length_append, Nat.add_sub_cancel]
  exact drop_append_length (B pre') targetBytes
end Selection