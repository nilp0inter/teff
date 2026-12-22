// Hosted reconciliation, 8-phase publication intent, and ambiguous-outcome
// recovery against GitHub.
//
// Phases: prepared -> branch_ready -> commit_pending -> committed -> pr_pending
//         -> complete | failed | uncertain
// Every phase transition persists in IndexedDB before the next external write.

import { BackendError, toBackendError } from "./backend";
import type { EngineHandle } from "./browserEngine";
import {
  MAX_MARKDOWN_BYTES,
  requireWebCryptoUuid,
  sha256Hex,
  type BrowserStorage,
} from "./browserStorage";
import { base64ToBytes, type GitHubProxyClient } from "./githubProxy";
import type {
  PublicationChangeRef,
  PublicationRecord,
  ReconciliationChoices,
  ReconciliationEntry,
  ReconciliationRecord,
  SnapshotRecord,
  WorkspacePrInfo,
  WorkspaceRecord,
} from "./hostedTypes";

export const MAX_PUBLICATION_PATHS = 100;
export const MAX_PUBLICATION_ADDITION_BYTES = 10 * 1024 * 1024;
export const MAX_RECOVERY_COMMIT_SCAN = 100;

export interface HostedPublicationDeps {
  storage: BrowserStorage;
  proxy: GitHubProxyClient;
  engine: EngineHandle;
}

function bytesEqual(a: Uint8Array | null, b: Uint8Array | null): boolean {
  if (a === null && b === null) return true;
  if (a === null || b === null) return false;
  if (a.byteLength !== b.byteLength) return false;
  for (let i = 0; i < a.byteLength; i += 1) {
    if (a[i] !== b[i]) return false;
  }
  return true;
}

function isDefinitiveRejection(error: BackendError): boolean {
  return (
    error.code === "access_denied" ||
    error.code === "invalid_input" ||
    error.code === "validation_error" ||
    error.code === "payload_too_large" ||
    error.code === "stale_head" ||
    error.code === "stale_document" ||
    error.code === "branch_missing" ||
    error.code === "workspace_frozen"
  );
}

export interface NetChanges {
  additions: { path: string; bytes: Uint8Array; snapshot_id: string }[];
  deletions: { path: string }[];
  refs: PublicationChangeRef[];
  snapshots: SnapshotRecord[];
}

export async function computeNetChanges(
  storage: BrowserStorage,
  workspaceId: string,
): Promise<NetChanges> {
  const docs = await storage.listDocuments(workspaceId);
  const additions: NetChanges["additions"] = [];
  const deletions: NetChanges["deletions"] = [];
  const refs: PublicationChangeRef[] = [];
  const snapshots: SnapshotRecord[] = [];
  let totalAdditionBytes = 0;

  for (const doc of docs) {
    const baseBytes = doc.base_snapshot_id ? await storage.getSnapshot(doc.base_snapshot_id) : null;
    const curBytes = doc.current_snapshot_id
      ? await storage.getSnapshot(doc.current_snapshot_id)
      : null;

    if (baseBytes === null && curBytes === null) {
      continue;
    }
    if (curBytes === null && baseBytes !== null) {
      deletions.push({ path: doc.path });
      refs.push({ path: doc.path, kind: "deletion", snapshot_id: null });
      continue;
    }
    if (curBytes !== null && !bytesEqual(baseBytes, curBytes)) {
      if (curBytes.byteLength > MAX_MARKDOWN_BYTES) {
        throw new BackendError("payload_too_large", `${doc.path} exceeds 2 MiB limit`);
      }
      totalAdditionBytes += curBytes.byteLength;
      if (totalAdditionBytes > MAX_PUBLICATION_ADDITION_BYTES) {
        throw new BackendError(
          "payload_too_large",
          "total publication addition bytes exceed 10 MiB limit",
        );
      }
      const id = doc.current_snapshot_id ?? (await sha256Hex(curBytes));
      additions.push({ path: doc.path, bytes: curBytes, snapshot_id: id });
      refs.push({ path: doc.path, kind: "addition", snapshot_id: id });
      snapshots.push({ id, bytes: curBytes.slice(), byte_length: curBytes.byteLength });
    }
  }

  if (additions.length + deletions.length > MAX_PUBLICATION_PATHS) {
    throw new BackendError(
      "payload_too_large",
      `publication exceeds ${MAX_PUBLICATION_PATHS} changed paths`,
    );
  }
  return { additions, deletions, refs, snapshots };
}

export async function reconcileWorkspace(
  deps: HostedPublicationDeps,
  workspace: WorkspaceRecord,
): Promise<{ status: "clean"; workspace: WorkspaceRecord } | { status: "conflicts"; reconciliation: ReconciliationRecord }> {
  const dataGen = await deps.storage.getDataGeneration();
  const remoteRef = await deps.proxy.ref(
    workspace.user_id,
    workspace.repository_id,
    workspace.ref_name,
  );
  const docs = await deps.storage.listDocuments(workspace.workspace_id);
  const cleanUpdates: {
    path: string;
    base_mode: string | null;
    base_oid: string | null;
    base_bytes: Uint8Array | null;
    current_bytes: Uint8Array | null;
    content_token: string | null;
    delete_overlay: boolean;
  }[] = [];
  const cleanSnapshotIds: Record<string, string | null> = {};
  const cleanBaseMeta: Record<string, { mode: string | null; oid: string | null }> = {};
  const conflicts: ReconciliationEntry[] = [];

  for (const doc of docs) {
    const baseBytes = doc.base_snapshot_id
      ? await deps.storage.getSnapshot(doc.base_snapshot_id)
      : null;
    const oursBytes = doc.current_snapshot_id
      ? await deps.storage.getSnapshot(doc.current_snapshot_id)
      : null;

    let theirsBytes: Uint8Array | null = null;
    let theirsMode: string | null = null;
    let theirsOid: string | null = null;
    try {
      const remoteDoc = await deps.proxy.document(
        workspace.user_id,
        workspace.repository_id,
        remoteRef.head_oid,
        doc.path,
      );
      if (remoteDoc.mode !== "100644") {
        throw new BackendError(
          "validation_error",
          `unsupported remote file mode ${remoteDoc.mode} for ${doc.path}`,
        );
      }
      theirsBytes = base64ToBytes(remoteDoc.contents_base64);
      theirsMode = remoteDoc.mode;
      theirsOid = remoteDoc.blob_oid;
    } catch (error) {
      const err = toBackendError(error);
      if (err.code !== "not_found") {
        throw err;
      }
    }

    // Fast-forward rules for optional bytes.
    if (bytesEqual(oursBytes, baseBytes)) {
      cleanUpdates.push({
        path: doc.path,
        base_mode: theirsMode,
        base_oid: theirsOid,
        base_bytes: theirsBytes,
        current_bytes: theirsBytes,
        content_token: null,
        delete_overlay: true,
      });
      cleanSnapshotIds[doc.path] = theirsBytes ? (await deps.storage.putSnapshot(theirsBytes)).id : null;
      cleanBaseMeta[doc.path] = { mode: theirsMode, oid: theirsOid };
      continue;
    }
    if (bytesEqual(theirsBytes, baseBytes) || bytesEqual(oursBytes, theirsBytes)) {
      const view = oursBytes ? await deps.engine.view(doc.path, oursBytes) : null;
      const deleteOverlay = bytesEqual(oursBytes, theirsBytes);
      cleanUpdates.push({
        path: doc.path,
        base_mode: theirsMode,
        base_oid: theirsOid,
        base_bytes: theirsBytes,
        current_bytes: oursBytes,
        content_token: deleteOverlay ? null : (view?.content_token ?? null),
        delete_overlay: deleteOverlay,
      });
      cleanSnapshotIds[doc.path] = oursBytes ? (await deps.storage.putSnapshot(oursBytes)).id : null;
      cleanBaseMeta[doc.path] = { mode: theirsMode, oid: theirsOid };
      continue;
    }

    // All three exist: call real Rust semantic merge through WASM.
    if (baseBytes !== null && oursBytes !== null && theirsBytes !== null) {
      const merge = await deps.engine.merge(doc.path, baseBytes, oursBytes, theirsBytes);
      if (merge.status === "clean" && merge.merged !== null) {
        const view = await deps.engine.view(doc.path, merge.merged);
        cleanUpdates.push({
          path: doc.path,
          base_mode: theirsMode,
          base_oid: theirsOid,
          base_bytes: theirsBytes,
          current_bytes: merge.merged,
          content_token: view.content_token,
          delete_overlay: bytesEqual(merge.merged, theirsBytes),
        });
        cleanSnapshotIds[doc.path] = (await deps.storage.putSnapshot(merge.merged)).id;
        cleanBaseMeta[doc.path] = { mode: theirsMode, oid: theirsOid };
        continue;
      }
      const baseId = baseBytes ? (await deps.storage.putSnapshot(baseBytes)).id : null;
      const oursId = oursBytes ? (await deps.storage.putSnapshot(oursBytes)).id : null;
      const theirsId = theirsBytes ? (await deps.storage.putSnapshot(theirsBytes)).id : null;
      conflicts.push({
        path: doc.path,
        kind: "semantic",
        base_snapshot_id: baseId,
        ours_snapshot_id: oursId,
        theirs_snapshot_id: theirsId,
        theirs_mode: theirsMode,
        theirs_oid: theirsOid,
        conflict_report: merge.conflict_report,
      });
      continue;
    }

    // Create/create or delete/modify requires explicit whole-file choice.
    const kind =
      baseBytes === null
        ? "create_create"
        : oursBytes === null
          ? "delete_modify"
          : "modify_delete";
    const baseId = baseBytes ? (await deps.storage.putSnapshot(baseBytes)).id : null;
    const oursId = oursBytes ? (await deps.storage.putSnapshot(oursBytes)).id : null;
    const theirsId = theirsBytes ? (await deps.storage.putSnapshot(theirsBytes)).id : null;
    conflicts.push({
      path: doc.path,
      kind,
      base_snapshot_id: baseId,
      ours_snapshot_id: oursId,
      theirs_snapshot_id: theirsId,
      theirs_mode: theirsMode,
      theirs_oid: theirsOid,
      conflict_report: null,
    });
  }

  if (conflicts.length === 0) {
    const updated = await deps.storage.applyReconciliationAtomic({
      scope: {
        instance_id: workspace.instance_id,
        user_id: workspace.user_id,
        repository_id: workspace.repository_id,
        workspace_id: workspace.workspace_id,
      },
      expected_data_generation: dataGen,
      expected_draft_revision: workspace.draft_revision,
      remote_head_oid: remoteRef.head_oid,
      remote_tree_oid: remoteRef.tree_oid,
      updates: cleanUpdates,
    });
    return { status: "clean", workspace: updated };
  }

  const record: ReconciliationRecord = {
    workspace_id: workspace.workspace_id,
    expected_draft_revision: workspace.draft_revision,
    remote_head_oid: remoteRef.head_oid,
    remote_tree_oid: remoteRef.tree_oid,
    clean_snapshot_ids: cleanSnapshotIds,
    clean_base_meta: cleanBaseMeta,
    conflicts,
    created_at: Date.now(),
  };
  await deps.storage.saveReconciliation(record, dataGen);
  return { status: "conflicts", reconciliation: record };
}

export async function applyReconciliationChoices(
  deps: HostedPublicationDeps,
  workspace: WorkspaceRecord,
  reconciliation: ReconciliationRecord,
  choices: ReconciliationChoices,
): Promise<WorkspaceRecord> {
  if (workspace.draft_revision !== reconciliation.expected_draft_revision) {
    throw new BackendError(
      "stale_content_token",
      "draft changed since reconciliation; run reconciliation again",
    );
  }
  // Recheck remote head before installing resolved bytes.
  const remoteRef = await deps.proxy.ref(
    workspace.user_id,
    workspace.repository_id,
    workspace.ref_name,
  );
  if (remoteRef.head_oid !== reconciliation.remote_head_oid) {
    throw new BackendError(
      "stale_head",
      "remote branch moved again; run reconciliation again",
    );
  }

  // Validate no missing or extra choices.
  const expectedSemantic = new Set(
    reconciliation.conflicts.filter((c) => c.kind === "semantic").map((c) => c.path),
  );
  const expectedWhole = new Set(
    reconciliation.conflicts.filter((c) => c.kind !== "semantic").map((c) => c.path),
  );
  for (const p of expectedSemantic) {
    if (!choices.semantic[p]) {
      throw new BackendError("invalid_input", `missing conflict plan for ${p}`);
    }
  }
  for (const p of Object.keys(choices.semantic)) {
    if (!expectedSemantic.has(p)) {
      throw new BackendError("invalid_input", `unexpected conflict plan for ${p}`);
    }
  }
  for (const p of expectedWhole) {
    if (!choices.whole_file[p]) {
      throw new BackendError("invalid_input", `missing whole-file choice for ${p}`);
    }
  }
  for (const p of Object.keys(choices.whole_file)) {
    if (!expectedWhole.has(p)) {
      throw new BackendError("invalid_input", `unexpected whole-file choice for ${p}`);
    }
  }

  const updates: {
    path: string;
    base_mode: string | null;
    base_oid: string | null;
    base_bytes: Uint8Array | null;
    current_bytes: Uint8Array | null;
    content_token: string | null;
    delete_overlay: boolean;
  }[] = [];

  for (const [path, snapId] of Object.entries(reconciliation.clean_snapshot_ids)) {
    const bytes = snapId ? await deps.storage.getSnapshot(snapId) : null;
    const meta = reconciliation.clean_base_meta[path] ?? { mode: null, oid: null };
    const view = bytes ? await deps.engine.view(path, bytes) : null;
    updates.push({
      path,
      base_mode: meta.mode,
      base_oid: meta.oid,
      base_bytes: bytes,
      current_bytes: bytes,
      content_token: view?.content_token ?? null,
      delete_overlay: true,
    });
  }

  for (const entry of reconciliation.conflicts) {
    const baseBytes = entry.base_snapshot_id
      ? await deps.storage.getSnapshot(entry.base_snapshot_id)
      : null;
    const oursBytes = entry.ours_snapshot_id
      ? await deps.storage.getSnapshot(entry.ours_snapshot_id)
      : null;
    const theirsBytes = entry.theirs_snapshot_id
      ? await deps.storage.getSnapshot(entry.theirs_snapshot_id)
      : null;

    let resolvedBytes: Uint8Array | null;
    if (entry.kind === "semantic") {
      if (!baseBytes || !oursBytes || !theirsBytes) {
        throw new BackendError("invalid_input", `missing snapshot for semantic conflict ${entry.path}`);
      }
      const plan = choices.semantic[entry.path];
      if (!plan) {
        throw new BackendError("invalid_input", `missing conflict plan for ${entry.path}`);
      }
      resolvedBytes = await deps.engine.resolveConflicts(
        entry.path,
        baseBytes,
        oursBytes,
        theirsBytes,
        plan,
      );
    } else {
      const choice = choices.whole_file[entry.path];
      resolvedBytes = choice === "ours" ? oursBytes : theirsBytes;
    }

    const view = resolvedBytes ? await deps.engine.view(entry.path, resolvedBytes) : null;
    updates.push({
      path: entry.path,
      base_mode: entry.theirs_mode,
      base_oid: entry.theirs_oid,
      base_bytes: theirsBytes,
      current_bytes: resolvedBytes,
      content_token: view?.content_token ?? null,
      delete_overlay: bytesEqual(resolvedBytes, theirsBytes),
    });
  }

  const dataGen = await deps.storage.getDataGeneration();
  return deps.storage.applyReconciliationAtomic({
    scope: {
      instance_id: workspace.instance_id,
      user_id: workspace.user_id,
      repository_id: workspace.repository_id,
      workspace_id: workspace.workspace_id,
    },
    expected_data_generation: dataGen,
    expected_draft_revision: workspace.draft_revision,
    remote_head_oid: remoteRef.head_oid,
    remote_tree_oid: remoteRef.tree_oid,
    updates,
  });
}

export interface PublishOptions {
  strategy: "pr" | "direct";
  headline: string;
  body: string;
  pr_title?: string;
  pr_body?: string;
}

export async function publishWorkspace(
  deps: HostedPublicationDeps,
  workspace: WorkspaceRecord,
  options: PublishOptions,
): Promise<{ publication: PublicationRecord; workspace: WorkspaceRecord }> {
  if (workspace.imported_from_other_owner) {
    throw new BackendError(
      "access_denied",
      "imported workspace belongs to another owner; verify repository permissions before publishing",
    );
  }
  if (
    !options.headline ||
    options.headline.includes("\n") ||
    options.headline.includes("\r") ||
    !options.headline.trim()
  ) {
    throw new BackendError("invalid_input", "commit headline must be a nonempty single line");
  }
  if (
    options.strategy === "pr" &&
    workspace.pull_request &&
    workspace.pull_request.state !== "OPEN"
  ) {
    throw new BackendError(
      "conflict",
      "existing pull request is closed or merged; start a new draft from your base branch",
    );
  }

  const net = await computeNetChanges(deps.storage, workspace.workspace_id);
  if (net.additions.length === 0 && net.deletions.length === 0) {
    throw new BackendError("invalid_input", "no document changes to publish");
  }

  // Validate normal Teff publication rules for every addition through WASM.
  for (const add of net.additions) {
    const view = await deps.engine.view(add.path, add.bytes);
    await deps.engine.validateForCommit(add.path, add.bytes, view.content_token);
  }

  const dataGen = await deps.storage.getDataGeneration();
  const publicationId = requireWebCryptoUuid();
  const followingOpenPr = options.strategy === "pr" && workspace.pull_request?.state === "OPEN";
  const targetRefName =
    options.strategy === "direct" || followingOpenPr
      ? workspace.ref_name
      : `teff/${workspace.user_id}/${publicationId}`;

  const pub: PublicationRecord = {
    publication_id: publicationId,
    workspace_id: workspace.workspace_id,
    scope: {
      instance_id: workspace.instance_id,
      user_id: workspace.user_id,
      repository_id: workspace.repository_id,
      workspace_id: workspace.workspace_id,
    },
    expected_draft_revision: workspace.draft_revision,
    parent_head_oid: workspace.base_head_oid,
    target_ref_name: targetRefName,
    target_ref_id:
      options.strategy === "direct" || followingOpenPr ? workspace.ref_id : null,
    strategy: options.strategy,
    base_ref_name: followingOpenPr ? workspace.pull_request!.base_ref_name : workspace.ref_name,
    headline: options.headline,
    body: options.body,
    pr_title: options.pr_title ?? options.headline,
    pr_body: options.pr_body ?? options.body,
    changes: net.refs,
    phase: "prepared",
    commit_oid: null,
    commit_url: null,
    pull_request: followingOpenPr ? workspace.pull_request : null,
    error_code: null,
    error_message: null,
    created_at: Date.now(),
    updated_at: Date.now(),
  };

  // Atomically create publication record and freeze workspace.
  await deps.storage.createPublicationAndFreeze({
    publication: pub,
    snapshots: net.snapshots,
    expected_data_generation: dataGen,
    expected_draft_revision: workspace.draft_revision,
  });

  return executePublication(deps, pub, net, dataGen);
}

async function executePublication(
  deps: HostedPublicationDeps,
  pub: PublicationRecord,
  net: NetChanges,
  dataGen: number,
): Promise<{ publication: PublicationRecord; workspace: WorkspaceRecord }> {
  // Phase 1: Ensure branch ref exists.
  if (!pub.target_ref_id) {
    try {
      const created = await deps.proxy.createRef(
        pub.scope.user_id,
        pub.scope.repository_id,
        pub.parent_head_oid,
        { publication_id: pub.publication_id },
      );
      pub.target_ref_id = created.ref_id;
      pub.target_ref_name = created.name.replace(/^refs\/heads\//, "");
      pub.phase = "branch_ready";
      await deps.storage.updatePublication(pub);
    } catch (error) {
      const err = toBackendError(error);
      if (err.code === "conflict") {
        // An existing deterministic branch at the recorded parent is resumable.
        try {
          const existing = await deps.proxy.ref(
            pub.scope.user_id,
            pub.scope.repository_id,
            pub.target_ref_name,
          );
          if (existing.head_oid === pub.parent_head_oid) {
            pub.target_ref_id = existing.ref_id;
            pub.phase = "branch_ready";
            await deps.storage.updatePublication(pub);
          } else {
            pub.phase = "uncertain";
            pub.error_code = err.code;
            pub.error_message = "deterministic branch already exists at a different head";
            await deps.storage.updatePublication(pub);
            throw err;
          }
        } catch (checkErr) {
          pub.phase = "uncertain";
          pub.error_code = toBackendError(checkErr).code;
          pub.error_message = toBackendError(checkErr).message;
          await deps.storage.updatePublication(pub);
          throw checkErr;
        }
      } else {
        pub.phase = isDefinitiveRejection(err) ? "failed" : "uncertain";
        pub.error_code = err.code;
        pub.error_message = err.message;
        await deps.storage.updatePublication(pub, pub.phase === "failed");
        throw err;
      }
    }
  }

  // Phase 2: Commit (persist commit_pending BEFORE calling GitHub).
  if (!pub.commit_oid) {
    pub.phase = "commit_pending";
    await deps.storage.updatePublication(pub);
    try {
      const committed = await deps.proxy.createCommit(pub.scope.user_id, {
        repository_id: pub.scope.repository_id,
        ref_id: pub.target_ref_id!,
        expected_head_oid: pub.parent_head_oid,
        headline: pub.headline,
        body: pub.body,
        additions: net.additions.map((a) => ({ path: a.path, bytes: a.bytes })),
        deletions: net.deletions,
      });
      pub.commit_oid = committed.commit_oid;
      pub.commit_url = committed.url;
      pub.phase = "committed";
      await deps.storage.updatePublication(pub);
    } catch (error) {
      const err = toBackendError(error);
      pub.phase = isDefinitiveRejection(err) ? "failed" : "uncertain";
      pub.error_code = err.code;
      pub.error_message = err.message;
      await deps.storage.updatePublication(pub, pub.phase === "failed");
      throw err;
    }
  }

  // Phase 3: Create PR if strategy === "pr" and no open PR yet.
  let prInfo: WorkspacePrInfo | null = pub.pull_request;
  if (pub.strategy === "pr" && !prInfo) {
    pub.phase = "pr_pending";
    await deps.storage.updatePublication(pub);
    try {
      const pr = await deps.proxy.createPullRequest(pub.scope.user_id, {
        repository_id: pub.scope.repository_id,
        base_ref_name: pub.base_ref_name,
        head_ref_name: pub.target_ref_name,
        title: pub.pr_title,
        body: pub.pr_body,
      });
      prInfo = {
        id: pr.pull_request_id,
        number: pr.number,
        url: pr.url,
        state: pr.state,
        base_ref_name: pub.base_ref_name,
        head_ref_name: pub.target_ref_name,
      };
      pub.pull_request = prInfo;
      await deps.storage.updatePublication(pub);
    } catch (error) {
      const err = toBackendError(error);
      pub.phase = "uncertain";
      pub.error_code = err.code;
      pub.error_message = err.message;
      await deps.storage.updatePublication(pub);
      throw err;
    }
  }

  // Phase 4: Finalize atomically in IndexedDB.
  const refAfter = await deps.proxy.ref(
    pub.scope.user_id,
    pub.scope.repository_id,
    pub.target_ref_name,
  );
  const updatedWs = await deps.storage.finalizePublicationAtomic({
    publication: pub,
    new_head_oid: pub.commit_oid,
    new_tree_oid: refAfter.tree_oid,
    new_ref_id: pub.target_ref_id!,
    new_ref_name: pub.target_ref_name,
    pull_request: prInfo,
    new_baselines: pub.changes.map((c) => ({
      path: c.path,
      base_mode: c.kind === "addition" ? "100644" : null,
      base_oid: null,
      base_snapshot_id: c.snapshot_id,
      current_snapshot_id: c.snapshot_id,
      delete_overlay: true,
    })),
    expected_data_generation: dataGen,
  });
  pub.phase = "complete";
  return { publication: pub, workspace: updatedWs };
}

/**
 * Recovers an uncertain or interrupted publication intent against GitHub.
 * Never creates another commit merely because a response or local finalization failed.
 */
export async function recoverPublication(
  deps: HostedPublicationDeps,
  publication: PublicationRecord,
  authorNodeId: string,
): Promise<{ status: "complete" | "uncertain" | "failed"; publication: PublicationRecord; workspace?: WorkspaceRecord }> {
  const pub = { ...publication };

  // Step 1: Resolve uncertain commit by scanning up to 100 first-parent commits.
  if (!pub.commit_oid && (pub.phase === "commit_pending" || pub.phase === "uncertain")) {
    const history = await deps.proxy.history(
      pub.scope.user_id,
      pub.scope.repository_id,
      pub.target_ref_name,
      { limit: MAX_RECOVERY_COMMIT_SCAN },
    );
    const matches = [];
    for (const node of history.nodes) {
      const parentMatches = node.parents.nodes[0]?.oid === pub.parent_head_oid;
      const authorMatches = node.author.user?.id === authorNodeId;
      const headlineMatches = node.messageHeadline === pub.headline;
      const bodyMatches = (node.messageBody ?? "") === pub.body;
      if (!parentMatches || !authorMatches || !headlineMatches || !bodyMatches) {
        continue;
      }
      // Verify complete net path/byte/mode tree changes.
      const fullCommit = await deps.proxy.commit(
        pub.scope.user_id,
        pub.scope.repository_id,
        node.oid,
        true,
      );
      const treeEntries = fullCommit.tree_entries ?? [];
      let allMatch = true;
      for (const ch of pub.changes) {
        const entry = treeEntries.find((t) => t.path === ch.path);
        if (ch.kind === "deletion") {
          if (entry) {
            allMatch = false;
            break;
          }
        } else {
          if (!entry || entry.mode !== "100644" || !ch.snapshot_id) {
            allMatch = false;
            break;
          }
          const expectedBytes = await deps.storage.getSnapshot(ch.snapshot_id);
          const remoteDoc = await deps.proxy.document(
            pub.scope.user_id,
            pub.scope.repository_id,
            node.oid,
            ch.path,
          );
          if (!expectedBytes || !bytesEqual(expectedBytes, base64ToBytes(remoteDoc.contents_base64))) {
            allMatch = false;
            break;
          }
        }
      }
      if (allMatch) {
        matches.push(node);
      }
    }
    const onlyMatch = matches.length === 1 ? matches[0] : undefined;
    if (onlyMatch) {
      pub.commit_oid = onlyMatch.oid;
      pub.phase = "committed";
      pub.error_code = null;
      pub.error_message = null;
      await deps.storage.updatePublication(pub);
    } else {
      pub.phase = "uncertain";
      pub.error_message =
        matches.length === 0
          ? "no matching commit found on GitHub yet"
          : "multiple matching commits found; manual inspection required";
      await deps.storage.updatePublication(pub);
      return { status: "uncertain", publication: pub };
    }
  }

  // Step 2: Resolve uncertain PR across ALL states (open, closed, merged).
  if (pub.strategy === "pr" && pub.commit_oid && !pub.pull_request) {
    const pulls = await deps.proxy.pullRequests(
      pub.scope.user_id,
      pub.scope.repository_id,
      {
        head_ref: pub.target_ref_name,
        base_ref: pub.base_ref_name,
        state: "all",
      },
    );
    const matching = pulls.pull_requests.filter(
      (pr) =>
        pr.head.ref === pub.target_ref_name &&
        pr.base.ref === pub.base_ref_name &&
        (pr.head.sha === pub.commit_oid || pr.user?.node_id === authorNodeId),
    );
    const onlyPr = matching.length === 1 ? matching[0] : undefined;
    if (onlyPr) {
      const pr = onlyPr;
      pub.pull_request = {
        id: pr.node_id,
        number: pr.number,
        url: pr.html_url,
        state: pr.merged_at ? "MERGED" : pr.state === "open" ? "OPEN" : "CLOSED",
        base_ref_name: pr.base.ref,
        head_ref_name: pr.head.ref,
      };
      await deps.storage.updatePublication(pub);
    } else if (matching.length > 1) {
      pub.phase = "uncertain";
      pub.error_message = "multiple matching pull requests found; inspect GitHub";
      await deps.storage.updatePublication(pub);
      return { status: "uncertain", publication: pub };
    }
  }

  // Step 3: If commit is confirmed and PR exists (or direct), finalize atomically.
  if (pub.commit_oid && (pub.strategy === "direct" || pub.pull_request)) {
    const dataGen = await deps.storage.getDataGeneration();
    const refAfter = await deps.proxy.ref(
      pub.scope.user_id,
      pub.scope.repository_id,
      pub.target_ref_name,
    );
    const ws = await deps.storage.finalizePublicationAtomic({
      publication: pub,
      new_head_oid: pub.commit_oid,
      new_tree_oid: refAfter.tree_oid,
      new_ref_id: pub.target_ref_id ?? refAfter.ref_id,
      new_ref_name: pub.target_ref_name,
      pull_request: pub.pull_request,
      new_baselines: pub.changes.map((c) => ({
        path: c.path,
        base_mode: c.kind === "addition" ? "100644" : null,
        base_oid: null,
        base_snapshot_id: c.snapshot_id,
        current_snapshot_id: c.snapshot_id,
        delete_overlay: true,
      })),
      expected_data_generation: dataGen,
    });
    pub.phase = "complete";
    return { status: "complete", publication: pub, workspace: ws };
  }

  return { status: "uncertain", publication: pub };
}
