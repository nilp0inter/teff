// Decorations render Teff comment/suggestion ranges and lightweight Markdown
// syntax styling over the exact body text. Backend anchors are UTF-8 byte
// offsets; they are converted to ProseMirror positions only for display.

import type { Node as ProseMirrorNode } from "prosemirror-model";
import { Plugin, PluginKey, type EditorState, type Transaction } from "prosemirror-state";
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
} from "./offsets";
import {
  resolveAnchorInRendered,
  type RenderedSourceMap,
} from "./rendered";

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
  const classes = [
    "teff-suggestion",
    `verdict-${proposal.verdict}`,
  ];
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
  pin.title = truncateTitle(`${discussion.summary} (${discussion.thread_status})`);
  pin.setAttribute("aria-label", `Discussion ${index + 1}: ${discussion.summary}`);
  return pin;
}

function markdownDecorations(doc: ProseMirrorNode): Decoration[] {
  const text = doc.firstChild?.textContent ?? "";
  if (text.length === 0) return [];
  const decorations: Decoration[] = [];
  const lines = text.split("\n");
  let offset = 0;
  let inFence = false;
  const inlinePattern =
    /(\*\*[^*\n]+\*\*|__[^_\n]+__|`[^`\n]+`|\[[^\]\n]+\]\([^)\n]+\)|\*[^*\n]+\*|_[^_\n]+_)/g;

  for (let lineIndex = 0; lineIndex < lines.length; lineIndex += 1) {
    const line = lines[lineIndex] ?? "";
    const lineStart = offset;
    const lineEnd = lineStart + line.length;
    offset = lineEnd + 1;
    if (lineEnd <= lineStart) continue;

    const withoutCr = line.endsWith("\r") ? line.slice(0, -1) : line;
    const trimmedStart = withoutCr.trimStart();
    const isFence = trimmedStart.startsWith("```") || trimmedStart.startsWith("~~~");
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

    if (!inFence && !isFence && classes.every((item) => item !== "md-code-block")) {
      inlinePattern.lastIndex = 0;
      let match = inlinePattern.exec(withoutCr);
      while (match !== null) {
        const value = match[0];
        const start = match.index;
        const end = start + value.length;
        let className = "md-em";
        if (value.startsWith("`")) {
          className = "md-inline-code";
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

export function buildDecorationSet(
  doc: ProseMirrorNode,
  view: DocumentView | null,
  selectedDiscussionId: string | null,
): DecorationSet {
  if (view === null) return DecorationSet.empty;
  const decorations: Decoration[] = [];
  const docText = doc.firstChild?.textContent ?? "";
  decorations.push(...markdownDecorations(doc));

  // Anchors are meaningful only against the same body bytes.
  if (docText !== view.body) {
    decorations.sort((left, right) => left.from - right.from || left.to - right.to);
    return DecorationSet.create(doc, decorations);
  }

  const bodyBytes = encodeUtf8(view.body);
  const textLength = docText.length;

  view.discussions.forEach((discussion, index) => {
    const selected = discussion.id === selectedDiscussionId;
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
          key: `teff-pin-${discussion.id}`,
          teffKind: "discussion-pin",
          discussionId: discussion.id,
          classes,
        },
      ),
    );

    for (const proposal of discussion.proposals) {
      const proposalPositions = anchorPositions(
        view.body,
        bodyBytes,
        proposal.version.anchor,
        textLength,
      );
      if (proposalPositions === null) continue;
      const titleParts = [
        `${proposal.verdict} suggestion at revision ${proposal.version.revision}`,
        `replace with ${JSON.stringify(proposal.version.effect)}`,
      ];
      if (proposal.superseded) titleParts.push("superseded");
      if (proposal.rejected) titleParts.push("rejected");
      const attrs = {
        class: suggestionClasses(proposal, discussion, selected),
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
      if (proposalPositions.to > proposalPositions.from) {
        decorations.push(
          Decoration.inline(
            proposalPositions.from,
            proposalPositions.to,
            attrs,
            suggestionSpec,
          ),
        );
      } else {
        decorations.push(
          Decoration.widget(
            proposalPositions.to,
            () => {
              const marker = document.createElement("span");
              marker.className = suggestionClasses(proposal, discussion, selected);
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

  decorations.sort((left, right) => left.from - right.from || left.to - right.to);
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

export function buildRenderedDecorationSet(
  doc: ProseMirrorNode,
  map: RenderedSourceMap,
  view: DocumentView | null,
  selectedDiscussionId: string | null,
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

  view.discussions.forEach((discussion, index) => {
    const selected = discussion.id === selectedDiscussionId;
    const classes = discussionClasses(discussion, selected);
    const resolution = resolveAnchorInRendered(map, discussion.anchor);
    if (resolution.status === "unresolved") {
      unresolvedDiscussions.push(discussion.id);
    } else {
      tryInlineDecoration(
        decorations,
        resolution.from,
        resolution.to,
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
      );
      decorations.push(
        Decoration.widget(
          resolution.to,
          () => createDiscussionPin(discussion, index, selected),
          {
            side: 1,
            key: `teff-pin-${discussion.id}`,
            teffKind: "discussion-pin",
            discussionId: discussion.id,
            classes,
          },
        ),
      );
    }

    for (const proposal of discussion.proposals) {
      const proposalResolution = resolveAnchorInRendered(
        map,
        proposal.version.anchor,
      );
      if (proposalResolution.status === "unresolved") {
        unresolvedProposals.push(proposal.version.id);
        continue;
      }
      const titleParts = [
        `${proposal.verdict} suggestion at revision ${proposal.version.revision}`,
        `replace with ${JSON.stringify(proposal.version.effect)}`,
      ];
      if (proposal.superseded) titleParts.push("superseded");
      if (proposal.rejected) titleParts.push("rejected");
      const attrs = {
        class: suggestionClasses(proposal, discussion, selected),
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
      if (proposalResolution.to > proposalResolution.from) {
        decorations.push(
          Decoration.inline(
            proposalResolution.from,
            proposalResolution.to,
            attrs,
            suggestionSpec,
          ),
        );
      } else {
        decorations.push(
          Decoration.widget(
            proposalResolution.to,
            () => {
              const marker = document.createElement("span");
              marker.className = suggestionClasses(proposal, discussion, selected);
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

  decorations.sort(
    (left, right) => left.from - right.from || left.to - right.to,
  );
  return {
    decorations: DecorationSet.create(doc, decorations),
    unresolvedDiscussions,
    unresolvedProposals,
  };
}

export const decorationPluginKey = new PluginKey<DecorationSet>("teff-decorations");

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
