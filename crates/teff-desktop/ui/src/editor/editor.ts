// Dual-mode ProseMirror editor over the accepted Markdown body B.
// - rendered: WYSIWYG CommonMark editing via prosemirror-markdown; edits are
//   converted back into source-preserving ordered byte edits.
// - source: exact single-textblock editor preserving every body byte.

import {
  baseKeymap,
  chainCommands,
  lift,
  newlineInCode,
  setBlockType,
  toggleMark as toggleMarkCommand,
  wrapIn,
} from "prosemirror-commands";
import { history, redo, undo } from "prosemirror-history";
import { keymap } from "prosemirror-keymap";
import {
  liftListItem,
  sinkListItem,
  splitListItem,
  wrapInList,
} from "prosemirror-schema-list";
import {
  EditorState,
  Selection,
  TextSelection,
  type Command,
  type Plugin,
  type Transaction,
} from "prosemirror-state";
import type { Attrs } from "prosemirror-model";
import { DecorationSet, EditorView } from "prosemirror-view";

import type { AnchorView, DocumentView } from "../api/types";
import {
  buildDecorationSet,
  buildRenderedDecorationSet,
  createDecorationPlugin,
  decorationPluginKey,
} from "./decorations";
import {
  anchorRangeBytes,
  encodeUtf8,
  utf16SelectionToBytes,
  utf8OffsetToUtf16,
  type ByteRange,
} from "./offsets";
import {
  RENDERED_SCHEMA,
  buildRenderedSourceMap,
  convertRenderedChange,
  parseRenderedMarkdown,
  renderedRangeForSourceBytes,
  renderedSelectionToBytes,
  resolveAnchorInRendered,
  type RenderedSourceMap,
} from "./rendered";
import { bodyToDoc, docToBody } from "./schema";

export type EditorSurfaceMode = "rendered" | "source";

export interface UnresolvedAnchors {
  discussions: string[];
  proposals: string[];
}

const insertNewline: Command = (state, dispatch) => {
  const { from, to } = state.selection;
  if (dispatch) {
    dispatch(state.tr.insertText("\n", from, to).scrollIntoView());
  }
  return true;
};

const insertTab: Command = (state, dispatch) => {
  const { from, to } = state.selection;
  if (dispatch) {
    dispatch(state.tr.insertText("  ", from, to).scrollIntoView());
  }
  return true;
};

const insertCodeTab: Command = (state, dispatch) => {
  if (state.selection.$from.parent.type !== RENDERED_SCHEMA.nodes.code_block) {
    return false;
  }
  const { from, to } = state.selection;
  if (dispatch) {
    dispatch(state.tr.insertText("  ", from, to).scrollIntoView());
  }
  return true;
};

function markCommand(name: string): Command {
  return (state, dispatch, view) => {
    const markType = RENDERED_SCHEMA.marks[name];
    if (markType === undefined) return false;
    return toggleMarkCommand(markType)(state, dispatch, view);
  };
}

function listItemType() {
  return RENDERED_SCHEMA.nodes.list_item;
}

export interface TeffEditorOptions {
  container: HTMLElement;
  initialBody: string;
  initialMode?: EditorSurfaceMode;
  onChange: (body: string) => void;
  onSelectionChange: (range: ByteRange | null) => void;
  onMappingError?: (message: string) => void;
}

export class TeffEditor {
  view: EditorView;
  private mode: EditorSurfaceMode;
  private sourceBody: string;
  private sourceMap: RenderedSourceMap | null = null;
  private editable = true;
  private suppressCallbacks = false;
  private lastDocumentView: DocumentView | null = null;
  private lastSelectedDiscussionId: string | null = null;
  private unresolved: UnresolvedAnchors = { discussions: [], proposals: [] };
  private readonly options: TeffEditorOptions;

  constructor(options: TeffEditorOptions) {
    this.options = options;
    this.mode = options.initialMode ?? "rendered";
    this.sourceBody = options.initialBody;
    const state = this.buildState(options.initialBody);
    this.view = this.createView(state);
  }

  getMode(): EditorSurfaceMode {
    return this.mode;
  }

  private buildState(body: string): EditorState {
    this.sourceBody = body;
    if (this.mode === "source") {
      this.sourceMap = null;
      return EditorState.create({
        doc: bodyToDoc(body),
        plugins: this.sourcePlugins(),
      });
    }
    const doc = parseRenderedMarkdown(body);
    this.sourceMap = buildRenderedSourceMap(body, doc);
    return EditorState.create({
      doc,
      plugins: this.renderedPlugins(),
    });
  }

  private createView(state: EditorState): EditorView {
    return new EditorView(this.options.container, {
      state,
      editable: () => this.editable,
      dispatchTransaction: (transaction) => this.dispatch(transaction),
      handlePaste: (viewInstance, event) =>
        this.handlePaste(viewInstance, event),
      attributes: {
        class: `teff-editor teff-editor-${this.mode}`,
        spellcheck: "false",
        "aria-label":
          this.mode === "rendered"
            ? "Rendered Markdown editor"
            : "Markdown source editor",
      },
    });
  }

  private sourcePlugins(): Plugin[] {
    return [
      history(),
      keymap({
        "Mod-z": undo,
        "Shift-Mod-z": redo,
        "Mod-y": redo,
        Enter: insertNewline,
        "Shift-Enter": insertNewline,
        Tab: insertTab,
      }),
      keymap(baseKeymap),
      createDecorationPlugin(),
    ];
  }

  private renderedPlugins(): Plugin[] {
    const itemType = listItemType();
    const listEnter: Command =
      itemType === undefined
        ? () => false
        : chainCommands(newlineInCode, splitListItem(itemType));
    const listTab: Command =
      itemType === undefined
        ? insertCodeTab
        : chainCommands(sinkListItem(itemType), insertCodeTab);
    const listUntab: Command =
      itemType === undefined ? () => false : liftListItem(itemType);
    return [
      history(),
      keymap({
        "Mod-z": undo,
        "Shift-Mod-z": redo,
        "Mod-y": redo,
        "Mod-b": markCommand("strong"),
        "Mod-i": markCommand("em"),
        "Mod-`": markCommand("code"),
        Enter: listEnter,
        Tab: listTab,
        "Shift-Tab": listUntab,
      }),
      keymap(baseKeymap),
      createDecorationPlugin(),
    ];
  }

  private handlePaste(view: EditorView, event: ClipboardEvent): boolean {
    if (this.mode !== "source") return false;
    const clipboard = event.clipboardData;
    if (clipboard === null) return false;
    const text = clipboard.getData("text/plain");
    if (text === "") return false;
    event.preventDefault();
    view.dispatch(view.state.tr.insertText(text).scrollIntoView());
    return true;
  }

  private dispatch(transaction: Transaction): void {
    const oldDoc = this.view.state.doc;
    const nextState = this.view.state.apply(transaction);
    if (this.mode === "source") {
      this.view.updateState(nextState);
      const nextBody = docToBody(nextState.doc);
      const changed = nextBody !== this.sourceBody;
      if (changed) this.sourceBody = nextBody;
      if (this.suppressCallbacks || transaction.getMeta("teffRemote") === true) {
        return;
      }
      if (changed) this.options.onChange(nextBody);
      if (changed || transaction.selectionSet) {
        this.options.onSelectionChange(this.getSelectionRange());
      }
      return;
    }

    if (!transaction.docChanged) {
      this.view.updateState(nextState);
      if (
        !this.suppressCallbacks &&
        transaction.getMeta("teffRemote") !== true &&
        transaction.selectionSet
      ) {
        this.options.onSelectionChange(this.getSelectionRange());
      }
      return;
    }

    if (this.suppressCallbacks || transaction.getMeta("teffRemote") === true) {
      this.view.updateState(nextState);
      return;
    }

    const change = convertRenderedChange(
      oldDoc,
      nextState.doc,
      this.sourceBody,
      this.sourceMap ?? undefined,
    );
    if (change === null) {
      this.options.onMappingError?.(
        "This rendered edit cannot be mapped safely to the Markdown source. Use Source mode for byte-exact edits.",
      );
      return;
    }
    this.view.updateState(nextState);
    if (change.edits.length === 0 || change.body === this.sourceBody) {
      // A no-op rendered transaction must never produce a backend write.
      this.sourceMap = buildRenderedSourceMap(this.sourceBody, nextState.doc);
      if (transaction.selectionSet) {
        this.options.onSelectionChange(this.getSelectionRange());
      }
      return;
    }
    this.sourceBody = change.body;
    this.sourceMap = buildRenderedSourceMap(this.sourceBody, nextState.doc);
    this.options.onChange(change.body);
    this.options.onSelectionChange(this.getSelectionRange());
  }

  getBody(): string {
    if (this.mode === "source") {
      return docToBody(this.view.state.doc);
    }
    return this.sourceBody;
  }

  getSelectionRange(): ByteRange | null {
    const state = this.view.state;
    if (this.mode === "source") {
      const text = docToBody(state.doc);
      const fromUtf16 = Math.min(
        Math.max(state.selection.from - 1, 0),
        text.length,
      );
      const toUtf16 = Math.min(
        Math.max(state.selection.to - 1, 0),
        text.length,
      );
      return utf16SelectionToBytes(
        text,
        Math.min(fromUtf16, toUtf16),
        Math.max(fromUtf16, toUtf16),
      );
    }
    if (this.sourceMap === null) return null;
    return renderedSelectionToBytes(
      this.sourceMap,
      state.selection.from,
      state.selection.to,
    );
  }

  private dispatchSelection(selection: Selection, scrollIntoView: boolean): void {
    const transaction = this.view.state.tr.setSelection(selection);
    if (scrollIntoView) transaction.scrollIntoView();
    this.view.dispatch(transaction);
  }

  private setRenderedSelection(from: number, to: number): boolean {
    const doc = this.view.state.doc;
    const max = doc.content.size;
    const safeFrom = Math.min(Math.max(from, 0), max);
    const safeTo = Math.min(Math.max(to, safeFrom), max);
    try {
      const selection = TextSelection.create(doc, safeFrom, safeTo);
      this.dispatchSelection(selection, true);
      return true;
    } catch {
      return false;
    }
  }

  selectAnchor(anchor: AnchorView): boolean {
    if (this.mode === "source") {
      const body = this.getBody();
      const range = anchorRangeBytes(anchor, encodeUtf8(body));
      if (range === null) return false;
      return this.selectByteRange(range);
    }
    if (this.sourceMap === null) return false;
    const resolution = resolveAnchorInRendered(this.sourceMap, anchor);
    if (resolution.status !== "resolved") return false;
    return this.setRenderedSelection(resolution.from, resolution.to);
  }

  selectByteRange(range: ByteRange): boolean {
    if (this.mode === "source") {
      const text = this.getBody();
      const fromUtf16 = utf8OffsetToUtf16(text, range.start);
      const toUtf16 = utf8OffsetToUtf16(text, range.end);
      if (fromUtf16 === null || toUtf16 === null) return false;
      const from = 1 + Math.min(fromUtf16, toUtf16);
      const to = 1 + Math.max(fromUtf16, toUtf16);
      try {
        this.dispatchSelection(
          TextSelection.create(this.view.state.doc, from, to),
          true,
        );
        return true;
      } catch {
        return false;
      }
    }
    if (this.sourceMap === null) return false;
    const positions = renderedRangeForSourceBytes(this.sourceMap, range);
    if (positions === null) return false;
    return this.setRenderedSelection(positions.from, positions.to);
  }

  replaceBody(body: string): void {
    if (this.getBody() === body) {
      this.sourceBody = body;
      return;
    }
    const preserved = this.getSelectionRange();
    this.suppressCallbacks = true;
    try {
      if (this.mode === "source") {
        const state = this.view.state;
        const paragraph = bodyToDoc(body).firstChild;
        if (paragraph === null) return;
        const transaction = state.tr
          .replaceWith(0, state.doc.content.size, paragraph)
          .setMeta("teffRemote", true);
        const fromUtf16 =
          preserved === null ? 0 : utf8OffsetToUtf16(body, preserved.start);
        const toUtf16 =
          preserved === null ? 0 : utf8OffsetToUtf16(body, preserved.end);
        const from = Math.min(
          Math.max(fromUtf16 ?? 0, 0),
          body.length,
        );
        const to = Math.min(Math.max(toUtf16 ?? from, from), body.length);
        transaction.setSelection(
          TextSelection.create(transaction.doc, 1 + from, 1 + to),
        );
        transaction.scrollIntoView();
        this.view.dispatch(transaction);
      } else {
        const freshDoc = parseRenderedMarkdown(body);
        const freshMap = buildRenderedSourceMap(body, freshDoc);
        this.sourceBody = body;
        this.sourceMap = freshMap;
        const state = this.view.state;
        const transaction = state.tr
          .replaceWith(0, state.doc.content.size, freshDoc.content)
          .setMeta("teffRemote", true);
        const mapped =
          preserved === null
            ? null
            : renderedRangeForSourceBytes(freshMap, preserved);
        if (mapped !== null) {
          transaction.setSelection(
            TextSelection.create(transaction.doc, mapped.from, mapped.to),
          );
        } else {
          transaction.setSelection(Selection.atStart(transaction.doc));
        }
        transaction.scrollIntoView();
        this.view.dispatch(transaction);
      }
    } finally {
      this.suppressCallbacks = false;
    }
    this.options.onSelectionChange(this.getSelectionRange());
  }

  setMode(mode: EditorSurfaceMode): void {
    if (this.mode === mode) return;
    const body = this.getBody();
    const preserved = this.getSelectionRange();
    this.mode = mode;
    this.suppressCallbacks = true;
    const oldView = this.view;
    try {
      const state = this.buildState(body);
      oldView.destroy();
      this.view = this.createView(state);
      this.updateDecorations(
        this.lastDocumentView,
        this.lastSelectedDiscussionId,
      );
      this.restoreSelectionAfterRebuild(preserved);
    } finally {
      this.suppressCallbacks = false;
    }
    this.options.onSelectionChange(this.getSelectionRange());
  }

  private restoreSelectionAfterRebuild(range: ByteRange | null): void {
    if (range === null) return;
    if (this.mode === "source") {
      const text = this.getBody();
      const fromUtf16 = utf8OffsetToUtf16(text, range.start);
      const toUtf16 = utf8OffsetToUtf16(text, range.end);
      if (fromUtf16 === null || toUtf16 === null) return;
      try {
        this.dispatchSelection(
          TextSelection.create(
            this.view.state.doc,
            1 + Math.min(fromUtf16, toUtf16),
            1 + Math.max(fromUtf16, toUtf16),
          ),
          false,
        );
      } catch {
        // Keep the default selection.
      }
      return;
    }
    if (this.sourceMap === null) return;
    const positions = renderedRangeForSourceBytes(this.sourceMap, range);
    if (positions === null) return;
    this.setRenderedSelection(positions.from, positions.to);
  }

  updateDecorations(
    view: DocumentView | null,
    selectedDiscussionId: string | null,
  ): UnresolvedAnchors {
    this.lastDocumentView = view;
    this.lastSelectedDiscussionId = selectedDiscussionId;
    if (this.mode === "source") {
      const decorations = buildDecorationSet(
        this.view.state.doc,
        view,
        selectedDiscussionId,
      );
      this.view.dispatch(
        this.view.state.tr.setMeta(decorationPluginKey, decorations),
      );
      this.unresolved = { discussions: [], proposals: [] };
      return this.getUnresolvedAnchors();
    }
    if (this.sourceMap === null) {
      this.unresolved = { discussions: [], proposals: [] };
      return this.getUnresolvedAnchors();
    }
    if (view === null) {
      this.view.dispatch(
        this.view.state.tr.setMeta(decorationPluginKey, DecorationSet.empty),
      );
      this.unresolved = { discussions: [], proposals: [] };
      return this.getUnresolvedAnchors();
    }
    if (this.sourceMap.body !== view.body) {
      // Local source edits are ahead of the last backend view; keep mapped
      // decorations untouched until the backend confirms the new token.
      return this.getUnresolvedAnchors();
    }
    const result = buildRenderedDecorationSet(
      this.view.state.doc,
      this.sourceMap,
      view,
      selectedDiscussionId,
    );
    this.view.dispatch(
      this.view.state.tr.setMeta(decorationPluginKey, result.decorations),
    );
    this.unresolved = {
      discussions: result.unresolvedDiscussions,
      proposals: result.unresolvedProposals,
    };
    return this.getUnresolvedAnchors();
  }

  getUnresolvedAnchors(): UnresolvedAnchors {
    return {
      discussions: [...this.unresolved.discussions],
      proposals: [...this.unresolved.proposals],
    };
  }

  setEditable(editable: boolean): void {
    if (this.editable === editable) return;
    this.editable = editable;
    this.view.setProps({ editable: () => this.editable });
  }

  private runRenderedCommand(command: Command): boolean {
    if (this.mode !== "rendered") return false;
    return command(this.view.state, this.view.dispatch, this.view);
  }

  toggleMark(name: "strong" | "em" | "code"): boolean {
    if (this.mode !== "rendered") return false;
    const markType = RENDERED_SCHEMA.marks[name];
    if (markType === undefined) return false;
    return this.runRenderedCommand(toggleMarkCommand(markType));
  }

  setBlock(
    name: "paragraph" | "heading" | "code_block",
    attrs?: Attrs,
  ): boolean {
    if (this.mode !== "rendered") return false;
    const nodeType = RENDERED_SCHEMA.nodes[name];
    if (nodeType === undefined) return false;
    return this.runRenderedCommand(setBlockType(nodeType, attrs));
  }

  toggleList(name: "bullet_list" | "ordered_list"): boolean {
    if (this.mode !== "rendered") return false;
    const listType = RENDERED_SCHEMA.nodes[name];
    const itemType = listItemType();
    if (listType === undefined || itemType === undefined) return false;
    const state = this.view.state;
    let inList = false;
    for (let depth = state.selection.$from.depth; depth > 0; depth -= 1) {
      if (state.selection.$from.node(depth).type === listType) {
        inList = true;
        break;
      }
    }
    return this.runRenderedCommand(
      inList ? liftListItem(itemType) : wrapInList(listType),
    );
  }

  toggleBlockquote(): boolean {
    if (this.mode !== "rendered") return false;
    const quoteType = RENDERED_SCHEMA.nodes.blockquote;
    if (quoteType === undefined) return false;
    const state = this.view.state;
    let inQuote = false;
    for (let depth = state.selection.$from.depth; depth > 0; depth -= 1) {
      if (state.selection.$from.node(depth).type === quoteType) {
        inQuote = true;
        break;
      }
    }
    return this.runRenderedCommand(inQuote ? lift : wrapIn(quoteType));
  }

  setLink(href: string | null): boolean {
    if (this.mode !== "rendered") return false;
    const linkType = RENDERED_SCHEMA.marks.link;
    if (linkType === undefined) return false;
    const state = this.view.state;
    const trimmed = (href ?? "").trim();
    if (trimmed.length === 0) {
      const { from, to } = state.selection;
      if (from === to) return false;
      const transaction = state.tr.removeMark(from, to, linkType);
      if (!transaction.docChanged) return false;
      this.view.dispatch(transaction);
      return true;
    }
    return this.runRenderedCommand(
      toggleMarkCommand(linkType, { href: trimmed, title: null }),
    );
  }

  focus(): void {
    this.view.focus();
  }

  destroy(): void {
    this.view.destroy();
  }
}
