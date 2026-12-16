import type {
  BodyConflictResolution,
  DiscussionConflictKindView,
  DiscussionConflictResolution,
  DiscussionConflictView,
  DocumentConflictReportView,
  MergeBodyChoice,
  MergeDiscussionChoice,
  SemanticConflictPlan,
  SemanticMergeView,
} from "../api/types";
import { shortId } from "./format";

export interface SemanticChoiceSelections {
  body: Map<string, MergeBodyChoice>;
  discussions: Map<string, MergeDiscussionChoice>;
}

export function emptySemanticSelections(): SemanticChoiceSelections {
  return { body: new Map(), discussions: new Map() };
}

export function bodyChoiceKey(path: string, index: number): string {
  return `${path}\u0000${index}`;
}

export function discussionChoiceKey(path: string, discussionId: string): string {
  return `${path}\u0000${discussionId}`;
}

export function discussionConflictGroups(
  document: DocumentConflictReportView,
): Array<{ discussionId: string; conflicts: DiscussionConflictView[] }> {
  const groups = new Map<string, DiscussionConflictView[]>();
  for (const conflict of document.definitions) {
    const existing = groups.get(conflict.discussion_id);
    if (existing === undefined) {
      groups.set(conflict.discussion_id, [conflict]);
    } else {
      existing.push(conflict);
    }
  }
  return Array.from(groups.entries()).map(([discussionId, conflicts]) => ({
    discussionId,
    conflicts,
  }));
}

export function buildDocumentPlan(
  document: DocumentConflictReportView,
  selections: SemanticChoiceSelections,
): SemanticConflictPlan | null {
  const body: BodyConflictResolution[] = [];
  for (let index = 0; index < document.body.length; index += 1) {
    const choice = selections.body.get(bodyChoiceKey(document.path, index));
    if (choice === undefined) return null;
    body.push({ index, choice });
  }
  const discussions: DiscussionConflictResolution[] = [];
  for (const group of discussionConflictGroups(document)) {
    const choice = selections.discussions.get(
      discussionChoiceKey(document.path, group.discussionId),
    );
    if (choice === undefined) return null;
    discussions.push({ discussion_id: group.discussionId, choice });
  }
  return { body, discussions };
}

export function plansComplete(
  view: SemanticMergeView,
  selections: SemanticChoiceSelections,
): boolean {
  const conflicting = view.conflict_report?.documents ?? [];
  for (const document of conflicting) {
    if (buildDocumentPlan(document, selections) === null) return false;
  }
  return true;
}

export function buildSemanticPlans(
  view: SemanticMergeView,
  selections: SemanticChoiceSelections,
): Record<string, SemanticConflictPlan> | null {
  const conflictingByPath = new Map(
    (view.conflict_report?.documents ?? []).map((document) => [
      document.path,
      document,
    ]),
  );
  const paths: string[] = [];
  for (const mergedDocument of view.documents) {
    if (!paths.includes(mergedDocument.path)) paths.push(mergedDocument.path);
  }
  for (const conflicting of conflictingByPath.values()) {
    if (!paths.includes(conflicting.path)) paths.push(conflicting.path);
  }
  const plans: Record<string, SemanticConflictPlan> = {};
  for (const path of paths) {
    const conflicting = conflictingByPath.get(path);
    if (conflicting === undefined) {
      plans[path] = { body: [], discussions: [] };
      continue;
    }
    const plan = buildDocumentPlan(conflicting, selections);
    if (plan === null) return null;
    plans[path] = plan;
  }
  return plans;
}

export function conflictKindDescription(
  kind: DiscussionConflictKindView,
): string {
  switch (kind.kind) {
    case "anchor_occurrence":
      return `Anchor occurrence conflict: ours ${shortId(
        kind.ours.occurrence,
        12,
      )} (${kind.ours.byte_length} bytes), theirs ${shortId(
        kind.theirs.occurrence,
        12,
      )} (${kind.theirs.byte_length} bytes), base ${
        kind.base === null ? "absent" : shortId(kind.base.occurrence, 12)
      }.`;
    case "summary":
      return `Summary conflict: ours ${JSON.stringify(
        kind.ours,
      )}, theirs ${JSON.stringify(kind.theirs)}, base ${
        kind.base === null ? "absent" : JSON.stringify(kind.base)
      }.`;
    case "event_id_collision":
      return `Event id collision for ${shortId(
        kind.event_id,
      )}: ours ${attributeSummary(kind.ours)}; theirs ${attributeSummary(
        kind.theirs,
      )}.`;
    case "event_id_across_discussions":
      return `Event id ${shortId(kind.event_id)} appears in both ${shortId(
        kind.first_discussion,
      )} and ${shortId(kind.second_discussion)}.`;
    case "delete_vs_modify":
      return "One side deleted this discussion while the other modified it.";
    case "cleanup_vs_reply":
      return "One side removed this discussion while the other added a reply.";
    case "marker_association":
      return `Marker association conflict: ${kind.message}`;
  }
}

export function attributeSummary(
  attributes: Array<{ name: string; value: string }>,
): string {
  if (attributes.length === 0) return "(no attributes)";
  return attributes
    .map((attribute) => `${attribute.name}=${JSON.stringify(attribute.value)}`)
    .join(", ");
}
