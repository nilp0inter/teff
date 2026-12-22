// Computes ordered, non-overlapping body edits in UTF-8 byte offsets from a
// before/after body string pair. Splits around unchanged interior passages so
// disjoint edits on opposite sides of a pending suggestion never coalesce into
// one replacement that swallows and detaches the suggestion (model SEL-02).
// Backend markers/footnotes are never included.

import type { BodyEdit } from "../api/types";
import {
  isHighSurrogate,
  isLowSurrogate,
  utf16OffsetToUtf8,
} from "./offsets";

const encoder = new TextEncoder();
const MAX_LCS_CELLS = 2_000_000;
const MIN_SPLIT_CHARS = 2;

function splitsSurrogatePairAt(text: string, offset: number): boolean {
  if (offset <= 0 || offset >= text.length) return false;
  return (
    isHighSurrogate(text.charCodeAt(offset - 1)) &&
    isLowSurrogate(text.charCodeAt(offset))
  );
}

function suffixStartsInsideSurrogatePair(text: string, suffixLength: number): boolean {
  if (suffixLength <= 0) return false;
  const start = text.length - suffixLength;
  if (start <= 0 || start >= text.length) return false;
  return (
    isLowSurrogate(text.charCodeAt(start)) &&
    isHighSurrogate(text.charCodeAt(start - 1))
  );
}

interface Utf16Span {
  oldStart: number;
  oldEnd: number;
  newStart: number;
  newEnd: number;
}

function trimCommonEdges(
  oldBody: string,
  newBody: string,
  oldStart: number,
  oldEnd: number,
  newStart: number,
  newEnd: number,
): Utf16Span {
  const oldSlice = oldBody.slice(oldStart, oldEnd);
  const newSlice = newBody.slice(newStart, newEnd);

  const maxPrefix = Math.min(oldSlice.length, newSlice.length);
  let prefix = 0;
  while (
    prefix < maxPrefix &&
    oldSlice.charCodeAt(prefix) === newSlice.charCodeAt(prefix)
  ) {
    prefix += 1;
  }
  while (
    prefix > 0 &&
    (splitsSurrogatePairAt(oldSlice, prefix) ||
      splitsSurrogatePairAt(newSlice, prefix))
  ) {
    prefix -= 1;
  }

  const maxSuffix = Math.min(oldSlice.length - prefix, newSlice.length - prefix);
  let suffix = 0;
  while (
    suffix < maxSuffix &&
    oldSlice.charCodeAt(oldSlice.length - 1 - suffix) ===
      newSlice.charCodeAt(newSlice.length - 1 - suffix)
  ) {
    suffix += 1;
  }
  while (
    suffix > 0 &&
    (suffixStartsInsideSurrogatePair(oldSlice, suffix) ||
      suffixStartsInsideSurrogatePair(newSlice, suffix))
  ) {
    suffix -= 1;
  }

  return {
    oldStart: oldStart + prefix,
    oldEnd: oldEnd - suffix,
    newStart: newStart + prefix,
    newEnd: newEnd - suffix,
  };
}

interface AnchorMatch {
  oldPos: number;
  newPos: number;
  len: number;
}

/**
 * Finds the longest shared substring between `oldSlice` and `newSlice` that
 * lies on valid UTF-16 codepoint boundaries (never splitting surrogate pairs).
 * Uses O(n) unique-line anchoring when slices are too large for quadratic LCS.
 */
function findLongestAnchor(oldSlice: string, newSlice: string): AnchorMatch | null {
  const m = oldSlice.length;
  const n = newSlice.length;
  if (m < MIN_SPLIT_CHARS || n < MIN_SPLIT_CHARS) return null;

  if (m * n > MAX_LCS_CELLS) {
    return findLongestUniqueLineAnchor(oldSlice, newSlice);
  }

  let bestLen = 0;
  let bestOldEnd = 0;
  let bestNewEnd = 0;
  let prev = new Uint32Array(n + 1);
  let curr = new Uint32Array(n + 1);

  for (let i = 1; i <= m; i += 1) {
    const ch = oldSlice.charCodeAt(i - 1);
    for (let j = 1; j <= n; j += 1) {
      if (ch === newSlice.charCodeAt(j - 1)) {
        const len = (prev[j - 1] ?? 0) + 1;
        curr[j] = len;
        if (len > bestLen) {
          bestLen = len;
          bestOldEnd = i;
          bestNewEnd = j;
        }
      } else {
        curr[j] = 0;
      }
    }
    const tmp = prev;
    prev = curr;
    curr = tmp;
    curr.fill(0);
  }

  if (bestLen < MIN_SPLIT_CHARS) return null;
  let oldStart = bestOldEnd - bestLen;
  let newStart = bestNewEnd - bestLen;
  let oldEnd = bestOldEnd;
  let newEnd = bestNewEnd;

  while (
    oldStart < oldEnd &&
    (splitsSurrogatePairAt(oldSlice, oldStart) ||
      splitsSurrogatePairAt(newSlice, newStart))
  ) {
    oldStart += 1;
    newStart += 1;
  }
  while (
    oldEnd > oldStart &&
    (splitsSurrogatePairAt(oldSlice, oldEnd) ||
      splitsSurrogatePairAt(newSlice, newEnd))
  ) {
    oldEnd -= 1;
    newEnd -= 1;
  }
  const len = oldEnd - oldStart;
  if (len < MIN_SPLIT_CHARS) return null;
  return { oldPos: oldStart, newPos: newStart, len };
}

function findLongestUniqueLineAnchor(oldSlice: string, newSlice: string): AnchorMatch | null {
  const indexLines = (text: string): Map<string, number> => {
    const counts = new Map<string, number>();
    const positions = new Map<string, number>();
    let pos = 0;
    while (pos < text.length) {
      const nl = text.indexOf("\n", pos);
      const end = nl === -1 ? text.length : nl + 1;
      const line = text.slice(pos, end);
      counts.set(line, (counts.get(line) ?? 0) + 1);
      if (!positions.has(line)) positions.set(line, pos);
      pos = end;
    }
    const unique = new Map<string, number>();
    for (const [line, count] of counts.entries()) {
      if (count === 1 && line.length >= MIN_SPLIT_CHARS) {
        unique.set(line, positions.get(line)!);
      }
    }
    return unique;
  };

  const oldUnique = indexLines(oldSlice);
  const newUnique = indexLines(newSlice);
  let best: AnchorMatch | null = null;
  for (const [line, oldPos] of oldUnique.entries()) {
    const newPos = newUnique.get(line);
    if (newPos === undefined) continue;
    if (!best || line.length > best.len) {
      best = { oldPos, newPos, len: line.length };
    }
  }
  return best;
}

function collectUtf16Edits(
  oldBody: string,
  newBody: string,
  oldStart: number,
  oldEnd: number,
  newStart: number,
  newEnd: number,
  out: Utf16Span[],
): void {
  const trimmed = trimCommonEdges(oldBody, newBody, oldStart, oldEnd, newStart, newEnd);
  if (trimmed.oldStart === trimmed.oldEnd && trimmed.newStart === trimmed.newEnd) {
    return;
  }
  if (trimmed.oldStart === trimmed.oldEnd || trimmed.newStart === trimmed.newEnd) {
    out.push(trimmed);
    return;
  }

  const oldSlice = oldBody.slice(trimmed.oldStart, trimmed.oldEnd);
  const newSlice = newBody.slice(trimmed.newStart, trimmed.newEnd);
  const anchor = findLongestAnchor(oldSlice, newSlice);
  if (!anchor) {
    out.push(trimmed);
    return;
  }

  collectUtf16Edits(
    oldBody,
    newBody,
    trimmed.oldStart,
    trimmed.oldStart + anchor.oldPos,
    trimmed.newStart,
    trimmed.newStart + anchor.newPos,
    out,
  );
  collectUtf16Edits(
    oldBody,
    newBody,
    trimmed.oldStart + anchor.oldPos + anchor.len,
    trimmed.oldEnd,
    trimmed.newStart + anchor.newPos + anchor.len,
    trimmed.newEnd,
    out,
  );
}

export function computeBodyEdits(oldBody: string, newBody: string): BodyEdit[] {
  if (oldBody === newBody) return [];
  const spans: Utf16Span[] = [];
  collectUtf16Edits(oldBody, newBody, 0, oldBody.length, 0, newBody.length, spans);
  if (spans.length === 0) return [];

  const edits: BodyEdit[] = [];
  for (const span of spans) {
    const start = utf16OffsetToUtf8(oldBody, span.oldStart);
    const end = utf16OffsetToUtf8(oldBody, span.oldEnd);
    if (start === null || end === null) {
      throw new Error("could not map body edit to UTF-8 byte offsets");
    }
    const replacement = Array.from(encoder.encode(newBody.slice(span.newStart, span.newEnd)));
    edits.push({ start, end, replacement });
  }
  return edits;
}
