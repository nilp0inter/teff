import { describe, expect, it } from "vitest";

import {
  anchorRangeBytes,
  bodyFragmentFromAnchor,
  byteRangeToPmPositions,
  encodeUtf8,
  isUtf8Boundary,
  utf16OffsetToUtf8,
  utf16SelectionToBytes,
  utf8OffsetToUtf16,
} from "../src/editor/offsets";

describe("UTF-16 and UTF-8 offset conversion", () => {
  const text = "aCafé😀z";

  it("maps every code point boundary exactly", () => {
    const entries: Array<[number, number]> = [
      [0, 0],
      [1, 1],
      [2, 2],
      [3, 3],
      [4, 4],
      [5, 6],
      [7, 10],
      [8, 11],
    ];
    for (const [utf16, utf8] of entries) {
      expect(utf16OffsetToUtf8(text, utf16)).toBe(utf8);
      expect(utf8OffsetToUtf16(text, utf8)).toBe(utf16);
    }
  });

  it("rejects offsets inside surrogate pairs and multibyte sequences", () => {
    expect(utf16OffsetToUtf8(text, 6)).toBeNull();
    expect(utf8OffsetToUtf16(text, 5)).toBeNull();
    expect(utf8OffsetToUtf16(text, 8)).toBeNull();
    expect(utf16OffsetToUtf8(text, 99)).toBeNull();
    expect(utf8OffsetToUtf16(text, -1)).toBeNull();
  });

  it("converts a selection to UTF-8 byte offsets", () => {
    expect(utf16SelectionToBytes(text, 2, 7)).toEqual({ start: 2, end: 10 });
    expect(utf16SelectionToBytes(text, 6, 7)).toBeNull();
  });
});

describe("anchor ranges", () => {
  it("maps a multibyte anchor to a ProseMirror position range", () => {
    const body = "aé😀b";
    const bytes = encodeUtf8(body);
    expect(isUtf8Boundary(bytes, 3)).toBe(true);
    expect(isUtf8Boundary(bytes, 4)).toBe(false);
    const range = anchorRangeBytes(
      { marker_endpoint: 7, byte_length: 4, expected_sha1: "x" },
      bytes,
    );
    expect(range).toEqual({ start: 3, end: 7 });
    expect(byteRangeToPmPositions(body, range!)).toEqual({ from: 3, to: 5 });
    expect(
      bodyFragmentFromAnchor(body, {
        marker_endpoint: 7,
        byte_length: 4,
        expected_sha1: "x",
      }),
    ).toBe("😀");
  });

  it("rejects an anchor that is outside the body or splits a code point", () => {
    const bytes = encodeUtf8("aé😀b");
    expect(
      anchorRangeBytes(
        { marker_endpoint: 100, byte_length: 1, expected_sha1: "x" },
        bytes,
      ),
    ).toBeNull();
    expect(
      anchorRangeBytes(
        { marker_endpoint: 4, byte_length: 1, expected_sha1: "x" },
        bytes,
      ),
    ).toBeNull();
    expect(
      anchorRangeBytes(
        { marker_endpoint: 1, byte_length: 2, expected_sha1: "x" },
        bytes,
      ),
    ).toBeNull();
  });
});
