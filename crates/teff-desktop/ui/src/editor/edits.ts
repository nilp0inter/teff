// Computes ordered, non-overlapping body edits in UTF-8 byte offsets from a
// before/after body string pair. Backend markers/footnotes are never included.

import type { BodyEdit } from "../api/types";
import {
  isHighSurrogate,
  isLowSurrogate,
  utf16OffsetToUtf8,
} from "./offsets";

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

export function computeBodyEdits(oldBody: string, newBody: string): BodyEdit[] {
  if (oldBody === newBody) return [];

  const maxPrefix = Math.min(oldBody.length, newBody.length);
  let prefix = 0;
  while (
    prefix < maxPrefix &&
    oldBody.charCodeAt(prefix) === newBody.charCodeAt(prefix)
  ) {
    prefix += 1;
  }
  while (
    prefix > 0 &&
    (splitsSurrogatePairAt(oldBody, prefix) ||
      splitsSurrogatePairAt(newBody, prefix))
  ) {
    prefix -= 1;
  }

  const maxSuffix = Math.min(oldBody.length - prefix, newBody.length - prefix);
  let suffix = 0;
  while (
    suffix < maxSuffix &&
    oldBody.charCodeAt(oldBody.length - 1 - suffix) ===
      newBody.charCodeAt(newBody.length - 1 - suffix)
  ) {
    suffix += 1;
  }
  while (
    suffix > 0 &&
    (suffixStartsInsideSurrogatePair(oldBody, suffix) ||
      suffixStartsInsideSurrogatePair(newBody, suffix))
  ) {
    suffix -= 1;
  }

  const oldMiddle = oldBody.slice(prefix, oldBody.length - suffix);
  const newMiddle = newBody.slice(prefix, newBody.length - suffix);
  if (oldMiddle === newMiddle) return [];

  const start = utf16OffsetToUtf8(oldBody, prefix);
  const end = utf16OffsetToUtf8(oldBody, oldBody.length - suffix);
  if (start === null || end === null) {
    throw new Error("could not map body edit to UTF-8 byte offsets");
  }
  const replacement = Array.from(new TextEncoder().encode(newMiddle));
  return [{ start, end, replacement }];
}
