// Rendered WYSIWYG support built on GFM-extended prosemirror-markdown. The
// accepted Markdown body B is the single source of truth: anchors map through
// deterministic UTF-8 source byte offsets, and rendered transactions are
// converted into ordered UTF-8 byte edits against the exact source body
// without touching Teff markers.

import { type Attrs, type Node as ProseMirrorNode } from "prosemirror-model";

import type { AnchorView, BodyEdit } from "../api/types";
import { computeBodyEdits } from "./edits";
import { GFM_PARSER, GFM_SCHEMA, GFM_SERIALIZER } from "./gfm";
import {
  anchorRangeBytes,
  encodeUtf8,
  utf16OffsetToUtf8,
  utf8OffsetToUtf16,
  type ByteRange,
} from "./offsets";

export const RENDERED_SCHEMA = GFM_SCHEMA;

export interface OutlineHeading {
  id: string;
  level: number;
  text: string;
  pos: number;
}

export type RenderedAnchorResolution =
  | { status: "resolved"; from: number; to: number; text: string }
  | {
      status: "unresolved";
      reason: "outside" | "ambiguous" | "unmapped";
      detail: string;
    };

export interface RenderedTextToken {
  char: string;
  pos: number;
  marks: string;
  context: string;
  sourceStart: number;
  sourceEnd: number;
}

export interface RenderedSourceMap {
  body: string;
  chars: RenderedTextToken[];
  complete: boolean;
}

export interface BaseRenderedToken {
  char: string;
  pos: number;
  marks: string;
  context: string;
}

export interface RenderedChange {
  body: string;
  edits: BodyEdit[];
}

function attrsKey(attrs: Attrs): string {
  const keys = Object.keys(attrs).sort();
  if (keys.length === 0) return "";
  return JSON.stringify(keys.map((key) => [key, attrs[key]]));
}

function markKeyFor(node: ProseMirrorNode): string {
  return node.marks
    .map((mark) => {
      const attrs = attrsKey(mark.attrs);
      return attrs.length > 0 ? `${mark.type.name}${attrs}` : mark.type.name;
    })
    .join("|");
}

export function parseRenderedMarkdown(body: string): ProseMirrorNode {
  return GFM_PARSER.parse(body);
}

export function serializeRenderedMarkdown(doc: ProseMirrorNode): string {
  return GFM_SERIALIZER.serialize(doc);
}

export function extractOutline(doc: ProseMirrorNode): OutlineHeading[] {
  const headings: OutlineHeading[] = [];
  doc.descendants((node, pos) => {
    if (node.type.name === "heading") {
      const text = node.textContent.trim();
      const level = Number(node.attrs["level"] ?? 1);
      if (text.length > 0) {
        headings.push({
          id: `heading-${pos}`,
          level,
          text,
          pos,
        });
      }
      return false;
    }
    return true;
  });
  return headings;
}

function collectTextTokens(doc: ProseMirrorNode): BaseRenderedToken[] {
  const tokens: BaseRenderedToken[] = [];
  const walk = (
    node: ProseMirrorNode,
    nodePos: number,
    blockContext: string,
  ): void => {
    if (node.isText) {
      const marks = markKeyFor(node);
      const text = node.text ?? "";
      for (let index = 0; index < text.length; index += 1) {
        tokens.push({
          char: text.charAt(index),
          pos: nodePos + index,
          marks,
          context: blockContext,
        });
      }
      return;
    }
    if (node.isLeaf) return;
    node.forEach((child, offset, childIndex) => {
      const childPos = nodePos + 1 + offset;
      if (child.isBlock) {
        const childContext = `${blockContext}/${child.type.name}${attrsKey(
          child.attrs,
        )}#${childIndex}`;
        walk(child, childPos, childContext);
      } else {
        walk(child, childPos, blockContext);
      }
    });
  };
  walk(doc, -1, "doc");
  return tokens;
}

function findSourceMatch(
  body: string,
  from: number,
  char: string,
): { start: number; end: number } | null {
  for (let index = from; index < body.length; index += 1) {
    const sourceChar = body.charAt(index);
    if (sourceChar === char) {
      if (sourceChar === "\r" && body.charAt(index + 1) === "\n" && char === "\r") {
        return { start: index, end: index + 2 };
      }
      return { start: index, end: index + 1 };
    }
    if (char === "\n" && sourceChar === "\r" && body.charAt(index + 1) === "\n") {
      return { start: index, end: index + 2 };
    }
    if (sourceChar === "\\" && body.charAt(index + 1) === char) {
      return { start: index + 1, end: index + 2 };
    }
    if (
      char === " " &&
      (sourceChar === " " ||
        sourceChar === "\t" ||
        sourceChar === "\n" ||
        sourceChar === "\r")
    ) {
      if (sourceChar === "\r" && body.charAt(index + 1) === "\n") {
        return { start: index, end: index + 2 };
      }
      return { start: index, end: index + 1 };
    }
  }
  return null;
}

export function buildRenderedSourceMap(
  body: string,
  doc: ProseMirrorNode,
): RenderedSourceMap {
  const base = collectTextTokens(doc);
  const chars: RenderedTextToken[] = [];
  let cursor = 0;
  let complete = true;
  for (const token of base) {
    const match = findSourceMatch(body, cursor, token.char);
    if (match === null) {
      complete = false;
      chars.push({
        ...token,
        sourceStart: -1,
        sourceEnd: -1,
      });
      continue;
    }
    chars.push({
      ...token,
      sourceStart: match.start,
      sourceEnd: match.end,
    });
    cursor = match.end;
  }
  return { body, chars, complete };
}

export function renderedSelectionToBytes(
  map: RenderedSourceMap,
  from: number,
  to: number,
): ByteRange | null {
  if (from > to) return null;
  if (map.body === "" && from === 1 && to === 1) return { start: 0, end: 0 };
  const covered = map.chars.filter(
    (token) => token.pos >= from && token.pos < to,
  );
  if (covered.length > 0) {
    if (covered.some((token) => token.sourceStart < 0 || token.sourceEnd < 0)) {
      return null;
    }
    const first = covered[0]!;
    const last = covered[covered.length - 1]!;
    const startByte = utf16OffsetToUtf8(map.body, first.sourceStart);
    const endByte = utf16OffsetToUtf8(map.body, last.sourceEnd);
    if (startByte === null || endByte === null || endByte < startByte) {
      return null;
    }
    return { start: startByte, end: endByte };
  }
  if (from !== to) return null;
  // Exact match at the start of a rendered character.
  for (const token of map.chars) {
    if (token.sourceStart >= 0 && token.pos === from) {
      const byte = utf16OffsetToUtf8(map.body, token.sourceStart);
      return byte === null ? null : { start: byte, end: byte };
    }
  }
  // Exact match at the end of a rendered character (e.g. end of a paragraph).
  for (let index = map.chars.length - 1; index >= 0; index -= 1) {
    const token = map.chars[index]!;
    if (token.sourceStart >= 0 && token.pos + 1 === from) {
      const byte = utf16OffsetToUtf8(map.body, token.sourceEnd);
      return byte === null ? null : { start: byte, end: byte };
    }
  }
  // Fallback for empty blocks: snap to nearest mapped neighbor.
  for (const token of map.chars) {
    if (token.sourceStart >= 0 && token.pos >= from) {
      const byte = utf16OffsetToUtf8(map.body, token.sourceStart);
      return byte === null ? null : { start: byte, end: byte };
    }
  }
  for (let index = map.chars.length - 1; index >= 0; index -= 1) {
    const token = map.chars[index]!;
    if (token.sourceStart >= 0 && token.pos + 1 <= from) {
      const byte = utf16OffsetToUtf8(map.body, token.sourceEnd);
      return byte === null ? null : { start: byte, end: byte };
    }
  }
  return null;
}

export function renderedRangeForSourceBytes(
  map: RenderedSourceMap,
  range: ByteRange,
): { from: number; to: number } | null {
  const sourceStart = utf8OffsetToUtf16(map.body, range.start);
  const sourceEnd = utf8OffsetToUtf16(map.body, range.end);
  if (sourceStart === null || sourceEnd === null || sourceStart > sourceEnd) {
    return null;
  }
  if (sourceStart === sourceEnd) {
    if (map.body === "") return { from: 1, to: 1 };
    for (const token of map.chars) {
      if (token.sourceStart >= 0 && sourceStart <= token.sourceStart) {
        return { from: token.pos, to: token.pos };
      }
      if (
        token.sourceStart >= 0 &&
        sourceStart > token.sourceStart &&
        sourceStart <= token.sourceEnd
      ) {
        return { from: token.pos + 1, to: token.pos + 1 };
      }
    }
    for (let index = map.chars.length - 1; index >= 0; index -= 1) {
      const token = map.chars[index]!;
      if (token.sourceStart >= 0 && sourceStart >= token.sourceEnd) {
        return { from: token.pos + 1, to: token.pos + 1 };
      }
    }
    return null;
  }
  const covered = map.chars.filter(
    (token) =>
      token.sourceStart >= 0 &&
      token.sourceEnd > sourceStart &&
      token.sourceStart < sourceEnd,
  );
  if (covered.length === 0) return null;
  const first = covered[0]!;
  const last = covered[covered.length - 1]!;
  return { from: first.pos, to: last.pos + 1 };
}

function unresolved(
  reason: "outside" | "ambiguous" | "unmapped",
  detail: string,
): RenderedAnchorResolution {
  return { status: "unresolved", reason, detail };
}

export function resolveAnchorInRendered(
  map: RenderedSourceMap,
  anchor: AnchorView,
): RenderedAnchorResolution {
  const bytes = encodeUtf8(map.body);
  const range = anchorRangeBytes(anchor, bytes);
  if (range === null) {
    return unresolved("outside", "anchor range is outside the current body");
  }
  const sourceStart = utf8OffsetToUtf16(map.body, range.start);
  const sourceEnd = utf8OffsetToUtf16(map.body, range.end);
  if (sourceStart === null || sourceEnd === null || sourceStart > sourceEnd) {
    return unresolved("outside", "anchor range is not on UTF-8 boundaries");
  }

  // Zero-length insertion anchor (e.g., an insertion suggestion).
  if (sourceStart === sourceEnd) {
    const pos = renderedRangeForSourceBytes(map, range);
    if (pos === null) {
      return unresolved("unmapped", "insertion anchor has no rendered position");
    }
    return { status: "resolved", from: pos.from, to: pos.to, text: "" };
  }

  // Map directly through the exact source-byte correspondence table so
  // repeated phrases in the document resolve to their exact occurrence.
  const covered = map.chars.filter(
    (token) =>
      token.sourceStart >= 0 &&
      token.sourceEnd > sourceStart &&
      token.sourceStart < sourceEnd,
  );
  if (covered.length === 0) {
    return unresolved("unmapped", "anchor fragment has no rendered text");
  }
  const first = covered[0]!;
  const last = covered[covered.length - 1]!;
  const text = covered.map((token) => token.char).join("");
  return {
    status: "resolved",
    from: first.pos,
    to: last.pos + 1,
    text,
  };
}

function renderedStructureSignature(doc: ProseMirrorNode): string {
  const parts: string[] = [];
  const walk = (node: ProseMirrorNode, path: string): void => {
    if (node.isText) return;
    parts.push(`${path}:${node.type.name}${attrsKey(node.attrs)}`);
    if (node.isLeaf) return;
    node.forEach((child, _offset, childIndex) => {
      if (child.isBlock) {
        walk(child, `${path}/${childIndex}`);
      } else if (!child.isText) {
        parts.push(
          `${path}/${childIndex}:${child.type.name}${attrsKey(child.attrs)}`,
        );
      }
    });
  };
  walk(doc, "doc");
  return parts.join("|");
}

function collectTopLevelBlocks(doc: ProseMirrorNode): ProseMirrorNode[] {
  const blocks: ProseMirrorNode[] = [];
  doc.forEach((child) => {
    blocks.push(child);
  });
  return blocks;
}

function serializeBlocks(blocks: ProseMirrorNode[]): string[] {
  return blocks.map((block) =>
    GFM_SERIALIZER.serialize(GFM_SCHEMA.node("doc", null, [block])),
  );
}

function canonicalMatches(body: string, canonicalNew: string): boolean {
  try {
    return serializeRenderedMarkdown(parseRenderedMarkdown(body)) === canonicalNew;
  } catch {
    return false;
  }
}

function buildChange(
  oldBody: string,
  sourceStart: number,
  sourceEnd: number,
  replacement: string,
): RenderedChange | null {
  if (sourceStart < 0 || sourceEnd < sourceStart || sourceEnd > oldBody.length) {
    return null;
  }
  const newBody =
    oldBody.slice(0, sourceStart) + replacement + oldBody.slice(sourceEnd);
  if (newBody === oldBody) {
    return { body: oldBody, edits: [] };
  }
  const startByte = utf16OffsetToUtf8(oldBody, sourceStart);
  const endByte = utf16OffsetToUtf8(oldBody, sourceEnd);
  if (startByte === null || endByte === null || endByte < startByte) {
    return null;
  }
  return {
    body: newBody,
    edits: [
      {
        start: startByte,
        end: endByte,
        replacement: Array.from(encodeUtf8(replacement)),
      },
    ],
  };
}

function tokenEqual(left: BaseRenderedToken, right: BaseRenderedToken): boolean {
  return (
    left.char === right.char &&
    left.marks === right.marks &&
    left.context === right.context
  );
}

function escapeInlineMarkdown(text: string): string {
  if (text.length === 0) return "";
  const paragraph = GFM_SCHEMA.node("paragraph", null, [GFM_SCHEMA.text(text)]);
  return GFM_SERIALIZER.serialize(GFM_SCHEMA.node("doc", null, [paragraph]));
}

function isCodeLike(context: string, marks: string): boolean {
  if (context.includes("code_block")) return true;
  return marks.split("|").includes("code");
}

function tryFastPath(
  oldDoc: ProseMirrorNode,
  newDoc: ProseMirrorNode,
  oldBody: string,
  map: RenderedSourceMap,
  canonicalNew: string,
): RenderedChange | null {
  if (renderedStructureSignature(oldDoc) !== renderedStructureSignature(newDoc)) {
    return null;
  }
  const oldTokens = map.chars;
  const newTokens = collectTextTokens(newDoc);
  if (oldBody.length === 0 || oldTokens.length === 0) {
    return null;
  }
  const oldLength = oldTokens.length;
  const newLength = newTokens.length;
  let prefix = 0;
  while (
    prefix < oldLength &&
    prefix < newLength &&
    tokenEqual(oldTokens[prefix]!, newTokens[prefix]!)
  ) {
    prefix += 1;
  }
  const maxSuffix = Math.min(oldLength - prefix, newLength - prefix);
  let suffix = 0;
  while (
    suffix < maxSuffix &&
    tokenEqual(
      oldTokens[oldLength - 1 - suffix]!,
      newTokens[newLength - 1 - suffix]!,
    )
  ) {
    suffix += 1;
  }
  const oldMiddle = oldTokens.slice(prefix, oldLength - suffix);
  const newMiddle = newTokens.slice(prefix, newLength - suffix);
  if (oldMiddle.length === 0 && newMiddle.length === 0) {
    return null;
  }
  const previous = prefix > 0 ? oldTokens[prefix - 1] : undefined;
  const next =
    oldLength - suffix < oldLength ? oldTokens[oldLength - suffix] : undefined;
  const context =
    oldMiddle[0]?.context ??
    previous?.context ??
    next?.context ??
    newMiddle[0]?.context;
  if (context === undefined) return null;
  if (
    oldMiddle.some((token) => token.context !== context) ||
    newMiddle.some((token) => token.context !== context)
  ) {
    return null;
  }

  const oldMarks = new Set(oldMiddle.map((token) => token.marks));
  const newMarks = new Set(newMiddle.map((token) => token.marks));
  if (oldMarks.size > 1 || newMarks.size > 1) return null;
  const oldMark = oldMiddle.length > 0 ? oldMiddle[0]!.marks : undefined;
  const newMark = newMiddle.length > 0 ? newMiddle[0]!.marks : undefined;

  let sourceStart: number;
  let sourceEnd: number;
  if (oldMiddle.length > 0) {
    if (oldMark !== undefined && newMark !== undefined && oldMark !== newMark) {
      return null;
    }
    if (
      newMiddle.length === 0 &&
      oldMark !== undefined &&
      oldMark !== "" &&
      previous?.marks !== oldMark &&
      next?.marks !== oldMark
    ) {
      return null;
    }
    const first = oldMiddle[0]!;
    const last = oldMiddle[oldMiddle.length - 1]!;
    if (first.sourceStart < 0 || last.sourceEnd < 0) return null;
    sourceStart = first.sourceStart;
    sourceEnd = last.sourceEnd;
  } else {
    if (newMiddle.length === 0) return null;
    const insertionMark = newMark ?? "";
    const previousMark = previous?.marks;
    const nextMark = next?.marks;
    const matchesPrevious = previousMark === insertionMark;
    const matchesNext = nextMark === insertionMark;
    if (!matchesPrevious && !matchesNext) return null;
    if (matchesPrevious && previous !== undefined && previous.sourceEnd >= 0) {
      sourceStart = previous.sourceEnd;
    } else if (next !== undefined && next.sourceStart >= 0) {
      sourceStart = next.sourceStart;
    } else if (previous !== undefined && previous.sourceEnd >= 0) {
      sourceStart = previous.sourceEnd;
    } else {
      return null;
    }
    sourceEnd = sourceStart;
  }

  const insertedText = newMiddle.map((token) => token.char).join("");
  const marks = newMark ?? oldMark ?? "";
  const replacement = isCodeLike(context, marks)
    ? insertedText
    : escapeInlineMarkdown(insertedText);
  const change = buildChange(oldBody, sourceStart, sourceEnd, replacement);
  if (change === null || !canonicalMatches(change.body, canonicalNew)) {
    return null;
  }
  return change;
}

interface TokenGroup {
  startLine: number;
  endLine: number;
}

function topLevelTokenGroups(body: string): TokenGroup[] | null {
  const tokens: Array<{ type: string; map: [number, number] | null }> =
    GFM_PARSER.tokenizer.parse(body, {});
  const groups: TokenGroup[] = [];
  const stack: TokenGroup[] = [];
  let depth = 0;
  for (const token of tokens) {
    const isOpen = token.type.endsWith("_open");
    const isClose = token.type.endsWith("_close");
    if (isOpen) {
      depth += 1;
      const map = token.map;
      stack.push(
        map === null
          ? { startLine: -1, endLine: -1 }
          : { startLine: map[0], endLine: map[1] },
      );
    } else if (isClose) {
      const group = stack.pop();
      depth -= 1;
      if (depth === 0) {
        if (
          group === undefined ||
          group.startLine < 0 ||
          group.endLine <= group.startLine
        ) {
          return null;
        }
        groups.push(group);
      }
    } else if (depth === 0) {
      if (token.type === "inline") continue;
      if (token.map === null || token.map[1] <= token.map[0]) return null;
      groups.push({ startLine: token.map[0], endLine: token.map[1] });
    }
  }
  if (depth !== 0) return null;
  return groups;
}

function computeLineStarts(body: string): number[] {
  const starts = [0];
  for (let index = 0; index < body.length; index += 1) {
    if (body.charAt(index) === "\n") starts.push(index + 1);
  }
  return starts;
}

function lineContentEnd(
  body: string,
  lineStarts: number[],
  lineIndex: number,
): number | null {
  if (lineIndex < 0 || lineIndex >= lineStarts.length) return null;
  const start = lineStarts[lineIndex]!;
  const next =
    lineIndex + 1 < lineStarts.length
      ? lineStarts[lineIndex + 1]!
      : body.length;
  let end = next;
  if (end > start && body.charAt(end - 1) === "\n") end -= 1;
  if (end > start && body.charAt(end - 1) === "\r") end -= 1;
  return end;
}

function topLevelSourceRanges(
  body: string,
): Array<{ start: number; end: number }> | null {
  const groups = topLevelTokenGroups(body);
  if (groups === null) return null;
  const lineStarts = computeLineStarts(body);
  const ranges: Array<{ start: number; end: number }> = [];
  for (const group of groups) {
    if (group.startLine < 0 || group.startLine >= lineStarts.length) {
      return null;
    }
    const start = lineStarts[group.startLine]!;
    const end = lineContentEnd(body, lineStarts, group.endLine - 1);
    if (end === null || end < start) return null;
    ranges.push({ start, end });
  }
  return ranges;
}

function tryBlockPath(
  oldDoc: ProseMirrorNode,
  newDoc: ProseMirrorNode,
  oldBody: string,
  canonicalNew: string,
): RenderedChange | null {
  const ranges = topLevelSourceRanges(oldBody);
  if (ranges === null) return null;
  const oldBlocks = collectTopLevelBlocks(oldDoc);
  const newBlocks = collectTopLevelBlocks(newDoc);
  if (ranges.length !== oldBlocks.length) return null;
  const oldSerials = serializeBlocks(oldBlocks);
  const newSerials = serializeBlocks(newBlocks);
  let prefix = 0;
  while (
    prefix < oldSerials.length &&
    prefix < newSerials.length &&
    oldSerials[prefix] === newSerials[prefix]
  ) {
    prefix += 1;
  }
  const maxSuffix = Math.min(
    oldSerials.length - prefix,
    newSerials.length - prefix,
  );
  let suffix = 0;
  while (
    suffix < maxSuffix &&
    oldSerials[oldSerials.length - 1 - suffix] ===
      newSerials[newSerials.length - 1 - suffix]
  ) {
    suffix += 1;
  }
  const oldStart = prefix;
  const oldEnd = oldSerials.length - suffix;
  const newStart = prefix;
  const newEnd = newSerials.length - suffix;
  if (oldStart === oldEnd && newStart === newEnd) return null;
  const newMiddle = newBlocks.slice(newStart, newEnd);
  const replacement =
    newMiddle.length === 0
      ? ""
      : GFM_SERIALIZER.serialize(GFM_SCHEMA.node("doc", null, newMiddle));
  let sourceStart: number;
  let sourceEnd: number;
  let inserted = replacement;
  if (oldStart < oldEnd) {
    sourceStart = ranges[oldStart]!.start;
    sourceEnd = ranges[oldEnd - 1]!.end;
  } else {
    if (oldStart < ranges.length) {
      sourceStart = ranges[oldStart]!.start;
    } else if (oldStart > 0) {
      sourceStart = ranges[oldStart - 1]!.end;
    } else {
      sourceStart = 0;
    }
    sourceEnd = sourceStart;
    const before = oldBody.slice(0, sourceStart);
    const after = oldBody.slice(sourceEnd);
    const needsLeading = before.length > 0 && !before.endsWith("\n\n");
    const needsTrailing = after.length > 0 && !after.startsWith("\n");
    inserted = `${needsLeading ? "\n\n" : ""}${replacement}${
      needsTrailing ? "\n" : ""
    }`;
  }
  const change = buildChange(oldBody, sourceStart, sourceEnd, inserted);
  if (change === null || !canonicalMatches(change.body, canonicalNew)) {
    return null;
  }
  return change;
}

function wholeBodyChange(
  oldBody: string,
  newDoc: ProseMirrorNode,
): RenderedChange {
  const serialized = serializeRenderedMarkdown(newDoc);
  let newBody = serialized;
  if (oldBody.endsWith("\r\n") && !newBody.endsWith("\r\n")) {
    newBody += "\r\n";
  } else if (oldBody.endsWith("\n") && !newBody.endsWith("\n")) {
    newBody += "\n";
  }
  if (newBody === oldBody) {
    return { body: oldBody, edits: [] };
  }
  return { body: newBody, edits: computeBodyEdits(oldBody, newBody) };
}

export function convertRenderedChange(
  oldDoc: ProseMirrorNode,
  newDoc: ProseMirrorNode,
  oldBody: string,
  existingMap?: RenderedSourceMap,
): RenderedChange | null {
  const canonicalOld = serializeRenderedMarkdown(oldDoc);
  const canonicalNew = serializeRenderedMarkdown(newDoc);
  if (oldDoc.eq(newDoc) || canonicalOld === canonicalNew) {
    return { body: oldBody, edits: [] };
  }
  const map =
    existingMap !== undefined && existingMap.body === oldBody
      ? existingMap
      : buildRenderedSourceMap(oldBody, oldDoc);
  const fast = tryFastPath(oldDoc, newDoc, oldBody, map, canonicalNew);
  if (fast !== null) return fast;
  const blocked = tryBlockPath(oldDoc, newDoc, oldBody, canonicalNew);
  if (blocked !== null) return blocked;
  return wholeBodyChange(oldBody, newDoc);
}
