// Dual-mode ProseMirror editor over the accepted Markdown body B.
// - rendered: WYSIWYG GFM editing (headings, lists, task lists, tables,
//   strikethrough, code blocks, links, input rules) mapped to source-preserving
//   ordered byte edits.
// - source: exact single-textblock editor preserving every body byte.
// Supports three Google Docs interaction modes: editing, suggesting, viewing.

import {
  baseKeymap,
  chainCommands,
  lift,
  newlineInCode,
  setBlockType,
  toggleMark as toggleMarkCommand,
  wrapIn,
} from "prosemirror-commands";
import { gapCursor } from "prosemirror-gapcursor";
import {
  InputRule,
  inputRules,
  textblockTypeInputRule,
  wrappingInputRule,
} from "prosemirror-inputrules";
import { keymap } from "prosemirror-keymap";
import type { Attrs, Node as ProseMirrorNode } from "prosemirror-model";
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
import {
  addColumnAfter,
  addRowAfter,
  deleteColumn,
  deleteRow,
  deleteTable,
  goToNextCell,
  isInTable,
  tableEditing,
} from "prosemirror-tables";
import { DecorationSet, EditorView, type NodeView } from "prosemirror-view";

import type { DocumentView } from "../api/types";
import {
  buildDecorationSet,
  buildRenderedDecorationSet,
  createDecorationPlugin,
  decorationPluginKey,
  type DraftSuggestionPreview,
} from "./decorations";
import { computeBodyEdits } from "./edits";
import { renderedOffsetToMarkdownOffset } from "./reviewMarkdown";
import {
  decodeUtf8,
  encodeUtf8,
  isLowSurrogate,
  utf16OffsetToUtf8,
  utf16SelectionToBytes,
  utf8OffsetToUtf16,
  type ByteRange,
} from "./offsets";
import {
  RENDERED_SCHEMA,
  buildRenderedSourceMap,
  convertRenderedChange,
  extractOutline,
  parseRenderedMarkdown,
  renderedRangeForSourceBytes,
  renderedSelectionToBytes,
  type OutlineHeading,
  type RenderedSourceMap,
} from "./rendered";
import type { HostedPresentationPolicy } from "./hostedPresentation";
import { applyHostedPresentationToElement, sanitizeLinkHref } from "./hostedPresentation";
import { bodyToDoc, docToBody } from "./schema";

export type EditorSurfaceMode = "rendered" | "source";
export type InteractionMode = "editing" | "suggesting" | "viewing";

export interface UnresolvedAnchors {
  discussions: string[];
  proposals: string[];
}

export interface EditorFormatState {
  strong: boolean;
  em: boolean;
  strikethrough: boolean;
  code: boolean;
  linkHref: string | null;
  blockType: "paragraph" | "heading" | "code_block" | "other";
  headingLevel: number | null;
  bulletList: boolean;
  orderedList: boolean;
  taskList: boolean;
  blockquote: boolean;
  inTable: boolean;
  codeLanguage: string;
}

// Shared across the edit's undo snapshots. The version advances on each
// successful write, even if the user has typed more characters meanwhile.
export interface SuggestionTarget {
  discussionId?: string;
  versionId?: string;
  saved?: string;
  writing?: boolean;
  range?: ByteRange;
  latest?: string;
}

export interface SuggestedEditCapture {
  range: ByteRange;
  originalText: string;
  replacement: string;
  target?: SuggestionTarget;
  caret?: number;
}

type InlineEdit = SuggestedEditCapture & { caret: number; target: SuggestionTarget };

export interface SelectionScreenRect {
  top: number;
  left: number;
  bottom: number;
  right: number;
  width: number;
  height: number;
}

export interface SearchMatch {
  from: number;
  to: number;
}

interface HistorySnapshot {
  body: string;
  selection: ByteRange | null;
}

const HISTORY_GROUP_DELAY_MS = 500;

const DEFAULT_FORMAT_STATE: EditorFormatState = {
  strong: false,
  em: false,
  strikethrough: false,
  code: false,
  linkHref: null,
  blockType: "paragraph",
  headingLevel: null,
  bulletList: false,
  orderedList: false,
  taskList: false,
  blockquote: false,
  inTable: false,
  codeLanguage: "",
};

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

function buildMarkdownInputRules(): Plugin {
  const rules: InputRule[] = [];

  const heading = RENDERED_SCHEMA.nodes.heading;
  if (heading !== undefined) {
    rules.push(
      textblockTypeInputRule(/^(#{1,6})\s$/, heading, (match) => ({
        level: match[1]?.length ?? 1,
      })),
    );
  }

  const blockquote = RENDERED_SCHEMA.nodes.blockquote;
  if (blockquote !== undefined) {
    rules.push(wrappingInputRule(/^\s*>\s$/, blockquote));
  }

  const orderedList = RENDERED_SCHEMA.nodes.ordered_list;
  if (orderedList !== undefined) {
    rules.push(
      wrappingInputRule(
        /^(\d+)\.\s$/,
        orderedList,
        (match) => ({ order: Number(match[1] ?? "1") }),
        (match, node) =>
          node.childCount + Number(node.attrs["order"] ?? 1) ===
          Number(match[1] ?? "1"),
      ),
    );
  }

  const bulletList = RENDERED_SCHEMA.nodes.bullet_list;
  if (bulletList !== undefined) {
    rules.push(wrappingInputRule(/^\s*([-+*])\s$/, bulletList));
  }

  const codeBlock = RENDERED_SCHEMA.nodes.code_block;
  if (codeBlock !== undefined) {
    rules.push(
      textblockTypeInputRule(/^```([a-zA-Z0-9_-]*)\s$/, codeBlock, (match) => ({
        params: match[1] ?? "",
      })),
    );
  }

  const hr = RENDERED_SCHEMA.nodes.horizontal_rule;
  if (hr !== undefined) {
    rules.push(
      new InputRule(/^---\s$/, (state, _match, start, end) => {
        const tr = state.tr.replaceWith(start - 1, end, hr.create());
        return tr;
      }),
    );
  }

  // Convert `[ ] ` or `[x] ` at the start of a list item into a task item.
  const listItem = listItemType();
  if (listItem !== undefined) {
    rules.push(
      new InputRule(/^\[([ xX])\]\s$/, (state, match, start, end) => {
        const $pos = state.doc.resolve(start);
        for (let depth = $pos.depth; depth > 0; depth -= 1) {
          const node = $pos.node(depth);
          if (node.type === listItem) {
            const itemPos = $pos.before(depth);
            const checked = (match[1] ?? " ").toLowerCase() === "x";
            const tr = state.tr
              .delete(start, end)
              .setNodeMarkup(itemPos, undefined, {
                ...node.attrs,
                checked,
              });
            return tr;
          }
        }
        return null;
      }),
    );
  }

  return inputRules({ rules });
}

class TaskListItemView implements NodeView {
  dom: HTMLLIElement;
  contentDOM: HTMLDivElement;
  private checkbox: HTMLInputElement | null = null;
  private node: ProseMirrorNode;
  private readonly view: EditorView;
  private readonly getPos: () => number | undefined;

  constructor(
    node: ProseMirrorNode,
    view: EditorView,
    getPos: () => number | undefined,
  ) {
    this.node = node;
    this.view = view;
    this.getPos = getPos;

    this.dom = document.createElement("li");
    this.contentDOM = document.createElement("div");
    this.contentDOM.className = "teff-li-content";
    this.syncStructure();
  }

  private syncStructure(): void {
    const checked = this.node.attrs["checked"] as boolean | null;
    if (checked === null) {
      this.dom.className = "";
      this.dom.removeAttribute("data-task-item");
      this.dom.removeAttribute("data-checked");
      if (this.checkbox !== null) {
        this.checkbox.remove();
        this.checkbox = null;
      }
      if (this.contentDOM.parentNode !== this.dom) {
        this.dom.append(this.contentDOM);
      }
      return;
    }

    this.dom.className = "teff-task-item";
    this.dom.setAttribute("data-task-item", "true");
    this.dom.setAttribute("data-checked", String(checked));

    if (this.checkbox === null) {
      const box = document.createElement("input");
      box.type = "checkbox";
      box.className = "teff-task-checkbox";
      box.contentEditable = "false";
      box.addEventListener("mousedown", (event) => {
        event.preventDefault();
      });
      box.addEventListener("change", () => {
        const pos = this.getPos();
        if (pos === undefined) return;
        const current = this.view.state.doc.nodeAt(pos);
        if (current === null) return;
        const tr = this.view.state.tr
          .setNodeMarkup(pos, undefined, {
            ...current.attrs,
            checked: box.checked,
          })
          .setMeta("teffHistoryBoundary", true);
        this.view.dispatch(tr);
      });
      this.checkbox = box;
      this.dom.prepend(box);
    }
    this.checkbox.checked = checked;
    if (this.contentDOM.parentNode !== this.dom) {
      this.dom.append(this.contentDOM);
    }
  }

  update(node: ProseMirrorNode): boolean {
    if (node.type !== this.node.type) return false;
    this.node = node;
    this.syncStructure();
    return true;
  }

  ignoreMutation(mutation: { type: string; target: Node }): boolean {
    return (
      this.checkbox !== null &&
      (mutation.target === this.checkbox ||
        this.checkbox.contains(mutation.target))
    );
  }
}

function sliceBodyBytes(body: string, start: number, end: number): string {
  const bytes = encodeUtf8(body);
  const safeStart = Math.max(0, Math.min(start, bytes.length));
  const safeEnd = Math.max(safeStart, Math.min(end, bytes.length));
  return decodeUtf8(bytes.slice(safeStart, safeEnd));
}

function prevCharByteOffset(body: string, byteOffset: number): number {
  const utf16 = utf8OffsetToUtf16(body, byteOffset);
  if (utf16 === null || utf16 <= 0) return 0;
  let prev = utf16 - 1;
  if (prev > 0) {
    const code = body.charCodeAt(prev);
    const high = body.charCodeAt(prev - 1);
    if (code >= 0xdc00 && code <= 0xdfff && high >= 0xd800 && high <= 0xdbff) {
      prev -= 1;
    }
  }
  return utf16OffsetToUtf8(body, prev) ?? 0;
}

function nextCharByteOffset(body: string, byteOffset: number): number {
  const totalBytes = encodeUtf8(body).length;
  const utf16 = utf8OffsetToUtf16(body, byteOffset);
  if (utf16 === null || utf16 >= body.length) return totalBytes;
  let next = utf16 + 1;
  if (next < body.length) {
    const high = body.charCodeAt(utf16);
    const low = body.charCodeAt(next);
    if (high >= 0xd800 && high <= 0xdbff && low >= 0xdc00 && low <= 0xdfff) {
      next += 1;
    }
  }
  return utf16OffsetToUtf8(body, next) ?? totalBytes;
}

function previousCharacter(text: string, offset: number): number {
  return offset - (offset > 1 && isLowSurrogate(text.charCodeAt(offset - 1)) ? 2 : 1);
}

function nextCharacter(text: string, offset: number): number {
  return offset + (isLowSurrogate(text.charCodeAt(offset + 1)) ? 2 : 1);
}

export interface TeffEditorOptions {
  container: HTMLElement;
  initialBody: string;
  initialMode?: EditorSurfaceMode;
  initialInteractionMode?: InteractionMode;
  onChange: (body: string) => void;
  onSelectionChange: (
    range: ByteRange | null,
    rect: SelectionScreenRect | null,
  ) => void;
  onFormatStateChange?: (state: EditorFormatState) => void;
  onOutlineChange?: (headings: OutlineHeading[]) => void;
  onSuggestEdit?: (capture: SuggestedEditCapture) => void;
  onSuggestCommit?: () => void;
  onEditProposal?: (discussionId: string, versionId: string, offset: number) => boolean;
  onDiscussionClick?: (discussionId: string | null, focusReply: boolean) => void;
  onMappingError?: (message: string) => void;
  presentation?: HostedPresentationPolicy | undefined;
}

export class TeffEditor {
  view: EditorView;
  private mode: EditorSurfaceMode;
  private interactionMode: InteractionMode;
  private sourceBody: string;
  private sourceMap: RenderedSourceMap | null = null;
  private editable = true;
  private suppressCallbacks = false;
  private lastDocumentView: DocumentView | null = null;
  private lastSelectedDiscussionId: string | null = null;
  private draftSuggestion: DraftSuggestionPreview | null = null;
  private inlineDraft: InlineEdit | null = null;
  private suggestionUndo: InlineEdit[] = [];
  private suggestionRedo: InlineEdit[] = [];
  private unresolved: UnresolvedAnchors = { discussions: [], proposals: [] };
  private historyUndo: HistorySnapshot[] = [];
  private historyRedo: HistorySnapshot[] = [];
  private historyGroupActive = false;
  private historyLastTime = 0;
  private readonly options: TeffEditorOptions;
  private cleanupPresentation: (() => void) | null = null;

  constructor(options: TeffEditorOptions) {
    this.options = options;
    this.mode = options.initialMode ?? "rendered";
    this.interactionMode = options.initialInteractionMode ?? "editing";
    this.sourceBody = options.initialBody;
    const state = this.buildState(options.initialBody);
    this.view = this.createView(state);
    this.applyPresentation();
    window.addEventListener("mousedown", this.handleOutsideMouseDown);
    this.emitOutline();
    this.emitFormatState();
  }

  private readonly handleOutsideMouseDown = (event: MouseEvent): void => {
    if (event.defaultPrevented || this.inlineDraft === null) return;
    const target = event.target;
    if (!(target instanceof Node)) return;
    if (this.view.dom.contains(target)) return;
    if (
      target instanceof Element &&
      target.closest("[data-add-comment], [data-history-command]") !== null
    ) {
      return;
    }
    this.commitInlineSuggestDraft();
  };

  getMode(): EditorSurfaceMode {
    return this.mode;
  }

  getInteractionMode(): InteractionMode {
    return this.interactionMode;
  }

  setInteractionMode(mode: InteractionMode): void {
    if (this.interactionMode === mode) return;
    if (this.interactionMode === "suggesting" && this.inlineDraft !== null) {
      this.commitInlineSuggestDraft();
    }
    this.interactionMode = mode;
    this.view.setProps({
      editable: () => this.isViewEditable(),
    });
  }

  private isViewEditable(): boolean {
    if (!this.editable) return false;
    return this.interactionMode !== "viewing";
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
      editable: () => this.isViewEditable(),
      dispatchTransaction: (transaction) => this.dispatch(transaction),
      handleTextInput: (_viewInstance, _from, _to, text) =>
        this.handleSuggestTextInput(text),
      handleKeyDown: (view, event) => {
        // ProseMirror treats a DOM jump to the start just after focus as a
        // browser reset. Record explicit navigation before the next edit.
        if ((event.ctrlKey || event.metaKey) && !event.altKey && !event.shiftKey &&
            !event.isComposing && (event.key === "Home" || event.key === "End")) {
          this.commitInlineSuggestDraft();
          const doc = view.state.doc;
          this.dispatchSelection(event.key === "Home" ? Selection.atStart(doc) : Selection.atEnd(doc), true);
          return true;
        }
        return this.handleSuggestKeyDown(event);
      },
      handlePaste: (viewInstance, event) =>
        this.handlePaste(viewInstance, event),
      handleDOMEvents: {
        mousedown: (_view, event) => {
          if (event.button !== 0 || !(event.target instanceof Element)) return false;
          const widget = event.target.closest<HTMLElement>(".teff-suggestion-ins");
          if (widget && this.editable && this.interactionMode !== "viewing") {
            const offset = this.widgetOffset(widget, event.clientX, event.clientY);
            if (widget.classList.contains("teff-draft-ins") && this.inlineDraft) {
              event.preventDefault();
              this.applyInlineDraft(this.inlineDraft,
                renderedOffsetToMarkdownOffset(this.inlineDraft.replacement, offset), false);
              return true;
            }
            const { discussionId, proposalId } = widget.dataset;
            if (discussionId && proposalId &&
                this.options.onEditProposal?.(discussionId, proposalId, offset)) {
              event.preventDefault();
              return true;
            }
          }
          this.commitInlineSuggestDraft();
          return false;
        },
        click: (_view, event) => {
          const target = event.target;
          if (!(target instanceof Element)) return false;
          if (!this.view.state.selection.empty) return false;
          if (this.inlineDraft && target.closest(".teff-suggestion-ins")) return true;
          const annotated = target.closest<HTMLElement>("[data-discussion-id]");
          // Keep the text caret when the user clicks editable highlighted prose.
          const widget = annotated?.matches(".teff-suggestion-ins, .teff-anchor-dot, .teff-discussion-pin");
          this.options.onDiscussionClick?.(annotated?.dataset["discussionId"] ?? null, !!widget);
          return false;
        },
      },
      nodeViews:
        this.mode === "rendered"
          ? {
              list_item: (node, view, getPos) =>
                new TaskListItemView(node, view, getPos),
            }
          : {},
      attributes: {
        class: `teff-editor teff-editor-${this.mode}`,
        spellcheck: this.mode === "rendered" ? "true" : "false",
        "aria-label":
          this.mode === "rendered"
            ? "Document editor"
            : "Markdown source editor",
      },
    });
  }

  private undoCommand(): Command {
    return () => this.undo();
  }

  private redoCommand(): Command {
    return () => this.redo();
  }

  private sourcePlugins(): Plugin[] {
    return [
      keymap({
        "Mod-z": this.undoCommand(),
        "Shift-Mod-z": this.redoCommand(),
        "Mod-y": this.redoCommand(),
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
        ? newlineInCode
        : chainCommands(newlineInCode, splitListItem(itemType));
    const tabCommand: Command =
      itemType === undefined
        ? chainCommands(goToNextCell(1), insertCodeTab)
        : chainCommands(goToNextCell(1), sinkListItem(itemType), insertCodeTab);
    const shiftTabCommand: Command =
      itemType === undefined
        ? goToNextCell(-1)
        : chainCommands(goToNextCell(-1), liftListItem(itemType));
    return [
      buildMarkdownInputRules(),
      keymap({
        "Mod-z": this.undoCommand(),
        "Shift-Mod-z": this.redoCommand(),
        "Mod-y": this.redoCommand(),
        "Mod-b": markCommand("strong"),
        "Mod-i": markCommand("em"),
        "Mod-Shift-s": markCommand("strikethrough"),
        "Mod-e": markCommand("code"),
        "Mod-`": markCommand("code"),
        Enter: listEnter,
        Tab: tabCommand,
        "Shift-Tab": shiftTabCommand,
      }),
      keymap(baseKeymap),
      gapCursor(),
      tableEditing(),
      createDecorationPlugin(),
    ];
  }

  private widgetOffset(widget: HTMLElement, x: number, y: number): number {
    const point = document.caretPositionFromPoint?.(x, y);
    const fallback = point ? null : document.caretRangeFromPoint?.(x, y);
    const node = point?.offsetNode ?? fallback?.startContainer;
    if (node && widget.contains(node)) {
      const prefix = document.createRange();
      prefix.selectNodeContents(widget);
      prefix.setEnd(node, point?.offset ?? fallback!.startOffset);
      return prefix.toString().length;
    }
    // Some WebViews report the edge of the non-editable widget instead.
    const walker = document.createTreeWalker(widget, NodeFilter.SHOW_TEXT);
    const range = document.createRange();
    let seen = 0;
    for (let text = walker.nextNode(); text; text = walker.nextNode()) {
      const value = text.textContent ?? "";
      for (let i = 0; i < value.length; i = nextCharacter(value, i)) {
        range.setStart(text, i);
        range.setEnd(text, nextCharacter(value, i));
        const rect = range.getBoundingClientRect();
        if (y < rect.top || (y <= rect.bottom && x <= rect.left + rect.width / 2)) return seen + i;
      }
      seen += value.length;
    }
    return seen;
  }

  editProposal(capture: SuggestedEditCapture, offset: number): void {
    this.commitInlineSuggestDraft();
    this.selectByteRange({ start: capture.range.end, end: capture.range.end });
    const earlier = this.suggestionUndo.find((step) => step.target.versionId &&
      step.target.versionId === capture.target?.versionId);
    if (earlier) capture.target = earlier.target;
    this.applyInlineDraft(capture, renderedOffsetToMarkdownOffset(capture.replacement, offset), false);
  }

  resetHistory(): void {
    this.suggestionUndo = [];
    this.suggestionRedo = [];
    this.historyUndo = [];
    this.historyRedo = [];
    this.historyGroupActive = false;
  }

  private applyInlineDraft(next: SuggestedEditCapture, caret = next.replacement.length, record = true): void {
    const before = this.inlineDraft;
    const target = next.target ?? before?.target ?? {};
    if (record) {
      this.suggestionUndo.push(before ?? {
        ...next, target, replacement: next.originalText, caret: next.originalText.length,
      });
      if (this.suggestionUndo.length > 300) this.suggestionUndo.shift();
      this.suggestionRedo = [];
    }
    target.latest = next.replacement;
    this.inlineDraft = { ...next, target, caret };
    this.setDraftSuggestion(this.inlineDraft);
    // Collapse browser text selection to the draft end so the native selection
    // highlight doesn't obscure the inline red strikethrough + green insertion.
    if (this.view.state.selection.from !== this.view.state.selection.to) {
      this.suppressCallbacks = true;
      try {
        this.selectByteRange({ start: next.range.end, end: next.range.end });
      } finally {
        this.suppressCallbacks = false;
      }
      this.options.onSelectionChange(this.getSelectionRange(), null);
    }
    this.options.onSuggestEdit?.(this.inlineDraft);
    if (next.replacement === next.originalText && record) this.commitInlineSuggestDraft();
    // Keep keyboard focus pinned to the document canvas during inline typing.
    if (document.activeElement !== this.view.dom) {
      this.view.focus();
    }
  }

  private handleSuggestTextInput(text: string): boolean {
    if (this.interactionMode !== "suggesting" || !this.editable) return false;
    if (text.length === 0) return false;
    if (this.inlineDraft !== null) {
      const { replacement, caret } = this.inlineDraft;
      this.applyInlineDraft({
        ...this.inlineDraft,
        replacement: replacement.slice(0, caret) + text + replacement.slice(caret),
      }, caret + text.length);
      return true;
    }
    const range = this.getSelectionRange();
    if (range === null) return false;
    const originalText = sliceBodyBytes(this.sourceBody, range.start, range.end);
    this.applyInlineDraft({
      range,
      originalText,
      replacement: text,
    });
    return true;
  }

  private handleSuggestKeyDown(event: KeyboardEvent): boolean {
    if (this.interactionMode !== "suggesting" || !this.editable) return false;
    if (event.isComposing) return false;
    const mod = event.metaKey || event.ctrlKey;

    if (event.key === "Escape" && this.inlineDraft !== null) {
      event.preventDefault();
      this.commitInlineSuggestDraft();
      return true;
    }

    // The preview is a widget, not part of ProseMirror's editable document.
    // Correcting a typo inside it must not start a second suggestion.
    const draft = this.inlineDraft;
    if (draft && !mod && !event.altKey && (!event.shiftKey || event.key === "Backspace")) {
      const { replacement, caret } = draft;
      if ((event.key === "ArrowLeft" || event.key === "Backspace") && caret > 0) {
        event.preventDefault();
        const previous = previousCharacter(replacement, caret);
        this.applyInlineDraft(event.key === "ArrowLeft" ? draft : {
          ...draft, replacement: replacement.slice(0, previous) + replacement.slice(caret),
        }, previous, event.key !== "ArrowLeft");
        return true;
      }
      if ((event.key === "ArrowRight" || event.key === "Delete") && caret < replacement.length) {
        event.preventDefault();
        const next = nextCharacter(replacement, caret);
        if (event.key === "ArrowRight") this.applyInlineDraft(draft, next, false);
        else this.applyInlineDraft({
          ...draft, replacement: replacement.slice(0, caret) + replacement.slice(next),
        }, caret);
        return true;
      }
    }

    if (mod && !event.altKey && ["z", "y"].includes(event.key.toLowerCase())) {
      event.preventDefault();
      if (event.key.toLowerCase() === "z" && !event.shiftKey) this.undo();
      else this.redo();
      return true;
    }

    if (event.key === "Enter" && mod && this.inlineDraft !== null) {
      event.preventDefault();
      this.commitInlineSuggestDraft();
      return true;
    }

    if (event.key === "Enter" && !mod && !event.altKey) {
      event.preventDefault();
      return this.handleSuggestTextInput("\n");
    }

    // Intercept printable characters directly on keydown BEFORE WebKitGTK
    // mutates contenteditable DOM next to a Decoration.widget, guaranteeing
    // continuous multi-character typing without focus loss.
    if (event.key.length === 1 && !mod && !event.altKey) {
      event.preventDefault();
      return this.handleSuggestTextInput(event.key);
    }

    // Once persisted, an edit has a fixed target. Deleting adjacent original
    // text must not silently change the target of an existing discussion.
    if (draft && (draft.target.discussionId || draft.target.writing) && !mod &&
        (event.key === "Backspace" || event.key === "Delete")) {
      const edge = event.key === "Backspace" ? draft.range.start : draft.range.end;
      this.commitInlineSuggestDraft();
      this.selectByteRange({ start: edge, end: edge });
    }

    if (event.key === "Backspace" && !mod) {
      event.preventDefault();
      if (this.inlineDraft !== null) {
        if (this.inlineDraft.range.start > 0) {
          const nextStart = prevCharByteOffset(
            this.sourceBody,
            this.inlineDraft.range.start,
          );
          const nextRange = { start: nextStart, end: this.inlineDraft.range.end };
          this.applyInlineDraft({
            range: nextRange,
            originalText: sliceBodyBytes(
              this.sourceBody,
              nextRange.start,
              nextRange.end,
            ),
            replacement: this.inlineDraft.replacement,
          }, 0);
        }
        return true;
      }
      const range = this.getSelectionRange();
      if (range === null) return true;
      if (range.end > range.start) {
        this.applyInlineDraft({
          range,
          originalText: sliceBodyBytes(this.sourceBody, range.start, range.end),
          replacement: "",
        });
      } else if (range.start > 0) {
        const prevStart = prevCharByteOffset(this.sourceBody, range.start);
        const delRange = { start: prevStart, end: range.start };
        this.applyInlineDraft({
          range: delRange,
          originalText: sliceBodyBytes(
            this.sourceBody,
            delRange.start,
            delRange.end,
          ),
          replacement: "",
        });
      }
      return true;
    }

    if (event.key === "Delete" && !mod) {
      event.preventDefault();
      if (this.inlineDraft !== null) {
        const nextEnd = nextCharByteOffset(
          this.sourceBody,
          this.inlineDraft.range.end,
        );
        if (nextEnd > this.inlineDraft.range.end) {
          const nextRange = { start: this.inlineDraft.range.start, end: nextEnd };
          this.applyInlineDraft({
            ...this.inlineDraft,
            range: nextRange,
            originalText: sliceBodyBytes(
              this.sourceBody,
              nextRange.start,
              nextRange.end,
            ),
          });
        }
        return true;
      }
      const range = this.getSelectionRange();
      if (range === null) return true;
      if (range.end > range.start) {
        this.applyInlineDraft({
          range,
          originalText: sliceBodyBytes(this.sourceBody, range.start, range.end),
          replacement: "",
        });
      } else {
        const nextEnd = nextCharByteOffset(this.sourceBody, range.end);
        if (nextEnd > range.end) {
          const delRange = { start: range.end, end: nextEnd };
          this.applyInlineDraft({
            range: delRange,
            originalText: sliceBodyBytes(
              this.sourceBody,
              delRange.start,
              delRange.end,
            ),
            replacement: "",
          });
        }
      }
      return true;
    }

    if (
      this.inlineDraft !== null &&
      (event.key === "ArrowLeft" ||
        event.key === "ArrowRight" ||
        event.key === "ArrowUp" ||
        event.key === "ArrowDown" ||
        event.key === "Home" ||
        event.key === "End" ||
        event.key === "PageUp" ||
        event.key === "PageDown" ||
        event.key === "Tab" ||
        (mod && event.key.toLowerCase() === "a"))
    ) {
      this.commitInlineSuggestDraft();
      return false;
    }

    return false;
  }

  commitInlineSuggestDraft(): void {
    const draft = this.inlineDraft;
    if (draft === null) return;
    this.inlineDraft = null;
    this.setDraftSuggestion(null);
    this.options.onSuggestCommit?.();
  }

  private restoreSuggestion(from: InlineEdit[], to: InlineEdit[]): boolean {
    const step = from.pop();
    if (!step) return false;
    const current = this.inlineDraft;
    if (current?.target !== step.target) this.commitInlineSuggestDraft();
    // A series of backspaces widens the target before its first save.
    // Undo restores just the removed characters inside that fixed target.
    const range = step.target.range ?? step.range;
    const prefix = sliceBodyBytes(this.sourceBody, range.start, step.range.start);
    const suffix = sliceBodyBytes(this.sourceBody, step.range.end, range.end);
    const restored = {
      ...step, range, originalText: prefix + step.originalText + suffix,
      replacement: prefix + step.replacement + suffix, caret: prefix.length + step.caret,
    };
    const previous = step.target.latest ?? step.target.saved ?? step.originalText;
    to.push(current?.target === step.target ? current :
      { ...restored, replacement: previous, caret: previous.length });
    this.selectByteRange({ start: range.end, end: range.end });
    this.applyInlineDraft(restored, restored.caret, false);
    if (restored.replacement === restored.originalText) this.commitInlineSuggestDraft();
    return true;
  }

  private handlePaste(view: EditorView, event: ClipboardEvent): boolean {
    const clipboard = event.clipboardData;
    if (clipboard === null) return false;
    const text = clipboard.getData("text/plain");
    if (text === "") return false;
    if (this.interactionMode === "suggesting" && this.editable) {
      event.preventDefault();
      return this.handleSuggestTextInput(text);
    }
    if (this.mode !== "source") return false;
    event.preventDefault();
    this.dispatchHistoryBoundary(
      view.state.tr.insertText(text).scrollIntoView(),
    );
    return true;
  }

  private interceptAsSuggestion(
    oldBody: string,
    newBody: string,
  ): boolean {
    const edits = computeBodyEdits(oldBody, newBody);
    if (edits.length === 0) return false;
    const first = edits[0]!;
    const last = edits[edits.length - 1]!;
    const bodyBytes = encodeUtf8(oldBody);
    const originalText = decodeUtf8(bodyBytes.slice(first.start, last.end));
    let replacement = "";
    if (edits.length === 1) {
      replacement = decodeUtf8(Uint8Array.from(first.replacement));
    } else {
      const startUtf16 = utf8OffsetToUtf16(oldBody, first.start) ?? 0;
      const tailLen = bodyBytes.length - last.end;
      const newBytes = encodeUtf8(newBody);
      const repEnd = Math.max(first.start, newBytes.length - tailLen);
      replacement =
        decodeUtf8(newBytes.slice(first.start, repEnd)) ||
        newBody.slice(startUtf16);
    }
    this.applyInlineDraft({
      range: { start: first.start, end: last.end },
      originalText,
      replacement,
    });
    return true;
  }

  private dispatch(transaction: Transaction): void {
    const beforeSelection = this.getSelectionRange();
    const oldDoc = this.view.state.doc;
    const nextState = this.view.state.apply(transaction);
    const isRemote =
      this.suppressCallbacks || transaction.getMeta("teffRemote") === true;

    if (this.mode === "source") {
      const beforeBody = this.sourceBody;
      const nextBody = docToBody(nextState.doc);
      const changed = nextBody !== beforeBody;
      if (changed && !isRemote && this.interactionMode === "suggesting") {
        this.interceptAsSuggestion(beforeBody, nextBody);
        return;
      }
      if (changed && !isRemote) {
        this.recordHistoryEdit(
          beforeBody,
          nextBody,
          beforeSelection,
          transaction,
        );
      }
      this.view.updateState(nextState);
      if (changed) this.sourceBody = nextBody;
      if (isRemote) return;
      if (changed) this.options.onChange(nextBody);
      if (changed || transaction.selectionSet) {
        this.emitSelection();
        this.emitFormatState();
      }
      return;
    }

    if (!transaction.docChanged) {
      this.view.updateState(nextState);
      if (!isRemote && transaction.selectionSet) {
        this.emitSelection();
        this.emitFormatState();
      }
      return;
    }

    if (isRemote) {
      this.view.updateState(nextState);
      this.emitOutline();
      this.emitFormatState();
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

    if (
      this.interactionMode === "suggesting" &&
      change.edits.length > 0 &&
      change.body !== this.sourceBody
    ) {
      this.interceptAsSuggestion(this.sourceBody, change.body);
      return;
    }

    if (change.edits.length > 0 && change.body !== this.sourceBody) {
      this.recordHistoryEdit(
        this.sourceBody,
        change.body,
        beforeSelection,
        transaction,
      );
    }
    this.view.updateState(nextState);
    if (change.edits.length === 0 || change.body === this.sourceBody) {
      this.sourceMap = buildRenderedSourceMap(this.sourceBody, nextState.doc);
      if (transaction.selectionSet) {
        this.emitSelection();
        this.emitFormatState();
      }
      return;
    }
    this.sourceBody = change.body;
    this.sourceMap = buildRenderedSourceMap(this.sourceBody, nextState.doc);
    this.options.onChange(change.body);
    this.emitOutline();
    this.emitSelection();
    this.emitFormatState();
  }

  private emitSelection(): void {
    const range = this.getSelectionRange();
    const rect =
      range !== null && range.end > range.start
        ? this.getSelectionRect()
        : null;
    this.options.onSelectionChange(range, rect);
  }

  private emitOutline(): void {
    if (this.options.onOutlineChange === undefined) return;
    if (this.mode === "rendered") {
      this.options.onOutlineChange(extractOutline(this.view.state.doc));
    } else {
      const parsed = parseRenderedMarkdown(this.sourceBody);
      this.options.onOutlineChange(extractOutline(parsed));
    }
  }

  private emitFormatState(): void {
    if (this.options.onFormatStateChange === undefined) return;
    this.options.onFormatStateChange(this.getFormatState());
  }

  getOutline(): OutlineHeading[] {
    if (this.mode === "rendered") {
      return extractOutline(this.view.state.doc);
    }
    return extractOutline(parseRenderedMarkdown(this.sourceBody));
  }

  getFormatState(): EditorFormatState {
    if (this.mode !== "rendered") {
      return { ...DEFAULT_FORMAT_STATE };
    }
    const state = this.view.state;
    const { from, $from, to, empty } = state.selection;
    const hasMark = (markName: string): boolean => {
      const markType = RENDERED_SCHEMA.marks[markName];
      if (markType === undefined) return false;
      if (empty) {
        return Boolean(
          markType.isInSet(state.storedMarks || $from.marks()),
        );
      }
      return state.doc.rangeHasMark(from, to, markType);
    };

    let linkHref: string | null = null;
    const linkType = RENDERED_SCHEMA.marks.link;
    if (linkType !== undefined) {
      const activeLink = linkType.isInSet(state.storedMarks || $from.marks());
      if (activeLink !== undefined) {
        linkHref = String(activeLink.attrs["href"] ?? "");
      } else if (!empty) {
        state.doc.nodesBetween(from, to, (node) => {
          if (linkHref !== null) return false;
          const found = linkType.isInSet(node.marks);
          if (found !== undefined) {
            linkHref = String(found.attrs["href"] ?? "");
            return false;
          }
          return true;
        });
      }
    }

    const parent = $from.parent;
    let blockType: EditorFormatState["blockType"] = "other";
    let headingLevel: number | null = null;
    let codeLanguage = "";
    if (parent.type === RENDERED_SCHEMA.nodes.paragraph) {
      blockType = "paragraph";
    } else if (parent.type === RENDERED_SCHEMA.nodes.heading) {
      blockType = "heading";
      headingLevel = Number(parent.attrs["level"] ?? 1);
    } else if (parent.type === RENDERED_SCHEMA.nodes.code_block) {
      blockType = "code_block";
      codeLanguage = String(parent.attrs["params"] ?? "");
    }

    let bulletList = false;
    let orderedList = false;
    let taskList = false;
    let blockquote = false;
    for (let depth = $from.depth; depth > 0; depth -= 1) {
      const ancestor = $from.node(depth);
      if (ancestor.type === RENDERED_SCHEMA.nodes.list_item) {
        if (ancestor.attrs["checked"] !== null) {
          taskList = true;
        }
      } else if (ancestor.type === RENDERED_SCHEMA.nodes.bullet_list) {
        bulletList = true;
      } else if (ancestor.type === RENDERED_SCHEMA.nodes.ordered_list) {
        orderedList = true;
      } else if (ancestor.type === RENDERED_SCHEMA.nodes.blockquote) {
        blockquote = true;
      }
    }

    return {
      strong: hasMark("strong"),
      em: hasMark("em"),
      strikethrough: hasMark("strikethrough"),
      code: hasMark("code"),
      linkHref,
      blockType,
      headingLevel,
      bulletList: bulletList && !taskList,
      orderedList,
      taskList,
      blockquote,
      inTable: isInTable(state),
      codeLanguage,
    };
  }

  getSelectionRect(): SelectionScreenRect | null {
    const { from, to } = this.view.state.selection;
    if (from === to) return null;
    try {
      const start = this.view.coordsAtPos(from);
      const end = this.view.coordsAtPos(to);
      const top = Math.min(start.top, end.top);
      const bottom = Math.max(start.bottom, end.bottom);
      const left = Math.min(start.left, end.left);
      const right = Math.max(start.right, end.right);
      return {
        top,
        left,
        bottom,
        right,
        width: Math.max(1, right - left),
        height: Math.max(1, bottom - top),
      };
    } catch {
      return null;
    }
  }

  /**
   * Computes the vertical top offset (relative to `scrollContainer`) for each
   * discussion anchor currently resolved in the editor DOM, so right-margin
   * cards can align beside their highlighted text.
   */
  getDiscussionAnchorTops(
    scrollContainer: HTMLElement,
    composer?: ByteRange,
  ): Record<string, number> {
    const result: Record<string, number> = {};
    const containerRect = scrollContainer.getBoundingClientRect();
    const scrollTop = scrollContainer.scrollTop;
    if (composer) {
      const offset = this.sourceMap
        ? renderedRangeForSourceBytes(this.sourceMap, composer)?.from
        : (utf8OffsetToUtf16(this.sourceBody, composer.start) ?? 0) + 1;
      if (offset !== undefined) {
        result["composer"] = this.view.coordsAtPos(offset).top - containerRect.top + scrollTop;
      }
    }
    const nodes = this.view.dom.querySelectorAll<HTMLElement>(
      "[data-discussion-id]",
    );
    for (const node of nodes) {
      const id = node.dataset["discussionId"];
      if (id === undefined || id in result) continue;
      const rect = node.getBoundingClientRect();
      if (rect.height === 0 && rect.width === 0) continue;
      result[id] = Math.max(0, Math.round(rect.top - containerRect.top + scrollTop));
    }
    return result;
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

  private dispatchSelection(
    selection: Selection,
    scrollIntoView: boolean,
  ): void {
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

  scrollToPos(pos: number): void {
    const doc = this.view.state.doc;
    const clamped = Math.min(Math.max(pos + 1, 1), doc.content.size);
    try {
      this.dispatchSelection(TextSelection.near(doc.resolve(clamped)), true);
      this.focus();
    } catch {
      // Ignore if position is out of bounds after edits.
    }
  }

  scrollToHeading(heading: OutlineHeading): void {
    if (this.mode === "rendered") {
      this.scrollToPos(heading.pos);
      return;
    }
    const text = this.getBody();
    const prefix = "#".repeat(Math.max(1, Math.min(6, heading.level)));
    const lines = text.split("\n");
    let offset = 0;
    let foundOffset: number | null = null;
    for (const line of lines) {
      const clean = line.replace(/\r$/, "").trim();
      if (
        clean.startsWith(`${prefix} `) &&
        clean.slice(prefix.length).trim().replace(/\s+#+$/, "") === heading.text
      ) {
        foundOffset = offset;
        break;
      }
      offset += line.length + 1;
    }
    if (foundOffset === null) {
      const fallback = text.indexOf(heading.text);
      if (fallback >= 0) foundOffset = fallback;
    }
    if (foundOffset !== null) {
      const pmPos = Math.min(1 + foundOffset, this.view.state.doc.content.size);
      try {
        this.dispatchSelection(
          TextSelection.create(this.view.state.doc, pmPos, pmPos),
          true,
        );
        this.focus();
      } catch {
        // Ignore if position is out of bounds.
      }
    }
  }

  collapseSelection(): void {
    const { selection, doc } = this.view.state;
    if (!selection.empty) this.dispatchSelection(TextSelection.near(doc.resolve(selection.to)), false);
  }

  scrollToDiscussion(id: string): void {
    // Don't select the quoted text: the next keystroke would replace it.
    this.view.dom.querySelector(`[data-discussion-id="${CSS.escape(id)}"]`)
      ?.scrollIntoView({ block: "nearest" });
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
        const from = Math.min(Math.max(fromUtf16 ?? 0, 0), body.length);
        const to = Math.min(Math.max(toUtf16 ?? from, from), body.length);
        transaction.setSelection(
          TextSelection.create(transaction.doc, 1 + from, 1 + to),
        );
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
        this.view.dispatch(transaction);
      }
    } finally {
      this.suppressCallbacks = false;
    }
    this.emitOutline();
    this.emitSelection();
    this.emitFormatState();
  }

  setMode(mode: EditorSurfaceMode): void {
    if (this.mode === mode) return;
    const body = this.getBody();
    const preserved = this.getSelectionRange();
    this.mode = mode;
    this.historyGroupActive = false;
    this.historyLastTime = 0;
    this.suppressCallbacks = true;
    const oldView = this.view;
    try {
      const state = this.buildState(body);
      oldView.destroy();
      this.view = this.createView(state);
      this.view.dom.classList.toggle(
        "is-inline-suggesting",
        this.inlineDraft !== null,
      );
      this.updateDecorations(
        this.lastDocumentView,
        this.lastSelectedDiscussionId,
        this.draftSuggestion,
      );
      this.restoreSelectionAfterRebuild(preserved);
    } finally {
      this.suppressCallbacks = false;
    }
    this.emitOutline();
    this.emitSelection();
    this.emitFormatState();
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
        // Keep default selection.
      }
      return;
    }
    if (this.sourceMap === null) return;
    const positions = renderedRangeForSourceBytes(this.sourceMap, range);
    if (positions === null) return;
    this.setRenderedSelection(positions.from, positions.to);
  }

  setDraftSuggestion(draft: DraftSuggestionPreview | null): void {
    if (!draft && !this.draftSuggestion && !this.inlineDraft) return;
    this.draftSuggestion = draft;
    if (draft === null) {
      this.inlineDraft = null;
    }
    this.view.dom.classList.toggle(
      "is-inline-suggesting",
      this.inlineDraft !== null,
    );
    this.updateDecorations(
      this.lastDocumentView,
      this.lastSelectedDiscussionId,
      draft,
    );
  }

  updateDecorations(
    view: DocumentView | null,
    selectedDiscussionId: string | null,
    draftSuggestion: DraftSuggestionPreview | null = this.draftSuggestion,
  ): UnresolvedAnchors {
    this.lastDocumentView = view;
    this.lastSelectedDiscussionId = selectedDiscussionId;
    if (draftSuggestion && this.inlineDraft?.target.discussionId) {
      draftSuggestion = { ...draftSuggestion, discussionId: this.inlineDraft.target.discussionId };
    }
    this.draftSuggestion = draftSuggestion;
    if (this.mode === "source") {
      const decorations = buildDecorationSet(
        this.view.state.doc,
        view,
        selectedDiscussionId,
        draftSuggestion,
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
      return this.getUnresolvedAnchors();
    }
    const result = buildRenderedDecorationSet(
      this.view.state.doc,
      this.sourceMap,
      view,
      selectedDiscussionId,
      draftSuggestion,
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
    this.view.setProps({ editable: () => this.isViewEditable() });
  }

  private dispatchHistoryBoundary(transaction: Transaction): void {
    transaction.setMeta("teffHistoryBoundary", true);
    this.view.dispatch(transaction);
  }

  private recordHistoryEdit(
    oldBody: string,
    newBody: string,
    selectionBefore: ByteRange | null,
    transaction: Transaction,
  ): void {
    if (oldBody === newBody) return;
    this.suggestionUndo = [];
    this.suggestionRedo = [];
    const now =
      typeof performance !== "undefined" ? performance.now() : Date.now();
    const boundary =
      transaction.getMeta("teffHistoryBoundary") === true;
    const extend =
      !boundary &&
      this.historyGroupActive &&
      now - this.historyLastTime <= HISTORY_GROUP_DELAY_MS;
    if (!extend) {
      this.historyUndo.push({ body: oldBody, selection: selectionBefore });
      if (this.historyUndo.length > 300) this.historyUndo.shift();
    }
    this.historyRedo = [];
    this.historyGroupActive = true;
    this.historyLastTime = now;
  }

  private restoreHistorySnapshot(snapshot: HistorySnapshot): void {
    const beforeBody = this.getBody();
    const changed = beforeBody !== snapshot.body;
    this.sourceBody = snapshot.body;
    this.suppressCallbacks = true;
    try {
      if (this.mode === "source") {
        const paragraph = bodyToDoc(snapshot.body).firstChild;
        if (paragraph === null) return;
        const state = this.view.state;
        const transaction = state.tr
          .replaceWith(0, state.doc.content.size, paragraph)
          .setMeta("teffRemote", true);
        const text = snapshot.body;
        const fromUtf16 =
          snapshot.selection === null
            ? 0
            : utf8OffsetToUtf16(text, snapshot.selection.start);
        const toUtf16 =
          snapshot.selection === null
            ? fromUtf16
            : utf8OffsetToUtf16(text, snapshot.selection.end);
        const from = Math.min(Math.max(fromUtf16 ?? 0, 0), text.length);
        const to = Math.min(Math.max(toUtf16 ?? from, from), text.length);
        transaction.setSelection(
          TextSelection.create(transaction.doc, 1 + from, 1 + to),
        );
        this.view.dispatch(transaction);
      } else {
        const freshDoc = parseRenderedMarkdown(snapshot.body);
        const freshMap = buildRenderedSourceMap(snapshot.body, freshDoc);
        this.sourceMap = freshMap;
        const state = this.view.state;
        const transaction = state.tr
          .replaceWith(
            0,
            state.doc.content.size,
            freshDoc.content,
          )
          .setMeta("teffRemote", true);
        const mapped =
          snapshot.selection === null
            ? null
            : renderedRangeForSourceBytes(freshMap, snapshot.selection);
        if (mapped !== null) {
          transaction.setSelection(
            TextSelection.create(transaction.doc, mapped.from, mapped.to),
          );
        } else {
          transaction.setSelection(Selection.atStart(transaction.doc));
        }
        this.view.dispatch(transaction);
      }
    } finally {
      this.suppressCallbacks = false;
    }
    if (changed) this.options.onChange(snapshot.body);
    this.emitOutline();
    this.emitSelection();
    this.emitFormatState();
  }

  private runRenderedCommand(command: Command): boolean {
    if (this.mode !== "rendered") return false;
    const dispatch = (transaction: Transaction): void => {
      this.dispatchHistoryBoundary(transaction);
    };
    return command(this.view.state, dispatch, this.view);
  }

  undo(): boolean {
    if (!this.editable || this.interactionMode === "viewing") return false;
    if (this.interactionMode === "suggesting") {
      return this.restoreSuggestion(this.suggestionUndo, this.suggestionRedo);
    }
    const previous = this.historyUndo.pop();
    if (previous === undefined) return false;
    const current: HistorySnapshot = {
      body: this.getBody(),
      selection: this.getSelectionRange(),
    };
    this.historyRedo.push(current);
    this.historyGroupActive = false;
    this.historyLastTime = 0;
    this.restoreHistorySnapshot(previous);
    return true;
  }

  redo(): boolean {
    if (!this.editable || this.interactionMode === "viewing") return false;
    if (this.interactionMode === "suggesting") {
      return this.restoreSuggestion(this.suggestionRedo, this.suggestionUndo);
    }
    const next = this.historyRedo.pop();
    if (next === undefined) return false;
    const current: HistorySnapshot = {
      body: this.getBody(),
      selection: this.getSelectionRange(),
    };
    this.historyUndo.push(current);
    this.historyGroupActive = false;
    this.historyLastTime = 0;
    this.restoreHistorySnapshot(next);
    return true;
  }

  toggleMark(name: "strong" | "em" | "code" | "strikethrough"): boolean {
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

  setCodeBlockLanguage(language: string): boolean {
    if (this.mode !== "rendered") return false;
    const { $from } = this.view.state.selection;
    if ($from.parent.type !== RENDERED_SCHEMA.nodes.code_block) return false;
    const pos = $from.before($from.depth);
    this.dispatchHistoryBoundary(
      this.view.state.tr.setNodeMarkup(pos, undefined, {
        ...$from.parent.attrs,
        params: language.trim(),
      }),
    );
    return true;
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

  toggleTaskList(): boolean {
    if (this.mode !== "rendered") return false;
    const bulletType = RENDERED_SCHEMA.nodes.bullet_list;
    const itemType = listItemType();
    if (bulletType === undefined || itemType === undefined) return false;
    const state = this.view.state;
    const $from = state.selection.$from;
    for (let depth = $from.depth; depth > 0; depth -= 1) {
      const node = $from.node(depth);
      if (node.type === itemType) {
        const pos = $from.before(depth);
        const current = node.attrs["checked"] as boolean | null;
        this.dispatchHistoryBoundary(
          state.tr.setNodeMarkup(pos, undefined, {
            ...node.attrs,
            checked: current === null ? false : null,
          }),
        );
        return true;
      }
    }
    const wrapped = this.runRenderedCommand(wrapInList(bulletType));
    if (!wrapped) return false;
    const nextState = this.view.state;
    const nextFrom = nextState.selection.$from;
    for (let depth = nextFrom.depth; depth > 0; depth -= 1) {
      const node = nextFrom.node(depth);
      if (node.type === itemType) {
        this.dispatchHistoryBoundary(
          nextState.tr.setNodeMarkup(nextFrom.before(depth), undefined, {
            ...node.attrs,
            checked: false,
          }),
        );
        return true;
      }
    }
    return true;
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

  insertHorizontalRule(): boolean {
    if (this.mode !== "rendered") return false;
    const hr = RENDERED_SCHEMA.nodes.horizontal_rule;
    if (hr === undefined) return false;
    this.dispatchHistoryBoundary(
      this.view.state.tr.replaceSelectionWith(hr.create()),
    );
    return true;
  }

  insertTable(rows = 3, cols = 3): boolean {
    if (this.mode !== "rendered") return false;
    const tableType = RENDERED_SCHEMA.nodes["table"];
    const rowType = RENDERED_SCHEMA.nodes["table_row"];
    const headerType = RENDERED_SCHEMA.nodes["table_header"];
    const cellType = RENDERED_SCHEMA.nodes["table_cell"];
    const paragraphType = RENDERED_SCHEMA.nodes.paragraph;
    if (!tableType || !rowType || !headerType || !cellType || !paragraphType) {
      return false;
    }
    const headerCells = Array.from({ length: cols }, (_, index) =>
      headerType.create(null, [
        paragraphType.create(null, [
          RENDERED_SCHEMA.text(`Column ${index + 1}`),
        ]),
      ]),
    );
    const bodyRows = Array.from({ length: Math.max(1, rows - 1) }, () =>
      rowType.create(
        null,
        Array.from({ length: cols }, () =>
          cellType.create(null, [paragraphType.create()]),
        ),
      ),
    );
    const tableNode = tableType.create(null, [
      rowType.create(null, headerCells),
      ...bodyRows,
    ]);
    this.dispatchHistoryBoundary(
      this.view.state.tr.replaceSelectionWith(tableNode).scrollIntoView(),
    );
    return true;
  }

  tableAction(
    action: "addRow" | "addColumn" | "deleteRow" | "deleteColumn" | "deleteTable",
  ): boolean {
    if (this.mode !== "rendered") return false;
    switch (action) {
      case "addRow":
        return this.runRenderedCommand(addRowAfter);
      case "addColumn":
        return this.runRenderedCommand(addColumnAfter);
      case "deleteRow":
        return this.runRenderedCommand(deleteRow);
      case "deleteColumn":
        return this.runRenderedCommand(deleteColumn);
      case "deleteTable":
        return this.runRenderedCommand(deleteTable);
    }
  }

  setLink(href: string | null): boolean {
    if (this.mode !== "rendered") return false;
    const linkType = RENDERED_SCHEMA.marks.link;
    if (linkType === undefined) return false;
    const state = this.view.state;
    const trimmed = (href ?? "").trim();
    const { from, to } = state.selection;
    if (trimmed.length === 0) {
      if (from === to) return false;
      const transaction = state.tr.removeMark(from, to, linkType);
      if (!transaction.docChanged) return false;
      this.dispatchHistoryBoundary(transaction);
      return true;
    }
    const safeHref = sanitizeLinkHref(trimmed);
    if (!safeHref) return false;
    if (from === to) {
      const textNode = RENDERED_SCHEMA.text(safeHref, [
        linkType.create({ href: safeHref, title: null }),
      ]);
      this.dispatchHistoryBoundary(
        state.tr.replaceSelectionWith(textNode, false),
      );
      return true;
    }
    const tr = state.tr
      .removeMark(from, to, linkType)
      .addMark(from, to, linkType.create({ href: safeHref, title: null }));
    this.dispatchHistoryBoundary(tr);
    return true;
  }

  private applyPresentation(): void {
    this.cleanupPresentation?.();
    this.cleanupPresentation = null;
    if (this.options.presentation && this.mode === "rendered") {
      this.cleanupPresentation = applyHostedPresentationToElement(
        this.view.dom,
        this.options.presentation,
      );
    }
  }

  findMatches(query: string): SearchMatch[] {
    const trimmed = query.trim();
    if (trimmed.length === 0) return [];
    const needle = trimmed.toLowerCase();
    const matches: SearchMatch[] = [];
    this.view.state.doc.descendants((node, pos) => {
      if (!node.isText) return true;
      const hay = (node.text ?? "").toLowerCase();
      let index = hay.indexOf(needle);
      while (index !== -1) {
        matches.push({ from: pos + index, to: pos + index + trimmed.length });
        index = hay.indexOf(needle, index + Math.max(1, trimmed.length));
      }
      return true;
    });
    return matches;
  }

  selectSearchMatch(match: SearchMatch): boolean {
    return this.setRenderedSelection(match.from, match.to);
  }

  replaceSearchMatch(match: SearchMatch, replacement: string): boolean {
    const tr = this.view.state.tr
      .insertText(replacement, match.from, match.to)
      .scrollIntoView();
    this.dispatchHistoryBoundary(tr);
    return true;
  }

  focus(): void {
    this.view.focus();
  }

  destroy(): void {
    this.cleanupPresentation?.();
    this.cleanupPresentation = null;
    window.removeEventListener("mousedown", this.handleOutsideMouseDown);
    this.view.destroy();
  }
}
