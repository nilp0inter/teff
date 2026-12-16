import { EditorState, TextSelection } from "prosemirror-state";
import { describe, expect, it } from "vitest";

import { computeBodyEdits } from "../src/editor/edits";
import { buildDecorationSet, createDecorationPlugin, decorationPluginKey } from "../src/editor/decorations";
import { byteRangeToPmPositions } from "../src/editor/offsets";
import { bodyToDoc, docToBody } from "../src/editor/schema";
import { decorationSpec } from "./decorationSpec";
import { anchorAt, discussionOf, documentOf } from "./fixtures";

function createState(body: string): EditorState {
  return EditorState.create({
    doc: bodyToDoc(body),
    plugins: [createDecorationPlugin()],
  });
}

function insertedBody(state: EditorState, text: string, pos: number): string {
  const next = state.apply(state.tr.insertText(text, pos, pos));
  return docToBody(next.doc);
}

describe("ProseMirror body transactions", () => {
  it("round-trips the exact Markdown body including newlines and unicode", () => {
    const body = "# Title\n\nCafé 😀 **bold**\n- item\n";
    const state = createState(body);
    expect(docToBody(state.doc)).toBe(body);
  });

  it("maps an insertion transaction to an ordered byte BodyEdit", () => {
    const body = "Hello\nworld\n";
    const state = createState(body);
    const nextBody = insertedBody(state, "!", 1 + 5);
    expect(nextBody).toBe("Hello!\nworld\n");
    expect(computeBodyEdits(body, nextBody)).toEqual([
      { start: 5, end: 5, replacement: [33] },
    ]);
  });

  it("maps a selection replacement to the exact body bytes", () => {
    const body = "Hello world\n";
    const state = createState(body);
    const selection = TextSelection.create(state.doc, 1, 1 + 5);
    const selected = state.apply(state.tr.setSelection(selection));
    const next = selected.apply(selected.tr.insertText("Hi"));
    expect(docToBody(next.doc)).toBe("Hi world\n");
    expect(computeBodyEdits(body, docToBody(next.doc))).toEqual([
      { start: 1, end: 5, replacement: [105] },
    ]);
  });

  it("allows newlines as body text and edits after emoji at exact byte offsets", () => {
    const body = "a😀b";
    const state = createState(body);
    expect(insertedBody(state, "\n", 1 + 3)).toBe("a😀\nb");
    const newlineState = createState("line");
    const withNewline = insertedBody(newlineState, "\n", 1 + 4);
    expect(withNewline).toBe("line\n");
    expect(computeBodyEdits("line", withNewline)).toEqual([
      { start: 4, end: 4, replacement: [10] },
    ]);

    const nextBody = insertedBody(state, "!", 1 + 3);
    expect(nextBody).toBe("a😀!b");
    expect(computeBodyEdits(body, nextBody)).toEqual([
      { start: 5, end: 5, replacement: [33] },
    ]);
  });

  it("translates byte anchor ranges to selectable ProseMirror positions", () => {
    const body = "aé😀b";
    const state = createState(body);
    const positions = byteRangeToPmPositions(body, { start: 3, end: 7 });
    expect(positions).toEqual({ from: 3, to: 5 });
    const selection = TextSelection.create(state.doc, positions!.from, positions!.to);
    const next = state.apply(state.tr.setSelection(selection));
    expect(next.doc.textBetween(selection.from, selection.to)).toBe("😀");
  });

  it("maps existing decorations through an edit transaction", () => {
    const body = "brave world";
    let state = createState(body);
    const view = documentOf(body, [
      discussionOf("0190a5e0-0000-7000-8000-0000000000a1", anchorAt(5, 5)),
    ]);
    const decorations = buildDecorationSet(state.doc, view, null);
    state = state.apply(state.tr.setMeta(decorationPluginKey, decorations));
    const before = decorationPluginKey.getState(state);
    expect(before).toBeDefined();
    const firstFrom = before?.find(1, 1 + 5)[0]?.from;
    expect(firstFrom).toBe(1);

    state = state.apply(state.tr.insertText("very ", 1, 1));
    const after = decorationPluginKey.getState(state);
    const mapped = after
      ?.find(1, 1 + body.length + 5)
      .filter((decoration) => decorationSpec(decoration).kind === "discussion");
    expect(mapped).toHaveLength(1);
    expect(mapped?.[0]?.from).toBe(6);
    expect(mapped?.[0]?.to).toBe(11);
  });
});
