// Decorations render Teff comment highlights, Google Docs-style inline
// suggestion diffs (strikethrough deletion + green insertion), and lightweight
// Markdown syntax styling in Source mode. Backend anchors are UTF-8 byte
// offsets mapped to ProseMirror positions purely for display.

import type { Node as ProseMirrorNode } from "prosemirror-model";
import {
  Plugin,
  PluginKey,
  type EditorState,
  type Transaction,
} from "prosemirror-state";
import { Decoration, DecorationSet } from "prosemirror-view";

import type {
  AnchorView,
  DiscussionView,
  DocumentView,
  ProposalView,
} from "../api/types";
import {
  anchorRangeBytes,
  byteRangeToPmPositions,
  encodeUtf8,
  isProposalApplied,
  utf8OffsetToUtf16,
  type ByteRange,
} from "./offsets";
import {
  renderedRangeForSourceBytes,
  resolveAnchorInRendered,
  type RenderedSourceMap,
  type RenderedTextToken,
} from "./rendered";
import {
  appendReviewMarkdown,
  appendReviewMarkdownNodes,
  reviewMarkdownNodesWithCaret,
} from "./reviewMarkdown";

export interface DraftSuggestionPreview {
  range: ByteRange;
  replacement: string;
  caret?: number;
  discussionId?: string;
  versionId?: string;
}

export interface RenderedDecorationResult {
  decorations: DecorationSet;
  unresolvedDiscussions: string[];
  unresolvedProposals: string[];
}

function discussionClasses(
  discussion: DiscussionView,
  selected: boolean,
): string {
  const classes = [
    "teff-discussion",
    `health-${discussion.health}`,
    `status-${discussion.thread_status}`,
  ];
  classes.push(discussion.unresolved ? "is-unresolved" : "is-resolved");
  if (!discussion.synced) classes.push("is-desynced");
  if (discussion.opaque_quarantined) classes.push("is-quarantined");
  if (selected) classes.push("is-selected");
  return classes.join(" ");
}

function suggestionClasses(
  proposal: ProposalView,
  discussion: DiscussionView,
  selected: boolean,
): string {
  const classes = ["teff-suggestion", `verdict-${proposal.verdict}`];
  if (proposal.superseded) classes.push("is-superseded");
  if (proposal.rejected) classes.push("is-rejected");
  if (discussion.conflict !== null) classes.push("is-conflict");
  if (selected) classes.push("is-selected");
  return classes.join(" ");
}

function truncateTitle(text: string): string {
  const compact = text.replace(/\s+/g, " ").trim();
  return compact.length > 240 ? `${compact.slice(0, 237)}...` : compact;
}

function proposalAnchorForDisplay(
  discussion: DiscussionView,
  proposal: ProposalView,
): AnchorView | null {
  if (proposal.version.occurrence !== discussion.occurrence) {
    return null;
  }
  // Use the discussion's live anchor directly rather than combining a post-apply
  // marker_endpoint with a pre-apply version byte_length.
  return discussion.anchor;
}

function anchorPositions(
  body: string,
  bodyBytes: Uint8Array,
  anchor: AnchorView,
  textLength: number,
): { from: number; to: number; length: number } | null {
  const range = anchorRangeBytes(anchor, bodyBytes);
  if (range === null) return null;
  if (range.end > bodyBytes.length || range.start > range.end) return null;
  const positions = byteRangeToPmPositions(body, range);
  if (positions === null) return null;
  if (positions.from > positions.to) return null;
  if (positions.to > 1 + textLength) return null;
  return { ...positions, length: range.end - range.start };
}

function createDiscussionPin(
  discussion: DiscussionView,
  index: number,
  selected: boolean,
): HTMLElement {
  const pin = document.createElement("button");
  pin.type = "button";
  pin.className = discussionClasses(discussion, selected);
  pin.classList.add("teff-discussion-pin");
  pin.dataset["discussionId"] = discussion.id;
  pin.textContent = `#${index + 1}`;
  pin.title = truncateTitle(
    `${discussion.summary} (${discussion.thread_status})`,
  );
  pin.setAttribute(
    "aria-label",
    `Discussion ${index + 1}: ${discussion.summary}`,
  );
  return pin;
}

function setInlineWidgetIds(
  span: HTMLElement,
  discussionId: string | null,
  proposalId: string | null,
): void {
  if (discussionId !== null) span.dataset["discussionId"] = discussionId;
  if (proposalId !== null) span.dataset["proposalId"] = proposalId;
}

function createInlineInsertionWidget(
  text: string,
  className: string,
  discussionId: string | null,
  proposalId: string | null,
  title: string,
): HTMLElement {
  const span = document.createElement("span");
  span.className = className;
  setInlineWidgetIds(span, discussionId, proposalId);
  appendReviewMarkdown(span, text, { inline: true });
  span.title = title;
  return span;
}

function markdownDecorations(doc: ProseMirrorNode): Decoration[] {
  const text = doc.firstChild?.textContent ?? "";
  if (text.length === 0) return [];
  const decorations: Decoration[] = [];
  const lines = text.split("\n");
  let offset = 0;
  let inFence = false;
  const inlinePattern =
    /(\*\*[^*\n]+\*\*|__[^_\n]+__|~~[^~\n]+~~|`[^`\n]+`|\[[^\]\n]+\]\([^)\n]+\)|\*[^*\n]+\*|_[^_\n]+_)/g;

  for (let lineIndex = 0; lineIndex < lines.length; lineIndex += 1) {
    const line = lines[lineIndex] ?? "";
    const lineStart = offset;
    const lineEnd = lineStart + line.length;
    offset = lineEnd + 1;
    if (lineEnd <= lineStart) continue;

    const withoutCr = line.endsWith("\r") ? line.slice(0, -1) : line;
    const trimmedStart = withoutCr.trimStart();
    const isFence =
      trimmedStart.startsWith("```") || trimmedStart.startsWith("~~~");
    const classes: string[] = ["md-line"];

    if (isFence) {
      inFence = !inFence;
      classes.push("md-code-block", "md-fence");
    } else if (inFence) {
      classes.push("md-code-block");
    } else {
      const heading = /^(#{1,6})(?:\s|$)/.exec(withoutCr);
      if (heading !== null) {
        const level = heading[1]?.length ?? 1;
        classes.push("md-heading", `md-h${level}`);
      } else if (/^\s{0,3}>/.test(withoutCr)) {
        classes.push("md-blockquote");
      } else if (/^\s{0,3}(?:[-+*]|\d+[.)])\s/.test(withoutCr)) {
        classes.push("md-list-item");
      } else if (
        /^\s{0,3}(?:(?:\*\s*){3,}|(?:-\s*){3,}|(?:_\s*){3,})$/.test(withoutCr)
      ) {
        classes.push("md-hr");
      }
    }

    const lineFrom = 1 + lineStart;
    const lineTo = 1 + lineEnd;
    if (lineTo > lineFrom && classes.length > 1) {
      decorations.push(
        Decoration.inline(
          lineFrom,
          lineTo,
          { class: classes.join(" ") },
          { teffKind: "markdown", classes: classes.join(" ") },
        ),
      );
    }

    if (
      !inFence &&
      !isFence &&
      classes.every((item) => item !== "md-code-block")
    ) {
      inlinePattern.lastIndex = 0;
      let match = inlinePattern.exec(withoutCr);
      while (match !== null) {
        const value = match[0];
        const start = match.index;
        const end = start + value.length;
        let className = "md-em";
        if (value.startsWith("`")) {
          className = "md-inline-code";
        } else if (value.startsWith("~~")) {
          className = "md-strike";
        } else if (value.startsWith("**") || value.startsWith("__")) {
          className = "md-strong";
        } else if (value.startsWith("[")) {
          className = "md-link";
        }
        const from = 1 + lineStart + start;
        const to = 1 + lineStart + end;
        if (to > from && to <= 1 + text.length) {
          decorations.push(
            Decoration.inline(
              from,
              to,
              { class: className },
              { teffKind: "markdown", classes: className },
            ),
          );
        }
        match = inlinePattern.exec(withoutCr);
      }
    }

    if (lineIndex === lines.length - 1) break;
  }
  return decorations;
}

function pushDraftSuggestionDecorations(
  decorations: Decoration[],
  pos: { from: number; to: number },
  draftSuggestion: DraftSuggestionPreview,
): void {
  const discussionId = draftSuggestion.discussionId ?? null;
  const versionId = draftSuggestion.versionId ?? null;
  const draftDelAttrs: Record<string, string> = {
    class: "teff-suggestion teff-suggestion-del teff-draft-del",
  };
  if (discussionId !== null) draftDelAttrs["data-discussion-id"] = discussionId;
  if (versionId !== null) draftDelAttrs["data-proposal-id"] = versionId;
  const draftDelSpec: Record<string, unknown> = {
    teffKind: "draft-del",
    classes: draftDelAttrs.class,
  };
  if (discussionId !== null) draftDelSpec["discussionId"] = discussionId;
  if (versionId !== null) draftDelSpec["proposalId"] = versionId;
  if (pos.to > pos.from) {
    decorations.push(
      Decoration.inline(pos.from, pos.to, draftDelAttrs, draftDelSpec),
    );
  }
  const title = "Type to suggest an edit. Press Esc to discard it.";
  decorations.push(
    Decoration.widget(
      pos.to,
      () => {
        const { replacement, caret = replacement.length } = draftSuggestion;
        if (!replacement) {
          const cursor = document.createElement("span");
          cursor.className = "teff-draft-caret";
          cursor.title = title;
          setInlineWidgetIds(cursor, discussionId, versionId);
          return cursor;
        }
        const widget = document.createElement("span");
        widget.className =
          "teff-suggestion teff-suggestion-ins teff-draft-ins";
        widget.title = title;
        setInlineWidgetIds(widget, discussionId, versionId);
        const caretIndex = Math.min(Math.max(caret, 0), replacement.length);
        const nodes = reviewMarkdownNodesWithCaret(
          replacement,
          caretIndex,
          { class: "teff-draft-caret", title },
          { inline: true },
        );
        appendReviewMarkdownNodes(widget, nodes);
        return widget;
      },
      {
        side: 1,
        key: `teff-draft-ins:${pos.from}:${pos.to}:${draftSuggestion.caret ?? ""}:${draftSuggestion.replacement}:${discussionId ?? ""}:${versionId ?? ""}`,
        teffKind: "draft-ins",
        classes: "teff-suggestion teff-suggestion-ins teff-draft-ins",
        ...(discussionId !== null ? { discussionId } : {}),
        ...(versionId !== null ? { proposalId: versionId } : {}),
      },
    ),
  );
}

export function buildDecorationSet(
  doc: ProseMirrorNode,
  view: DocumentView | null,
  selectedDiscussionId: string | null,
  draftSuggestion: DraftSuggestionPreview | null = null,
): DecorationSet {
  if (view === null) return DecorationSet.empty;
  const decorations: Decoration[] = [];
  const docText = doc.firstChild?.textContent ?? "";
  decorations.push(...markdownDecorations(doc));

  // Anchors are meaningful only against the same body bytes.
  if (docText !== view.body) {
    if (draftSuggestion !== null) {
      const pos = byteRangeToPmPositions(docText, draftSuggestion.range);
      if (pos !== null && pos.from <= pos.to && pos.to <= 1 + docText.length) {
        pushDraftSuggestionDecorations(decorations, pos, draftSuggestion);
      }
    }
    decorations.sort(
      (left, right) => left.from - right.from || left.to - right.to,
    );
    return DecorationSet.create(doc, decorations);
  }

  const bodyBytes = encodeUtf8(view.body);
  const textLength = docText.length;
  const draftDiscussionId = draftSuggestion?.discussionId ?? null;

  view.discussions.forEach((discussion, index) => {
    const selected = discussion.id === selectedDiscussionId;
    if (!selected && discussion.thread_status === "resolved" && discussion.synced &&
        discussion.health === "clean") return;
    const positions = anchorPositions(
      view.body,
      bodyBytes,
      discussion.anchor,
      textLength,
    );
    if (positions === null) return;

    const classes = discussionClasses(discussion, selected);
    if (positions.to > positions.from) {
      decorations.push(
        Decoration.inline(
          positions.from,
          positions.to,
          {
            class: classes,
            "data-discussion-id": discussion.id,
            title: truncateTitle(
              `${discussion.summary} [${discussion.thread_status}, ${discussion.health}]`,
            ),
          },
          {
            teffKind: "discussion",
            discussionId: discussion.id,
            classes,
          },
        ),
      );
    }

    decorations.push(
      Decoration.widget(
        positions.to,
        () => createDiscussionPin(discussion, index, selected),
        {
          side: 1,
          key: `teff-pin-${discussion.id}-${classes}`,
          teffKind: "discussion-pin",
          discussionId: discussion.id,
          classes,
        },
      ),
    );

    const suppressProposals = discussion.id === draftDiscussionId;
    for (const proposal of discussion.proposals) {
      if (suppressProposals) continue;
      if (isProposalApplied(view.body, discussion, proposal, bodyBytes)) {
        continue;
      }
      const displayAnchor = proposalAnchorForDisplay(discussion, proposal);
      if (displayAnchor === null) continue;
      const proposalPositions = anchorPositions(
        view.body,
        bodyBytes,
        displayAnchor,
        textLength,
      );
      if (proposalPositions === null) continue;
      const titleParts = [
        `${proposal.verdict} suggestion at revision ${proposal.version.revision}`,
        `replace with ${JSON.stringify(proposal.version.effect)}`,
      ];
      if (proposal.superseded) titleParts.push("superseded");
      if (proposal.rejected) titleParts.push("rejected");
      const isActive =
        discussion.thread_status !== "resolved" && !proposal.superseded &&
        (proposal.verdict === "pending" ||
          proposal.verdict === "accepted" ||
          proposal.verdict === "opposed");
      if (!isActive && !selected) continue;
      const sClasses = suggestionClasses(proposal, discussion, selected);
      const isDeleteOrReplace = proposalPositions.to > proposalPositions.from;
      const attrs = {
        class:
          isDeleteOrReplace && isActive
            ? `${sClasses} teff-suggestion-del`
            : sClasses,
        "data-proposal-id": proposal.version.id,
        "data-discussion-id": discussion.id,
        "data-verdict": proposal.verdict,
        title: truncateTitle(titleParts.join("; ")),
      };
      const suggestionSpec = {
        teffKind: "suggestion",
        discussionId: discussion.id,
        proposalId: proposal.version.id,
        verdict: proposal.verdict,
        classes: attrs.class,
      };
      if (isDeleteOrReplace) {
        decorations.push(
          Decoration.inline(
            proposalPositions.from,
            proposalPositions.to,
            attrs,
            suggestionSpec,
          ),
        );
      }
      if (proposal.version.effect.length > 0 && isActive) {
        decorations.push(
          Decoration.widget(
            proposalPositions.to,
            () =>
              createInlineInsertionWidget(
                proposal.version.effect,
                `${sClasses} teff-suggestion-ins`,
                discussion.id,
                proposal.version.id,
                attrs.title,
              ),
            {
              side: 1,
              key: `teff-suggestion-ins-${proposal.version.id}-${sClasses}`,
              ...suggestionSpec,
              teffKind: "suggestion-ins",
            },
          ),
        );
      } else if (!isDeleteOrReplace && isActive) {
        decorations.push(
          Decoration.widget(
            proposalPositions.to,
            () => {
              const marker = document.createElement("span");
              marker.className = sClasses;
              marker.classList.add("teff-suggestion-marker");
              marker.dataset["proposalId"] = proposal.version.id;
              marker.dataset["discussionId"] = discussion.id;
              marker.textContent = "Δ";
              marker.title = attrs.title;
              return marker;
            },
            {
              side: 1,
              key: `teff-suggestion-marker-${proposal.version.id}`,
              ...suggestionSpec,
              teffKind: "suggestion-marker",
            },
          ),
        );
      }
    }
  });

  if (draftSuggestion !== null) {
    const pos = byteRangeToPmPositions(view.body, draftSuggestion.range);
    if (pos !== null && pos.from <= pos.to && pos.to <= 1 + textLength) {
      pushDraftSuggestionDecorations(decorations, pos, draftSuggestion);
    }
  }

  decorations.sort(
    (left, right) => left.from - right.from || left.to - right.to,
  );
  return DecorationSet.create(doc, decorations);
}

function tryInlineDecoration(
  decorations: Decoration[],
  from: number,
  to: number,
  attrs: Record<string, string>,
  spec: Record<string, unknown>,
): void {
  if (to > from) {
    decorations.push(Decoration.inline(from, to, attrs, spec));
  }
}

function activeInlineProposals(
  body: string,
  bodyBytes: Uint8Array,
  discussion: DiscussionView,
): ProposalView[] {
  return discussion.proposals.filter(
    (proposal) =>
      !proposal.superseded &&
      proposal.version.occurrence === discussion.occurrence &&
      !isProposalApplied(body, discussion, proposal, bodyBytes) &&
      (proposal.verdict === "pending" ||
        proposal.verdict === "accepted" ||
        proposal.verdict === "opposed"),
  );
}

type DisplayAnchorResolution =
  | { status: "resolved"; from: number; to: number }
  | { status: "unresolved" };

interface SyntaxCandidate {
  index: number;
  token: RenderedTextToken;
  gapLength: number;
}

const MAX_SYNTAX_GAP = 8;
const BLANK_LINE_GAP = /\r?\n[ \t]*\r?\n/;

function markDepth(token: RenderedTextToken): number {
  if (token.marks.length === 0) return 0;
  return token.marks.split("|").filter((part) => part.length > 0).length;
}

function sourceRangeForAnchor(
  map: RenderedSourceMap,
  anchor: AnchorView,
): { start: number; end: number } | null {
  const bytes = encodeUtf8(map.body);
  const range = anchorRangeBytes(anchor, bytes);
  if (range === null || range.end > bytes.length || range.start > range.end) {
    return null;
  }
  const start = utf8OffsetToUtf16(map.body, range.start);
  const end = utf8OffsetToUtf16(map.body, range.end);
  if (start === null || end === null || start > end) return null;
  return { start, end };
}

function overlapsImageSyntax(body: string, start: number, end: number): boolean {
  const pattern =
    /!\[[^\]\r\n]*\]\([^)\r\n]*\)|!\[[^\]\r\n]*\]\[[^\]\r\n]*\]/g;
  let match = pattern.exec(body);
  while (match !== null) {
    const matchStart = match.index;
    const matchEnd = matchStart + match[0].length;
    if (start < matchEnd && end > matchStart) return true;
    match = pattern.exec(body);
  }
  return false;
}

function syntaxCandidate(
  map: RenderedSourceMap,
  token: RenderedTextToken,
  index: number,
  before: boolean,
  start: number,
  end: number,
): SyntaxCandidate | null {
  const gap = before
    ? map.body.slice(token.sourceEnd, start)
    : map.body.slice(end, token.sourceStart);
  if (gap.length > MAX_SYNTAX_GAP || BLANK_LINE_GAP.test(gap)) return null;
  return { index, token, gapLength: gap.length };
}

function chooseSyntaxCandidate(
  before: SyntaxCandidate | null,
  after: SyntaxCandidate | null,
): SyntaxCandidate | null {
  if (before === null) return after;
  if (after === null) return before;
  const beforeMarks = markDepth(before.token);
  const afterMarks = markDepth(after.token);
  if (beforeMarks !== afterMarks) {
    return beforeMarks > afterMarks ? before : after;
  }
  if (before.gapLength !== after.gapLength) {
    return before.gapLength < after.gapLength ? before : after;
  }
  // Prefix syntax (heading, list, quote, fence) belongs to the following
  // content; closing inline delimiters normally resolve through markDepth.
  return after;
}

function validTokenAt(
  map: RenderedSourceMap,
  index: number,
): RenderedTextToken | null {
  const token = map.chars[index];
  if (token === undefined || token.sourceStart < 0 || token.sourceEnd < 0) {
    return null;
  }
  return token;
}

function tokenRunAround(
  map: RenderedSourceMap,
  index: number,
): { from: number; to: number } | null {
  const center = validTokenAt(map, index);
  if (center === null) return null;
  let left = index;
  let right = index;
  let current = center;
  while (left > 0) {
    const candidate = validTokenAt(map, left - 1);
    if (
      candidate === null ||
      candidate.sourceEnd !== current.sourceStart ||
      candidate.pos + 1 !== current.pos
    ) {
      break;
    }
    left -= 1;
    current = candidate;
  }
  current = center;
  while (right < map.chars.length - 1) {
    const candidate = validTokenAt(map, right + 1);
    if (
      candidate === null ||
      current.sourceEnd !== candidate.sourceStart ||
      current.pos + 1 !== candidate.pos
    ) {
      break;
    }
    right += 1;
    current = candidate;
  }
  while (left <= right) {
    const first = validTokenAt(map, left);
    if (first === null || !/\s/.test(first.char)) break;
    left += 1;
  }
  while (left <= right) {
    const last = validTokenAt(map, right);
    if (last === null || !/\s/.test(last.char)) break;
    right -= 1;
  }
  const first = validTokenAt(map, left);
  const last = validTokenAt(map, right);
  if (first === null || last === null || first.pos > last.pos) return null;
  return { from: first.pos, to: last.pos + 1 };
}

function resolveSyntaxOnlyAnchor(
  doc: ProseMirrorNode,
  map: RenderedSourceMap,
  anchor: AnchorView,
): DisplayAnchorResolution | null {
  const range = sourceRangeForAnchor(map, anchor);
  if (range === null) return null;
  const { start, end } = range;
  let prevIndex: number | null = null;
  let prevToken: RenderedTextToken | null = null;
  let nextIndex: number | null = null;
  let nextToken: RenderedTextToken | null = null;
  for (let index = 0; index < map.chars.length; index += 1) {
    const token = map.chars[index];
    if (token === undefined || token.sourceStart < 0 || token.sourceEnd < 0) {
      continue;
    }
    if (token.sourceEnd <= start) {
      if (prevToken === null || token.sourceEnd > prevToken.sourceEnd) {
        prevToken = token;
        prevIndex = index;
      }
    } else if (token.sourceStart >= end) {
      if (nextToken === null || token.sourceStart < nextToken.sourceStart) {
        nextToken = token;
        nextIndex = index;
      }
    }
  }
  let pinPos: number | null = null;
  if (prevToken !== null && nextToken !== null) {
    const beforeGap = start - prevToken.sourceEnd;
    const afterGap = nextToken.sourceStart - end;
    pinPos = beforeGap <= afterGap ? prevToken.pos + 1 : nextToken.pos;
  } else if (prevToken !== null) {
    pinPos = prevToken.pos + 1;
  } else if (nextToken !== null) {
    pinPos = nextToken.pos;
  }
  const docSize = doc.content.size;
  if (pinPos === null) pinPos = Math.min(1, docSize);
  const pin = Math.min(Math.max(pinPos, 0), docSize);
  const pinResolution: DisplayAnchorResolution = {
    status: "resolved",
    from: pin,
    to: pin,
  };
  if (start === end) return pinResolution;
  const slice = map.body.slice(start, end);
  if (slice.trim().length === 0 || overlapsImageSyntax(map.body, start, end)) {
    return pinResolution;
  }
  const before =
    prevToken !== null && prevIndex !== null
      ? syntaxCandidate(map, prevToken, prevIndex, true, start, end)
      : null;
  const after =
    nextToken !== null && nextIndex !== null
      ? syntaxCandidate(map, nextToken, nextIndex, false, start, end)
      : null;
  const chosen = chooseSyntaxCandidate(before, after);
  if (chosen === null) return pinResolution;
  const run = tokenRunAround(map, chosen.index);
  if (run === null) return pinResolution;
  return { status: "resolved", from: run.from, to: run.to };
}

function resolveDisplayAnchor(
  doc: ProseMirrorNode,
  map: RenderedSourceMap,
  anchor: AnchorView,
): DisplayAnchorResolution {
  const resolved = resolveAnchorInRendered(map, anchor);
  if (resolved.status === "resolved") {
    return { status: "resolved", from: resolved.from, to: resolved.to };
  }
  if (resolved.reason === "unmapped") {
    const fallback = resolveSyntaxOnlyAnchor(doc, map, anchor);
    if (fallback !== null) return fallback;
  }
  return { status: "unresolved" };
}

export function buildRenderedDecorationSet(
  doc: ProseMirrorNode,
  map: RenderedSourceMap,
  view: DocumentView | null,
  selectedDiscussionId: string | null,
  draftSuggestion: DraftSuggestionPreview | null = null,
): RenderedDecorationResult {
  const empty = DecorationSet.empty;
  if (view === null || map.body !== view.body) {
    return {
      decorations: empty,
      unresolvedDiscussions: [],
      unresolvedProposals: [],
    };
  }
  const decorations: Decoration[] = [];
  const unresolvedDiscussions: string[] = [];
  const unresolvedProposals: string[] = [];
  const bodyBytes = encodeUtf8(view.body);
  const draftDiscussionId = draftSuggestion?.discussionId ?? null;

  for (const discussion of view.discussions) {
    const selected = discussion.id === selectedDiscussionId;
    const resolvedHidden =
      discussion.thread_status === "resolved" && !selected && discussion.synced && discussion.health === "clean";
    const classes = discussionClasses(discussion, selected);
    const resolution = resolveDisplayAnchor(doc, map, discussion.anchor);

    const suppressProposals = discussion.id === draftDiscussionId;
    const activeProposals = suppressProposals
      ? []
      : activeInlineProposals(view.body, bodyBytes, discussion);
    const hasInlineSuggestion =
      activeProposals.length > 0 && discussion.thread_status !== "resolved";

    if (resolution.status === "unresolved") {
      unresolvedDiscussions.push(discussion.id);
    } else if (!resolvedHidden && !hasInlineSuggestion) {
      if (resolution.to > resolution.from) {
        tryInlineDecoration(
          decorations,
          resolution.from,
          resolution.to,
          {
            class: classes,
            "data-discussion-id": discussion.id,
          },
          {
            teffKind: "discussion",
            discussionId: discussion.id,
            classes,
          },
        );
      } else {
        decorations.push(
          Decoration.widget(
            resolution.to,
            () => {
              const dot = document.createElement("span");
              dot.className = `${classes} teff-anchor-dot`;
              dot.dataset["discussionId"] = discussion.id;
              dot.title = truncateTitle(discussion.summary);
              return dot;
            },
            {
              side: 1,
              key: `teff-dot-${discussion.id}-${classes}`,
              teffKind: "discussion",
              discussionId: discussion.id,
              classes,
            },
          ),
        );
      }
    }

    for (const proposal of discussion.proposals) {
      if (suppressProposals) continue;
      if (isProposalApplied(view.body, discussion, proposal, bodyBytes)) {
        continue;
      }
      const displayAnchor = proposalAnchorForDisplay(discussion, proposal);
      if (displayAnchor === null) continue;
      const proposalResolution = resolveDisplayAnchor(doc, map, displayAnchor);
      if (proposalResolution.status === "unresolved") {
        unresolvedProposals.push(proposal.version.id);
        continue;
      }
      if (!hasInlineSuggestion || !activeProposals.includes(proposal)) continue;

      const sClasses = suggestionClasses(proposal, discussion, selected);
      const isDeleteOrReplace = proposalResolution.to > proposalResolution.from;
      const effectText = proposal.version.effect;
      const tooltip = truncateTitle(
        effectText.length === 0
          ? `Suggested deletion (${proposal.verdict})`
          : `Suggested change: "${effectText}" (${proposal.verdict})`,
      );
      const suggestionSpec = {
        teffKind: "suggestion",
        discussionId: discussion.id,
        proposalId: proposal.version.id,
        verdict: proposal.verdict,
        classes: sClasses,
      };

      if (isDeleteOrReplace) {
        decorations.push(
          Decoration.inline(
            proposalResolution.from,
            proposalResolution.to,
            {
              class: `${sClasses} teff-suggestion-del`,
              "data-proposal-id": proposal.version.id,
              "data-discussion-id": discussion.id,
              "data-verdict": proposal.verdict,
              title: tooltip,
            },
            suggestionSpec,
          ),
        );
      }

      if (effectText.length > 0) {
        decorations.push(
          Decoration.widget(
            proposalResolution.to,
            () =>
              createInlineInsertionWidget(
                effectText,
                `${sClasses} teff-suggestion-ins`,
                discussion.id,
                proposal.version.id,
                tooltip,
              ),
            {
              side: 1,
              key: `teff-suggestion-ins-${proposal.version.id}-${sClasses}`,
              ...suggestionSpec,
              teffKind: "suggestion-ins",
            },
          ),
        );
      } else if (!isDeleteOrReplace) {
        decorations.push(
          Decoration.widget(
            proposalResolution.to,
            () =>
              createInlineInsertionWidget(
                effectText.length > 0 ? effectText : "Δ",
                `${sClasses} teff-suggestion-ins`,
                discussion.id,
                proposal.version.id,
                tooltip,
              ),
            {
              side: 1,
              key: `teff-suggestion-marker-${proposal.version.id}`,
              ...suggestionSpec,
              teffKind: "suggestion-marker",
            },
          ),
        );
      }
    }
  }

  // Render live draft suggestion preview when user is composing in Suggesting mode.
  if (draftSuggestion !== null) {
    const pos = renderedRangeForSourceBytes(map, draftSuggestion.range);
    if (pos !== null) {
      pushDraftSuggestionDecorations(decorations, pos, draftSuggestion);
    }
  }

  decorations.sort(
    (left, right) => left.from - right.from || left.to - right.to,
  );
  return {
    decorations: DecorationSet.create(doc, decorations),
    unresolvedDiscussions,
    unresolvedProposals,
  };
}

export const decorationPluginKey = new PluginKey<DecorationSet>(
  "teff-decorations",
);

export function createDecorationPlugin(): Plugin<DecorationSet> {
  return new Plugin<DecorationSet>({
    key: decorationPluginKey,
    state: {
      init: () => DecorationSet.empty,
      apply(transaction, value, _oldState, newState) {
        const replacement = transaction.getMeta(decorationPluginKey) as
          | DecorationSet
          | undefined;
        if (replacement !== undefined) {
          return replacement;
        }
        if (transaction.docChanged) {
          return value.map(transaction.mapping, newState.doc);
        }
        return value;
      },
    },
    props: {
      decorations(state) {
        return decorationPluginKey.getState(state) ?? DecorationSet.empty;
      },
    },
  });
}

export function setDecorationsTransaction(
  state: EditorState,
  decorations: DecorationSet,
): Transaction {
  return state.tr.setMeta(decorationPluginKey, decorations);
}

export function currentDecorations(state: EditorState): DecorationSet {
  return decorationPluginKey.getState(state) ?? DecorationSet.empty;
}
