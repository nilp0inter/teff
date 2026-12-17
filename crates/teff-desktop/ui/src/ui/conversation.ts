// Conversation projection helpers.
//
// Message additions (edits, deletes, reactions, assignments) are append-only
// activity events with attributes `action`, `message_id`, and `value`. This
// module folds those events into the visible conversation without changing
// the underlying review history.

import type { DiscussionView, EventView } from "../api/types";

export type MessageActionKind = "edit" | "delete" | "react" | "assign";

export interface ReactionSummary {
  name: string;
  actors: string[];
  count: number;
}

export interface ConversationMessage {
  id: string;
  actor: string;
  text: string;
  kind: "comment" | "reply";
  createdAt: number | null;
  edited: boolean;
  reactions: ReactionSummary[];
  assignee: string | null;
  isRoot: boolean;
}

export interface MentionQuery {
  start: number;
  query: string;
}

interface MessageAction {
  kind: MessageActionKind;
  messageId: string;
  value: string;
}

interface ReactionEntry {
  actor: string;
  eventId: string;
}

interface MutableMessage {
  id: string;
  actor: string;
  text: string;
  kind: "comment" | "reply";
  createdAt: number | null;
  edited: boolean;
  deleted: boolean;
  reactions: Map<string, Map<string, ReactionEntry>>;
  assignee: string | null;
}

interface ProjectedConversation {
  messages: ConversationMessage[];
  byId: Map<string, ConversationMessage>;
  rootActor: string | null;
  activeReactionEvents: Map<string, Map<string, Map<string, ReactionEntry>>>;
}

const UUID_PATTERN =
  /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
const WORD_BOUNDARY = /[\p{L}\p{N}_-]/u;
const MENTION_PREFIX = /[\p{L}\p{N}_.@-]/u;
const MENTION_QUERY = /(?:^|[^\p{L}\p{N}_.@-])@([^@\n]*)$/u;

export function normalizePerson(value: string | null | undefined): string {
  return typeof value === "string" ? value.trim().toLowerCase() : "";
}

export function sameActor(
  left: string | null | undefined,
  right: string | null | undefined,
): boolean {
  const a = normalizePerson(left);
  return a.length > 0 && a === normalizePerson(right);
}

function uniquePeople(people: string[]): string[] {
  const seen = new Set<string>();
  const result: string[] = [];
  for (const raw of people) {
    if (typeof raw !== "string") continue;
    const name = raw.trim();
    if (name.length === 0) continue;
    const key = normalizePerson(name);
    if (seen.has(key)) continue;
    seen.add(key);
    result.push(name);
  }
  return result;
}

export function timestampFromId(id: string): number | null {
  if (!UUID_PATTERN.test(id)) return null;
  const hex = id.replace(/-/g, "");
  if (hex.slice(12, 13).toLowerCase() !== "7") return null;
  const value = Number.parseInt(hex.slice(0, 12), 16);
  return Number.isFinite(value) ? value : null;
}

export function formatTimestamp(ms: number | null): string {
  if (ms === null) return "";
  const date = new Date(ms);
  if (Number.isNaN(date.getTime())) return "";
  return date.toLocaleString(undefined, {
    dateStyle: "medium",
    timeStyle: "short",
  });
}

function attribute(event: EventView, name: string): string | null {
  const attributes = event.attributes ?? [];
  const found = attributes.find((item) => item.name === name);
  return found === undefined ? null : found.value;
}

export function messageActionOf(event: EventView): MessageAction | null {
  const action = attribute(event, "action");
  if (
    action !== "edit" && action !== "delete" && action !== "react" &&
    action !== "assign"
  ) {
    return null;
  }
  const messageId = attribute(event, "message_id");
  if (messageId === null || messageId.length === 0) return null;
  return { kind: action, messageId, value: attribute(event, "value") ?? "" };
}

function emptyMutableMessage(
  event: EventView,
  kind: "comment" | "reply",
): MutableMessage {
  const actor = event.actor !== null && event.actor.trim().length > 0
    ? event.actor.trim()
    : "Reviewer";
  return {
    id: event.id,
    actor,
    text: event.text ?? "",
    kind,
    createdAt: timestampFromId(event.id),
    edited: false,
    deleted: false,
    reactions: new Map(),
    assignee: null,
  };
}

function toggleReaction(
  message: MutableMessage,
  event: EventView,
  name: string,
): void {
  let byActor = message.reactions.get(name);
  if (byActor === undefined) {
    byActor = new Map();
    message.reactions.set(name, byActor);
  }
  const actor = event.actor?.trim() ?? "";
  const key = normalizePerson(actor);
  if (byActor.has(key)) {
    byActor.delete(key);
    if (byActor.size === 0) message.reactions.delete(name);
    return;
  }
  byActor.set(key, {
    actor: actor.length > 0 ? actor : "Reviewer",
    eventId: event.id,
  });
}

function project(discussion: DiscussionView): ProjectedConversation {
  const mutable: MutableMessage[] = [];
  const mutableById = new Map<string, MutableMessage>();

  for (const event of discussion.events) {
    if (messageActionOf(event) !== null) continue;
    if (event.kind !== "comment" && event.kind !== "reply") continue;
    if (event.text === null || event.text.trim().length === 0) continue;
    const message = emptyMutableMessage(event, event.kind);
    mutable.push(message);
    mutableById.set(message.id, message);
  }

  for (const event of discussion.events) {
    const action = messageActionOf(event);
    if (action === null) continue;
    const target = mutableById.get(action.messageId);
    if (target === undefined || target.deleted) continue;
    if ((action.kind === "edit" || action.kind === "delete") && event.actor !== target.actor) continue;
    switch (action.kind) {
      case "edit": {
        target.text = action.value;
        target.edited = true;
        break;
      }
      case "delete": {
        target.deleted = true;
        break;
      }
      case "react": {
        const name = action.value.trim();
        if (name.length > 0) toggleReaction(target, event, name);
        break;
      }
      case "assign": {
        const value = action.value.trim();
        target.assignee = value.length > 0 ? value : null;
        break;
      }
    }
  }

  const visible = mutable.filter(
    (message) => !message.deleted && message.text.trim().length > 0,
  );
  const messages: ConversationMessage[] = visible.map((message) => ({
    id: message.id,
    actor: message.actor,
    text: message.text,
    kind: message.kind,
    createdAt: message.createdAt,
    edited: message.edited,
    reactions: Array.from(
      message.reactions,
      ([name, byActor]) => {
        const actors = Array.from(byActor.values(), (entry) => entry.actor);
        return { name, actors, count: actors.length };
      },
    ),
    assignee: message.assignee,
    isRoot: message.kind === "comment",
  }));
  const byId = new Map(messages.map((message) => [message.id, message]));
  const root = discussion.events.find((event) =>
    (event.kind === "comment" || event.kind === "propose") && !messageActionOf(event));
  const activeReactionEvents = new Map<
    string,
    Map<string, Map<string, ReactionEntry>>
  >();
  for (const message of visible) {
    if (message.reactions.size > 0) {
      activeReactionEvents.set(message.id, message.reactions);
    }
  }
  return {
    messages,
    byId,
    rootActor: root === undefined ? null : root.actor,
    activeReactionEvents,
  };
}

export function messages(discussion: DiscussionView): ConversationMessage[] {
  return project(discussion).messages;
}

export function extractMentions(text: string, people: string[]): string[] {
  const candidates = uniquePeople(people).sort(
    (left, right) => right.length - left.length,
  );
  if (candidates.length === 0 || text.length === 0) return [];
  const lower = text.toLowerCase();
  const found: string[] = [];
  let index = 0;
  while (index < text.length) {
    if (text[index] !== "@") {
      index += 1;
      continue;
    }
    const previous = index === 0 ? "" : text[index - 1] ?? "";
    if (previous.length > 0 && MENTION_PREFIX.test(previous)) {
      index += 1;
      continue;
    }
    const start = index + 1;
    const rest = lower.slice(start);
    let matched: string | null = null;
    for (const name of candidates) {
      if (!rest.startsWith(name.toLowerCase())) continue;
      const next = text[start + name.length] ?? "";
      if (next.length > 0 && WORD_BOUNDARY.test(next)) continue;
      const trailing = text.slice(start + name.length);
      if (!name.includes(" ") && /^[ \t]+\p{Lu}/u.test(trailing)) {
        continue;
      }
      matched = name;
      break;
    }
    if (matched === null) {
      index += 1;
      continue;
    }
    found.push(matched);
    index = start + matched.length;
  }
  return found;
}

export function mentionQueryAt(text: string, caret: number): MentionQuery | null {
  const position = Math.max(0, Math.min(caret, text.length));
  const before = text.slice(0, position);
  const match = MENTION_QUERY.exec(before);
  if (match === null) return null;
  const query = match[1] ?? "";
  return {
    start: position - query.length - 1,
    query,
  };
}

export function filterMentionPeople(
  query: string,
  people: string[],
): string[] {
  const needle = query.toLowerCase();
  return uniquePeople(people).filter((name) =>
    name.toLowerCase().startsWith(needle)
  );
}

export function applyMention(
  text: string,
  mention: MentionQuery,
  caret: number,
  name: string,
): { text: string; caret: number } {
  const before = text.slice(0, mention.start);
  const cursor = Math.max(caret, mention.start);
  const after = text.slice(cursor);
  const next = after.charAt(0);
  const needsSpace = next.length === 0 || /[\p{L}\p{N}_]/u.test(next);
  const insertion = `@${name}${needsSpace ? " " : ""}`;
  const skipNext = !needsSpace && /\s/.test(next) ? 1 : 0;
  const caretAfter = before.length + insertion.length + skipNext;
  return {
    text: `${before}${insertion}${after}`,
    caret: caretAfter,
  };
}

function knownPeopleFor(
  discussion: DiscussionView,
  actor: string,
): string[] {
  const names: string[] = [actor];
  for (const event of discussion.events) {
    if (event.actor !== null) names.push(event.actor);
    const action = messageActionOf(event);
    if (action !== null && action.kind === "assign" && action.value.trim()) {
      names.push(action.value);
    }
  }
  return uniquePeople(names);
}

function mentionsPerson(
  text: string,
  person: string,
  known: string[],
): boolean {
  const target = normalizePerson(person);
  if (target.length === 0) return false;
  return extractMentions(text, uniquePeople([person, ...known])).some(
    (name) => normalizePerson(name) === target,
  );
}

export function forYou(discussion: DiscussionView, actor: string): boolean {
  const target = normalizePerson(actor);
  if (target.length === 0) return false;
  const conversation = project(discussion);
  if (discussion.events.some((event) => sameActor(event.actor, actor))) {
    return true;
  }
  if (
    conversation.messages.some((message) =>
      message.assignee !== null && sameActor(message.assignee, actor)
    )
  ) {
    return true;
  }
  const known = knownPeopleFor(discussion, actor);
  return conversation.messages.some((message) =>
    mentionsPerson(message.text, actor, known)
  );
}

export function notificationIds(
  discussion: DiscussionView,
  actor: string,
): string[] {
  if (normalizePerson(actor).length === 0) return [];
  const conversation = project(discussion);
  const known = knownPeopleFor(discussion, actor);
  const targeted = new Set<string>();

  for (const message of conversation.messages) {
    if (sameActor(message.actor, actor)) continue;
    if (mentionsPerson(message.text, actor, known)) {
      targeted.add(message.id);
    }
    if (
      message.kind === "reply" &&
      conversation.rootActor !== null &&
      sameActor(conversation.rootActor, actor)
    ) {
      targeted.add(message.id);
    }
  }

  for (const event of discussion.events) {
    const action = messageActionOf(event);
    if (action === null) continue;
    const target = conversation.byId.get(action.messageId);
    if (target === undefined) continue;
    if (action.kind === "assign") {
      if (
        !sameActor(event.actor, actor) && sameActor(target.assignee, actor) &&
        action.value.trim().length > 0 &&
        sameActor(action.value, actor)
      ) {
        targeted.add(event.id);
      }
    }
  }

  const ownsThread = conversation.rootActor !== null &&
    sameActor(conversation.rootActor, actor);
  for (const [messageId, byName] of conversation.activeReactionEvents) {
    const message = conversation.byId.get(messageId);
    if (message === undefined) continue;
    if (!ownsThread && !sameActor(message.actor, actor)) continue;
    for (const byActor of byName.values()) {
      for (const entry of byActor.values()) {
        if (!sameActor(entry.actor, actor)) targeted.add(entry.eventId);
      }
    }
  }

  const ordered: string[] = [];
  const emitted = new Set<string>();
  for (const event of discussion.events) {
    if (targeted.has(event.id) && !emitted.has(event.id)) {
      emitted.add(event.id);
      ordered.push(event.id);
    }
  }
  return ordered;
}
