// Exact conversions between JavaScript UTF-16 string offsets, UTF-8 byte
// offsets used by Teff anchors/BodyEdit, and ProseMirror document positions.

import type { AnchorView, DiscussionView, ProposalView } from "../api/types";

export interface ByteRange {
  start: number;
  end: number;
}

export function utf32CodeUnitLength(codePoint: number): number {
  return codePoint > 0xffff ? 2 : 1;
}

export function utf8CodeUnitLength(codePoint: number): number {
  // Matches TextEncoder: lone surrogates are encoded as U+FFFD (3 bytes).
  if (codePoint <= 0x7f) return 1;
  if (codePoint <= 0x7ff) return 2;
  if (codePoint <= 0xffff) return 3;
  return 4;
}

export function isHighSurrogate(codeUnit: number): boolean {
  return codeUnit >= 0xd800 && codeUnit <= 0xdbff;
}

export function isLowSurrogate(codeUnit: number): boolean {
  return codeUnit >= 0xdc00 && codeUnit <= 0xdfff;
}

export function utf16OffsetToUtf8(text: string, utf16Offset: number): number | null {
  if (!Number.isInteger(utf16Offset) || utf16Offset < 0 || utf16Offset > text.length) {
    return null;
  }
  let utf16 = 0;
  let bytes = 0;
  for (const ch of text) {
    if (utf16Offset === utf16) return bytes;
    const nextUtf16 = utf16 + ch.length;
    if (utf16Offset > utf16 && utf16Offset < nextUtf16) {
      return null;
    }
    const codePoint = ch.codePointAt(0);
    if (codePoint === undefined) return null;
    bytes += utf8CodeUnitLength(codePoint);
    utf16 = nextUtf16;
    if (utf16Offset === utf16) return bytes;
  }
  return utf16Offset === text.length ? bytes : null;
}

export function utf8OffsetToUtf16(text: string, utf8Offset: number): number | null {
  if (!Number.isInteger(utf8Offset) || utf8Offset < 0) {
    return null;
  }
  if (utf8Offset === 0) return 0;
  let utf16 = 0;
  let bytes = 0;
  for (const ch of text) {
    if (utf8Offset === bytes) return utf16;
    const codePoint = ch.codePointAt(0);
    if (codePoint === undefined) return null;
    const nextBytes = bytes + utf8CodeUnitLength(codePoint);
    if (utf8Offset > bytes && utf8Offset < nextBytes) {
      return null;
    }
    bytes = nextBytes;
    utf16 += ch.length;
    if (utf8Offset === bytes) return utf16;
  }
  return null;
}

export function isUtf8Boundary(bytes: Uint8Array, offset: number): boolean {
  if (!Number.isInteger(offset) || offset < 0 || offset > bytes.length) {
    return false;
  }
  if (offset === 0 || offset === bytes.length) {
    return true;
  }
  const byte = bytes[offset];
  return byte !== undefined && (byte & 0xc0) !== 0x80;
}

export function encodeUtf8(text: string): Uint8Array {
  return new TextEncoder().encode(text);
}

export function decodeUtf8(bytes: Uint8Array): string {
  return new TextDecoder("utf-8", { fatal: true }).decode(bytes);
}

export function anchorRangeBytes(anchor: AnchorView, bodyBytes: Uint8Array): ByteRange | null {
  const end = anchor.marker_endpoint;
  const length = anchor.byte_length;
  if (!Number.isInteger(end) || !Number.isInteger(length) || length < 0) {
    return null;
  }
  const start = end - length;
  if (start < 0 || end > bodyBytes.length) {
    return null;
  }
  if (!isUtf8Boundary(bodyBytes, start) || !isUtf8Boundary(bodyBytes, end)) {
    return null;
  }
  return { start, end };
}

export function utf16SelectionToBytes(
  text: string,
  fromUtf16: number,
  toUtf16: number,
): ByteRange | null {
  if (fromUtf16 > toUtf16) return null;
  const start = utf16OffsetToUtf8(text, fromUtf16);
  const end = utf16OffsetToUtf8(text, toUtf16);
  if (start === null || end === null) return null;
  return { start, end };
}

/**
 * Maps a UTF-8 byte range in the body to ProseMirror positions in the
 * single-paragraph body document (text starts at position 1).
 */
export function byteRangeToPmPositions(
  body: string,
  range: ByteRange,
): { from: number; to: number } | null {
  const fromUtf16 = utf8OffsetToUtf16(body, range.start);
  const toUtf16 = utf8OffsetToUtf16(body, range.end);
  if (fromUtf16 === null || toUtf16 === null || fromUtf16 > toUtf16) {
    return null;
  }
  return { from: 1 + fromUtf16, to: 1 + toUtf16 };
}

export function bodyFragmentFromAnchor(body: string, anchor: AnchorView): string | null {
  let bytes: Uint8Array;
  try {
    bytes = encodeUtf8(body);
  } catch {
    return null;
  }
  const range = anchorRangeBytes(anchor, bytes);
  if (range === null) return null;
  try {
    return decodeUtf8(bytes.slice(range.start, range.end));
  } catch {
    return null;
  }
}

/**
 * Matches teff-core's `apply_accepted_effect` idempotency condition: an
 * accepted proposal is already applied when the discussion's live synced
 * anchor matches the proposal's exact effect bytes.
 */
export function isProposalApplied(
  body: string,
  discussion: DiscussionView,
  proposal: ProposalView,
  bodyBytes?: Uint8Array,
): boolean {
  if (
    proposal.verdict !== "accepted" ||
    proposal.version.occurrence !== discussion.occurrence ||
    !discussion.synced
  ) {
    return false;
  }
  const bytes = bodyBytes ?? encodeUtf8(body);
  const effectBytes = encodeUtf8(proposal.version.effect);
  if (discussion.anchor.byte_length !== effectBytes.length) {
    return false;
  }
  const range = anchorRangeBytes(discussion.anchor, bytes);
  if (range === null) return false;
  for (let i = 0; i < effectBytes.length; i += 1) {
    if (bytes[range.start + i] !== effectBytes[i]) {
      return false;
    }
  }
  return true;
}
