import { describe, expect, it } from "vitest";

import type { QuarantineView, RecoveryMode } from "../src/api/types";
import {
  buildRecoveryRequest,
  describeRecoveryMode,
  describeRemainingQuarantine,
  type RecoveryDraft,
} from "../src/ui/recoveryForm";

function draft(overrides: Partial<RecoveryDraft> = {}): RecoveryDraft {
  return {
    mode: "restore_from_commit",
    commit: "abc123",
    discussionId: "",
    actor: "alice",
    reason: "repair document",
    ...overrides,
  };
}

function quarantine(overrides: Partial<QuarantineView> = {}): QuarantineView {
  return {
    affected_discussions: [],
    commit_blocked: false,
    ordinary_writes_disabled: false,
    preserved_raw_document: false,
    spans: [],
    ...overrides,
  };
}

describe("recovery mode choice and explicit request construction", () => {
  it("requires an explicit mode and never defaults to a recovery mode", () => {
    const validation = buildRecoveryRequest(draft({ mode: "" }));
    expect(validation.ok).toBe(false);
    if (!validation.ok) {
      expect(validation.error.field).toBe("mode");
      expect(validation.error.message).toMatch(/never runs automatically/);
    }
    const unknown = buildRecoveryRequest(draft({ mode: "auto_repair" }));
    expect(unknown.ok).toBe(false);
    if (!unknown.ok) expect(unknown.error.field).toBe("mode");
  });

  it("builds each recovery mode with its required target", () => {
    const restore = buildRecoveryRequest(
      draft({
        mode: "restore_from_commit",
        commit: "  deadbeef  ",
        actor: "  alice ",
        reason: " restore base ",
      }),
    );
    expect(restore).toEqual({
      ok: true,
      request: {
        actor: "alice",
        reason: "restore base",
        mode: { mode: "restore_from_commit", commit: "deadbeef" },
      },
    });

    const remove = buildRecoveryRequest(
      draft({
        mode: "remove_discussion",
        discussionId: " discussion-one ",
        actor: "bob",
        reason: "remove corrupt discussion",
      }),
    );
    expect(remove).toEqual({
      ok: true,
      request: {
        actor: "bob",
        reason: "remove corrupt discussion",
        mode: { mode: "remove_discussion", discussion_id: "discussion-one" },
      },
    });

    const accept = buildRecoveryRequest(
      draft({
        mode: "accept_current_bytes",
        discussionId: "discussion-two",
        actor: "carol",
        reason: "audit accepted bytes",
      }),
    );
    expect(accept).toEqual({
      ok: true,
      request: {
        actor: "carol",
        reason: "audit accepted bytes",
        mode: {
          mode: "accept_current_bytes",
          discussion_id: "discussion-two",
        },
      },
    });
    if (accept.ok) {
      expect(JSON.parse(JSON.stringify(accept.request.mode))).toEqual({
        mode: "accept_current_bytes",
        discussion_id: "discussion-two",
      });
    }
  });

  it("rejects missing actor and missing reason", () => {
    const missingActor = buildRecoveryRequest(draft({ actor: "   " }));
    expect(missingActor.ok).toBe(false);
    if (!missingActor.ok) {
      expect(missingActor.error.field).toBe("actor");
      expect(missingActor.error.message).toMatch(/actor/i);
    }

    const missingReason = buildRecoveryRequest(
      draft({ mode: "remove_discussion", discussionId: "d1", reason: " " }),
    );
    expect(missingReason.ok).toBe(false);
    if (!missingReason.ok) {
      expect(missingReason.error.field).toBe("reason");
      expect(missingReason.error.message).toMatch(/reason/i);
    }
  });

  it("rejects missing commit or discussion targets", () => {
    const noCommit = buildRecoveryRequest(draft({ commit: "  " }));
    expect(noCommit.ok).toBe(false);
    if (!noCommit.ok) expect(noCommit.error.field).toBe("commit");

    const noRemoveTarget = buildRecoveryRequest(
      draft({ mode: "remove_discussion", discussionId: "" }),
    );
    expect(noRemoveTarget.ok).toBe(false);
    if (!noRemoveTarget.ok) {
      expect(noRemoveTarget.error.field).toBe("discussion");
    }

    const noAcceptTarget = buildRecoveryRequest(
      draft({ mode: "accept_current_bytes", discussionId: " " }),
    );
    expect(noAcceptTarget.ok).toBe(false);
    if (!noAcceptTarget.ok) {
      expect(noAcceptTarget.error.field).toBe("discussion");
    }
  });
});

describe("recovery receipt and quarantine display helpers", () => {
  it("describes every recovery mode including its target", () => {
    const modes: RecoveryMode[] = [
      { mode: "restore_from_commit", commit: "abc123" },
      { mode: "remove_discussion", discussion_id: "disc-1" },
      { mode: "accept_current_bytes", discussion_id: "disc-2" },
    ];
    expect(describeRecoveryMode(modes[0]!)).toContain("abc123");
    expect(describeRecoveryMode(modes[1]!)).toContain("disc-1");
    expect(describeRecoveryMode(modes[2]!)).toContain("disc-2");
  });

  it("shows remaining quarantine state in the receipt summary", () => {
    expect(describeRemainingQuarantine(quarantine())).toBe(
      "No remaining quarantine",
    );
    const remaining = describeRemainingQuarantine(
      quarantine({
        spans: [{ kind: "root_mismatch", span: { start: 1, end: 8 } }],
        affected_discussions: ["d1"],
        commit_blocked: true,
        ordinary_writes_disabled: false,
        preserved_raw_document: true,
      }),
    );
    expect(remaining).toContain("1 quarantine span(s), 1 affected discussion(s)");
    expect(remaining).toContain("commit blocked");
    expect(remaining).toContain("raw bytes preserved");
  });
});
