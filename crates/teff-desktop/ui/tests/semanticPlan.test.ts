import { describe, expect, it } from "vitest";

import type {
  DiscussionConflictView,
  DocumentConflictReportView,
  SemanticMergeView,
} from "../src/api/types";
import {
  bodyChoiceKey,
  buildSemanticPlans,
  conflictKindDescription,
  discussionChoiceKey,
  discussionConflictGroups,
  emptySemanticSelections,
  plansComplete,
} from "../src/ui/semanticPlan";

const HASH_A = "a".repeat(40);
const HASH_B = "b".repeat(40);
const HASH_C = "c".repeat(40);

function documentReport(
  path: string,
  bodyCount: number,
  definitions: DiscussionConflictView[] = [],
): DocumentConflictReportView {
  return {
    path,
    body: Array.from({ length: bodyCount }, (_, index) => ({
      base: `base ${index}`,
      ours: `ours ${index}`,
      theirs: `theirs ${index}`,
    })),
    definitions,
  };
}

describe("semantic merge conflict plans", () => {
  const anchorConflict: DiscussionConflictView = {
    discussion_id: "0190a5e0-0000-7000-8000-0000000000a1",
    kind: {
      kind: "anchor_occurrence",
      base: null,
      ours: {
        occurrence: "0190a5e0-0000-7000-8000-0000000000c1",
        byte_length: 5,
        expected_sha1: "1".repeat(40),
      },
      theirs: {
        occurrence: "0190a5e0-0000-7000-8000-0000000000c2",
        byte_length: 6,
        expected_sha1: "2".repeat(40),
      },
    },
  };
  const summaryConflict: DiscussionConflictView = {
    discussion_id: "0190a5e0-0000-7000-8000-0000000000a1",
    kind: { kind: "summary", base: "base", ours: "ours", theirs: "theirs" },
  };
  const otherConflict: DiscussionConflictView = {
    discussion_id: "0190a5e0-0000-7000-8000-0000000000b2",
    kind: { kind: "delete_vs_modify" },
  };
  const conflictA = documentReport("docs/a.md", 2, [
    anchorConflict,
    summaryConflict,
  ]);
  const conflictB = documentReport("docs/b.md", 1, [otherConflict]);
  const view: SemanticMergeView = {
    status: "conflicts",
    ours: HASH_A,
    base: HASH_B,
    theirs: HASH_C,
    merge_commit: null,
    parents: [],
    documents: [
      {
        path: "docs/a.md",
        status: "conflicts",
        merged: null,
        conflict_report: conflictA,
      },
      {
        path: "docs/clean.md",
        status: "clean",
        merged: [1, 2, 3],
        conflict_report: null,
      },
      {
        path: "docs/b.md",
        status: "conflicts",
        merged: null,
        conflict_report: conflictB,
      },
    ],
    conflict_report: { documents: [conflictA, conflictB] },
  };

  it("groups multiple conflict kinds for one discussion id", () => {
    const groups = discussionConflictGroups(conflictA);
    expect(groups).toHaveLength(1);
    expect(groups[0]?.discussionId).toBe(anchorConflict.discussion_id);
    expect(groups[0]?.conflicts).toHaveLength(2);
  });

  it("requires a choice for every hunk and discussion in every conflicting document", () => {
    const selections = emptySemanticSelections();
    expect(plansComplete(view, selections)).toBe(false);

    selections.body.set(bodyChoiceKey("docs/a.md", 0), "ours");
    selections.body.set(bodyChoiceKey("docs/a.md", 1), "theirs");
    selections.discussions.set(
      discussionChoiceKey("docs/a.md", anchorConflict.discussion_id),
      "base",
    );
    expect(plansComplete(view, selections)).toBe(false);

    selections.body.set(bodyChoiceKey("docs/b.md", 0), "delete");
    selections.discussions.set(
      discussionChoiceKey("docs/b.md", otherConflict.discussion_id),
      "theirs",
    );
    expect(plansComplete(view, selections)).toBe(true);

    const plans = buildSemanticPlans(view, selections);
    expect(plans).not.toBeNull();
    expect(Object.keys(plans ?? {}).sort()).toEqual([
      "docs/a.md",
      "docs/b.md",
      "docs/clean.md",
    ]);
    expect(plans?.["docs/clean.md"]).toEqual({ body: [], discussions: [] });
    expect(plans?.["docs/a.md"]).toEqual({
      body: [
        { index: 0, choice: "ours" },
        { index: 1, choice: "theirs" },
      ],
      discussions: [
        { discussion_id: anchorConflict.discussion_id, choice: "base" },
      ],
    });
    expect(plans?.["docs/b.md"]).toEqual({
      body: [{ index: 0, choice: "delete" }],
      discussions: [
        { discussion_id: otherConflict.discussion_id, choice: "theirs" },
      ],
    });
  });

  it("returns null until every conflicting document is fully chosen", () => {
    const selections = emptySemanticSelections();
    selections.body.set(bodyChoiceKey("docs/a.md", 0), "base");
    selections.body.set(bodyChoiceKey("docs/a.md", 1), "base");
    selections.discussions.set(
      discussionChoiceKey("docs/a.md", anchorConflict.discussion_id),
      "ours",
    );
    selections.body.set(bodyChoiceKey("docs/b.md", 0), "ours");
    expect(buildSemanticPlans(view, selections)).toBeNull();
  });

  it("describes every discussion conflict kind for the reviewer", () => {
    const kinds: DiscussionConflictView["kind"][] = [
      anchorConflict.kind,
      summaryConflict.kind,
      {
        kind: "event_id_collision",
        event_id: "0190a5e0-0000-7000-8000-0000000000e1",
        ours: [{ name: "text", value: "ours" }],
        theirs: [{ name: "text", value: "theirs" }],
      },
      {
        kind: "event_id_across_discussions",
        event_id: "0190a5e0-0000-7000-8000-0000000000e2",
        first_discussion: "0190a5e0-0000-7000-8000-0000000000a1",
        second_discussion: "0190a5e0-0000-7000-8000-0000000000b2",
      },
      { kind: "delete_vs_modify" },
      { kind: "cleanup_vs_reply" },
      { kind: "marker_association", message: "broken marker" },
    ];
    for (const kind of kinds) {
      const description = conflictKindDescription(kind);
      expect(description.length).toBeGreaterThan(10);
    }
    expect(
      conflictKindDescription({
        kind: "event_id_collision",
        event_id: "0190a5e0-0000-7000-8000-0000000000e1",
        ours: [{ name: "text", value: "ours" }],
        theirs: [],
      }),
    ).toContain("text=\"ours\"");
  });
});
