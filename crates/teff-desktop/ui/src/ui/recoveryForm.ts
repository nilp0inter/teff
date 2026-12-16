import type {
  QuarantineView,
  RecoveryMode,
  RecoveryRequest,
} from "../api/types";

export type RecoveryModeKind =
  | ""
  | "restore_from_commit"
  | "remove_discussion"
  | "accept_current_bytes";

export interface RecoveryDraft {
  mode: string;
  commit: string;
  discussionId: string;
  actor: string;
  reason: string;
}

export interface RecoveryValidationError {
  field: "mode" | "commit" | "discussion" | "actor" | "reason";
  message: string;
}

export type RecoveryValidation =
  | { ok: true; request: RecoveryRequest }
  | { ok: false; error: RecoveryValidationError };

export const RECOVERY_MODE_LABELS: Record<
  Exclude<RecoveryModeKind, "">,
  string
> = {
  restore_from_commit: "Restore document from Git commit",
  remove_discussion: "Remove corrupt discussion (preserve unrelated bytes)",
  accept_current_bytes: "Accept current bytes for discussion (audit event)",
};

export function buildRecoveryRequest(draft: RecoveryDraft): RecoveryValidation {
  let mode: RecoveryMode;
  if (draft.mode === "restore_from_commit") {
    const commit = draft.commit.trim();
    if (commit.length === 0) {
      return {
        ok: false,
        error: {
          field: "commit",
          message: "Enter the target Git commit to restore from.",
        },
      };
    }
    mode = { mode: "restore_from_commit", commit };
  } else if (draft.mode === "remove_discussion") {
    const discussionId = draft.discussionId.trim();
    if (discussionId.length === 0) {
      return {
        ok: false,
        error: {
          field: "discussion",
          message: "Choose the target discussion to remove.",
        },
      };
    }
    mode = { mode: "remove_discussion", discussion_id: discussionId };
  } else if (draft.mode === "accept_current_bytes") {
    const discussionId = draft.discussionId.trim();
    if (discussionId.length === 0) {
      return {
        ok: false,
        error: {
          field: "discussion",
          message: "Choose the target discussion to accept current bytes for.",
        },
      };
    }
    mode = { mode: "accept_current_bytes", discussion_id: discussionId };
  } else {
    return {
      ok: false,
      error: {
        field: "mode",
        message: "Choose an explicit recovery mode; recovery never runs automatically.",
      },
    };
  }

  const actor = draft.actor.trim();
  if (actor.length === 0) {
    return {
      ok: false,
      error: {
        field: "actor",
        message: "Enter the actor responsible for this recovery.",
      },
    };
  }
  const reason = draft.reason.trim();
  if (reason.length === 0) {
    return {
      ok: false,
      error: {
        field: "reason",
        message: "Enter a reason for this recovery.",
      },
    };
  }
  return {
    ok: true,
    request: { actor, reason, mode },
  };
}

export function describeRecoveryMode(mode: RecoveryMode): string {
  switch (mode.mode) {
    case "restore_from_commit":
      return `restore from commit ${mode.commit}`;
    case "remove_discussion":
      return `remove discussion ${mode.discussion_id}`;
    case "accept_current_bytes":
      return `accept current bytes for discussion ${mode.discussion_id}`;
  }
}

export function describeRemainingQuarantine(
  quarantine: QuarantineView,
): string {
  const parts: string[] = [];
  if (quarantine.spans.length === 0 && quarantine.affected_discussions.length === 0) {
    parts.push("No remaining quarantine");
  } else {
    parts.push(
      `${quarantine.spans.length} quarantine span(s), ${
        quarantine.affected_discussions.length
      } affected discussion(s)`,
    );
  }
  if (quarantine.commit_blocked) parts.push("commit blocked");
  if (quarantine.ordinary_writes_disabled) {
    parts.push("ordinary writes disabled");
  }
  if (quarantine.preserved_raw_document) parts.push("raw bytes preserved");
  return parts.join("; ");
}
