import { describe, expect, it } from "vitest";
import { createDemoBackend } from "../src/api/demoBackend";
import { buildDecorationSet, buildRenderedDecorationSet } from "../src/editor/decorations";
import { buildRenderedSourceMap, parseRenderedMarkdown, renderedSelectionToBytes } from "../src/editor/rendered";
import { bodyToDoc } from "../src/editor/schema";
import { TeffStore } from "../src/state/appStore.svelte";
import { decorationSpec } from "./decorationSpec";

async function openReview(body = "Hello world\n") {
  const backend = createDemoBackend();
  const view = await backend.createDocument("/workspace/acme-docs/review.md", body);
  const store = new TeffStore(backend);
  await store.openDocument(view.path, true);
  return store;
}

const replacement = {
  range: { start: 0, end: 5 },
  originalText: "Hello",
  replacement: "Welcome",
};

describe("reviewing a document", () => {
  it("keeps a caret comment visible after resolving and reopening from history", async () => {
    const store = await openReview("Café here\n");
    store.selection = { start: 5, end: 5 };
    store.startDraftComment();
    store.draftComment!.text = "More detail here";
    await store.submitComment();
    const comment = store.view!.discussions[0]!;
    expect(comment.anchor).toMatchObject({ marker_endpoint: 5, byte_length: 0 });
    await store.resolveDiscussion(comment.id);
    expect(store.selectedDiscussionId).toBeNull();
    store.showHistory("resolved");
    await store.replyToDiscussion(comment.id, "");
    expect(store.historyOpen).toBe(false);
    expect(store.selectedDiscussionId).toBe(comment.id);
    expect(store.view!.discussions[0]!.thread_status).toBe("reopened");
    expect(store.view!.body).toBe("Café here\n");
  });

  it("maps the cursor in an empty document to an insertion and applies it once", async () => {
    const doc = parseRenderedMarkdown("");
    const map = buildRenderedSourceMap("", doc);
    const range = renderedSelectionToBytes(map, 1, 1);
    expect(range).toEqual({ start: 0, end: 0 });
    const store = await openReview("");
    store.startDraftSuggestion({ range: range!, originalText: "", replacement: "Café" });
    await store.commitInlineSuggestion();
    const thread = store.view!.discussions[0]!;
    const preview = buildRenderedDecorationSet(doc, map, store.view, null);
    expect(preview.decorations.find().map((d) => decorationSpec(d).kind)).toEqual(["suggestion-ins"]);
    await store.decideProposal(thread, thread.proposals[0]!.version.id, "accept");
    expect(store.view!.body).toBe("Café");
    expect(store.openDiscussionCount).toBe(0);
  });

  it("posts the note on the suggestion and keeps alternatives actionable after rejection", async () => {
    const store = await openReview();
    store.startDraftSuggestion(replacement);
    await store.commitInlineSuggestion();
    const first = store.view!.discussions[0]!;
    await store.replyToDiscussion(first.id, "More personal");
    expect(store.view!.discussions[0]!.events.at(-1)).toMatchObject({ kind: "reply", text: "More personal" });
    expect(store.view!.body).toBe("Hello world\n");
    store.setActor("Other reviewer");
    store.startDraftSuggestion({ ...replacement, replacement: "Hi", target: { discussionId: first.id } });
    await store.commitInlineSuggestion();
    const thread = store.view!.discussions[0]!;
    expect(await store.previewAll("accept")).toBe(false);
    expect(store.selectedDiscussionId).toBe(first.id);
    expect(store.proposalChoices(thread)).toHaveLength(2);
    await store.decideProposal(thread, thread.proposals[0]!.version.id, "reject");
    expect(store.openDiscussionCount).toBe(1);
    const remaining = store.view!.discussions[0]!;
    await store.decideProposal(remaining, remaining.proposals[1]!.version.id, "accept");
    const saved = await store.documents!.reloadDocument(store.documentPath);
    expect(saved.body).toBe("Hi world\n");
    expect(saved.discussions[0]!.thread_status).toBe("resolved");
    expect(store.selectedDiscussionId).toBeNull();
  });

  it("removes inline marks after rejection, including in history", async () => {
    const store = await openReview();
    store.startDraftSuggestion(replacement);
    await store.commitInlineSuggestion();
    const thread = store.view!.discussions[0]!;
    await store.decideProposal(thread, thread.proposals[0]!.version.id, "reject");
    const view = store.view!;
    expect(view.body).toBe("Hello world\n");
    expect(view.discussions[0]!.thread_status).toBe("resolved");
    expect(buildDecorationSet(bodyToDoc(view.body), view, null).find()).toEqual([]);
    const doc = parseRenderedMarkdown(view.body);
    const history = buildRenderedDecorationSet(doc, buildRenderedSourceMap(view.body, doc), view, thread.id);
    expect(history.decorations.find().map((d) => decorationSpec(d).kind)).toEqual(["discussion"]);
  });

  it("applies a previously approved suggestion without a second approval", async () => {
    const store = await openReview();
    store.startDraftSuggestion({ ...replacement, replacement: "" });
    await store.commitInlineSuggestion();
    const thread = store.view!.discussions[0]!;
    const id = thread.proposals[0]!.version.id;
    await store.documents!.decide(store.documentPath, store.view!.content_token, {
      discussion_id: thread.id, actor: "External reviewer", version_id: id,
      decision: "accept", seen_versions: [],
    });
    await store.reloadDocument(true);
    expect(store.view!.body).toBe("Hello world\n");
    expect(store.openDiscussionCount).toBe(1);
    await store.decideProposal(store.view!.discussions[0]!, id, "accept");
    expect(store.view!.discussions[0]!.events.filter((e) => e.decision === "accept")).toHaveLength(1);
    expect(store.view!.body).toBe(" world\n");
    expect(store.openDiscussionCount).toBe(0);
  });

  it("does not record approval when a nested anchor blocks application", async () => {
    const store = await openReview();
    store.selection = { start: 1, end: 3 };
    store.startDraftComment();
    store.draftComment!.text = "Nested comment";
    await store.submitComment();
    store.startDraftSuggestion(replacement);
    await store.commitInlineSuggestion();
    const thread = store.view!.discussions[1]!;
    await store.decideProposal(thread, thread.proposals[0]!.version.id, "accept");
    expect(store.view!.body).toBe("Hello world\n");
    expect(store.view!.discussions[1]!.proposals[0]!.verdict).toBe("pending");
    expect(store.openDiscussionCount).toBe(2);
    await store.replyToDiscussion(thread.id, "Check the nested note first");
    const saved = await store.documents!.reloadDocument(store.documentPath);
    expect(saved.discussions[1]!.events.at(-1)?.text).toBe("Check the nested note first");
  });

  it.each(["accept", "reject"] as const)("previews and confirms %s all without an early write", async (choice) => {
    const store = await openReview("Hello café\n");
    store.startDraftSuggestion(replacement);
    await store.commitInlineSuggestion();
    store.startDraftSuggestion({
      range: { start: 6, end: 11 }, originalText: "café", replacement: "world",
    });
    await store.commitInlineSuggestion();
    const token = store.view!.content_token;
    expect(await store.previewAll(choice)).toBe(true);
    const expected = choice === "accept" ? "Welcome world\n" : "Hello café\n";
    expect(store.bulkReview!.body).toBe(expected);
    expect((await store.documents!.reloadDocument(store.documentPath)).content_token).toBe(token);
    expect(await store.confirmReview()).toBe(true);
    expect(store.view!.body).toBe(expected);
    expect(store.openDiscussionCount).toBe(0);
    expect(store.pendingCount).toBe(0);
  });

  it("refuses a stale bulk acceptance without dropping intervening replies", async () => {
    const store = await openReview();
    store.startDraftSuggestion(replacement);
    await store.commitInlineSuggestion();
    await store.previewAll("accept");
    const id = store.openThreads[0]!.id;
    await store.replyToDiscussion(id, "Stop");
    expect(await store.confirmReview()).toBe(false);
    expect(store.view!.body).toBe("Hello world\n");
    expect(store.openThreads[0]!.events.at(-1)?.text).toBe("Stop");
  });

  it("keeps the same suggestion and conversation when typing continues after autosave", async () => {
    const store = await openReview();
    const target = {};
    store.startDraftSuggestion({ ...replacement, target });
    await store.commitInlineSuggestion();
    const before = store.openThreads[0]!;
    await store.replyToDiscussion(before.id, "Keep this");
    store.startDraftSuggestion({ ...replacement, replacement: "Hi", target });
    await store.commitInlineSuggestion();
    expect(store.openThreads.map((d) => d.id)).toEqual([before.id]);
    const current = store.openThreads[0]!;
    expect(store.proposalChoices(current).map((p) => p.version.effect)).toEqual(["Hi"]);
    expect(current.events.some((event) => event.text === "Keep this")).toBe(true);
    expect(store.view!.body).toBe("Hello world\n");
    store.startDraftSuggestion({ ...replacement, replacement: "Hello", target });
    await store.commitInlineSuggestion();
    expect(store.pendingCount).toBe(0);
  });

  it("moves an unfinished comment past unrelated multibyte edits without retargeting changed text", async () => {
    const store = await openReview();
    store.selection = { start: 6, end: 11 };
    store.startDraftComment();
    store.draftComment!.text = "Which world?";
    const edit = async (start: number, end: number, text: string) => {
      await store.documents!.directEdit(store.documentPath, store.view!.content_token, {
        edits: [{ start, end, replacement: Array.from(new TextEncoder().encode(text)) }],
      });
      await store.reloadDocument(true);
    };
    await edit(0, 0, "Café ");
    expect(store.draftComment!.range).toEqual({ start: 12, end: 17 });
    await edit(13, 14, "X");
    expect(await store.submitComment()).toBe(false);
    expect(store.draftComment!.text).toBe("Which world?");
    expect(store.openDiscussionCount).toBe(0);
  });

  it("targets notifications and keeps read status separate for each actor", async () => {
    const store = await openReview();
    store.setActor("Mira");
    store.selection = replacement.range;
    store.startDraftComment();
    store.draftComment!.text = "Please check this, @Jo Lee.";
    await store.submitComment();
    const d = store.discussions[0]!;
    store.setActor("Jo Lee");
    expect(store.unread.has(d.id)).toBe(true);
    store.selectDiscussion(d.id);
    expect(store.unread.has(d.id)).toBe(false);
    store.setActor("Mira");
    expect(await store.messageAction(d.id, d.events[0]!.id, "assign", "Jo Lee")).toBe(true);
    store.setActor("Jo Lee");
    expect(store.unread.has(d.id)).toBe(true);
    expect(await store.messageAction(d.id, d.events[0]!.id, "edit", "Edited by another actor")).toBe(false);
    store.setActor("Mira");
    expect(await store.messageAction(d.id, d.events[0]!.id, "delete", "")).toBe(true);
    expect(store.discussions).toHaveLength(0);
  });
});
