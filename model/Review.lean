/-! Teff review algebra: arbitrary histories, versions, decisions, and outcomes.
Independence and common-base provenance between histories are not modeled; callers supply them. -/
namespace Review
abbrev History (E : Type) := E → Prop
abbrev Actor := Nat
abbrev ThreadId := Nat
abbrev Occurrence := Nat
abbrev Effect := Nat

structure Version where
  thread : ThreadId
  revision : Nat
  occ : Occurrence
  effect : Effect

inductive Decision where
  | accept
  | reject
  | withdraw

def merge {E : Type} (h₁ h₂ : History E) : History E :=
  fun e => h₁ e ∨ h₂ e

theorem merge_comm {E : Type} (h₁ h₂ : History E) : merge h₁ h₂ = merge h₂ h₁ := by
  funext e
  apply propext
  constructor
  · intro h; exact h.elim Or.inr Or.inl
  · intro h; exact h.elim Or.inr Or.inl

theorem merge_idem {E : Type} (h : History E) : merge h h = h := by
  funext e
  apply propext
  constructor
  · intro h; exact h.elim id id
  · intro h; exact Or.inl h

theorem merge_assoc {E : Type} (h₁ h₂ h₃ : History E) :
    merge (merge h₁ h₂) h₃ = merge h₁ (merge h₂ h₃) := by
  funext e
  apply propext
  constructor
  · intro h; exact h.elim (fun h12 => h12.elim Or.inl (fun h2 => Or.inr (Or.inl h2))) (fun h3 => Or.inr (Or.inr h3))
  · intro h; exact h.elim (fun h1 => Or.inl (Or.inl h1)) (fun h23 => h23.elim (fun h2 => Or.inl (Or.inr h2)) (fun h3 => Or.inr h3))

/-- eventId distinguishes repeated replies by one actor to one thread. -/
structure Reply where
  eventId : Nat
  thread : ThreadId
  actor : Actor

structure Resolution where
  thread : ThreadId
  seen : Reply → Prop

def IsResolved (replies : History Reply) (res : Resolution) : Prop :=
  ∀ r, replies r → r.thread = res.thread → res.seen r

theorem unseen_reply_reopens (replies : History Reply) (res : Resolution)
    (r : Reply) (hr : r.thread = res.thread) (hunseen : ¬ res.seen r) :
    ¬ IsResolved (merge replies (fun x => x = r)) res := by
  intro hres
  exact hunseen (hres r (Or.inr rfl) hr)

/-- A reply on another thread preserves resolution; sharing an Occurrence does not matter. -/
theorem other_thread_reply_preserves_resolved (replies : History Reply)
    (res : Resolution) (r : Reply) (hother : r.thread ≠ res.thread)
    (hresolved : IsResolved replies res) : IsResolved
      (merge replies (fun x => x = r)) res := by
  intro x hx hthread
  change replies x ∨ x = r at hx
  cases hx with
  | inl hold => exact hresolved x hold hthread
  | inr hnew => rw [hnew] at hthread; exact False.elim (hother hthread)

structure DecisionEvent where
  actor : Actor
  version : Version
  decision : Decision
  seen : List Version

abbrev Decisions := History DecisionEvent
def Decides (h : Decisions) (a : Actor) (v : Version) (d : Decision) : Prop :=
  ∃ e, h e ∧ e.actor = a ∧ e.version = v ∧ e.decision = d
def OnlyDecisionsFor (h : Decisions) (v : Version) : Prop :=
  ∀ e, h e → e.version = v
theorem decisions_stay_on_their_version (h : Decisions) (a : Actor)
    (u v : Version) (d : Decision) (honly : OnlyDecisionsFor h u)
    (hne : u ≠ v) : ¬ Decides h a v d := by
  intro hdec
  cases hdec with
  | intro e he =>
    exact hne ((honly e he.1).symm.trans he.2.2.1)

def RejectedVersion (h : Decisions) (v : Version) : Prop :=
  ∃ e, h e ∧ e.version = v ∧ e.decision = Decision.reject
def DecidedVersion (h : Decisions) (v : Version) : Prop :=
  ∃ e, h e ∧ e.version = v
def AcceptsAfter (h : Decisions) (u v : Version) : Prop :=
  ∃ e, h e ∧ e.version = u ∧ e.decision = Decision.accept ∧ v ∈ e.seen

structure Superseded (proposals : History Version) (h : Decisions)
    (v : Version) : Prop where
  proposed : proposals v
  notDecided : ¬ DecidedVersion h v
  superseder : ∃ u, AcceptsAfter h u v ∧ u.occ = v.occ ∧ u.effect ≠ v.effect

theorem accepted_supersedes_pending (proposals : History Version)
    (h : Decisions) (u v : Version) (hp : proposals v)
    (hnd : ¬ DecidedVersion h v) (hsaw : AcceptsAfter h u v)
    (hsame : u.occ = v.occ) (hdiff : u.effect ≠ v.effect) : Superseded proposals h v :=
  { proposed := hp, notDecided := hnd,
    superseder := Exists.intro u (And.intro hsaw (And.intro hsame hdiff)) }

theorem superseded_not_rejected (proposals : History Version)
    (h : Decisions) (v : Version) (hsup : Superseded proposals h v) :
    ¬ RejectedVersion h v := by
  intro hrej
  apply hsup.notDecided
  cases hrej with
  | intro e he =>
    exact Exists.intro e (And.intro he.1 he.2.1)

def IsAccept (ev : DecisionEvent) (o : Occurrence) (e : Effect) : Prop :=
  ev.version.occ = o ∧ ev.version.effect = e ∧ ev.decision = Decision.accept
def AcceptedBy (h : Decisions) (o : Occurrence) (e : Effect)
    (a : Actor) : Prop :=
  ∃ ev, h ev ∧ ev.actor = a ∧ IsAccept ev o e
def AcceptedContributors (h : Decisions) (o : Occurrence)
    (e : Effect) : Actor → Prop :=
  fun a => AcceptedBy h o e a
def HasAccepted (h : Decisions) (o : Occurrence) (e : Effect) : Prop :=
  ∃ ev, h ev ∧ IsAccept ev o e

theorem exists_merge_iff (h₁ h₂ : Decisions) (P : DecisionEvent → Prop) :
    (∃ ev, merge h₁ h₂ ev ∧ P ev) ↔
      (∃ ev, h₁ ev ∧ P ev) ∨ (∃ ev, h₂ ev ∧ P ev) := by
  constructor
  · intro h
    cases h with
    | intro ev hev =>
      have hmem : h₁ ev ∨ h₂ ev := hev.1
      cases hmem with
      | inl h1 => exact Or.inl ⟨ev, h1, hev.2⟩
      | inr h2 => exact Or.inr ⟨ev, h2, hev.2⟩
  · intro h
    cases h with
    | inl h1 =>
      cases h1 with
      | intro ev hev => exact ⟨ev, Or.inl hev.1, hev.2⟩
    | inr h2 =>
      cases h2 with
      | intro ev hev => exact ⟨ev, Or.inr hev.1, hev.2⟩

theorem accepted_merge_iff (h₁ h₂ : Decisions) (o : Occurrence) (e : Effect) (a : Actor) :
    AcceptedBy (merge h₁ h₂) o e a ↔
      AcceptedBy h₁ o e a ∨ AcceptedBy h₂ o e a :=
  exists_merge_iff h₁ h₂ (fun ev => ev.actor = a ∧ IsAccept ev o e)

theorem hasAccepted_merge_iff (h₁ h₂ : Decisions) (o : Occurrence) (e : Effect) :
    HasAccepted (merge h₁ h₂) o e ↔
      HasAccepted h₁ o e ∨ HasAccepted h₂ o e :=
  exists_merge_iff h₁ h₂ (fun ev => IsAccept ev o e)

theorem merged_contributors (h₁ h₂ : Decisions) (o : Occurrence) (e : Effect) :
    AcceptedContributors (merge h₁ h₂) o e =
      fun a => AcceptedBy h₁ o e a ∨ AcceptedBy h₂ o e a := by
  funext a
  apply propext
  exact accepted_merge_iff h₁ h₂ o e a

/-- Conflict is observed in the merged result at one occurrence. Offline branches
are compared against a common starting occurrence, after their decisions merge. -/
def Conflict (h : Decisions) (o : Occurrence) : Prop :=
  ∃ e₁ e₂, HasAccepted h o e₁ ∧ HasAccepted h o e₂ ∧ e₁ ≠ e₂
def SoleApplicable (h : Decisions) (o : Occurrence) (e : Effect) : Prop :=
  HasAccepted h o e ∧ ∀ e', HasAccepted h o e' → e' = e

/-- This merge does not model independence or common-base provenance;
those remain caller-supplied parameters. -/
theorem incompatible_acceptances_conflict (x y : Decisions)
    (o : Occurrence) (e₁ e₂ : Effect) (hne : e₁ ≠ e₂)
    (hx : HasAccepted x o e₁) (hy : HasAccepted y o e₂) :
    Conflict (merge x y) o :=
  Exists.intro e₁ (Exists.intro e₂
    (And.intro ((hasAccepted_merge_iff x y o e₁).mpr (Or.inl hx))
      (And.intro ((hasAccepted_merge_iff x y o e₂).mpr (Or.inr hy)) hne)))

theorem conflicted_no_sole_applicable (h : Decisions) (o : Occurrence)
    (hconf : Conflict h o) : ¬ ∃ e, SoleApplicable h o e := by
  intro hsole
  cases hsole with
  | intro e hs =>
    cases hconf with
    | intro e₁ hrest =>
      cases hrest with
      | intro e₂ hrest2 =>
        exact hrest2.2.2 ((hs.2 e₁ hrest2.1).trans (hs.2 e₂ hrest2.2.1).symm)

theorem compatible_sole_applicable_merge (x y : Decisions) (o : Occurrence)
    (e : Effect) (hx : SoleApplicable x o e) (hy : SoleApplicable y o e) :
    SoleApplicable (merge x y) o e := by
  constructor
  · exact (hasAccepted_merge_iff x y o e).mpr (Or.inl hx.1)
  · intro e' hacc
    have hsplit := (hasAccepted_merge_iff x y o e').mp hacc
    cases hsplit with
    | inl hx' => exact hx.2 e' hx'
    | inr hy' => exact hy.2 e' hy'

section Example
def v60 : Version := { thread := 0, revision := 0, occ := 0, effect := 60 }
def v45 : Version := { thread := 0, revision := 1, occ := 0, effect := 45 }
def e60 : DecisionEvent := ⟨0, v60, Decision.accept, [v60, v45]⟩
def e45 : DecisionEvent := ⟨1, v45, Decision.accept, [v60, v45]⟩
def b60 : Decisions := fun ev => ev = e60
def b45 : Decisions := fun ev => ev = e45

theorem accept_v60_supersedes_pending_v45 : Superseded (fun v => v = v45) b60 v45 := by
  refine accepted_supersedes_pending (fun v => v = v45) b60 v60 v45 rfl ?_ ?_ rfl ?_
  · intro hdec
    cases hdec with
    | intro ev hev =>
      have heq : ev = e60 := hev.1
      have hver : ev.version = v45 := hev.2
      rw [heq] at hver
      change v60 = v45 at hver
      exact absurd (congrArg Version.revision hver) (by decide)
  · exact Exists.intro e60 (And.intro rfl (And.intro rfl (And.intro rfl (by simp [e60]))))
  · decide

theorem reachable_conflict : Conflict (merge b60 b45) 0 := by
  apply incompatible_acceptances_conflict b60 b45 0 60 45
  · decide
  · exact Exists.intro e60 (And.intro rfl (And.intro rfl (And.intro rfl rfl)))
  · exact Exists.intro e45 (And.intro rfl (And.intro rfl (And.intro rfl rfl)))
end Example
end Review
