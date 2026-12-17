import { describe, expect, it } from "vitest";
import type { AttributeView, DiscussionView, EventView } from "../src/api/types";
import {
  applyMention,
  extractMentions,
  filterMentionPeople,
  forYou,
  mentionQueryAt,
  messages,
  notificationIds,
  timestampFromId,
} from "../src/ui/conversation";

const BASE_MS = 1_700_000_000_000;

function makeId(offsetMs: number, sequence: number): string {
  const timestamp = (BASE_MS + offsetMs)
    .toString(16)
    .padStart(12, "0")
    .slice(-12);
  const tail = sequence.toString(16).padStart(12, "0").slice(-12);
  return `${timestamp.slice(0, 8)}-${timestamp.slice(8, 12)}-7000-8000-${tail}`;
}

function attr(name: string, value: string): AttributeView {
  return { name, value };
}

function event(
  id: string,
  kind: string,
  actor: string | null,
  text: string | null,
  attributes: AttributeView[] = [],
): EventView {
  return {
    id,
    kind,
    actor,
    text,
    reason: null,
    version: null,
    decision: null,
    seen_replies: [],
    seen_versions: [],
    attributes,
  };
}

function action(
  id: string,
  actor: string,
  kind: "edit" | "delete" | "react" | "assign",
  messageId: string,
  value: string,
): EventView {
  return event(id, "message_action", actor, null, [
    attr("action", kind),
    attr("message_id", messageId),
    attr("value", value),
  ]);
}

function discussion(events: EventView[]): DiscussionView {
  return {
    id: makeId(900_000, 999),
    occurrence: makeId(900_000, 998),
    summary: "Conversation fixture",
    anchor: {
      marker_endpoint: 0,
      byte_length: 0,
      expected_sha1: "a".repeat(40),
    },
    actual_sha1: null,
    synced: true,
    health: "clean",
    root: null,
    computed_root: null,
    marker_span: null,
    definition_span: null,
    unresolved: false,
    thread_status: "open",
    events,
    proposals: [],
    conflict: null,
    opaque_quarantined: false,
  };
}

describe("conversation projection", () => {
  it("derives timestamps from UUIDv7 event ids", () => {
    expect(timestampFromId(makeId(0, 1))).toBe(BASE_MS);
    expect(timestampFromId(makeId(1234, 2))).toBe(BASE_MS + 1234);
    expect(timestampFromId("not-a-uuid")).toBeNull();
    expect(timestampFromId(makeId(0, 1).replace("-7000-", "-4000-"))).toBeNull();
  });

  it("folds edits, deletes, reactions, and assignments into visible messages", () => {
    const c1 = makeId(1000, 1);
    const r1 = makeId(2000, 2);
    const r2 = makeId(3000, 3);
    const propose = makeId(4000, 4);
    const edit = makeId(5000, 5);
    const react1 = makeId(6000, 6);
    const react2 = makeId(7000, 7);
    const assign = makeId(8000, 8);
    const remove = makeId(9000, 9);
    const thread = discussion([
      event(c1, "comment", "Alice", "Original"),
      event(r1, "reply", "Bob", "Reply"),
      event(r2, "reply", "Carol", "Temporary"),
      event(propose, "propose", "Alice", null),
      action(edit, "Alice", "edit", c1, "Edited"),
      action(react1, "Bob", "react", r1, "👍"),
      action(react2, "Carol", "react", r1, "👍"),
      action(assign, "Alice", "assign", r1, "Carol"),
      action(remove, "Carol", "delete", r2, ""),
      action(makeId(10_000, 10), "Bob", "delete", c1, ""),
    ]);

    const projected = messages(thread);
    expect(projected.map((message) => message.id)).toEqual([c1, r1]);
    for (const message of projected) {
      expect(typeof message.id).toBe("string");
      expect(typeof message.actor).toBe("string");
      expect(typeof message.text).toBe("string");
    }

    expect(projected[0]).toMatchObject({
      id: c1,
      actor: "Alice",
      text: "Edited",
      kind: "comment",
      createdAt: BASE_MS + 1000,
      edited: true,
      isRoot: true,
      assignee: null,
      reactions: [],
    });
    expect(projected[1]).toMatchObject({
      id: r1,
      actor: "Bob",
      text: "Reply",
      kind: "reply",
      createdAt: BASE_MS + 2000,
      edited: false,
      isRoot: false,
      assignee: "Carol",
      reactions: [{ name: "👍", actors: ["Bob", "Carol"], count: 2 }],
    });
  });

  it("toggles reactions per actor and clears an unassigned message", () => {
    const c1 = makeId(1000, 1);
    const r1 = makeId(2000, 2);
    const react1 = makeId(3000, 3);
    const react2 = makeId(4000, 4);
    const react3 = makeId(5000, 5);
    const assign = makeId(6000, 6);
    const unassign = makeId(7000, 7);
    const thread = discussion([
      event(c1, "comment", "Alice", "Topic"),
      event(r1, "reply", "Bob", "Reply"),
      action(react1, "Bob", "react", r1, "👍"),
      action(react2, "Bob", "react", r1, "👍"),
      action(react3, "Carol", "react", r1, "👍"),
      action(assign, "Alice", "assign", r1, "Bob"),
      action(unassign, "Alice", "assign", r1, ""),
    ]);
    const reply = messages(thread).find((message) => message.id === r1);
    expect(reply?.reactions).toEqual([
      { name: "👍", actors: ["Carol"], count: 1 },
    ]);
    expect(reply?.assignee).toBeNull();
  });

  it("supports mentions with spaces and mention input helpers", () => {
    expect(
      extractMentions("@Jane Doe and @Bob Smith!", [
        "Bob Smith",
        "Jane Doe",
        "Jane",
      ]),
    ).toEqual(["Jane Doe", "Bob Smith"]);
    expect(extractMentions("@Jane Doe, please", ["Jane", "Jane Doe"])).toEqual([
      "Jane Doe",
    ]);
    expect(extractMentions("@Jane Doe please", ["Jane"])).toEqual([]);

    expect(mentionQueryAt("Hello @Jane D", 13)).toEqual({
      start: 6,
      query: "Jane D",
    });
    expect(mentionQueryAt("email a@b", 9)).toBeNull();
    expect(
      filterMentionPeople("jane d", ["Jane Doe", "Janet", "Bob", "jane doe"]),
    ).toEqual(["Jane Doe"]);
    expect(
      applyMention("Hi @Ja there", { start: 3, query: "Ja" }, 6, "Jane Doe"),
    ).toEqual({ text: "Hi @Jane Doe there", caret: 13 });
  });

  it("focuses a thread for active assignments, mentions, and participation", () => {
    const c1 = makeId(1000, 1);
    const assign = makeId(2000, 2);
    const unassign = makeId(3000, 3);

    const assigned = discussion([
      event(c1, "comment", "Alice", "Please review, @Jane Doe"),
      action(assign, "Alice", "assign", c1, "Bob Smith"),
    ]);
    expect(forYou(assigned, "Alice")).toBe(true);
    expect(forYou(assigned, "Bob Smith")).toBe(true);
    expect(forYou(assigned, "Jane Doe")).toBe(true);
    expect(forYou(assigned, "Jane")).toBe(false);
    expect(forYou(assigned, "Dana")).toBe(false);

    const unassigned = discussion([
      event(c1, "comment", "Alice", "No mention here"),
      action(assign, "Alice", "assign", c1, "Bob Smith"),
      action(unassign, "Alice", "assign", c1, ""),
    ]);
    expect(forYou(unassigned, "Bob Smith")).toBe(false);
  });

  it("projects targeted notification event ids", () => {
    const c1 = makeId(1000, 1);
    const r1 = makeId(2000, 2);
    const r2 = makeId(3000, 3);
    const assign1 = makeId(4000, 4);
    const react1 = makeId(5000, 5);
    const r3 = makeId(6000, 6);
    const react2 = makeId(7000, 7);
    const thread = discussion([
      event(c1, "comment", "Alice", "Please review this, @Bob Smith"),
      event(r1, "reply", "Bob Smith", "Looking now"),
      event(r2, "reply", "Carol", "Also checking"),
      action(assign1, "Alice", "assign", c1, "Bob Smith"),
      action(react1, "Carol", "react", r1, "👍"),
      event(r3, "reply", "Carol", "Thanks @Bob Smith"),
      action(react2, "Bob Smith", "react", c1, "❤️"),
    ]);

    expect(notificationIds(thread, "Bob Smith")).toEqual([
      c1,
      assign1,
      react1,
      r3,
    ]);
    expect(notificationIds(thread, "Alice")).toEqual([
      r1,
      r2,
      react1,
      r3,
      react2,
    ]);
    expect(notificationIds(thread, "Carol")).toEqual([]);
    expect(notificationIds(thread, "Dana")).toEqual([]);

    const mentioned = discussion([
      event(makeId(1000, 10), "comment", "Alice", "Hi @Jane Doe, please check"),
    ]);
    const mentionId = mentioned.events[0]!.id;
    expect(notificationIds(mentioned, "Jane Doe")).toEqual([mentionId]);
    expect(notificationIds(mentioned, "Jane")).toEqual([]);
  });

  it("does not notify for reactions that were toggled off", () => {
    const c1 = makeId(1000, 1);
    const react1 = makeId(2000, 2);
    const react2 = makeId(3000, 3);
    const thread = discussion([
      event(c1, "comment", "Alice", "Hi"),
      action(react1, "Bob", "react", c1, "👍"),
      action(react2, "Bob", "react", c1, "👍"),
    ]);
    expect(messages(thread)).toHaveLength(1);
    expect(notificationIds(thread, "Alice")).toEqual([]);
  });
});
