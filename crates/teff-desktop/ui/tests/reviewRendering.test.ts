import type { Node as ProseMirrorNode } from "prosemirror-model";
import type { Decoration } from "prosemirror-view";
import { describe, expect, it, vi } from "vitest";

import type { AnchorView } from "../src/api/types";
import {
  buildDecorationSet,
  buildRenderedDecorationSet,
  type DraftSuggestionPreview,
} from "../src/editor/decorations";
import { utf16OffsetToUtf8 } from "../src/editor/offsets";
import {
  buildRenderedSourceMap,
  parseRenderedMarkdown,
} from "../src/editor/rendered";
import {
  markdownCaretToRenderedOffset,
  renderedOffsetToMarkdownOffset,
  reviewMarkdownNodes,
  reviewMarkdownNodesWithCaret,
  safeReviewLink,
  type ReviewMarkdownNode,
  type ReviewElementNode,
} from "../src/editor/reviewMarkdown";
import { bodyToDoc } from "../src/editor/schema";
import { classTokens, decorationSpec } from "./decorationSpec";
import { anchorAt, discussionOf, documentOf, proposalOf } from "./fixtures";

const DISCUSSION_ID = "0190a5e0-0000-7000-8000-0000000000a1";
const PROPOSAL_ID = "0190a5e0-0000-7000-8000-0000000000f1";
const OCCURRENCE_ID = "0190a5e0-0000-7000-8000-0000000000c1";

function anchorForSpan(
  body: string,
  startUtf16: number,
  endUtf16: number,
): AnchorView {
  const start = utf16OffsetToUtf8(body, startUtf16);
  const end = utf16OffsetToUtf8(body, endUtf16);
  if (start === null || end === null) {
    throw new Error("range is not on UTF-8 boundaries");
  }
  return {
    marker_endpoint: end,
    byte_length: end - start,
    expected_sha1: "0".repeat(40),
  };
}

function findTextRange(
  doc: ProseMirrorNode,
  target: string,
  occurrence = 0,
): { from: number; to: number } {
  let seen = 0;
  let result: { from: number; to: number } | null = null;
  doc.descendants((node, pos) => {
    if (result !== null) return false;
    if (!node.isText) return true;
    const text = node.text ?? "";
    let index = text.indexOf(target);
    while (index !== -1) {
      if (seen === occurrence) {
        result = { from: pos + index, to: pos + index + target.length };
        return false;
      }
      seen += 1;
      index = text.indexOf(target, index + 1);
    }
    return true;
  });
  if (result === null) {
    throw new Error(`text ${JSON.stringify(target)} not found`);
  }
  return result;
}

class FakeNode {
  children: Array<FakeNode | string> = [];
  text: string | undefined;

  constructor(text?: string) {
    this.text = text;
  }

  get textContent(): string {
    if (this.text !== undefined) return this.text;
    return this.children
      .map((child) => (typeof child === "string" ? child : child.textContent))
      .join("");
  }

  appendChild(child: FakeNode | string): FakeNode | string {
    this.children.push(child);
    return child;
  }

  append(...children: Array<FakeNode | string>): void {
    this.children.push(...children);
  }
}

class FakeElement extends FakeNode {
  tagName: string;
  className = "";
  title = "";
  dataset: Record<string, string> = {};
  attributes: Record<string, string> = {};

  constructor(tagName: string) {
    super();
    this.tagName = tagName;
  }

  setAttribute(name: string, value: string): void {
    this.attributes[name] = value;
    if (name === "class") this.className = value;
  }
}

const fakeDocument = {
  createElement: (tag: string) => new FakeElement(tag),
  createTextNode: (text: string) => new FakeNode(text),
  createDocumentFragment: () => new FakeNode(),
};

function flattenDom(node: FakeNode | string): Array<FakeNode | string> {
  if (typeof node === "string") return [node];
  const result: Array<FakeNode | string> = [node];
  for (const child of node.children) {
    result.push(...flattenDom(child));
  }
  return result;
}

function widgetDom(decoration: Decoration): FakeElement {
  if (!("type" in decoration)) {
    throw new Error("decoration is not a widget");
  }
  const type: unknown = decoration.type;
  if (
    type === null ||
    typeof type !== "object" ||
    !("toDOM" in type) ||
    typeof type.toDOM !== "function"
  ) {
    throw new Error("decoration is not a widget");
  }
  const result: unknown = type.toDOM(null, () => 0);
  if (!(result instanceof FakeElement)) {
    throw new Error("widget did not return an element");
  }
  return result;
}

function widgetTagNames(dom: FakeElement): string[] {
  return flattenDom(dom)
    .filter((node): node is FakeElement => node instanceof FakeElement)
    .map((node) => node.tagName);
}

function collectElements(
  nodes: ReviewMarkdownNode[],
): ReviewElementNode[] {
  const elements: ReviewElementNode[] = [];
  for (const node of nodes) {
    if (node.kind !== "element") continue;
    elements.push(node);
    elements.push(...collectElements(node.children));
  }
  return elements;
}

function collectText(nodes: ReviewMarkdownNode[]): string {
  return nodes
    .map((node) =>
      node.kind === "text" ? node.text : collectText(node.children),
    )
    .join("");
}

describe("rendered syntax-only anchor mapping", () => {
  it("maps emphasis delimiters to the nearby rendered content and keeps the exact source target", () => {
    const source = "Before **brave** after\n";
    const doc = parseRenderedMarkdown(source);
    const map = buildRenderedSourceMap(source, doc);
    const brave = findTextRange(doc, "brave");
    const opening = source.indexOf("**");
    const closing = source.lastIndexOf("**");
    const spans: Array<[number, number]> = [
      [opening, opening + 2],
      [closing, closing + 2],
    ];
    for (const [start, end] of spans) {
      const anchor = anchorForSpan(source, start, end);
      const view = documentOf(source, [discussionOf(DISCUSSION_ID, anchor)]);
      const result = buildRenderedDecorationSet(doc, map, view, null);
      expect(result.unresolvedDiscussions).toEqual([]);
      const rendered = result.decorations
        .find()
        .find((decoration) => decorationSpec(decoration).kind === "discussion");
      expect(rendered?.from).toBe(brave.from);
      expect(rendered?.to).toBe(brave.to);
      expect(view.discussions[0]?.anchor).toEqual(anchor);

      const sourceDecoration = buildDecorationSet(
        bodyToDoc(source),
        view,
        null,
      )
        .find()
        .find(
          (decoration) => decorationSpec(decoration).kind === "discussion",
        );
      expect(sourceDecoration?.from).toBe(1 + start);
      expect(sourceDecoration?.to).toBe(1 + end);
    }
  });

  it("maps heading, list, and link syntax to their rendered content", () => {
    const source = "See [link](https://example.com) now\n\n# Heading\n\n- item\n";
    const doc = parseRenderedMarkdown(source);
    const map = buildRenderedSourceMap(source, doc);
    const linkStart = source.indexOf("(https://example.com)");
    const linkEnd = linkStart + "(https://example.com)".length;
    const headingStart = source.indexOf("# ");
    const listStart = source.indexOf("- ");
    const cases: Array<{ anchor: AnchorView; target: string }> = [
      {
        anchor: anchorForSpan(source, linkStart, linkEnd),
        target: "link",
      },
      {
        anchor: anchorForSpan(source, headingStart, headingStart + 2),
        target: "Heading",
      },
      {
        anchor: anchorForSpan(source, listStart, listStart + 2),
        target: "item",
      },
    ];
    for (const item of cases) {
      const expected = findTextRange(doc, item.target);
      const view = documentOf(source, [discussionOf(DISCUSSION_ID, item.anchor)]);
      const result = buildRenderedDecorationSet(doc, map, view, null);
      expect(result.unresolvedDiscussions).toEqual([]);
      const decoration = result.decorations
        .find()
        .find((entry) => decorationSpec(entry).kind === "discussion");
      expect(decoration?.from).toBe(expected.from);
      expect(decoration?.to).toBe(expected.to);
    }
  });

  it("resolves duplicate formatted phrases to the exact syntax occurrence", () => {
    const source = "Before **one** and **two** after\n";
    const doc = parseRenderedMarkdown(source);
    const map = buildRenderedSourceMap(source, doc);
    const second = source.indexOf("**two**");
    const anchor = anchorForSpan(source, second, second + 2);
    const expected = findTextRange(doc, "two");
    const view = documentOf(source, [discussionOf(DISCUSSION_ID, anchor)]);
    const result = buildRenderedDecorationSet(doc, map, view, null);
    expect(result.unresolvedDiscussions).toEqual([]);
    const decoration = result.decorations
      .find()
      .find((entry) => decorationSpec(entry).kind === "discussion");
    expect(decoration?.from).toBe(expected.from);
    expect(decoration?.to).toBe(expected.to);
    expect(findTextRange(doc, "one").from).not.toBe(decoration?.from);
  });

  it("renders a proposal anchored on syntax-only bytes at the nearby content", () => {
    const source = "Before **brave** after\n";
    const doc = parseRenderedMarkdown(source);
    const map = buildRenderedSourceMap(source, doc);
    const opening = source.indexOf("**");
    const anchor = anchorForSpan(source, opening, opening + 2);
    const brave = findTextRange(doc, "brave");
    const discussion = discussionOf(DISCUSSION_ID, anchor, {
      proposals: [
        proposalOf(
          PROPOSAL_ID,
          DISCUSSION_ID,
          OCCURRENCE_ID,
          anchor,
          "**bold**",
        ),
      ],
    });
    const view = documentOf(source, [discussion]);
    const result = buildRenderedDecorationSet(doc, map, view, null);
    expect(result.unresolvedDiscussions).toEqual([]);
    expect(result.unresolvedProposals).toEqual([]);
    const decorations = result.decorations.find();
    const suggestion = decorations.find(
      (entry) => decorationSpec(entry).kind === "suggestion",
    );
    expect(suggestion?.from).toBe(brave.from);
    expect(suggestion?.to).toBe(brave.to);
    const insertion = decorations.find(
      (entry) => decorationSpec(entry).kind === "suggestion-ins",
    );
    expect(insertion?.from).toBe(brave.to);
    expect(insertion?.to).toBe(brave.to);
  });

  it("pins syntax-only anchors that have no adjacent rendered content", () => {
    const source = "Above\n\n---\n\nBelow\n";
    const doc = parseRenderedMarkdown(source);
    const map = buildRenderedSourceMap(source, doc);
    const hrStart = source.indexOf("---");
    const anchors = [
      anchorForSpan(source, hrStart, hrStart + 3),
      anchorForSpan(source, 5, 7),
    ];
    for (const anchor of anchors) {
      const view = documentOf(source, [discussionOf(DISCUSSION_ID, anchor)]);
      const result = buildRenderedDecorationSet(doc, map, view, null);
      expect(result.unresolvedDiscussions).toEqual([]);
      const decorations = result.decorations
        .find()
        .filter((entry) => decorationSpec(entry).kind === "discussion");
      expect(decorations).toHaveLength(1);
      expect(decorations[0]?.from).toBe(decorations[0]?.to);
    }
  });

  it("pins image syntax anchors instead of highlighting adjacent text", () => {
    const source = "Before ![alt](https://tracker.example/x.png) after\n";
    const doc = parseRenderedMarkdown(source);
    const map = buildRenderedSourceMap(source, doc);
    const imageStart = source.indexOf("![");
    const imageEnd = source.indexOf(")", imageStart) + 1;
    const anchor = anchorForSpan(source, imageStart, imageEnd);
    const view = documentOf(source, [discussionOf(DISCUSSION_ID, anchor)]);
    const result = buildRenderedDecorationSet(doc, map, view, null);
    expect(result.unresolvedDiscussions).toEqual([]);
    const decorations = result.decorations
      .find()
      .filter((entry) => decorationSpec(entry).kind === "discussion");
    expect(decorations).toHaveLength(1);
    expect(decorations[0]?.from).toBe(decorations[0]?.to);
  });

  it("still reports anchors outside the current body as unresolved", () => {
    const source = "Above\n";
    const doc = parseRenderedMarkdown(source);
    const map = buildRenderedSourceMap(source, doc);
    const anchor = anchorAt(999, 2);
    const view = documentOf(source, [
      discussionOf(DISCUSSION_ID, anchor),
    ]);
    const result = buildRenderedDecorationSet(doc, map, view, null);
    expect(result.unresolvedDiscussions).toEqual([DISCUSSION_ID]);
  });
});

describe("draft suggestion suppression", () => {
  const source = "Hello brave world\n";
  const anchor = anchorAt(11, 5);

  function makeView() {
    return documentOf(source, [
      discussionOf(DISCUSSION_ID, anchor, {
        proposals: [
          proposalOf(
            PROPOSAL_ID,
            DISCUSSION_ID,
            OCCURRENCE_ID,
            anchor,
            "**bold**",
          ),
        ],
      }),
    ]);
  }

  it("suppresses saved proposal decorations for the discussion while a draft is shown", () => {
    const view = makeView();
    const draft: DraftSuggestionPreview = {
      range: { start: 6, end: 11 },
      replacement: "new",
      discussionId: DISCUSSION_ID,
      versionId: PROPOSAL_ID,
    };
    const sourceDecorations = buildDecorationSet(
      bodyToDoc(source),
      view,
      null,
      draft,
    ).find();
    expect(
      sourceDecorations.filter(
        (entry) => decorationSpec(entry).kind === "suggestion-ins",
      ),
    ).toHaveLength(0);
    expect(
      sourceDecorations.filter(
        (entry) => decorationSpec(entry).kind === "suggestion",
      ),
    ).toHaveLength(0);
    const sourceDraftIns = sourceDecorations.find(
      (entry) => decorationSpec(entry).kind === "draft-ins",
    );
    expect(sourceDraftIns).toBeDefined();
    expect(decorationSpec(sourceDraftIns!).discussionId).toBe(DISCUSSION_ID);
    expect(decorationSpec(sourceDraftIns!).proposalId).toBe(PROPOSAL_ID);
    const sourceDraftDel = sourceDecorations.find(
      (entry) => decorationSpec(entry).kind === "draft-del",
    );
    expect(decorationSpec(sourceDraftDel!).discussionId).toBe(DISCUSSION_ID);
    expect(decorationSpec(sourceDraftDel!).proposalId).toBe(PROPOSAL_ID);

    const doc = parseRenderedMarkdown(source);
    const map = buildRenderedSourceMap(source, doc);
    const rendered = buildRenderedDecorationSet(doc, map, view, null, draft);
    expect(rendered.unresolvedProposals).toEqual([]);
    const renderedDecorations = rendered.decorations.find();
    expect(
      renderedDecorations.filter(
        (entry) => decorationSpec(entry).kind === "suggestion-ins",
      ),
    ).toHaveLength(0);
    expect(
      renderedDecorations.filter(
        (entry) => decorationSpec(entry).kind === "suggestion",
      ),
    ).toHaveLength(0);
    const renderedDraftIns = renderedDecorations.find(
      (entry) => decorationSpec(entry).kind === "draft-ins",
    );
    expect(renderedDraftIns).toBeDefined();
    expect(decorationSpec(renderedDraftIns!).discussionId).toBe(DISCUSSION_ID);
    expect(decorationSpec(renderedDraftIns!).proposalId).toBe(PROPOSAL_ID);
  });

  it("keeps saved proposal decorations when the draft is not tied to the discussion", () => {
    const view = makeView();
    const draft: DraftSuggestionPreview = {
      range: { start: 0, end: 5 },
      replacement: "Hi",
    };
    const decorations = buildDecorationSet(
      bodyToDoc(source),
      view,
      null,
      draft,
    ).find();
    expect(
      decorations.some(
        (entry) => decorationSpec(entry).kind === "suggestion-ins",
      ),
    ).toBe(true);
  });

  it("renders draft markup and maps the caret into the formatted content", () => {
    vi.stubGlobal("document", fakeDocument);
    try {
      const view = documentOf(source, []);
      const draft: DraftSuggestionPreview = {
        range: { start: 6, end: 11 },
        replacement: "**bold**",
        caret: 4,
        discussionId: DISCUSSION_ID,
        versionId: PROPOSAL_ID,
      };
      const decorations = buildDecorationSet(
        bodyToDoc(source),
        view,
        null,
        draft,
      ).find();
      const draftIns = decorations.find(
        (entry) => decorationSpec(entry).kind === "draft-ins",
      );
      expect(draftIns).toBeDefined();
      const dom = widgetDom(draftIns!);
      expect(dom.className).toBe(
        "teff-suggestion teff-suggestion-ins teff-draft-ins",
      );
      expect(dom.dataset["discussionId"]).toBe(DISCUSSION_ID);
      expect(dom.dataset["proposalId"]).toBe(PROPOSAL_ID);
      expect(dom.textContent).toBe("bold");
      expect(widgetTagNames(dom)).toContain("strong");
      expect(dom.textContent).not.toContain("**");
      const strong = flattenDom(dom).find(
        (node): node is FakeElement =>
          node instanceof FakeElement && node.tagName === "strong",
      );
      expect(strong).toBeDefined();
      const caret = flattenDom(dom).find(
        (node): node is FakeElement =>
          node instanceof FakeElement && node.className === "teff-draft-caret",
      );
      expect(caret).toBeDefined();
      expect(
        strong?.children.map((child) =>
          typeof child === "string" ? child : child.textContent,
        ),
      ).toEqual(["bo", "", "ld"]);
      expect(strong?.children[1]).toBe(caret);
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it("keeps an empty draft caret widget without insertion markup", () => {
    vi.stubGlobal("document", fakeDocument);
    try {
      const view = documentOf(source, []);
      const draft: DraftSuggestionPreview = {
        range: { start: 6, end: 11 },
        replacement: "",
        discussionId: DISCUSSION_ID,
        versionId: PROPOSAL_ID,
      };
      const decorations = buildDecorationSet(
        bodyToDoc(source),
        view,
        null,
        draft,
      ).find();
      const draftIns = decorations.find(
        (entry) => decorationSpec(entry).kind === "draft-ins",
      );
      expect(draftIns).toBeDefined();
      const dom = widgetDom(draftIns!);
      expect(dom.className).toBe("teff-draft-caret");
      expect(dom.textContent).toBe("");
      expect(dom.dataset["discussionId"]).toBe(DISCUSSION_ID);
    } finally {
      vi.unstubAllGlobals();
    }
  });
});

describe("proposed formatting rendering", () => {
  it("renders saved insertion effects as formatted Markdown with existing classes and ids", () => {
    vi.stubGlobal("document", fakeDocument);
    try {
      const source = "Hello world\n";
      const anchor = anchorAt(11, 5);
      const discussion = discussionOf(DISCUSSION_ID, anchor, {
        proposals: [
          proposalOf(
            PROPOSAL_ID,
            DISCUSSION_ID,
            OCCURRENCE_ID,
            anchor,
            "**bold** and [site](https://example.com)",
          ),
        ],
      });
      const view = documentOf(source, [discussion]);
      const sourceDecorations = buildDecorationSet(
        bodyToDoc(source),
        view,
        null,
      ).find();
      const sourceIns = sourceDecorations.find(
        (entry) => decorationSpec(entry).kind === "suggestion-ins",
      );
      expect(sourceIns).toBeDefined();
      const sourceDom = widgetDom(sourceIns!);
      expect(classTokens(sourceDom.className)).toContain(
        "teff-suggestion-ins",
      );
      expect(sourceDom.dataset["discussionId"]).toBe(DISCUSSION_ID);
      expect(sourceDom.dataset["proposalId"]).toBe(PROPOSAL_ID);
      expect(sourceDom.textContent).toBe("bold and site");
      expect(widgetTagNames(sourceDom)).toContain("strong");
      expect(widgetTagNames(sourceDom)).toContain("a");

      const doc = parseRenderedMarkdown(source);
      const map = buildRenderedSourceMap(source, doc);
      const rendered = buildRenderedDecorationSet(doc, map, view, null);
      const renderedIns = rendered.decorations
        .find()
        .find((entry) => decorationSpec(entry).kind === "suggestion-ins");
      expect(renderedIns).toBeDefined();
      const renderedDom = widgetDom(renderedIns!);
      expect(renderedDom.dataset["discussionId"]).toBe(DISCUSSION_ID);
      expect(renderedDom.dataset["proposalId"]).toBe(PROPOSAL_ID);
      expect(renderedDom.textContent).toBe("bold and site");
      expect(widgetTagNames(renderedDom)).toContain("strong");
      expect(widgetTagNames(renderedDom)).toContain("a");
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it("does not create active remote images or unsafe links in proposed formatting", () => {
    vi.stubGlobal("document", fakeDocument);
    try {
      const source = "Hello world\n";
      const anchor = anchorAt(11, 5);
      const discussion = discussionOf(DISCUSSION_ID, anchor, {
        proposals: [
          proposalOf(
            PROPOSAL_ID,
            DISCUSSION_ID,
            OCCURRENCE_ID,
            anchor,
            "![alt](https://tracker.example/x.png) [bad](javascript:alert(1))",
          ),
        ],
      });
      const doc = parseRenderedMarkdown(source);
      const map = buildRenderedSourceMap(source, doc);
      const rendered = buildRenderedDecorationSet(
        doc,
        map,
        documentOf(source, [discussion]),
        null,
      );
      const ins = rendered.decorations
        .find()
        .find((entry) => decorationSpec(entry).kind === "suggestion-ins");
      expect(ins).toBeDefined();
      const dom = widgetDom(ins!);
      expect(widgetTagNames(dom)).not.toContain("img");
      expect(widgetTagNames(dom)).not.toContain("script");
      expect(dom.textContent).toContain("[Image: alt]");
      expect(dom.textContent).not.toContain("https://tracker.example");
      const anchors = flattenDom(dom).filter(
        (node): node is FakeElement =>
          node instanceof FakeElement && node.tagName === "a",
      );
      expect(anchors).toHaveLength(0);
    } finally {
      vi.unstubAllGlobals();
    }
  });
});

describe("review Markdown helper", () => {
  it("renders formatting as semantic elements instead of raw syntax", () => {
    const nodes = reviewMarkdownNodes(
      "**bold** *em* ~~del~~ `code` [site](https://example.com)",
    );
    const tags = collectElements(nodes).map((node) => node.tag);
    expect(tags).toContain("strong");
    expect(tags).toContain("em");
    expect(tags).toContain("s");
    expect(tags).toContain("code");
    expect(tags).toContain("a");
    expect(collectText(nodes)).toBe("bold em del code site");
  });

  it("escapes raw HTML and blocks unsafe links", () => {
    const nodes = reviewMarkdownNodes(
      "<script>alert(1)</script> [bad](javascript:alert(1)) [ok](https://example.com)",
    );
    const elements = collectElements(nodes);
    expect(elements.map((node) => node.tag)).not.toContain("script");
    expect(collectText(nodes)).toContain("<script>alert(1)</script>");
    expect(
      elements.some((node) => (node.attrs["href"] ?? "").startsWith("javascript:")),
    ).toBe(false);
    const anchors = elements.filter((node) => node.tag === "a");
    expect(anchors).toHaveLength(1);
    expect(anchors[0]?.attrs["href"]).toBe("https://example.com");
    expect(anchors[0]?.attrs["target"]).toBe("_blank");
    expect(anchors[0]?.attrs["rel"]).toContain("noopener");
  });

  it("renders remote images as inert text placeholders", () => {
    const nodes = reviewMarkdownNodes(
      "before ![diagram](https://tracker.example/x.png) after",
    );
    const flat = JSON.stringify(nodes);
    expect(flat).not.toContain("tracker.example");
    expect(flat).toContain("[Image: diagram]");
    const tags = collectElements(nodes).map((node) => node.tag);
    expect(tags).toContain("span");
    expect(tags).not.toContain("img");
  });

  it("blocks unsafe link schemes while allowing safe and relative links", () => {
    expect(safeReviewLink("javascript:alert(1)")).toBeNull();
    expect(safeReviewLink("  java\nscript:alert(1)")).toBeNull();
    expect(safeReviewLink("data:text/html,<script>")).toBeNull();
    expect(safeReviewLink("vbscript:msgbox(1)")).toBeNull();
    expect(safeReviewLink("file:///etc/passwd")).toBeNull();
    expect(safeReviewLink("https://example.com/a?b=1")).toBe(
      "https://example.com/a?b=1",
    );
    expect(safeReviewLink("mailto:review@example.com")).toBe(
      "mailto:review@example.com",
    );
    expect(safeReviewLink("/relative/path")).toBe("/relative/path");
    expect(safeReviewLink("#section")).toBe("#section");
  });

  it("renders inline mode without block wrappers", () => {
    const nodes = reviewMarkdownNodes("**bold**\n\n- item", { inline: true });
    const tags = collectElements(nodes).map((node) => node.tag);
    expect(tags).not.toContain("p");
    expect(tags).not.toContain("ul");
    expect(tags).not.toContain("li");
    expect(tags).toContain("strong");
  });

  it("maps raw caret offsets into rendered text and back", () => {
    expect(markdownCaretToRenderedOffset("hello", 0)).toBe(0);
    expect(markdownCaretToRenderedOffset("hello", 2)).toBe(2);
    expect(markdownCaretToRenderedOffset("hello", 5)).toBe(5);
    expect(renderedOffsetToMarkdownOffset("hello", 2)).toBe(2);

    const text = "**bold** after";
    expect(markdownCaretToRenderedOffset(text, 0)).toBe(0);
    expect(markdownCaretToRenderedOffset(text, 2)).toBe(0);
    expect(markdownCaretToRenderedOffset(text, 4)).toBe(2);
    expect(markdownCaretToRenderedOffset(text, 6)).toBe(4);
    expect(markdownCaretToRenderedOffset(text, 8)).toBe(4);
    expect(markdownCaretToRenderedOffset(text, 9)).toBe(5);
    expect(markdownCaretToRenderedOffset(text, text.length)).toBe(10);
    expect(renderedOffsetToMarkdownOffset(text, 0)).toBe(2);
    expect(renderedOffsetToMarkdownOffset(text, 2)).toBe(4);
    expect(renderedOffsetToMarkdownOffset(text, 4)).toBe(6);
    expect(renderedOffsetToMarkdownOffset(text, 5)).toBe(9);
    expect(renderedOffsetToMarkdownOffset(text, 10)).toBe(text.length);
    for (let renderedOffset = 0; renderedOffset <= 10; renderedOffset += 1) {
      const rawOffset = renderedOffsetToMarkdownOffset(text, renderedOffset);
      expect(markdownCaretToRenderedOffset(text, rawOffset)).toBe(
        renderedOffset,
      );
    }
  });

  it("places the draft caret inside formatted text and snaps syntax offsets", () => {
    const nodes = reviewMarkdownNodesWithCaret(
      "**bold**",
      4,
      { class: "teff-draft-caret" },
      { inline: true },
    );
    expect(nodes).toHaveLength(1);
    const strong = nodes[0];
    expect(strong?.kind).toBe("element");
    if (strong?.kind === "element") {
      expect(strong.tag).toBe("strong");
      expect(strong.children.map((node) => node.kind)).toEqual([
        "text",
        "element",
        "text",
      ]);
      expect(strong.children[0]?.kind).toBe("text");
      if (strong.children[0]?.kind === "text") {
        expect(strong.children[0].text).toBe("bo");
      }
      const caret = strong.children[1];
      expect(caret?.kind).toBe("element");
      if (caret?.kind === "element") {
        expect(caret.attrs["class"]).toBe("teff-draft-caret");
      }
      if (strong.children[2]?.kind === "text") {
        expect(strong.children[2].text).toBe("ld");
      }
    }
    expect(collectText(nodes)).toBe("bold");
  });
});
