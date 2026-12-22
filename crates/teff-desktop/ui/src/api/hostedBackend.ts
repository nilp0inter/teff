// Hosted backend implementation. Keeps browser document operations strictly
// inside IndexedDB + WASM (`HostedWorkspaceBackend`). Only repository selection,
// remote reads, reconciliation fetches, and explicit publication cross the
// authenticated GitHub proxy. Never sends ordinary edits to the server.

import { AuthCoordinator } from "./authCoordinator";
import {
  BackendError,
  type HostedBackend,
  type HostedWorkspaceBackend,
} from "./backend";
import type { EngineHandle, EngineOperationKind } from "./browserEngine";
import {
  checkPersistentStorage,
  requestPersistentStorage,
  requireWebCryptoUuid,
  triggerDownload,
  type BrowserStorage,
} from "./browserStorage";
import { base64ToBytes, type GitHubProxyClient } from "./githubProxy";
import {
  applyReconciliationChoices,
  computeNetChanges,
  publishWorkspace,
  reconcileWorkspace,
  recoverPublication,
} from "./hostedPublication";
import type {
  HostedBootstrap,
  PersistenceStatus,
  WorkspaceRecord,
} from "./hostedTypes";
import type { DocumentView, RecoveryView } from "./types";

const encoder = new TextEncoder();

export interface CreateHostedBackendOptions {
  bootstrap: HostedBootstrap;
  offline: boolean;
  auth: AuthCoordinator;
  proxy: GitHubProxyClient;
  engine: EngineHandle;
  storage: BrowserStorage;
  persistence: PersistenceStatus;
}

export function createHostedBackend(options: CreateHostedBackendOptions): HostedBackend {
  const { bootstrap, offline, auth, proxy, engine, storage } = options;
  let persistence = options.persistence;
  let firstSaveAttempted = false;

  async function maybeRequestPersistence(): Promise<void> {
    if (firstSaveAttempted) return;
    firstSaveAttempted = true;
    persistence = await requestPersistentStorage();
  }

  function bindWorkspace(initialWorkspace: WorkspaceRecord): HostedWorkspaceBackend {
    let currentWs = initialWorkspace;
    const scope = {
      instance_id: initialWorkspace.instance_id,
      user_id: initialWorkspace.user_id,
      repository_id: initialWorkspace.repository_id,
      workspace_id: initialWorkspace.workspace_id,
    };

    async function refreshWs(): Promise<WorkspaceRecord> {
      const fresh = await storage.getWorkspace(currentWs.workspace_id);
      if (fresh) currentWs = fresh;
      return currentWs;
    }

    async function readOrFetchBytes(
      path: string,
      forceRemote = false,
    ): Promise<{ bytes: Uint8Array; baseMode: string | null; baseOid: string | null; fromBase: boolean }> {
      if (!forceRemote) {
        const doc = await storage.getDocument(currentWs.workspace_id, path);
        if (doc) {
          if (doc.current_snapshot_id === null) {
            throw new BackendError("not_found", `document was deleted locally: ${path}`);
          }
          const bytes = await storage.getSnapshot(doc.current_snapshot_id);
          if (bytes) {
            return {
              bytes,
              baseMode: doc.base_mode,
              baseOid: doc.base_oid,
              fromBase: false,
            };
          }
        }
      }
      if (offline) {
        throw new BackendError("offline", `cannot download ${path} while offline`);
      }
      const remote = await proxy.document(
        scope.user_id,
        scope.repository_id,
        currentWs.base_head_oid,
        path,
      );
      const bytes = base64ToBytes(remote.contents_base64);
      const baseSnap = await storage.putSnapshot(bytes);
      // Cache remote baseline locally without creating an overlay edit.
      const existing = await storage.getDocument(currentWs.workspace_id, path);
      if (!existing || forceRemote) {
        const view = await engine.view(path, bytes);
        const gen = await storage.getDataGeneration();
        const ws = await refreshWs();
        await storage.commitDocumentEdit({
          scope,
          expected_data_generation: gen,
          expected_draft_revision: ws.draft_revision,
          expected_token: null,
          path,
          new_bytes: bytes,
          new_token: view.content_token,
          base_update: {
            mode: remote.mode,
            oid: remote.blob_oid,
            snapshot: bytes,
          },
        }).catch(() => undefined);
        // Keep baseSnap referenced cleanly.
        void baseSnap;
      }
      return { bytes, baseMode: remote.mode, baseOid: remote.blob_oid, fromBase: true };
    }

    async function mutate(
      path: string,
      expected: string,
      kind: EngineOperationKind,
      request: unknown,
    ): Promise<DocumentView> {
      const ws = await refreshWs();
      const gen = await storage.getDataGeneration();
      const loaded = await readOrFetchBytes(path);
      const mutation = await engine.prepare(path, loaded.bytes, expected, kind, request);
      if (mutation.preview) {
        // Preview never alters IndexedDB or workspace revisions.
        return mutation.view;
      }
      const result = await storage.commitDocumentEdit({
        scope,
        expected_data_generation: gen,
        expected_draft_revision: ws.draft_revision,
        expected_token: expected,
        path,
        new_bytes: mutation.bytes,
        new_token: mutation.view.content_token,
      });
      currentWs = result.workspace;
      await maybeRequestPersistence();
      return mutation.view;
    }

    const bound: HostedWorkspaceBackend = {
      get workspace() {
        return currentWs;
      },
      writerId: storage.writerId,

      async openDocument(path) {
        const loaded = await readOrFetchBytes(path);
        return engine.view(path, loaded.bytes);
      },

      async reloadDocument(path) {
        const loaded = await readOrFetchBytes(path, false);
        return engine.view(path, loaded.bytes);
      },

      addComment: (path, expected, request) => mutate(path, expected, "add_comment", request),
      reply: (path, expected, request) => mutate(path, expected, "reply", request),
      reopen: (path, expected, request) => mutate(path, expected, "reopen", request),
      resolve: (path, expected, request) => mutate(path, expected, "resolve", request),
      suggest: (path, expected, request) => mutate(path, expected, "suggest", request),
      addSuggestion: (path, expected, request) => mutate(path, expected, "add_suggestion", request),
      reattach: (path, expected, request) => mutate(path, expected, "reattach", request),
      decide: (path, expected, request) => mutate(path, expected, "decide", request),
      applyAccepted: (path, expected, request) => mutate(path, expected, "apply_accepted", request),
      review: (path, expected, request) => mutate(path, expected, "review", request),
      // Hosted typing uses DesktopDirectEdit semantics per PLAN A1.
      directEdit: (path, expected, request) => mutate(path, expected, "desktop_direct_edit", request),

      async recoverDocument(path, expected, request): Promise<RecoveryView> {
        const ws = await refreshWs();
        const gen = await storage.getDataGeneration();
        const loaded = await readOrFetchBytes(path);
        let restoreBytes: Uint8Array | null = null;
        if (request.mode.mode === "restore_from_commit") {
          const remote = await proxy.document(
            scope.user_id,
            scope.repository_id,
            request.mode.commit,
            path,
          );
          restoreBytes = base64ToBytes(remote.contents_base64);
        }
        const recovery = await engine.recover(path, loaded.bytes, expected, request, restoreBytes);
        const committed = await storage.commitDocumentEdit({
          scope,
          expected_data_generation: gen,
          expected_draft_revision: ws.draft_revision,
          expected_token: expected,
          path,
          new_bytes: recovery.bytes,
          new_token: recovery.view.content_token,
        });
        currentWs = committed.workspace;
        await maybeRequestPersistence();
        return { document: recovery.view, receipt: recovery.receipt };
      },

      async createDocument(path, initialContent = "") {
        const ws = await refreshWs();
        const gen = await storage.getDataGeneration();
        const existing = await storage.getDocument(ws.workspace_id, path);
        if (existing && existing.current_snapshot_id !== null) {
          throw new BackendError("conflict", `document already exists: ${path}`);
        }
        const bytes = encoder.encode(initialContent);
        const view = await engine.view(path, bytes);
        const result = await storage.commitDocumentEdit({
          scope,
          expected_data_generation: gen,
          expected_draft_revision: ws.draft_revision,
          expected_token: null,
          path,
          new_bytes: bytes,
          new_token: view.content_token,
          base_update: { mode: null, oid: null, snapshot: null },
        });
        currentWs = result.workspace;
        await maybeRequestPersistence();
        return view;
      },

      async renameDocument(from, to) {
        const ws = await refreshWs();
        const gen = await storage.getDataGeneration();
        const loaded = await readOrFetchBytes(from);
        const view = await engine.view(to, loaded.bytes);
        const result = await storage.renameDocumentAtomic({
          scope,
          expected_data_generation: gen,
          expected_draft_revision: ws.draft_revision,
          from,
          to,
          new_bytes: loaded.bytes,
          new_token: view.content_token,
        });
        currentWs = result.workspace;
        await maybeRequestPersistence();
        return to;
      },

      async listTree(dirPath = "") {
        const ws = await refreshWs();
        const remote = await proxy.tree(scope.user_id, scope.repository_id, ws.base_head_oid, dirPath);
        return remote.entries;
      },

      async history(path, limit = 20) {
        const ws = await refreshWs();
        return proxy.history(
          scope.user_id,
          scope.repository_id,
          ws.ref_name,
          path ? { path, limit } : { limit },
        );
      },

      async fetchAssetBlob(repoPath) {
        if (offline) return null;
        try {
          const ws = await refreshWs();
          const result = await proxy.asset(scope.user_id, scope.repository_id, ws.base_head_oid, repoPath);
          const bytes = base64ToBytes(result.contents_base64);
          return new Blob([bytes.slice()], { type: result.mime_type });
        } catch {
          return null;
        }
      },

      async reconcile() {
        const ws = await refreshWs();
        const result = await reconcileWorkspace({ storage, proxy, engine }, ws);
        if (result.status === "clean") currentWs = result.workspace;
        return result;
      },

      async applyReconciliation(reconciliation, choices) {
        const ws = await refreshWs();
        const updated = await applyReconciliationChoices(
          { storage, proxy, engine },
          ws,
          reconciliation,
          choices,
        );
        currentWs = updated;
        return updated;
      },

      getReconciliation: () => storage.getReconciliation(currentWs.workspace_id),
      listPublications: () => storage.listPublications(currentWs.workspace_id),

      async publish(publishOptions) {
        const ws = await refreshWs();
        const result = await publishWorkspace({ storage, proxy, engine }, ws, publishOptions);
        currentWs = result.workspace;
        return result;
      },

      async recoverPublication(publication, authorNodeId) {
        const result = await recoverPublication({ storage, proxy, engine }, publication, authorNodeId);
        if (result.workspace) currentWs = result.workspace;
        return result;
      },

      exportBundle: () => storage.exportWorkspace(currentWs.workspace_id),

      async downloadRawMarkdown(path) {
        const loaded = await readOrFetchBytes(path);
        const filename = path.split("/").pop() || "document.md";
        triggerDownload(filename, loaded.bytes.slice(), "text/markdown;charset=utf-8");
      },

      async checkRemoteHead() {
        const ws = await refreshWs();
        const remote = await proxy.ref(scope.user_id, scope.repository_id, ws.ref_name);
        return {
          head_oid: remote.head_oid,
          changed: remote.head_oid !== ws.base_head_oid,
        };
      },

      async saveJournalDraft(path, pendingBody, composerText, localRevision) {
        const gen = await storage.getDataGeneration();
        const doc = await storage.getDocument(currentWs.workspace_id, path);
        await storage.saveJournal(
          {
            workspace_id: currentWs.workspace_id,
            writer_id: storage.writerId,
            path,
            acknowledged_snapshot_id: doc?.current_snapshot_id ?? null,
            acknowledged_token: doc?.content_token ?? null,
            pending_body: pendingBody,
            composer_text: composerText,
            submitted_operation: null,
            local_revision: localRevision,
            updated_at: Date.now(),
          },
          gen,
        );
      },

      async listLocalDocs() {
        const docs = await storage.listDocuments(currentWs.workspace_id);
        return docs.filter((d) => d.current_snapshot_id !== null).map((d) => d.path).sort();
      },

      async listChangedPaths() {
        const net = await computeNetChanges(storage, currentWs.workspace_id);
        return [...net.additions.map((a) => a.path), ...net.deletions.map((d) => d.path)].sort();
      },

      getPersistenceStatus: () => checkPersistentStorage(),

      async getRawDocumentBytes(path) {
        const doc = await storage.getDocument(currentWs.workspace_id, path);
        if (!doc?.current_snapshot_id) return null;
        return storage.getSnapshot(doc.current_snapshot_id);
      },

      async commitRecoveryBody(path, body) {
        const ws = await refreshWs();
        const gen = await storage.getDataGeneration();
        const loaded = await readOrFetchBytes(path);
        const view = await engine.view(path, loaded.bytes);
        const targetBytes = encoder.encode(body);
        const mutation = await engine.prepare(
          path,
          loaded.bytes,
          view.content_token,
          "desktop_direct_edit",
          {
            edits: [
              {
                start: 0,
                end: encoder.encode(view.body).byteLength,
                replacement: Array.from(targetBytes),
              },
            ],
          },
        );
        const result = await storage.commitDocumentEdit({
          scope,
          expected_data_generation: gen,
          expected_draft_revision: ws.draft_revision,
          expected_token: view.content_token,
          path,
          new_bytes: mutation.bytes,
          new_token: mutation.view.content_token,
        });
        currentWs = result.workspace;
        return mutation.view;
      },

      refreshWorkspaceRecord: refreshWs,
    };

    return bound;
  }

  return {
    mode: "hosted",
    bootstrap,
    offline,
    get persistence() {
      return persistence;
    },
    getSession: () => auth.session,
    loadSession: async () => {
      const sess = await auth.loadSession();
      if (sess.user) {
        await storage.saveAccountMetadata(bootstrap.instance_id, sess.user);
      }
      return sess;
    },
    onSessionChanged: (handler) => auth.onSessionChanged(handler),
    async startLogin() {
      const url = await auth.startAuth();
      window.location.assign(url);
    },
    logout: () => auth.logout(),
    disconnect: (confirmAllDevices) => auth.disconnect(confirmAllDevices),
    listKnownAccounts: () => storage.listAccounts(bootstrap.instance_id),
    async listInstallations() {
      const user = auth.session.user;
      if (!user) throw new BackendError("auth_required", "sign in first");
      const collected: Awaited<ReturnType<typeof proxy.installations>>["installations"] = [];
      const perPage = 100;
      for (let page = 1; page <= 20; page += 1) {
        const resp = await proxy.installations(user.id, page, perPage);
        collected.push(...resp.installations);
        if (
          resp.installations.length < perPage ||
          collected.length >= resp.total_count
        ) {
          break;
        }
      }
      return collected;
    },
    async listInstallationRepos(installationId) {
      const user = auth.session.user;
      if (!user) throw new BackendError("auth_required", "sign in first");
      const collected: Awaited<ReturnType<typeof proxy.repositories>>["repositories"] = [];
      const perPage = 100;
      for (let page = 1; page <= 20; page += 1) {
        const resp = await proxy.repositories(user.id, installationId, page, perPage);
        collected.push(...resp.repositories);
        if (
          resp.repositories.length < perPage ||
          collected.length >= resp.total_count
        ) {
          break;
        }
      }
      return collected;
    },
    async getRepository(target) {
      const user = auth.session.user;
      if (!user) throw new BackendError("auth_required", "sign in first");
      return proxy.repository(user.id, target);
    },
    async listBranches(repositoryId) {
      const user = auth.session.user;
      if (!user) throw new BackendError("auth_required", "sign in first");
      return proxy.branches(user.id, repositoryId);
    },
    listWorkspaces: (userId, repositoryId) =>
      storage.listWorkspaces(bootstrap.instance_id, userId, repositoryId),
    async createWorkspace({ userId, repository, branch }) {
      const workspaceId = requireWebCryptoUuid();
      return storage.createWorkspace({
        workspace_id: workspaceId,
        instance_id: bootstrap.instance_id,
        user_id: userId,
        repository_id: repository.repository_id,
        repository_full_name: repository.full_name,
        owner: repository.owner,
        name: repository.name,
        ref_id: branch.ref_id,
        ref_name: branch.name,
        base_head_oid: branch.head_oid,
        base_tree_oid: branch.tree_oid,
        pull_request: null,
        imported_from_other_owner: false,
      });
    },
    bindWorkspace,
    importWorkspaceBundle: (bundle, userId) =>
      storage.importWorkspace(bundle, bootstrap.instance_id, userId),
    async forgetLocalData(userId) {
      const nextGen = await storage.forgetLocalData(bootstrap.instance_id, userId);
      engine.advanceGeneration();
      // Clear private caches if any exist.
      if (typeof caches !== "undefined") {
        const keys = await caches.keys();
        for (const key of keys) {
          if (key.startsWith("teff-private-")) await caches.delete(key);
        }
      }
      return nextGen;
    },
    async getLatestCommits(repo, path) {
      const result = await proxy.history(
        repo.user_id,
        repo.repository_id,
        repo.ref_name,
        path ? { path, limit: 20 } : { limit: 20 },
      );
      return result.nodes;
    },
    onStorageEvent: (handler) => storage.onEvent(handler),
    dispose() {
      engine.terminate();
      storage.close();
    },
  };
}
