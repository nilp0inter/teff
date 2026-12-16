import { describe, expect, it } from "vitest";

import type { BodyEdit } from "../src/api/types";
import { computeBodyEdits } from "../src/editor/edits";

function applyEditsToBytes(body: string, edits: BodyEdit[]): Uint8Array {
  const encoder = new TextEncoder();
  const bytes = encoder.encode(body);
  const out: number[] = [];
  let cursor = 0;
  for (const edit of edits) {
    expect(edit.start).toBeGreaterThanOrEqual(cursor);
    expect(edit.end).toBeGreaterThanOrEqual(edit.start);
    for (let index = cursor; index < edit.start; index += 1) {
      out.push(bytes[index]!);
    }
    out.push(...edit.replacement);
    cursor = edit.end;
  }
  for (let index = cursor; index < bytes.length; index += 1) {
    out.push(bytes[index]!);
  }
  return Uint8Array.from(out);
}

function decode(bytes: Uint8Array): string {
  return new TextDecoder("utf-8", { fatal: true }).decode(bytes);
}

describe("computeBodyEdits", () => {
  it("returns no edits for identical bodies", () => {
    expect(computeBodyEdits("same\n", "same\n")).toEqual([]);
  });

  it("emits byte offsets and replacement bytes for insert, replace, and delete", () => {
    const cases: Array<[string, string, number, number, string]> = [
      ["Hello\n", "Hello!\n", 5, 5, "!"],
      ["Hello world\n", "Hi world\n", 1, 5, "i"],
      ["Hello world\n", "Held\n", 3, 10, ""],
      ["line one\n", "line one\nline two\n", 9, 9, "line two\n"],
    ];
    for (const [before, after, start, end, replacement] of cases) {
      const edits = computeBodyEdits(before, after);
      expect(edits).toHaveLength(1);
      expect(edits[0]).toEqual({
        start,
        end,
        replacement: Array.from(new TextEncoder().encode(replacement)),
      });
      expect(decode(applyEditsToBytes(before, edits))).toBe(after);
    }
  });

  it("preserves exact UTF-8 byte offsets around multibyte text", () => {
    const before = "Café **old** 😀 end\n";
    const after = "Café **new** 😀 end\n";
    const edits = computeBodyEdits(before, after);
    expect(edits).toHaveLength(1);
    const start = new TextEncoder().encode("Café **").length;
    const end = new TextEncoder().encode("Café **old").length;
    expect(edits[0]).toEqual({
      start,
      end,
      replacement: Array.from(new TextEncoder().encode("new")),
    });
    expect(decode(applyEditsToBytes(before, edits))).toBe(after);
  });

  it("never splits surrogate pairs when replacing emoji", () => {
    const before = "x😀z";
    const after = "x😁z";
    const edits = computeBodyEdits(before, after);
    expect(edits).toHaveLength(1);
    const start = new TextEncoder().encode("x").length;
    const end = start + new TextEncoder().encode("😀").length;
    expect(edits[0]?.start).toBe(start);
    expect(edits[0]?.end).toBe(end);
    expect(decode(applyEditsToBytes(before, edits))).toBe(after);

    const insert = computeBodyEdits("a😀b", "a😀!b");
    expect(decode(applyEditsToBytes("a😀b", insert))).toBe("a😀!b");
    expect(insert[0]?.start).toBe(new TextEncoder().encode("a😀").length);
  });

  it("coalesces disjoint changes into one ordered replacement that rebuilds the new body", () => {
    const before = "alpha beta gamma delta\n";
    const after = "ALPHA beta gamma DELTA\n";
    const edits = computeBodyEdits(before, after);
    expect(edits).toHaveLength(1);
    expect(decode(applyEditsToBytes(before, edits))).toBe(after);
  });
});
