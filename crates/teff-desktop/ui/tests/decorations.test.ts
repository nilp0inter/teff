import { describe, expect, it } from "vitest";

import { buildDecorationSet } from "../src/editor/decorations";
import { bodyToDoc } from "../src/editor/schema";
import { classTokens, decorationSpec } from "./decorationSpec";
import { anchorAt, discussionOf, documentOf, proposalOf } from "./fixtures";

const DISCUSSION_ID = "0190a5e0-0000-7000-8000-0000000000a1";
const PROPOSAL_ID = "0190a5e0-0000-7000-8000-0000000000f1";
const ACCEPTED_ID = "0190a5e0-0000-7000-8000-0000000000f2";

describe("Teff decoration builder", () => {
  it("renders discussion ranges, pins, and proposal verdicts as decorations", () => {
    const body = "Hello brave world\nSecond line\n";
    const anchor = anchorAt(11, 5);
    const discussion = discussionOf(DISCUSSION_ID, anchor, {
      proposals: [
        proposalOf(
          PROPOSAL_ID,
          DISCUSSION_ID,
          "0190a5e0-0000-7000-8000-0000000000c1",
          anchor,
          "bold",
        ),
        proposalOf(
          ACCEPTED_ID,
          DISCUSSION_ID,
          "0190a5e0-0000-7000-8000-0000000000c1",
          anchor,
          "BOLD",
          {
            verdict: "accepted",
            accept_contributors: ["alice"],
          },
        ),
      ],
    });
    const view = documentOf(body, [discussion]);
    const set = buildDecorationSet(bodyToDoc(body), view, null);
    const decorations = set.find();

    const discussionDecorations = decorations.filter(
      (decoration) => decorationSpec(decoration).kind === "discussion",
    );
    expect(discussionDecorations).toHaveLength(1);
    expect(discussionDecorations[0]?.from).toBe(7);
    expect(discussionDecorations[0]?.to).toBe(12);
    const discussionClasses = classTokens(
      decorationSpec(discussionDecorations[0]!).classes,
    );
    expect(discussionClasses).toContain("teff-discussion");
    expect(discussionClasses).toContain("health-clean");
    expect(discussionClasses).toContain("status-open");
    expect(discussionClasses).toContain("is-unresolved");
    expect(discussionClasses).not.toContain("is-selected");

    const pins = decorations.filter(
      (decoration) => decorationSpec(decoration).kind === "discussion-pin",
    );
    expect(pins).toHaveLength(1);
    expect(pins[0]?.from).toBe(12);
    expect(pins[0]?.to).toBe(12);
    expect(decorationSpec(pins[0]!).discussionId).toBe(DISCUSSION_ID);

    const suggestions = decorations.filter(
      (decoration) => decorationSpec(decoration).kind === "suggestion",
    );
    expect(suggestions).toHaveLength(2);
    const byProposal = new Map(
      suggestions.map((decoration) => [
        decorationSpec(decoration).proposalId,
        decoration,
      ]),
    );
    const pending = byProposal.get(PROPOSAL_ID);
    const accepted = byProposal.get(ACCEPTED_ID);
    expect(pending).toBeDefined();
    expect(accepted).toBeDefined();
    expect(pending?.from).toBe(7);
    expect(pending?.to).toBe(12);
    expect(classTokens(decorationSpec(pending!).classes)).toContain(
      "verdict-pending",
    );
    expect(classTokens(decorationSpec(accepted!).classes)).toContain(
      "verdict-accepted",
    );
  });

  it("adds selected, desynchronized, resolved, and conflict classes", () => {
    const body = "Hello brave world\n";
    const anchor = anchorAt(11, 5);
    const discussion = discussionOf(DISCUSSION_ID, anchor, {
      synced: false,
      health: "desync",
      thread_status: "resolved",
      unresolved: false,
      conflict: {
        occurrence: "0190a5e0-0000-7000-8000-0000000000c1",
        effects: [
          { effect: "BOLD", contributors: ["alice"] },
          { effect: "strong", contributors: ["bob"] },
        ],
      },
      proposals: [
        proposalOf(
          PROPOSAL_ID,
          DISCUSSION_ID,
          "0190a5e0-0000-7000-8000-0000000000c1",
          anchor,
          "BOLD",
          { superseded: true, rejected: true },
        ),
      ],
    });
    const set = buildDecorationSet(
      bodyToDoc(body),
      documentOf(body, [discussion]),
      DISCUSSION_ID,
    );
    const decorations = set.find();
    const discussionDecoration = decorations.find(
      (decoration) => decorationSpec(decoration).kind === "discussion",
    );
    expect(discussionDecoration).toBeDefined();
    const classes = classTokens(
      decorationSpec(discussionDecoration!).classes,
    );
    expect(classes).toContain("is-selected");
    expect(classes).toContain("is-desynced");
    expect(classes).toContain("is-resolved");
    expect(classes).toContain("status-resolved");
    expect(classes).toContain("health-desync");

    const suggestion = decorations.find(
      (decoration) => decorationSpec(decoration).kind === "suggestion",
    );
    expect(suggestion).toBeDefined();
    const suggestionClasses = classTokens(
      decorationSpec(suggestion!).classes,
    );
    expect(suggestionClasses).toContain("is-superseded");
    expect(suggestionClasses).toContain("is-rejected");
    expect(suggestionClasses).toContain("is-conflict");
    expect(suggestionClasses).toContain("is-selected");
  });

  it("maps multibyte anchors to the right ProseMirror positions", () => {
    const body = "Café 😀 world";
    const anchor = anchorAt(10, 4);
    const view = documentOf(body, [discussionOf(DISCUSSION_ID, anchor)]);
    const set = buildDecorationSet(bodyToDoc(body), view, null);
    const discussion = set
      .find()
      .find(
        (decoration) => decorationSpec(decoration).kind === "discussion",
      );
    expect(discussion?.from).toBe(6);
    expect(discussion?.to).toBe(8);
  });

  it("renders a widget for an empty anchor and skips out-of-range anchors", () => {
    const body = "abc";
    const emptyAnchor = anchorAt(2, 0);
    const invalidAnchor = anchorAt(99, 3);
    const view = documentOf(body, [
      discussionOf(DISCUSSION_ID, emptyAnchor),
      discussionOf("0190a5e0-0000-7000-8000-0000000000b2", invalidAnchor),
    ]);
    const decorations = buildDecorationSet(bodyToDoc(body), view, null).find();
    const pins = decorations.filter(
      (decoration) => decorationSpec(decoration).kind === "discussion-pin",
    );
    expect(pins).toHaveLength(1);
    expect(pins[0]?.from).toBe(3);
    expect(
      decorations.filter(
        (decoration) => decorationSpec(decoration).kind === "discussion",
      ),
    ).toHaveLength(0);
  });

  it("skips anchors when the local body differs from the last backend body", () => {
    const docBody = "# Heading\n";
    const view = documentOf("different body\n", [
      discussionOf(DISCUSSION_ID, anchorAt(7, 7)),
    ]);
    const decorations = buildDecorationSet(bodyToDoc(docBody), view, null).find();
    expect(
      decorations.filter((decoration) =>
        decorationSpec(decoration).kind.startsWith("discussion"),
      ),
    ).toHaveLength(0);
    const heading = decorations.find((decoration) => {
      const classes = classTokens(decorationSpec(decoration).classes);
      return (
        decorationSpec(decoration).kind === "markdown" &&
        classes.includes("md-heading")
      );
    });
    expect(heading).toBeDefined();
  });

  it("styles Markdown blocks and inline spans without changing text", () => {
    const body = "# Heading\n\n> quote\n- item\n```\ncode\n```\n**bold** and `code`\n";
    const doc = bodyToDoc(body);
    const decorations = buildDecorationSet(doc, documentOf(body, []), null).find();
    const markdown = decorations.filter(
      (decoration) => decorationSpec(decoration).kind === "markdown",
    );
    const classes = markdown.flatMap((decoration) =>
      classTokens(decorationSpec(decoration).classes),
    );
    expect(classes).toContain("md-h1");
    expect(classes).toContain("md-heading");
    expect(classes).toContain("md-blockquote");
    expect(classes).toContain("md-list-item");
    expect(classes).toContain("md-code-block");
    expect(classes).toContain("md-strong");
    expect(classes).toContain("md-inline-code");
    for (const decoration of decorations) {
      expect(decoration.from).toBeGreaterThanOrEqual(1);
      expect(decoration.to).toBeLessThanOrEqual(1 + body.length);
    }
  });

  it("positions source-mode proposals using discussion.anchor.marker_endpoint when proposal version endpoint is 0", () => {
    const body = "Hello brave world\n";
    const discussion = discussionOf(DISCUSSION_ID, anchorAt(11, 5), {
      occurrence: "0190a5e0-0000-7000-8000-0000000000c1",
      proposals: [
        proposalOf(
          PROPOSAL_ID,
          DISCUSSION_ID,
          "0190a5e0-0000-7000-8000-0000000000c1",
          anchorAt(0, 5),
          "bold",
        ),
        proposalOf(
          ACCEPTED_ID,
          DISCUSSION_ID,
          "0190a5e0-0000-7000-8000-0000000000ff",
          anchorAt(0, 5),
          "stale-occurrence",
        ),
      ],
    });
    const decorations = buildDecorationSet(
      bodyToDoc(body),
      documentOf(body, [discussion]),
      null,
    ).find();
    const suggestions = decorations.filter(
      (decoration) => decorationSpec(decoration).kind === "suggestion",
    );
    expect(suggestions).toHaveLength(1);
    expect(suggestions[0]?.from).toBe(7);
    expect(suggestions[0]?.to).toBe(12);
    const insWidgets = decorations.filter(
      (decoration) => decorationSpec(decoration).kind === "suggestion-ins",
    );
    expect(insWidgets).toHaveLength(1);
    expect(insWidgets[0]?.from).toBe(12);
  });

  it("renders live draft suggestion deletion and insertion decorations in source mode", () => {
    const body = "# Heading\n\nHello brave world\n";
    const start = body.indexOf("brave");
    const end = start + "brave".length;
    const decorations = buildDecorationSet(
      bodyToDoc(body),
      documentOf(body, []),
      null,
      { range: { start, end }, replacement: "bold" },
    ).find();
    const draftDel = decorations.filter(
      (decoration) => decorationSpec(decoration).kind === "draft-del",
    );
    const draftIns = decorations.filter(
      (decoration) => decorationSpec(decoration).kind === "draft-ins",
    );
    expect(draftDel).toHaveLength(1);
    expect(draftDel[0]?.from).toBe(1 + start);
    expect(draftDel[0]?.to).toBe(1 + end);
    expect(draftIns).toHaveLength(1);
    expect(draftIns[0]?.from).toBe(1 + end);
  });
});
