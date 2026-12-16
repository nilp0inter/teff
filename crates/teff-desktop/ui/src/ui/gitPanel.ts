import type {
  GitCommitView,
  GitPushView,
  GitStatusEntryView,
  GitStatusView,
  MergeBodyChoice,
  MergeDiscussionChoice,
  SemanticConflictPlan,
  SemanticMergeView,
} from "../api/types";
import { badge, el } from "./dom";
import { shortId } from "./format";
import {
  bodyChoiceKey,
  buildSemanticPlans,
  conflictKindDescription,
  discussionChoiceKey,
  discussionConflictGroups,
  emptySemanticSelections,
  plansComplete,
  type SemanticChoiceSelections,
} from "./semanticPlan";

export interface GitPanelModel {
  repoPath: string;
  remote: string;
  documentPath: string;
  commitMessage: string;
  commitPathsText: string;
  status: GitStatusView | null;
  statusError: string | null;
  lastCommit: GitCommitView | null;
  lastSemanticMerge: SemanticMergeView | null;
  pendingSemanticConflict: SemanticMergeView | null;
  lastPush: GitPushView | null;
  busy: boolean;
}

export interface GitPanelActions {
  onRepoPathChange(value: string): void;
  onRemoteChange(value: string): void;
  onCommitMessageChange(value: string): void;
  onCommitPathsChange(value: string): void;
  onRefreshStatus(): Promise<void>;
  onCommit(): Promise<void>;
  onFetchMerge(): Promise<void>;
  onPush(): Promise<void>;
  onResolveSemantic(plans: Record<string, SemanticConflictPlan>): Promise<void>;
  onDiscardSemantic(): void;
}

function statusEntry(entry: GitStatusEntryView): HTMLElement {
  const details: string[] = [];
  if (entry.index_status !== null) details.push(`index:${entry.index_status}`);
  if (entry.worktree_status !== null) {
    details.push(`worktree:${entry.worktree_status}`);
  }
  if (entry.original_path !== null) {
    details.push(`from ${entry.original_path}`);
  }
  return el(
    "li",
    { class: "git-entry" },
    badge(entry.kind, `git-${entry.kind}`),
    el("code", {}, entry.path),
    details.length > 0
      ? el("span", { class: "muted" }, ` ${details.join(" ")}`)
      : null,
  );
}

function semanticConflictKey(view: SemanticMergeView): string {
  const report = view.conflict_report;
  const documents = report?.documents ?? [];
  return [
    view.ours,
    view.base,
    view.theirs,
    ...documents.map(
      (document) =>
        `${document.path}:${document.body.length}:${document.definitions
          .map((conflict) => `${conflict.discussion_id}/${conflict.kind.kind}`)
          .join(",")}`,
    ),
  ].join("|");
}

export class GitPanel {
  private readonly host: HTMLElement;
  private readonly actions: GitPanelActions;
  private model: GitPanelModel;
  private selections: SemanticChoiceSelections = emptySemanticSelections();
  private conflictKey = "";

  constructor(
    host: HTMLElement,
    model: GitPanelModel,
    actions: GitPanelActions,
  ) {
    this.host = host;
    this.model = model;
    this.actions = actions;
  }

  update(model: GitPanelModel): void {
    this.model = model;
    this.render();
  }

  render(): void {
    const model = this.model;
    this.host.replaceChildren();

    const connection = el("section", { class: "git-section" });
    connection.append(el("h2", {}, "Repository"));

    const repoInput = el("input", {
      type: "text",
      placeholder: "Path to Git repository root",
      "aria-label": "Repository path",
    });
    repoInput.value = model.repoPath;
    repoInput.addEventListener("input", () => {
      this.actions.onRepoPathChange(repoInput.value);
    });

    const remoteInput = el("input", {
      type: "text",
      placeholder: "origin",
      "aria-label": "Remote name",
    });
    remoteInput.value = model.remote;
    remoteInput.addEventListener("input", () => {
      this.actions.onRemoteChange(remoteInput.value);
    });

    const refreshButton = el(
      "button",
      { type: "button", disabled: model.busy },
      "Refresh status",
    );
    refreshButton.addEventListener("click", () => {
      void this.actions.onRefreshStatus();
    });

    connection.append(
      el(
        "label",
        { class: "field" },
        el("span", {}, "Repository root path"),
        repoInput,
      ),
      el("label", { class: "field" }, el("span", {}, "Remote"), remoteInput),
      el("div", { class: "form-actions" }, refreshButton),
    );

    if (model.statusError !== null) {
      connection.append(el("p", { class: "form-error" }, model.statusError));
    }

    if (model.status !== null) {
      connection.append(this.renderStatus(model.status));
    }

    this.host.append(connection);

    const commitSection = el("section", { class: "git-section" });
    commitSection.append(el("h2", {}, "Signed commit and documents"));
    const pathsArea = el("textarea", {
      rows: 3,
      placeholder: "docs/example.md",
      "aria-label": "Document paths to commit",
      spellcheck: "false",
    });
    pathsArea.value = model.commitPathsText;
    pathsArea.addEventListener("input", () => {
      this.actions.onCommitPathsChange(pathsArea.value);
    });
    const messageInput = el("input", {
      type: "text",
      placeholder: "Commit message",
      "aria-label": "Commit message",
    });
    messageInput.value = model.commitMessage;
    messageInput.addEventListener("input", () => {
      this.actions.onCommitMessageChange(messageInput.value);
    });
    const commitButton = el(
      "button",
      {
        type: "button",
        class: "primary",
        disabled: model.busy,
      },
      "Commit signed",
    );
    commitButton.addEventListener("click", () => {
      void this.actions.onCommit();
    });
    commitSection.append(
      el(
        "label",
        { class: "field" },
        el(
          "span",
          {},
          "Document paths (one per line, relative to repository root; used for commit and semantic merge)",
        ),
        pathsArea,
      ),
      el("label", { class: "field" }, el("span", {}, "Message"), messageInput),
      el(
        "div",
        { class: "form-actions" },
        commitButton,
        el(
          "span",
          { class: "muted" },
          "Uses Git-configured signing (git commit -S) on main.",
        ),
      ),
    );
    if (model.status !== null && !model.status.on_main) {
      commitSection.append(
        el(
          "p",
          { class: "warning-inline" },
          "Teff writes require the main branch; commit, merge, and push are refused elsewhere.",
        ),
      );
    }
    if (model.lastCommit !== null) {
      commitSection.append(
        el(
          "p",
          { class: "success-line" },
          `Committed ${shortId(model.lastCommit.commit, 12)} on ${
            model.lastCommit.branch
          }. Staged: ${model.lastCommit.staged_paths.join(", ") || "none"}`,
        ),
      );
    }
    this.host.append(commitSection);

    const remoteSection = el("section", { class: "git-section" });
    remoteSection.append(el("h2", {}, "Fetch, merge, and push"));
    const mergeButton = el(
      "button",
      { type: "button", disabled: model.busy },
      "Fetch and semantically merge main",
    );
    mergeButton.addEventListener("click", () => {
      void this.actions.onFetchMerge();
    });
    const pushButton = el(
      "button",
      { type: "button", disabled: model.busy },
      "Push main",
    );
    pushButton.addEventListener("click", () => {
      void this.actions.onPush();
    });
    remoteSection.append(
      el(
        "p",
        { class: "muted" },
        "Semantic merge uses the document paths above and creates one signed merge commit. Conflicts require explicit choices.",
      ),
      el("div", { class: "form-actions" }, mergeButton, pushButton),
    );

    if (model.lastSemanticMerge !== null) {
      const merge = model.lastSemanticMerge;
      const summary = el("div", { class: "git-result" });
      summary.append(
        el(
          "p",
          {},
          `Semantic merge status: ${merge.status}${
            merge.merge_commit !== null
              ? ` (${shortId(merge.merge_commit, 12)})`
              : ""
          }`,
        ),
      );
      summary.append(
        el(
          "p",
          { class: "muted" },
          `ours ${shortId(merge.ours, 12)} | base ${shortId(
            merge.base,
            12,
          )} | theirs ${shortId(merge.theirs, 12)}${
            merge.parents.length > 0
              ? ` | parents ${merge.parents
                  .map((parent) => shortId(parent, 12))
                  .join(", ")}`
              : ""
          }`,
        ),
      );
      remoteSection.append(summary);
    }
    if (model.lastPush !== null) {
      remoteSection.append(
        el(
          "p",
          { class: "git-result" },
          `Push to ${model.lastPush.remote}: ${model.lastPush.status} - ${model.lastPush.summary}`,
        ),
      );
    }
    this.host.append(remoteSection);

    if (model.pendingSemanticConflict !== null) {
      this.host.append(
        this.renderSemanticConflict(model.pendingSemanticConflict),
      );
    }
  }

  private renderSemanticConflict(view: SemanticMergeView): HTMLElement {
    const report = view.conflict_report;
    const section = el("section", {
      class: "git-section semantic-conflicts",
    });
    section.append(el("h2", {}, "Semantic conflicts"));

    const key = semanticConflictKey(view);
    if (key !== this.conflictKey) {
      this.conflictKey = key;
      this.selections = emptySemanticSelections();
    }

    if (report === null || report.documents.length === 0) {
      section.append(
        el("p", { class: "muted" }, "No conflict details are available."),
      );
      return section;
    }

    section.append(
      el(
        "p",
        { class: "meta-line" },
        `base ${shortId(view.base, 12)} | ours ${shortId(
          view.ours,
          12,
        )} | theirs ${shortId(view.theirs, 12)}`,
      ),
      el(
        "p",
        { class: "warning-inline" },
        "Choose one resolution for every body hunk and discussion conflict. All conflicting documents are committed together in one signed merge commit; no arrival order selects a winner.",
      ),
    );

    let radioGroup = 0;
    let resolveButton: HTMLButtonElement | null = null;

    const refreshResolveButton = (): void => {
      if (resolveButton === null) return;
      resolveButton.disabled =
        this.model.busy || !plansComplete(view, this.selections);
    };

    const addRadio = (
      parent: HTMLElement,
      groupName: string,
      value: string,
      labelText: string,
      checked: boolean,
      preview: string | null,
      onChange: () => void,
    ): void => {
      const radio = el("input", {
        type: "radio",
        name: groupName,
        value,
        disabled: this.model.busy,
      });
      radio.checked = checked;
      radio.addEventListener("change", () => {
        if (!radio.checked) return;
        onChange();
        refreshResolveButton();
      });
      if (preview === null) {
        parent.append(
          el(
            "label",
            { class: "conflict-choice inline-choice" },
            radio,
            el("span", { class: "choice-title" }, labelText),
          ),
        );
      } else {
        parent.append(
          el(
            "label",
            { class: "conflict-choice" },
            radio,
            el("span", { class: "choice-title" }, labelText),
            el(
              "pre",
              { class: "choice-preview" },
              preview === "" ? "(empty)" : preview,
            ),
          ),
        );
      }
    };

    for (const document of report.documents) {
      const documentBox = el("div", {
        class: "conflict-document",
        "data-path": document.path,
      });
      documentBox.append(el("h3", {}, document.path));

      if (document.body.length === 0 && document.definitions.length === 0) {
        documentBox.append(
          el(
            "p",
            { class: "muted" },
            "No conflict details were reported for this document.",
          ),
        );
      }

      document.body.forEach((hunk, index) => {
        const fieldset = el("fieldset", { class: "conflict-hunk" });
        fieldset.append(el("legend", {}, `Body hunk ${index + 1}`));
        const groupName = `semantic-body-${radioGroup}`;
        radioGroup += 1;
        const keyForHunk = bodyChoiceKey(document.path, index);
        const choices: Array<[MergeBodyChoice, string, string]> = [
          ["base", "Base", hunk.base],
          ["ours", "Ours", hunk.ours],
          ["theirs", "Theirs", hunk.theirs],
        ];
        for (const [choice, label, content] of choices) {
          addRadio(
            fieldset,
            groupName,
            choice,
            label,
            this.selections.body.get(keyForHunk) === choice,
            content,
            () => {
              this.selections.body.set(keyForHunk, choice);
            },
          );
        }
        addRadio(
          fieldset,
          groupName,
          "delete",
          "Delete hunk",
          this.selections.body.get(keyForHunk) === "delete",
          "(remove this region)",
          () => {
            this.selections.body.set(keyForHunk, "delete");
          },
        );
        documentBox.append(fieldset);
      });

      for (const groupInfo of discussionConflictGroups(document)) {
        const fieldset = el("fieldset", { class: "conflict-discussion" });
        fieldset.append(
          el("legend", {}, `Discussion ${shortId(groupInfo.discussionId)}`),
        );
        for (const conflict of groupInfo.conflicts) {
          fieldset.append(
            el(
              "p",
              { class: "meta-line" },
              conflictKindDescription(conflict.kind),
            ),
          );
        }
        const groupName = `semantic-discussion-${radioGroup}`;
        radioGroup += 1;
        const keyForDiscussion = discussionChoiceKey(
          document.path,
          groupInfo.discussionId,
        );
        const choices: Array<[MergeDiscussionChoice, string]> = [
          ["base", "Base"],
          ["ours", "Ours"],
          ["theirs", "Theirs"],
          ["delete", "Delete"],
        ];
        for (const [choice, label] of choices) {
          addRadio(
            fieldset,
            groupName,
            choice,
            label,
            this.selections.discussions.get(keyForDiscussion) === choice,
            null,
            () => {
              this.selections.discussions.set(keyForDiscussion, choice);
            },
          );
        }
        documentBox.append(fieldset);
      }
      section.append(documentBox);
    }

    resolveButton = el(
      "button",
      { type: "button", class: "primary" },
      "Resolve all conflicts and complete merge",
    );
    refreshResolveButton();
    resolveButton.addEventListener("click", () => {
      const plans = buildSemanticPlans(view, this.selections);
      if (plans === null) return;
      if (resolveButton !== null) resolveButton.disabled = true;
      void this.actions.onResolveSemantic(plans).finally(() => {
        refreshResolveButton();
      });
    });

    const clearButton = el(
      "button",
      { type: "button", disabled: this.model.busy },
      "Clear conflict choices",
    );
    clearButton.addEventListener("click", () => {
      this.actions.onDiscardSemantic();
    });

    section.append(
      el("div", { class: "form-actions" }, resolveButton, clearButton),
    );
    return section;
  }

  private renderStatus(status: GitStatusView): HTMLElement {
    const section = el("section", { class: "git-status" });
    const badges = el(
      "div",
      { class: "badges" },
      status.on_main
        ? badge("main", "ok")
        : badge(
            status.detached ? "detached" : status.branch ?? "non-main",
            "warn",
          ),
      status.clean ? badge("clean", "ok") : badge("dirty", "warn"),
      status.ahead !== null
        ? badge(`ahead ${status.ahead}`, "neutral")
        : null,
      status.behind !== null
        ? badge(`behind ${status.behind}`, "neutral")
        : null,
    );
    section.append(
      badges,
      el(
        "p",
        { class: "meta-line" },
        `HEAD ${shortId(status.commit ?? "none", 12)} | upstream ${
          status.upstream ?? "none"
        } | branch ${status.branch ?? (status.detached ? "(detached)" : "none")}`,
      ),
    );
    if (status.entries.length > 0) {
      const list = el("ul", { class: "git-entries" });
      for (const entry of status.entries) {
        list.append(statusEntry(entry));
      }
      section.append(list);
    }
    return section;
  }
}
