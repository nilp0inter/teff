/-! Abstract per-discussion Merkle model: no serialization format, crypto,
signatures, or global root. -/

namespace Merkle

/-- Protected leaf payload fixed for one revision: expected target digest,
summary and revision content. Never hashes a live external target. -/
structure LeafPayload (Digest Content : Type) where
  expectedTarget : Digest
  summary : String
  content : Content
  deriving DecidableEq

inductive Tree (α : Type) where
  | leaf : α → Tree α
  | node : Tree α → Tree α → Tree α
  deriving DecidableEq

abbrev DiscussionTree (Digest Content : Type) :=
  Tree (LeafPayload Digest Content)

inductive Input (α Digest : Type) where
  | leaf : α → Input α Digest
  | node : Digest → Digest → Input α Digest

inductive Ctx (α : Type) where
  | hole
  | left : Ctx α → Tree α → Ctx α
  | right : Tree α → Ctx α → Ctx α

variable {α Digest : Type}

/-- Abstract Merkle root for an arbitrary hash H. -/
def root (H : Input α Digest → Digest) : Tree α → Digest
  | .leaf x => H (.leaf x)
  | .node l r => H (.node (root H l) (root H r))

/-- Inputs actually occurring in a tree. -/
inductive Occurs (H : Input α Digest → Digest) :
    Input α Digest → Tree α → Prop where
  | leaf (x : α) : Occurs H (.leaf x) (.leaf x)
  | node (l r : Tree α) :
      Occurs H (.node (root H l) (root H r)) (.node l r)
  | left {i : Input α Digest} {l r : Tree α} :
      Occurs H i l → Occurs H i (.node l r)
  | right {i : Input α Digest} {l r : Tree α} :
      Occurs H i r → Occurs H i (.node l r)

/-- Distinct occurring inputs whose hashes collide. -/
def Collision (H : Input α Digest → Digest) (t u : Tree α) : Prop :=
  ∃ i j, Occurs H i t ∧ Occurs H j u ∧ i ≠ j ∧ H i = H j

/-- Different trees with the same root yield a collision in inputs occurring
in those trees (not a global injectivity claim for H). -/
theorem collision_of_same_root [DecidableEq α] [DecidableEq Digest]
    (H : Input α Digest → Digest) :
    ∀ {t u : Tree α}, t ≠ u → root H t = root H u →
      Collision H t u := by
  intro t
  induction t with
  | leaf x =>
      intro u hne hroot
      cases u with
      | leaf y =>
          by_cases hxy : x = y
          · exact (hne (by cases hxy; rfl)).elim
          · exact ⟨.leaf x, .leaf y, Occurs.leaf x, Occurs.leaf y,
              (by intro h; exact hxy (Input.leaf.inj h)), hroot⟩
      | node l r =>
          exact ⟨.leaf x, .node (root H l) (root H r),
            Occurs.leaf x, Occurs.node l r,
            (by intro h; cases h), hroot⟩
  | node l r ihl ihr =>
      intro u hne hroot
      cases u with
      | leaf y =>
          exact ⟨.node (root H l) (root H r), .leaf y,
            Occurs.node l r, Occurs.leaf y,
            (by intro h; cases h), hroot⟩
      | node l2 r2 =>
          by_cases hp :
            (root H l, root H r) = (root H l2, root H r2)
          · have hl := congrArg Prod.fst hp
            have hr := congrArg Prod.snd hp
            by_cases hll : l = l2
            · have hrr : r ≠ r2 := by
                intro hrreq
                exact hne (by cases hll; cases hrreq; rfl)
              obtain ⟨i, j, hi, hj, hneij, hHeq⟩ := ihr hrr hr
              exact ⟨i, j, Occurs.right hi, Occurs.right hj,
                hneij, hHeq⟩
            · obtain ⟨i, j, hi, hj, hneij, hHeq⟩ := ihl hll hl
              exact ⟨i, j, Occurs.left hi, Occurs.left hj,
                hneij, hHeq⟩
          · have hnot :
                (Input.node (root H l) (root H r) : Input α Digest) ≠
                  Input.node (root H l2) (root H r2) := by
              intro h
              have hinj := Input.node.inj h
              exact hp (Prod.ext hinj.1 hinj.2)
            exact ⟨.node (root H l) (root H r),
              .node (root H l2) (root H r2),
              Occurs.node l r, Occurs.node l2 r2, hnot, hroot⟩

def Ctx.plug : Ctx α → Tree α → Tree α
  | .hole, t => t
  | .left c r, t => .node (Ctx.plug c t) r
  | .right l c, t => .node l (Ctx.plug c t)

def Ctx.recompute (H : Input α Digest → Digest) :
    Ctx α → Digest → Digest
  | .hole, d => d
  | .left c r, d => H (.node (Ctx.recompute H c d) (root H r))
  | .right l c, d => H (.node (root H l) (Ctx.recompute H c d))

/-- Path recomputation agrees with rooting the updated tree; plugging
`Tree.leaf x` into `c` is a leaf update. -/
theorem root_plug (H : Input α Digest → Digest) (c : Ctx α)
    (t : Tree α) :
    root H (Ctx.plug c t) = Ctx.recompute H c (root H t) := by
  induction c with
  | hole => rfl
  | left c r ih =>
      exact congrArg (fun d : Digest => H (.node d (root H r))) ih
  | right l c ih =>
      exact congrArg (fun d : Digest => H (.node (root H l) d)) ih

end Merkle