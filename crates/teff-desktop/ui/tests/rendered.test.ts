import type { Node as ProseMirrorNode } from "prosemirror-model";
import { setBlockType, toggleMark } from "prosemirror-commands";
import { wrapInList } from "prosemirror-schema-list";
import { EditorState, TextSelection } from "prosemirror-state";
import * as fc from "fast-check";
import { describe, expect, it } from "vitest";

import type { AnchorView, BodyEdit } from "../src/api/types";
import { createDemoBackend } from "../src/api/demoBackend";
import { buildDecorationSet, buildRenderedDecorationSet } from "../src/editor/decorations";
import { computeBodyEdits } from "../src/editor/edits";
import {
  RENDERED_SCHEMA,
  buildRenderedSourceMap,
  convertRenderedChange,
  parseRenderedMarkdown,
  renderedSelectionToBytes,
  resolveAnchorInRendered,
  serializeRenderedMarkdown,
} from "../src/editor/rendered";
import { bodyToDoc, docToBody } from "../src/editor/schema";
import { decodeUtf8, encodeUtf8, utf16OffsetToUtf8 } from "../src/editor/offsets";
import { decorationSpec } from "./decorationSpec";
import { discussionOf, documentOf, proposalOf } from "./fixtures";

const DISCUSSION_ID = "0190a5e0-0000-7000-8000-0000000000a1";
const PROPOSAL_ID = "0190a5e0-0000-7000-8000-0000000000f1";
const OCCURRENCE_ID = "0190a5e0-0000-7000-8000-0000000000c1";

const unicodeFragment = fc.constantFrom("a", "😀", "e\u0301", "漢");
const unicodeText = fc
  .array(unicodeFragment, { minLength: 1, maxLength: 12 })
  .map((parts) => parts.join(""));
const multilineUnicodeText = fc
  .array(unicodeText, { minLength: 1, maxLength: 4 })
  .map((parts) => parts.join("\n\n"));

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

function anchorForSourceRange(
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

function anchorForText(body: string, target: string, occurrence = 0): AnchorView {
  let index = -1;
  let from = 0;
  for (let count = 0; count <= occurrence; count += 1) {
    index = body.indexOf(target, from);
    if (index === -1) throw new Error(`source text ${target} not found`);
    from = index + 1;
  }
  return anchorForSourceRange(body, index, index + target.length);
}

function applyBodyEdits(body: string, edits: BodyEdit[]): string {
  const bytes = encodeUtf8(body);
  const out: number[] = [];
  let cursor = 0;
  for (const edit of edits) {
    expect(edit.start).toBeGreaterThanOrEqual(cursor);
    expect(edit.end).toBeGreaterThanOrEqual(edit.start);
    for (let index = cursor; index < edit.start; index += 1) {
      out.push(bytes[index]!);
    }
    out.push(...edit.replacement);
    cursor = edit.end;
  }
  for (let index = cursor; index < bytes.length; index += 1) {
    out.push(bytes[index]!);
  }
  return decodeUtf8(Uint8Array.from(out));
}

function replaceRenderedText(
  body: string,
  target: string,
  replacement: string,
  occurrence = 0,
): { oldDoc: ProseMirrorNode; newDoc: ProseMirrorNode } {
  const oldDoc = parseRenderedMarkdown(body);
  const range = findTextRange(oldDoc, target, occurrence);
  const state = EditorState.create({ doc: oldDoc });
  const next = state.apply(
    state.tr.insertText(replacement, range.from, range.to),
  );
  return { oldDoc, newDoc: next.doc };
}

function selectedSourceSlice(body: string, anchor: AnchorView): string {
  const bytes = encodeUtf8(body);
  const end = anchor.marker_endpoint;
  const start = end - anchor.byte_length;
  return decodeUtf8(bytes.slice(start, end));
}

describe("rendered Markdown schema, parser, and serializer", () => {
  const sample = [
    "# Heading One",
    "",
    "## Heading Two",
    "",
    "- bullet one",
    "- bullet **strong** and *em*",
    "",
    "1. ordered one",
    "2. ordered two",
    "",
    "See [link text](https://example.com \"Title\") and `inline code`.",
    "",
    "```js",
    "const value = 1;",
    "```",
    "",
    "> quoted **text**",
    "",
  ].join("\n");

  it("parses headings, lists, emphasis, links, and code blocks", () => {
    const doc = parseRenderedMarkdown(sample);
    const blockTypes = doc.content.content.map((node) => node.type.name);
    expect(blockTypes).toContain("heading");
    expect(blockTypes).toContain("bullet_list");
    expect(blockTypes).toContain("ordered_list");
    expect(blockTypes).toContain("code_block");
    expect(blockTypes).toContain("blockquote");

    const headings = doc.content.content.filter(
      (node) => node.type.name === "heading",
    );
    expect(headings.map((heading) => heading.attrs["level"])).toEqual([1, 2]);
    expect(findTextRange(doc, "strong")).toBeTruthy();

    const marks = new Set<string>();
    doc.descendants((node) => {
      for (const mark of node.marks) {
        marks.add(mark.type.name);
        if (mark.type.name === "link") {
          expect(mark.attrs["href"]).toBe("https://example.com");
        }
      }
      return true;
    });
    expect(marks).toEqual(new Set(["strong", "em", "link", "code"]));

    const codeBlock = doc.content.content.find(
      (node) => node.type.name === "code_block",
    );
    expect(codeBlock?.attrs["params"]).toBe("js");
    expect(codeBlock?.textContent).toBe("const value = 1;");
  });

  it("round-trips rendered documents through the Markdown serializer", () => {
    const doc = parseRenderedMarkdown(sample);
    const serialized = serializeRenderedMarkdown(doc);
    expect(serialized).toContain("# Heading One");
    expect(serialized).toContain("**strong**");
    expect(serialized).toContain("[link text](https://example.com \"Title\")");
    expect(serialized).toContain("```js");
    expect(serialized).toContain("> quoted **text**");
    const reparsed = parseRenderedMarkdown(serialized);
    expect(reparsed.eq(doc)).toBe(true);
    expect(serializeRenderedMarkdown(reparsed)).toBe(serialized);
  });
});

describe("rendered source mapping and decorations", () => {
  const body = [
    "# Heading **bold** [link](https://example.com)",
    "",
    "- item one",
    "",
    "```js",
    "code line",
    "```",
    "",
    "> quote",
    "",
  ].join("\n");

  it("maps rendered selections to exact UTF-8 source byte ranges", () => {
    const doc = parseRenderedMarkdown(body);
    const map = buildRenderedSourceMap(body, doc);
    expect(map.complete).toBe(true);
    const expectations: Array<[string, string]> = [
      ["Heading", "Heading"],
      ["bold", "bold"],
      ["link", "link"],
      ["item", "item"],
      ["code line", "code line"],
      ["quote", "quote"],
    ];
    for (const [renderedText, sourceText] of expectations) {
      const range = findTextRange(doc, renderedText);
      const bytes = renderedSelectionToBytes(map, range.from, range.to);
      expect(bytes).not.toBeNull();
      const bytesSlice = encodeUtf8(body).slice(bytes!.start, bytes!.end);
      expect(decodeUtf8(bytesSlice)).toBe(sourceText);
    }
  });

  it("turns rendered selections into comment anchors and rendered decorations", () => {
    const source = "# Review heading\n\n- list item\n\n> quote\n";
    const doc = parseRenderedMarkdown(source);
    const map = buildRenderedSourceMap(source, doc);
    for (const target of ["heading", "item", "quote"]) {
      const range = findTextRange(doc, target);
      const bytes = renderedSelectionToBytes(map, range.from, range.to);
      expect(bytes).not.toBeNull();
      const startUtf16 = decodeUtf8(
        encodeUtf8(source).slice(0, bytes!.start),
      ).length;
      const endUtf16 = decodeUtf8(
        encodeUtf8(source).slice(0, bytes!.end),
      ).length;
      const anchor = anchorForSourceRange(source, startUtf16, endUtf16);
      const resolution = resolveAnchorInRendered(map, anchor);
      expect(resolution.status).toBe("resolved");
      if (resolution.status === "resolved") {
        expect(resolution.from).toBe(range.from);
        expect(resolution.to).toBe(range.to);
        const discussion = discussionOf(DISCUSSION_ID, anchor);
        const result = buildRenderedDecorationSet(
          doc,
          map,
          documentOf(source, [discussion]),
          null,
        );
        expect(result.unresolvedDiscussions).toEqual([]);
        const decoration = result.decorations
          .find()
          .find(
            (item) => decorationSpec(item).kind === "discussion",
          );
        expect(decoration?.from).toBe(range.from);
        expect(decoration?.to).toBe(range.to);
      }
    }
  });

  it("renders discussion and proposal decorations at rendered positions", () => {
    const source = "Before **brave** after\n";
    const doc = parseRenderedMarkdown(source);
    const map = buildRenderedSourceMap(source, doc);
    const anchor = anchorForText(source, "brave");
    const braveRange = findTextRange(doc, "brave");
    const discussion = discussionOf(DISCUSSION_ID, anchor, {
      proposals: [
        proposalOf(
          PROPOSAL_ID,
          DISCUSSION_ID,
          OCCURRENCE_ID,
          anchor,
          "bold",
        ),
      ],
    });
    const view = documentOf(source, [discussion]);
    const result = buildRenderedDecorationSet(doc, map, view, null);
    expect(result.unresolvedDiscussions).toEqual([]);
    expect(result.unresolvedProposals).toEqual([]);
    const decorations = result.decorations.find();
    // Active pending suggestions render inline strikethrough + green insertion
    // directly without duplicating a separate comment highlight or inline pin.
    const suggestion = decorations.find(
      (decoration) => decorationSpec(decoration).kind === "suggestion",
    );
    expect(suggestion?.from).toBe(braveRange.from);
    expect(suggestion?.to).toBe(braveRange.to);
    const suggestionIns = decorations.find(
      (decoration) => decorationSpec(decoration).kind === "suggestion-ins",
    );
    expect(suggestionIns?.from).toBe(braveRange.to);
    expect(suggestionIns?.to).toBe(braveRange.to);
  });

  it("maps a rendered selection across emphasis markup to a source anchor", () => {
    const source = "Before **brave** after\n";
    const doc = parseRenderedMarkdown(source);
    const map = buildRenderedSourceMap(source, doc);
    const from = findTextRange(doc, "brave").from;
    const to = findTextRange(doc, "brave").to;
    const bytes = renderedSelectionToBytes(map, from, to);
    expect(bytes).not.toBeNull();
    const selected = decodeUtf8(
      encodeUtf8(source).slice(bytes!.start, bytes!.end),
    );
    expect(selected).toBe("brave");
    const anchor = anchorForSourceRange(source, 9, 14);
    const resolution = resolveAnchorInRendered(map, anchor);
    expect(resolution.status).toBe("resolved");
    if (resolution.status === "resolved") {
      expect(resolution.from).toBe(from);
      expect(resolution.to).toBe(to);
    }
  });

  it("resolves duplicate-text anchors to their exact byte occurrence in rendered view", () => {
    const source = "same word and same word\n";
    const doc = parseRenderedMarkdown(source);
    const map = buildRenderedSourceMap(source, doc);
    const firstAnchor = anchorForText(source, "same", 0);
    const secondAnchor = anchorForText(source, "same", 1);
    const firstRes = resolveAnchorInRendered(map, firstAnchor);
    const secondRes = resolveAnchorInRendered(map, secondAnchor);
    expect(firstRes.status).toBe("resolved");
    expect(secondRes.status).toBe("resolved");
    if (firstRes.status === "resolved" && secondRes.status === "resolved") {
      expect(firstRes.from).toBe(1);
      expect(firstRes.to).toBe(5);
      expect(secondRes.from).toBe(15);
      expect(secondRes.to).toBe(19);
    }

    const discussion = discussionOf(DISCUSSION_ID, secondAnchor, {
      proposals: [
        proposalOf(
          PROPOSAL_ID,
          DISCUSSION_ID,
          OCCURRENCE_ID,
          secondAnchor,
          "replacement",
        ),
      ],
    });
    const view = documentOf(source, [discussion]);
    const rendered = buildRenderedDecorationSet(doc, map, view, null);
    expect(rendered.unresolvedDiscussions).toEqual([]);
    expect(rendered.unresolvedProposals).toEqual([]);
    const suggestion = rendered.decorations
      .find()
      .find((decoration) => decorationSpec(decoration).kind === "suggestion");
    expect(suggestion?.from).toBe(15);
    expect(suggestion?.to).toBe(19);

    // Source mode still maps the exact byte range and shows the anchor.
    const sourceDecorations = buildDecorationSet(
      bodyToDoc(source),
      view,
      null,
    ).find();
    const sourceDiscussion = sourceDecorations.find(
      (decoration) => decorationSpec(decoration).kind === "discussion",
    );
    expect(sourceDiscussion?.from).toBe(15);
    expect(sourceDiscussion?.to).toBe(19);

    // Anchors pointing exclusively to raw Markdown syntax remain unmapped.
    const rawSyntaxAnchor = anchorForSourceRange("**bold**\n", 0, 2);
    const boldMap = buildRenderedSourceMap(
      "**bold**\n",
      parseRenderedMarkdown("**bold**\n"),
    );
    expect(resolveAnchorInRendered(boldMap, rawSyntaxAnchor).status).toBe(
      "unresolved",
    );
    expect(selectedSourceSlice(source, secondAnchor)).toBe("same");
  });

  it("supports GFM strikethrough, task lists, and tables with round-trip serialization", () => {
    const gfm = [
      "# Project Plan",
      "",
      "~~legacy~~ **modern**",
      "",
      "* [x] Finish core",
      "* [ ] Polish UI",
      "",
      "| Area | Status |",
      "| --- | --- |",
      "| Editor | Ready |",
      "",
    ].join("\n");
    const doc = parseRenderedMarkdown(gfm);
    const serialized = serializeRenderedMarkdown(doc);
    expect(serialized).toContain("~~legacy~~");
    expect(serialized).toContain("[x] Finish core");
    expect(serialized).toContain("[ ] Polish UI");
    expect(serialized).toContain("| Area | Status |");
    expect(serialized).toContain("| Editor | Ready |");
    const reparsed = parseRenderedMarkdown(serialized);
    expect(reparsed.eq(doc)).toBe(true);
  });
});

describe("rendered transactions to source-preserving body edits", () => {
  const cases: Array<{
    name: string;
    body: string;
    target: string;
    replacement: string;
    expected: string;
  }> = [
    {
      name: "paragraph insertion",
      body: "Hello world\n",
      target: "Hello",
      replacement: "Hello!",
      expected: "Hello! world\n",
    },
    {
      name: "heading edit",
      body: "# Head\n\nBody\n",
      target: "Head",
      replacement: "Heading",
      expected: "# Heading\n\nBody\n",
    },
    {
      name: "list item edit keeps bullet style",
      body: "- item one\n- item two\n",
      target: "one",
      replacement: "ONE",
      expected: "- item ONE\n- item two\n",
    },
    {
      name: "emphasis edit keeps underscore markers",
      body: "This is _em_ and **strong**.\n",
      target: "em",
      replacement: "EM",
      expected: "This is _EM_ and **strong**.\n",
    },
    {
      name: "link text replacement without marks falls back cleanly",
      body: "See [docs](https://example.com) now\n",
      target: "docs",
      replacement: "guide",
      expected: "See guide now\n",
    },
    {
      name: "code block edit keeps fences and raw characters",
      body: "```js\nconst x = 1;\n```\n",
      target: "1",
      replacement: "*",
      expected: "```js\nconst x = *;\n```\n",
    },
  ];

  for (const testCase of cases) {
    it(`converts a rendered ${testCase.name} into ordered localized edits`, () => {
      const { oldDoc, newDoc } = replaceRenderedText(
        testCase.body,
        testCase.target,
        testCase.replacement,
      );
      const change = convertRenderedChange(oldDoc, newDoc, testCase.body);
      expect(change).not.toBeNull();
      expect(change!.edits.length).toBeGreaterThan(0);
      expect(change!.body).toBe(testCase.expected);
      expect(applyBodyEdits(testCase.body, change!.edits)).toBe(
        testCase.expected,
      );
      const reparsed = parseRenderedMarkdown(change!.body);
      expect(reparsed.eq(newDoc)).toBe(true);
      expect(
        serializeRenderedMarkdown(parseRenderedMarkdown(change!.body)),
      ).toBe(serializeRenderedMarkdown(newDoc));
      for (let index = 0; index < change!.edits.length; index += 1) {
        const edit = change!.edits[index]!;
        expect(edit.end).toBeGreaterThanOrEqual(edit.start);
        if (index > 0) {
          expect(edit.start).toBeGreaterThanOrEqual(
            change!.edits[index - 1]!.end,
          );
        }
      }
    });
  }

  it("inserts text inside a link label while preserving the link URL", () => {
    const body = "See [docs](https://example.com) now\n";
    const oldDoc = parseRenderedMarkdown(body);
    const range = findTextRange(oldDoc, "docs");
    const state = EditorState.create({ doc: oldDoc });
    const inside = range.to - 1;
    const next = state.apply(state.tr.insertText("s", inside, inside));
    const change = convertRenderedChange(oldDoc, next.doc, body);
    expect(change).not.toBeNull();
    expect(change!.body).toBe("See [docss](https://example.com) now\n");
    expect(applyBodyEdits(body, change!.edits)).toBe(
      "See [docss](https://example.com) now\n",
    );
    expect(parseRenderedMarkdown(change!.body).eq(next.doc)).toBe(true);
    const linkRange = findTextRange(next.doc, "docss");
    expect(next.doc.nodeAt(linkRange.from)?.marks.map((mark) => mark.type.name)).toEqual([
      "link",
    ]);
  });

  it("localizes edits so existing discussion marker offsets stay untouched", () => {
    const body = "Keep this and that\n";
    const markerOffset = utf16OffsetToUtf8(body, "Keep this".length)!;
    const { oldDoc, newDoc } = replaceRenderedText(body, "that", "THAT");
    const change = convertRenderedChange(oldDoc, newDoc, body);
    expect(change).not.toBeNull();
    expect(change!.body).toBe("Keep this and THAT\n");
    expect(change!.edits).toHaveLength(1);
    const edit = change!.edits[0]!;
    expect(edit.start).toBeGreaterThan(markerOffset);
  });

  it("produces no edits and no body change for no-op rendered transactions", () => {
    const body = "- item one\n\n# Heading\n";
    const doc = parseRenderedMarkdown(body);
    const state = EditorState.create({ doc });
    const selectionTransaction = state.tr.setSelection(
      TextSelection.create(doc, 2, 6),
    );
    expect(selectionTransaction.docChanged).toBe(false);
    const selectionOnly = state.apply(selectionTransaction);
    expect(convertRenderedChange(doc, selectionOnly.doc, body)).toEqual({
      body,
      edits: [],
    });
    expect(convertRenderedChange(doc, doc, body)).toEqual({
      body,
      edits: [],
    });
    const metaTransaction = state.tr.setMeta("teffRemote", false);
    expect(metaTransaction.docChanged).toBe(false);
    const metaOnly = state.apply(metaTransaction);
    expect(convertRenderedChange(doc, metaOnly.doc, body)).toEqual({
      body,
      edits: [],
    });
  });

  it("converts bold, heading, and list formatting commands back to Markdown", () => {
    const body = "Hello brave world\n";
    const oldDoc = parseRenderedMarkdown(body);
    const brave = findTextRange(oldDoc, "brave");
    const strongState = EditorState.create({
      doc: oldDoc,
      selection: TextSelection.create(oldDoc, brave.from, brave.to),
    });
    const strongCommand = toggleMark(RENDERED_SCHEMA.marks.strong!);
    let boldDoc: EditorState | null = null;
    strongCommand(strongState, (transaction) => {
      boldDoc = strongState.apply(transaction);
    });
    expect(boldDoc).not.toBeNull();
    const boldChange = convertRenderedChange(
      oldDoc,
      boldDoc!.doc,
      body,
    );
    expect(boldChange).not.toBeNull();
    expect(boldChange!.body).toBe("Hello **brave** world\n");
    expect(parseRenderedMarkdown(boldChange!.body).eq(boldDoc!.doc)).toBe(true);

    const styledBody = "Hello **brave** world\n";
    const styledDoc = parseRenderedMarkdown(styledBody);
    const styledRange = findTextRange(styledDoc, "brave");
    const unstyledState = EditorState.create({
      doc: styledDoc,
      selection: TextSelection.create(styledDoc, styledRange.from, styledRange.to),
    });
    let plainDoc: EditorState | null = null;
    strongCommand(unstyledState, (transaction) => {
      plainDoc = unstyledState.apply(transaction);
    });
    expect(plainDoc).not.toBeNull();
    const plainChange = convertRenderedChange(
      styledDoc,
      plainDoc!.doc,
      styledBody,
    );
    expect(plainChange).not.toBeNull();
    expect(plainChange!.body).toBe("Hello brave world\n");
    expect(parseRenderedMarkdown(plainChange!.body).eq(plainDoc!.doc)).toBe(true);

    const headingBody = "Title\n";
    const headingOld = parseRenderedMarkdown(headingBody);
    const headingState = EditorState.create({ doc: headingOld });
    const headingType = RENDERED_SCHEMA.nodes.heading!;
    let headingDoc: EditorState | null = null;
    setBlockType(headingType, { level: 1 })(
      headingState,
      (transaction) => {
        headingDoc = headingState.apply(transaction);
      },
    );
    expect(headingDoc).not.toBeNull();
    const headingChange = convertRenderedChange(
      headingOld,
      headingDoc!.doc,
      headingBody,
    );
    expect(headingChange).not.toBeNull();
    expect(headingChange!.body).toBe("# Title\n");
    expect(parseRenderedMarkdown(headingChange!.body).eq(headingDoc!.doc)).toBe(
      true,
    );

    const listBody = "item\n";
    const listOld = parseRenderedMarkdown(listBody);
    const listState = EditorState.create({ doc: listOld });
    let listDoc: EditorState | null = null;
    wrapInList(RENDERED_SCHEMA.nodes.bullet_list!)(listState, (transaction) => {
      listDoc = listState.apply(transaction);
    });
    expect(listDoc).not.toBeNull();
    const listChange = convertRenderedChange(
      listOld,
      listDoc!.doc,
      listBody,
    );
    expect(listChange).not.toBeNull();
    expect(
      serializeRenderedMarkdown(parseRenderedMarkdown(listChange!.body)),
    ).toBe(serializeRenderedMarkdown(listDoc!.doc));
    expect(listChange!.body).toContain("item");
    expect(listChange!.body).toMatch(/^[*+-] item\n$/);
  });

  it("splits a rendered paragraph through the block fallback and preserves the trailing newline", () => {
    const body = "FirstSecond\n";
    const oldDoc = parseRenderedMarkdown(body);
    const state = EditorState.create({ doc: oldDoc });
    const split = state.apply(state.tr.split(6));
    expect(split.doc.childCount).toBe(2);
    const change = convertRenderedChange(oldDoc, split.doc, body);
    expect(change).not.toBeNull();
    expect(change!.body).toBe("First\n\nSecond\n");
    expect(applyBodyEdits(body, change!.edits)).toBe("First\n\nSecond\n");
    expect(parseRenderedMarkdown(change!.body).eq(split.doc)).toBe(true);
  });
});

describe("source-mode byte preservation alongside rendered mode", () => {
  it("keeps the exact source body through source schema round-trips and no-op transactions", () => {
    const body = "# Title\r\n\r\n- item  *em*  \r\n[t](u)\n  trailing  ";
    expect(docToBody(bodyToDoc(body))).toBe(body);
    expect(computeBodyEdits(body, docToBody(bodyToDoc(body)))).toEqual([]);
    const sourceState = EditorState.create({ doc: bodyToDoc(body) });
    const noOpTransaction = sourceState.tr.setSelection(
      TextSelection.create(sourceState.doc, 3, 8),
    );
    expect(noOpTransaction.docChanged).toBe(false);
    const noOp = sourceState.apply(noOpTransaction);
    expect(docToBody(noOp.doc)).toBe(body);
  });

  it("edits source mode by exact byte offsets without normalizing surrounding Markdown", () => {
    const body = "# Title\r\n\r\n- item  *em*  \r\n[t](u)\n  trailing  ";
    const state = EditorState.create({ doc: bodyToDoc(body) });
    const range = findTextRange(state.doc, "Title");
    const next = state.apply(
      state.tr.insertText("TITLE", range.from, range.to),
    );
    const nextBody = docToBody(next.doc);
    expect(nextBody).toBe(
      "# TITLE\r\n\r\n- item  *em*  \r\n[t](u)\n  trailing  ",
    );
    expect(computeBodyEdits(body, nextBody)).toEqual([
      { start: 3, end: 7, replacement: Array.from(encodeUtf8("ITLE")) },
    ]);
  });

  it("does not rewrite source bytes while parsing or mapping rendered mode", () => {
    const body = "- item one\n- item two\n";
    const doc = parseRenderedMarkdown(body);
    const map = buildRenderedSourceMap(body, doc);
    expect(map.body).toBe(body);
    expect(convertRenderedChange(doc, doc, body)).toEqual({
      body,
      edits: [],
    });
    // The serializer canonicalizes bullets to '*', but source bytes stay exact
    // until a rendered edit is actually committed.
    expect(serializeRenderedMarkdown(doc)).toContain("* item one");
    expect(body).toContain("- item one");
  });
});

// Keep schema export exercised in tests for consumers switching on the rendered schema.
describe("rendered schema export", () => {
  it("exposes CommonMark nodes and marks", () => {
    expect(RENDERED_SCHEMA.nodes.heading).toBeDefined();
    expect(RENDERED_SCHEMA.marks.strong).toBeDefined();
  });
});

describe("rendered generated Unicode properties", () => {
  it("round-trips multibyte Markdown through parse, serialize, and reparse", async () => {
    await fc.assert(
      fc.property(multilineUnicodeText, (body) => {
        const doc = parseRenderedMarkdown(body);
        const serialized = serializeRenderedMarkdown(doc);
        const reparsed = parseRenderedMarkdown(serialized);
        expect(reparsed.eq(doc)).toBe(true);
        expect(serializeRenderedMarkdown(reparsed)).toBe(serialized);
      }),
    );
  });

  it("reconstructs generated body edits without corrupting multibyte text", async () => {
    await fc.assert(
      fc.property(
        fc.tuple(multilineUnicodeText, multilineUnicodeText),
        ([oldBody, newBody]) => {
          const edits = computeBodyEdits(oldBody, newBody);
          expect(applyBodyEdits(oldBody, edits)).toBe(newBody);
        },
      ),
    );
  });

  it("rejects generated UTF-16 offsets inside surrogate pairs", async () => {
    await fc.assert(
      fc.property(
        fc.tuple(
          multilineUnicodeText,
          fc.constantFrom("😀", "🚀", "🧪"),
          multilineUnicodeText,
        ),
        ([before, emoji, after]) => {
          const body = before + emoji + after;
          expect(utf16OffsetToUtf8(body, before.length + 1)).toBeNull();
          const start = utf16OffsetToUtf8(body, before.length);
          const end = utf16OffsetToUtf8(
            body,
            before.length + emoji.length,
          );
          expect(start).not.toBeNull();
          expect(end).not.toBeNull();
          expect(
            decodeUtf8(encodeUtf8(body).slice(start!, end!)),
          ).toBe(emoji);
        },
      ),
    );
  });
});

describe("demo backend public view projection", () => {
  it("keeps Teff markers and human summaries while hiding private metadata", async () => {
    const backend = createDemoBackend();
    const created = await backend.createDocument(
      "/workspace/acme-docs/public-view.md",
      "Hello public world\n",
    );
    const view = await backend.addComment(
      created.path,
      created.content_token,
      {
        actor: "Elena",
        start: 0,
        end: 5,
        text: "Keep this note public",
      },
    );
    const discussion = view.discussions[0]!;
    const marker = `[^teff-${discussion.id}]`;

    expect(view.public_markdown).toContain(marker);
    expect(view.public_markdown).toContain(
      `${marker}: ${discussion.summary}`,
    );
    expect(view.public_markdown).toContain(
      "Comment by Elena: Keep this note public",
    );

    for (const hidden of [
      "<details>",
      "<summary>Teff metadata</summary>",
      "<teff-review",
      discussion.anchor.expected_sha1,
      discussion.occurrence,
      discussion.root!,
    ]) {
      expect(view.public_markdown).not.toContain(hidden);
    }
  });

  it("preserves generated public text and hides private metadata", async () => {
    await fc.assert(
      fc.asyncProperty(
        fc.tuple(multilineUnicodeText, unicodeText, unicodeText),
        async ([body, summary, comment]) => {
          const backend = createDemoBackend();
          const created = await backend.createDocument(
            "/workspace/acme-docs/public-view-property.md",
            body,
          );
          const bodyBytes = encodeUtf8(body).length;
          const commented = await backend.addComment(
            created.path,
            created.content_token,
            {
              actor: "Elena",
              start: 0,
              end: bodyBytes,
              text: comment,
            },
          );
          const view = await backend.addSuggestion(
            commented.path,
            commented.content_token,
            {
              actor: "Elena",
              start: 0,
              end: bodyBytes,
              replacement: summary,
              reason: summary,
              comment: null,
            },
          );

          expect(view.discussions).toHaveLength(2);
          const expectedSummaries = [
            `Comment by Elena: ${comment}`,
            `Suggestion by Elena: ${summary}`,
          ];
          for (const [index, discussion] of view.discussions.entries()) {
            const marker = `[^teff-${discussion.id}]`;
            const expectedSummary = expectedSummaries[index]!;
            expect(view.public_markdown).toContain(marker);
            expect(view.public_markdown).toContain(
              `${marker}: ${expectedSummary}`,
            );
            for (const hidden of [
              "<details>",
              "<summary>Teff metadata</summary>",
              "<teff-review",
              discussion.anchor.expected_sha1,
              discussion.occurrence,
              discussion.root!,
            ]) {
              expect(view.public_markdown).not.toContain(hidden);
            }
          }
        },
      ),
    );
  });
});

describe("inline suggestion anchor resolution", () => {
  it("anchors persisted proposals at discussion.anchor.marker_endpoint when version.anchor.marker_endpoint is 0", () => {
    const body = "# Title\n\nFirst paragraph.\n\nSecond paragraph.\n";
    const doc = parseRenderedMarkdown(body);
    const map = buildRenderedSourceMap(body, doc);

    // Zero-length insertion after "Second" in paragraph 2.
    const secondRange = findTextRange(doc, "Second");
    const insertByte = encodeUtf8(body.slice(0, body.indexOf("Second") + "Second".length)).length;
    const insertDiscussion = discussionOf(
      DISCUSSION_ID,
      { marker_endpoint: insertByte, byte_length: 0, expected_sha1: "0".repeat(40) },
      {
        occurrence: OCCURRENCE_ID,
        proposals: [
          proposalOf(
            PROPOSAL_ID,
            DISCUSSION_ID,
            OCCURRENCE_ID,
            { marker_endpoint: 0, byte_length: 0, expected_sha1: "0".repeat(40) },
            " updated",
          ),
        ],
      },
    );

    const renderedResult = buildRenderedDecorationSet(
      doc,
      map,
      documentOf(body, [insertDiscussion]),
      null,
    );
    expect(renderedResult.unresolvedProposals).toEqual([]);
    const insWidgets = renderedResult.decorations
      .find()
      .filter((d) => decorationSpec(d).kind === "suggestion-ins");
    expect(insWidgets).toHaveLength(1);
    expect(insWidgets[0]?.from).toBe(secondRange.to);
    expect(insWidgets[0]?.to).toBe(secondRange.to);
    expect(insWidgets[0]?.from).toBeGreaterThan(1);

    // Replacement on "First" with version.anchor.marker_endpoint === 0.
    const firstRange = findTextRange(doc, "First");
    const firstAnchor = anchorForText(body, "First");
    const replaceDiscussion = discussionOf(
      DISCUSSION_ID,
      firstAnchor,
      {
        occurrence: OCCURRENCE_ID,
        proposals: [
          proposalOf(
            PROPOSAL_ID,
            DISCUSSION_ID,
            OCCURRENCE_ID,
            {
              marker_endpoint: 0,
              byte_length: firstAnchor.byte_length,
              expected_sha1: firstAnchor.expected_sha1,
            },
            "Initial",
          ),
        ],
      },
    );
    const replaceResult = buildRenderedDecorationSet(
      doc,
      map,
      documentOf(body, [replaceDiscussion]),
      null,
    );
    expect(replaceResult.unresolvedProposals).toEqual([]);
    const delInline = replaceResult.decorations
      .find()
      .filter((d) => decorationSpec(d).kind === "suggestion");
    const repWidget = replaceResult.decorations
      .find()
      .filter((d) => decorationSpec(d).kind === "suggestion-ins");
    expect(delInline).toHaveLength(1);
    expect(delInline[0]?.from).toBe(firstRange.from);
    expect(delInline[0]?.to).toBe(firstRange.to);
    expect(repWidget).toHaveLength(1);
    expect(repWidget[0]?.from).toBe(firstRange.to);
  });

  it("maps a collapsed caret at the end of a paragraph to that paragraph end, not the next paragraph start", () => {
    const body = "Hello\n\nWorld\n";
    const doc = parseRenderedMarkdown(body);
    const map = buildRenderedSourceMap(body, doc);
    const helloRange = findTextRange(doc, "Hello");
    const bytes = renderedSelectionToBytes(map, helloRange.to, helloRange.to);
    expect(bytes).toEqual({ start: 5, end: 5 });
  });

  it("does not render red deletion boxes or duplicate insertions after an accepted suggestion is applied", () => {
    // Post-apply state of deleting "like " from "And I don't like this\n":
    // discussion.anchor is now { marker_endpoint: 12, byte_length: 0 } while
    // proposal.version.anchor still records pre-apply byte_length: 5.
    const bodyAfterDelete = "And I don't this\n";
    const doc = parseRenderedMarkdown(bodyAfterDelete);
    const map = buildRenderedSourceMap(bodyAfterDelete, doc);
    const appliedDelete = discussionOf(
      DISCUSSION_ID,
      { marker_endpoint: 12, byte_length: 0, expected_sha1: "0".repeat(40) },
      {
        occurrence: OCCURRENCE_ID,
        synced: true,
        thread_status: "open",
        proposals: [
          proposalOf(
            PROPOSAL_ID,
            DISCUSSION_ID,
            OCCURRENCE_ID,
            { marker_endpoint: 0, byte_length: 5, expected_sha1: "0".repeat(40) },
            "",
            { verdict: "accepted", accept_contributors: ["alice"] },
          ),
        ],
      },
    );

    const result = buildRenderedDecorationSet(
      doc,
      map,
      documentOf(bodyAfterDelete, [appliedDelete]),
      DISCUSSION_ID,
    );
    const suggestionDecos = result.decorations
      .find()
      .filter((d) => decorationSpec(d).kind.startsWith("suggestion"));
    expect(suggestionDecos).toEqual([]);

    // Post-apply state of replacing "old" with "new":
    const bodyAfterReplace = "Hello new world\n";
    const repDoc = parseRenderedMarkdown(bodyAfterReplace);
    const repMap = buildRenderedSourceMap(bodyAfterReplace, repDoc);
    const appliedReplace = discussionOf(
      DISCUSSION_ID,
      anchorForText(bodyAfterReplace, "new"),
      {
        occurrence: OCCURRENCE_ID,
        synced: true,
        thread_status: "open",
        proposals: [
          proposalOf(
            PROPOSAL_ID,
            DISCUSSION_ID,
            OCCURRENCE_ID,
            { marker_endpoint: 0, byte_length: 3, expected_sha1: "0".repeat(40) },
            "new",
            { verdict: "accepted", accept_contributors: ["alice"] },
          ),
        ],
      },
    );
    const repResult = buildRenderedDecorationSet(
      repDoc,
      repMap,
      documentOf(bodyAfterReplace, [appliedReplace]),
      DISCUSSION_ID,
    );
    const repSuggestionDecos = repResult.decorations
      .find()
      .filter((d) => decorationSpec(d).kind.startsWith("suggestion"));
    expect(repSuggestionDecos).toEqual([]);
  });
});
