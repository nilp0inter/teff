import { describe, expect, it } from "vitest";

import { createDemoBackend } from "../src/api/demoBackend";
import { encodeUtf8 } from "../src/editor/offsets";

async function setup(body = "Hello world\n") {
  const backend = createDemoBackend();
  const view = await backend.createDocument(
    "/workspace/acme-docs/api-review.md",
    body,
  );
  return { backend, view };
}

function uuidv7Timestamp(id: string): number {
  return Number.parseInt(id.slice(0, 8) + id.slice(9, 13), 16);
}

describe("demo review transaction API", () => {
  it("accepts, applies, and resolves an unambiguous suggestion atomically", async () => {
    const { backend, view } = await setup();
    const suggested = await backend.addSuggestion(
      view.path,
      view.content_token,
      {
        actor: "Elena",
        start: 0,
        end: 5,
        replacement: "Hi",
        reason: "",
        comment: null,
      },
    );
    const thread = suggested.discussions[0]!;
    const versionId = thread.proposals[0]!.version.id;
    const request = {
      actor: "Marcus",
      steps: [
        {
          kind: "accept" as const,
          discussion_id: thread.id,
          version_id: versionId,
        },
      ],
      preview: false,
    };

    const preview = await backend.review(
      suggested.path,
      suggested.content_token,
      { ...request, preview: true },
    );
    expect(preview.body).toBe("Hi world\n");
    expect(preview.discussions[0]!.thread_status).toBe("resolved");

    const unchanged = await backend.openDocument(suggested.path);
    expect(unchanged.body).toBe("Hello world\n");
    expect(unchanged.content_token).toBe(suggested.content_token);

    const applied = await backend.review(
      suggested.path,
      suggested.content_token,
      request,
    );
    expect(applied.body).toBe("Hi world\n");
    const accepted = applied.discussions[0]!;
    expect(accepted.thread_status).toBe("resolved");
    expect(accepted.unresolved).toBe(false);
    expect(accepted.proposals[0]!.verdict).toBe("accepted");
    const resolveEvent = accepted.events.at(-1)!;
    expect(resolveEvent.kind).toBe("resolve");
    expect(uuidv7Timestamp(resolveEvent.id)).toBeGreaterThan(
      Date.now() - 5_000,
    );
  });

  it("rolls back an accept step when applying its effect fails", async () => {
    const { backend, view } = await setup();
    const commented = await backend.addComment(
      view.path,
      view.content_token,
      { actor: "Marcus", start: 1, end: 3, text: "Nested note" },
    );
    const suggested = await backend.addSuggestion(
      commented.path,
      commented.content_token,
      {
        actor: "Elena",
        start: 0,
        end: 5,
        replacement: "Hi",
        reason: "",
        comment: null,
      },
    );
    const thread = suggested.discussions[1]!;
    const before = await backend.openDocument(suggested.path);

    await expect(
      backend.review(before.path, before.content_token, {
        actor: "Marcus",
        steps: [
          {
            kind: "accept",
            discussion_id: thread.id,
            version_id: thread.proposals[0]!.version.id,
          },
        ],
        preview: false,
      }),
    ).rejects.toMatchObject({ code: "domain_refusal" });

    const after = await backend.openDocument(before.path);
    expect(after.content_token).toBe(before.content_token);
    expect(after.body).toBe("Hello world\n");
    const unchanged = after.discussions.find((item) => item.id === thread.id)!;
    expect(unchanged.proposals[0]!.verdict).toBe("pending");
    expect(unchanged.events).toEqual(thread.events);
  });

  it("keeps alternatives open until all are decided and supersedes on accept", async () => {
    const { backend, view } = await setup();
    const suggested = await backend.addSuggestion(
      view.path,
      view.content_token,
      {
        actor: "Elena",
        start: 0,
        end: 5,
        replacement: "Hi",
        reason: "",
        comment: null,
      },
    );
    const thread = suggested.discussions[0]!;
    const first = thread.proposals[0]!;
    const secondView = await backend.suggest(
      suggested.path,
      suggested.content_token,
      {
        actor: "Elena",
        discussion_id: thread.id,
        replacement: "Hey",
        reason: "Alternative",
      },
    );
    const second = secondView.discussions[0]!.proposals[1]!;

    await expect(
      backend.review(secondView.path, secondView.content_token, {
        actor: "Marcus",
        steps: [
          {
            kind: "reject",
            discussion_id: thread.id,
            version_id: first.version.id,
          },
          {
            kind: "accept",
            discussion_id: thread.id,
            version_id: "0190a5e0-0000-7000-8000-000000000000",
          },
        ],
        preview: false,
      }),
    ).rejects.toMatchObject({ code: "invalid_input" });
    const afterFailure = await backend.openDocument(secondView.path);
    expect(afterFailure.content_token).toBe(secondView.content_token);
    expect(afterFailure.discussions[0]!.proposals[0]!.verdict).toBe("pending");
    expect(afterFailure.discussions[0]!.proposals[1]!.verdict).toBe("pending");

    const rejected = await backend.review(
      secondView.path,
      secondView.content_token,
      {
        actor: "Marcus",
        steps: [
          {
            kind: "reject",
            discussion_id: thread.id,
            version_id: first.version.id,
          },
        ],
        preview: false,
      },
    );
    expect(rejected.body).toBe("Hello world\n");
    expect(rejected.discussions[0]!.thread_status).toBe("open");
    expect(rejected.discussions[0]!.proposals[0]!.verdict).toBe("rejected");

    const accepted = await backend.review(
      rejected.path,
      rejected.content_token,
      {
        actor: "Marcus",
        steps: [
          {
            kind: "accept",
            discussion_id: thread.id,
            version_id: second.version.id,
          },
        ],
        preview: false,
      },
    );
    expect(accepted.body).toBe("Hey world\n");
    expect(accepted.discussions[0]!.thread_status).toBe("resolved");

    const altSetup = await setup();
    const suggestedAgain = await altSetup.backend.addSuggestion(
      altSetup.view.path,
      altSetup.view.content_token,
      {
        actor: "Elena",
        start: 0,
        end: 5,
        replacement: "Hello",
        reason: "",
        comment: null,
      },
    );
    const altThread = suggestedAgain.discussions[0]!;
    const alt = await altSetup.backend.suggest(
      suggestedAgain.path,
      suggestedAgain.content_token,
      {
        actor: "Elena",
        discussion_id: altThread.id,
        replacement: "Howdy",
        reason: "",
      },
    );
    const chosen = altThread.proposals[0]!;
    const applied = await altSetup.backend.review(alt.path, alt.content_token, {
      actor: "Marcus",
      steps: [
        {
          kind: "accept",
          discussion_id: altThread.id,
          version_id: chosen.version.id,
        },
      ],
      preview: false,
    });
    expect(applied.body).toBe("Hello world\n");
    expect(applied.discussions[0]!.thread_status).toBe("resolved");
    expect(applied.discussions[0]!.proposals[1]!.superseded).toBe(true);
  });

  it("revises only the author's pending proposal and never resolves on revise", async () => {
    const { backend, view } = await setup();
    const suggested = await backend.addSuggestion(
      view.path,
      view.content_token,
      {
        actor: "Elena",
        start: 0,
        end: 5,
        replacement: "Hi",
        reason: "",
        comment: null,
      },
    );
    const thread = suggested.discussions[0]!;
    const prior = thread.proposals[0]!;
    const before = await backend.openDocument(suggested.path);

    await expect(
      backend.review(before.path, before.content_token, {
        actor: "Marcus",
        steps: [
          {
            kind: "revise",
            discussion_id: thread.id,
            version_id: prior.version.id,
            replacement: "Hey",
          },
        ],
        preview: false,
      }),
    ).rejects.toMatchObject({ code: "invalid_input" });
    expect((await backend.openDocument(before.path)).content_token).toBe(
      before.content_token,
    );

    const revised = await backend.review(
      before.path,
      before.content_token,
      {
        actor: "Elena",
        steps: [
          {
            kind: "revise",
            discussion_id: thread.id,
            version_id: prior.version.id,
            replacement: "Hey",
          },
        ],
        preview: false,
      },
    );
    const revisedThread = revised.discussions[0]!;
    expect(revised.body).toBe("Hello world\n");
    expect(revisedThread.thread_status).toBe("open");
    expect(revisedThread.proposals).toHaveLength(2);
    expect(revisedThread.proposals[0]!.verdict).toBe("withdrawn");
    expect(revisedThread.proposals[1]!.verdict).toBe("pending");
    expect(revisedThread.proposals[1]!.version.effect).toBe("Hey");
    expect(revisedThread.proposals[1]!.version.revision).toBe(2);
    expect(revisedThread.events.at(-1)!.kind).toBe("propose");

    await expect(
      backend.review(revised.path, revised.content_token, {
        actor: "Elena",
        steps: [
          {
            kind: "withdraw",
            discussion_id: thread.id,
            version_id: prior.version.id,
          },
        ],
        preview: false,
      }),
    ).rejects.toMatchObject({ code: "invalid_input" });

    const withdrawn = await backend.review(
      revised.path,
      revised.content_token,
      {
        actor: "Elena",
        steps: [
          {
            kind: "withdraw",
            discussion_id: thread.id,
            version_id: revisedThread.proposals[1]!.version.id,
          },
        ],
        preview: false,
      },
    );
    expect(withdrawn.discussions[0]!.thread_status).toBe("resolved");
    expect(withdrawn.body).toBe("Hello world\n");
  });

  it("applies a previously approved exact version and resolves", async () => {
    const { backend, view } = await setup();
    const suggested = await backend.addSuggestion(
      view.path,
      view.content_token,
      {
        actor: "Elena",
        start: 0,
        end: 5,
        replacement: "Hi",
        reason: "",
        comment: null,
      },
    );
    const thread = suggested.discussions[0]!;
    const versionId = thread.proposals[0]!.version.id;
    const approved = await backend.decide(
      suggested.path,
      suggested.content_token,
      {
        actor: "Marcus",
        discussion_id: thread.id,
        version_id: versionId,
        decision: "accept",
        seen_versions: [],
      },
    );
    expect(approved.body).toBe("Hello world\n");

    const applied = await backend.review(
      approved.path,
      approved.content_token,
      {
        actor: "Marcus",
        steps: [
          { kind: "apply", discussion_id: thread.id, version_id: versionId },
        ],
        preview: false,
      },
    );
    expect(applied.body).toBe("Hi world\n");
    expect(applied.discussions[0]!.thread_status).toBe("resolved");

    const again = await backend.review(applied.path, applied.content_token, {
      actor: "Marcus",
      steps: [
        { kind: "apply", discussion_id: thread.id, version_id: versionId },
      ],
      preview: false,
    });
    expect(again.body).toBe("Hi world\n");
    expect(again.content_token).toBe(applied.content_token);
  });

  it("stores validated append-only message actions without changing thread state", async () => {
    const { backend, view } = await setup("Café here\n");
    const commented = await backend.addComment(
      view.path,
      view.content_token,
      { actor: "Marcus", start: 0, end: 5, text: "First note" },
    );
    const thread = commented.discussions[0]!;
    const message = thread.events[0]!;

    await expect(
      backend.review(commented.path, commented.content_token, {
        actor: "Elena",
        steps: [
          {
            kind: "edit",
            discussion_id: thread.id,
            event_id: message.id,
            value: "Hijacked",
          },
        ],
        preview: false,
      }),
    ).rejects.toMatchObject({ code: "invalid_input" });

    const preview = await backend.review(
      commented.path,
      commented.content_token,
      {
        actor: "Marcus",
        steps: [
          {
            kind: "edit",
            discussion_id: thread.id,
            event_id: message.id,
            value: "Edited note",
          },
          {
            kind: "react",
            discussion_id: thread.id,
            event_id: message.id,
            value: "👍",
          },
          {
            kind: "assign",
            discussion_id: thread.id,
            event_id: message.id,
            value: "Elena",
          },
        ],
        preview: true,
      },
    );
    expect(preview.discussions[0]!.events).toHaveLength(4);
    expect(preview.discussions[0]!.summary).toContain("Edited note");
    const unchanged = await backend.openDocument(commented.path);
    expect(unchanged.discussions[0]!.events).toHaveLength(1);

    const edited = await backend.review(
      commented.path,
      commented.content_token,
      {
        actor: "Marcus",
        steps: [
          {
            kind: "edit",
            discussion_id: thread.id,
            event_id: message.id,
            value: "Edited note",
          },
        ],
        preview: false,
      },
    );
    const editEvent = edited.discussions[0]!.events.at(-1)!;
    expect(editEvent).toMatchObject({
      kind: "comment",
      actor: "Marcus",
      text: null,
    });
    expect(editEvent.attributes).toEqual([
      { name: "action", value: "edit" },
      { name: "message_id", value: message.id },
      { name: "value", value: "Edited note" },
    ]);
    expect(edited.discussions[0]!.summary).toContain("Edited note");
    expect(edited.discussions[0]!.thread_status).toBe("open");
    expect(uuidv7Timestamp(editEvent.id)).toBeGreaterThan(Date.now() - 5_000);

    const reacted = await backend.review(
      edited.path,
      edited.content_token,
      {
        actor: "Elena",
        steps: [
          {
            kind: "react",
            discussion_id: thread.id,
            event_id: message.id,
            value: "👍",
          },
          {
            kind: "assign",
            discussion_id: thread.id,
            event_id: message.id,
            value: "Elena",
          },
        ],
        preview: false,
      },
    );
    expect(reacted.discussions[0]!.events).toHaveLength(4);
    expect(reacted.discussions[0]!.events[2]!.attributes).toEqual([
      { name: "action", value: "react" },
      { name: "message_id", value: message.id },
      { name: "value", value: "👍" },
    ]);
    expect(reacted.discussions[0]!.events[3]!.attributes).toEqual([
      { name: "action", value: "assign" },
      { name: "message_id", value: message.id },
      { name: "value", value: "Elena" },
    ]);
    expect(reacted.discussions[0]!.summary).toContain("Edited note");

    await expect(
      backend.review(reacted.path, reacted.content_token, {
        actor: "Elena",
        steps: [
          {
            kind: "delete",
            discussion_id: thread.id,
            event_id: message.id,
            value: "",
          },
        ],
        preview: false,
      }),
    ).rejects.toMatchObject({ code: "invalid_input" });

    const deleted = await backend.review(
      reacted.path,
      reacted.content_token,
      {
        actor: "Marcus",
        steps: [
          {
            kind: "delete",
            discussion_id: thread.id,
            event_id: message.id,
            value: "",
          },
        ],
        preview: false,
      },
    );
    expect(deleted.discussions[0]!.thread_status).toBe("open");
    expect(deleted.discussions[0]!.summary).not.toContain("Edited note");
    expect(deleted.discussions[0]!.events.at(-1)!.attributes).toEqual([
      { name: "action", value: "delete" },
      { name: "message_id", value: message.id },
      { name: "value", value: "" },
    ]);
    await expect(
      backend.review(deleted.path, deleted.content_token, {
        actor: "Marcus",
        steps: [
          {
            kind: "edit",
            discussion_id: thread.id,
            event_id: message.id,
            value: "Again",
          },
        ],
        preview: false,
      }),
    ).rejects.toMatchObject({ code: "invalid_input" });
  });

  it("keeps ordinary comment anchors attached through direct edits but not pending targets", async () => {
    const { backend, view } = await setup();
    const commented = await backend.addComment(
      view.path,
      view.content_token,
      { actor: "Marcus", start: 0, end: 5, text: "Keep attached" },
    );
    const originalAnchor = { ...commented.discussions[0]!.anchor };

    const atEnd = await backend.directEdit(
      commented.path,
      commented.content_token,
      { edits: [{ start: 5, end: 5, replacement: Array.from(encodeUtf8("!")) }] },
    );
    expect(atEnd.body).toBe("Hello! world\n");
    const attached = atEnd.discussions[0]!;
    expect(attached.synced).toBe(true);
    expect(attached.health).toBe("clean");
    expect(attached.anchor).toEqual(originalAnchor);

    const inside = await backend.directEdit(atEnd.path, atEnd.content_token, {
      edits: [
        { start: 2, end: 3, replacement: Array.from(encodeUtf8("LL")) },
      ],
    });
    expect(inside.body).toBe("HeLLlo! world\n");
    const extended = inside.discussions[0]!;
    expect(extended.synced).toBe(true);
    expect(extended.health).toBe("clean");
    expect(extended.anchor).toMatchObject({
      marker_endpoint: 6,
      byte_length: 6,
    });
    expect(extended.actual_sha1).toBe(extended.anchor.expected_sha1);
    const bytes = encodeUtf8(inside.body);
    const start = extended.anchor.marker_endpoint - extended.anchor.byte_length;
    expect(new TextDecoder().decode(bytes.slice(start, extended.anchor.marker_endpoint))).toBe(
      "HeLLlo",
    );

    const suggestionSetup = await setup();
    const suggestionView = await suggestionSetup.backend.addSuggestion(
      suggestionSetup.view.path,
      suggestionSetup.view.content_token,
      {
        actor: "Elena",
        start: 0,
        end: 5,
        replacement: "Hi",
        reason: "",
        comment: null,
      },
    );
    const suggestion = suggestionView.discussions[0]!;
    const pendingAnchor = { ...suggestion.anchor };
    const edited = await suggestionSetup.backend.directEdit(
      suggestionView.path,
      suggestionView.content_token,
      { edits: [{ start: 2, end: 2, replacement: Array.from(encodeUtf8("X")) }] },
    );
    const target = edited.discussions[0]!;
    expect(edited.body).toBe("HeXllo world\n");
    expect(target.synced).toBe(false);
    expect(target.health).toBe("desync");
    expect(target.anchor.expected_sha1).toBe(pendingAnchor.expected_sha1);
    expect(target.anchor.byte_length).toBe(pendingAnchor.byte_length);
    expect(target.proposals[0]!.version.anchor).toEqual(
      suggestion.proposals[0]!.version.anchor,
    );
  });
});
