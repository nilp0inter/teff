import type { Decoration } from "prosemirror-view";

export interface DecorationSpecView {
  kind: string;
  classes: string;
  discussionId: string | null;
  proposalId: string | null;
  verdict: string | null;
}

export function decorationSpec(decoration: Decoration): DecorationSpecView {
  const spec: unknown = decoration.spec;
  const record: Record<string, unknown> = {};
  if (typeof spec === "object" && spec !== null) {
    for (const [key, value] of Object.entries(spec)) {
      record[key] = value;
    }
  }
  return {
    kind: typeof record["teffKind"] === "string" ? record["teffKind"] : "",
    classes:
      typeof record["classes"] === "string" ? record["classes"] : "",
    discussionId:
      typeof record["discussionId"] === "string"
        ? record["discussionId"]
        : null,
    proposalId:
      typeof record["proposalId"] === "string" ? record["proposalId"] : null,
    verdict: typeof record["verdict"] === "string" ? record["verdict"] : null,
  };
}

export function classTokens(classes: string): string[] {
  return classes.split(/\s+/).filter((token) => token.length > 0);
}
