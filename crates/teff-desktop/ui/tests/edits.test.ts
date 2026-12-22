import * as fc from "fast-check";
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
    expect(edit.end).toBeLessThanOrEqual(bytes.length);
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

  it("splits disjoint edits on opposite sides of an unchanged passage (SEL-02)", () => {
    const before = "alpha beta gamma delta\n";
    const after = "ALPHA beta gamma DELTA\n";
    const edits = computeBodyEdits(before, after);
    expect(edits).toHaveLength(2);
    expect(decode(applyEditsToBytes(before, edits))).toBe(after);

    const encoder = new TextEncoder();
    const targetStart = encoder.encode("alpha").length;
    const targetEnd = encoder.encode("alpha beta gamma ").length;
    for (const edit of edits) {
      const overlaps = edit.start < targetEnd && edit.end > targetStart;
      expect(overlaps).toBe(false);
    }
  });

  it("property (SEL-02): disjoint edits around any unique target never overlap it", async () => {
    const safeChar = fc.constantFrom("a", "b", "c", " ", "é", "🙂", "\n");
    const chunk = fc.array(safeChar, { minLength: 1, maxLength: 16 }).map((chars) => chars.join(""));
    const encoder = new TextEncoder();

    await fc.assert(
      fc.property(chunk, chunk, chunk, chunk, (pre, prePrime, suf, sufPrime) => {
        // Unique anchor larger than either edited side guarantees unambiguous
        // anchor recovery matching SEL-02's non-ambiguous framing premise.
        const target = "«UNTOUCHED_SUGGESTION_ANCHOR_TARGET_0123456789»";
        const before = `${pre}${target}${suf}`;
        const after = `${prePrime}${target}${sufPrime}`;
        const edits = computeBodyEdits(before, after);

        // Exact UTF-8 byte round-trip.
        expect(decode(applyEditsToBytes(before, edits))).toBe(after);

        // Strictly ordered, non-overlapping, never crossing target bytes.
        const targetStart = encoder.encode(pre).length;
        const targetEnd = targetStart + encoder.encode(target).length;
        let prevEnd = 0;
        for (const edit of edits) {
          expect(edit.start).toBeGreaterThanOrEqual(prevEnd);
          expect(edit.end).toBeGreaterThanOrEqual(edit.start);
          const overlapsTarget = edit.start < targetEnd && edit.end > targetStart;
          expect(overlapsTarget).toBe(false);
          prevEnd = edit.end;
        }
      }),
      { numRuns: 200 },
    );
  });

  it("property: arbitrary valid UTF-8 strings always round-trip cleanly", async () => {
    await fc.assert(
      fc.property(fc.string({ maxLength: 80 }), fc.string({ maxLength: 80 }), (before, after) => {
        // Guard against lone surrogates from arbitrary generators.
        const enc = new TextEncoder();
        const dec = new TextDecoder("utf-8");
        const cleanBefore = dec.decode(enc.encode(before));
        const cleanAfter = dec.decode(enc.encode(after));
        const edits = computeBodyEdits(cleanBefore, cleanAfter);
        expect(decode(applyEditsToBytes(cleanBefore, edits))).toBe(cleanAfter);
      }),
      { numRuns: 200 },
    );
  });
});
