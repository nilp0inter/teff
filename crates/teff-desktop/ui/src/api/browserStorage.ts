// Scoped IndexedDB storage (`teff-browser`, version 1) for hosted mode.
// Stores:
// - meta: data_generation, instance metadata, account metadata
// - workspaces: local UUID workspaces scoped to {instance_id, user_id, repository_id, workspace_id}
// - snapshots: immutable raw byte snapshots keyed by SHA-256 hex digest
// - documents: base/current snapshot references and content tokens (null != empty)
// - journals: per-page writer journals keyed by [workspace_id, writer_id]
// - reconciliations: persisted conflict state for explicit reconciliation
// - publications: 8-phase publication intent records referencing snapshots
//
// Invariants:
// - Never store tokens or CSRF values here.
// - Never await WASM or network inside an IndexedDB transaction.
// - Acquire exclusive Web Lock `teff-workspace:<instance_id>:<user_id>:<workspace_id>`
//   before every workspace mutation.
// - BroadcastChannel carries invalidation hints only, never concurrency authority.
// - Explicit local-data deletion advances `data_generation` so stale worker
//   responses cannot recreate deleted records.

import { BackendError } from "./backend";
import { base64ToBytes, bytesToBase64 } from "./githubProxy";
import type {
  AccountMetadataRecord,
  DocumentRecord,
  HostedUser,
  JournalRecord,
  PersistenceStatus,
  PublicationRecord,
  ReconciliationRecord,
  SnapshotRecord,
  WorkspaceExportBundle,
  WorkspaceRecord,
  WorkspaceScope,
} from "./hostedTypes";

export const DB_NAME = "teff-browser";
export const DB_VERSION = 1;
export const BROADCAST_CHANNEL_NAME = "teff-browser-events";
export const DATA_GENERATION_KEY = "data_generation";

export const STORES = {
  meta: "meta",
  workspaces: "workspaces",
  snapshots: "snapshots",
  documents: "documents",
  journals: "journals",
  reconciliations: "reconciliations",
  publications: "publications",
} as const;

export const MAX_MARKDOWN_BYTES = 2 * 1024 * 1024;
export const MAX_EXPORT_TOTAL_BYTES = 50 * 1024 * 1024;

export interface BrowserStorageEvent {
  kind: "workspace_changed" | "local_data_forgotten" | "publication_changed";
  instance_id: string;
  user_id?: string;
  workspace_id?: string;
  data_generation: number;
}

export function requireWebCryptoUuid(): string {
  if (typeof crypto === "undefined" || typeof crypto.randomUUID !== "function") {
    throw new BackendError("unsupported_browser", "WebCrypto randomUUID is required");
  }
  return crypto.randomUUID();
}

export async function sha256Hex(bytes: Uint8Array): Promise<string> {
  if (typeof crypto === "undefined" || !crypto.subtle) {
    throw new BackendError("unsupported_browser", "WebCrypto subtle.digest is required");
  }
  const digest = await crypto.subtle.digest("SHA-256", bytes.slice());
  const view = new Uint8Array(digest);
  let out = "";
  for (let i = 0; i < view.length; i += 1) {
    out += (view[i] ?? 0).toString(16).padStart(2, "0");
  }
  return out;
}

export function workspaceLockName(scope: WorkspaceScope): string {
  return `teff-workspace:${scope.instance_id}:${scope.user_id}:${scope.workspace_id}`;
}

export async function withWorkspaceLock<T>(
  scope: WorkspaceScope,
  fn: () => Promise<T>,
): Promise<T> {
  if (typeof navigator !== "undefined" && navigator.locks?.request) {
    return navigator.locks.request(workspaceLockName(scope), { mode: "exclusive" }, fn);
  }
  return fn();
}

export async function requestPersistentStorage(): Promise<PersistenceStatus> {
  if (typeof navigator === "undefined" || !navigator.storage?.persist) {
    return { supported: false, persisted: null, last_error: null };
  }
  try {
    const persisted = await navigator.storage.persist();
    return { supported: true, persisted, last_error: null };
  } catch (error) {
    return {
      supported: true,
      persisted: false,
      last_error: error instanceof Error ? error.message : String(error),
    };
  }
}

export async function checkPersistentStorage(): Promise<PersistenceStatus> {
  if (typeof navigator === "undefined" || !navigator.storage?.persisted) {
    return { supported: false, persisted: null, last_error: null };
  }
  try {
    const persisted = await navigator.storage.persisted();
    return { supported: true, persisted, last_error: null };
  } catch (error) {
    return {
      supported: true,
      persisted: null,
      last_error: error instanceof Error ? error.message : String(error),
    };
  }
}

export function checkHostedBrowserCapabilities(): { ok: true } | { ok: false; missing: string[] } {
  const missing: string[] = [];
  if (typeof indexedDB === "undefined") missing.push("IndexedDB");
  if (typeof navigator === "undefined" || !navigator.locks?.request) missing.push("Web Locks");
  if (typeof crypto === "undefined" || !crypto.subtle || !crypto.randomUUID) {
    missing.push("WebCrypto");
  }
  if (typeof Worker === "undefined") missing.push("Web Workers");
  return missing.length === 0 ? { ok: true } : { ok: false, missing };
}

function validateRelativeMarkdownPath(path: string): void {
  if (!path || path.startsWith("/") || path.endsWith("/") || path.includes("\\")) {
    throw new BackendError("invalid_input", `invalid document path: ${path}`);
  }
  for (let i = 0; i < path.length; i += 1) {
    const code = path.charCodeAt(i);
    if (code < 0x20 || code === 0x7f) {
      throw new BackendError("invalid_input", `control character in path: ${path}`);
    }
  }
  for (const seg of path.split("/")) {
    if (!seg || seg === "." || seg === "..") {
      throw new BackendError("invalid_input", `invalid path segment in: ${path}`);
    }
  }
  const lower = path.toLowerCase();
  if (!lower.endsWith(".md") && !lower.endsWith(".markdown")) {
    throw new BackendError("invalid_input", `path must end in .md or .markdown: ${path}`);
  }
}

function reqToPromise<T>(request: IDBRequest<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error ?? new Error("IndexedDB request failed"));
  });
}

function txDone(tx: IDBTransaction): Promise<void> {
  return new Promise((resolve, reject) => {
    tx.oncomplete = () => resolve();
    tx.onabort = () =>
      reject(
        new BackendError(
          "storage_error",
          tx.error?.message || "browser storage transaction aborted",
        ),
      );
    tx.onerror = () =>
      reject(
        new BackendError(
          "storage_error",
          tx.error?.message || "browser storage transaction failed",
        ),
      );
  });
}

function openTransaction(
  db: IDBDatabase,
  stores: string[],
  mode: IDBTransactionMode,
): IDBTransaction {
  if (mode === "readwrite") {
    try {
      return db.transaction(stores, mode, { durability: "strict" } as IDBTransactionOptions);
    } catch {
      return db.transaction(stores, mode);
    }
  }
  return db.transaction(stores, mode);
}

export interface BrowserStorage {
  readonly writerId: string;
  getDataGeneration(): Promise<number>;
  saveAccountMetadata(instanceId: string, user: HostedUser): Promise<void>;
  listAccounts(instanceId: string): Promise<AccountMetadataRecord[]>;
  listWorkspaces(instanceId: string, userId: string, repositoryId?: string): Promise<WorkspaceRecord[]>;
  getWorkspace(workspaceId: string): Promise<WorkspaceRecord | null>;
  createWorkspace(workspace: Omit<WorkspaceRecord, "draft_revision" | "busy_publication_id" | "created_at" | "updated_at">): Promise<WorkspaceRecord>;
  getSnapshot(snapshotId: string): Promise<Uint8Array | null>;
  putSnapshot(bytes: Uint8Array): Promise<SnapshotRecord>;
  getDocument(workspaceId: string, path: string): Promise<DocumentRecord | null>;
  listDocuments(workspaceId: string): Promise<DocumentRecord[]>;
  commitDocumentEdit(input: {
    scope: WorkspaceScope;
    expected_data_generation: number;
    expected_draft_revision: number;
    expected_token: string | null;
    path: string;
    new_bytes: Uint8Array | null;
    new_token: string | null;
    base_update?: { mode: string | null; oid: string | null; snapshot: Uint8Array | null };
    submitted_local_revision?: number;
    writer_id?: string;
  }): Promise<{ workspace: WorkspaceRecord; document: DocumentRecord; snapshot_id: string | null }>;
  renameDocumentAtomic(input: {
    scope: WorkspaceScope;
    expected_data_generation: number;
    expected_draft_revision: number;
    from: string;
    to: string;
    new_bytes: Uint8Array;
    new_token: string;
  }): Promise<{ workspace: WorkspaceRecord }>;
  saveJournal(entry: JournalRecord, expectedDataGeneration: number): Promise<void>;
  listJournals(workspaceId: string): Promise<JournalRecord[]>;
  deleteJournal(workspaceId: string, writerId: string, expectedLocalRevision: number): Promise<void>;
  getReconciliation(workspaceId: string): Promise<ReconciliationRecord | null>;
  saveReconciliation(record: ReconciliationRecord, expectedDataGeneration: number): Promise<void>;
  applyReconciliationAtomic(input: {
    scope: WorkspaceScope;
    expected_data_generation: number;
    expected_draft_revision: number;
    remote_head_oid: string;
    remote_tree_oid: string;
    updates: {
      path: string;
      base_mode: string | null;
      base_oid: string | null;
      base_bytes: Uint8Array | null;
      current_bytes: Uint8Array | null;
      content_token: string | null;
      delete_overlay: boolean;
    }[];
  }): Promise<WorkspaceRecord>;
  listPublications(workspaceId: string): Promise<PublicationRecord[]>;
  getPublication(publicationId: string): Promise<PublicationRecord | null>;
  createPublicationAndFreeze(input: {
    publication: PublicationRecord;
    snapshots: SnapshotRecord[];
    expected_data_generation: number;
    expected_draft_revision: number;
  }): Promise<WorkspaceRecord>;
  updatePublication(publication: PublicationRecord, releaseBusyIfTerminal?: boolean): Promise<void>;
  finalizePublicationAtomic(input: {
    publication: PublicationRecord;
    new_head_oid: string;
    new_tree_oid: string;
    new_ref_id: string;
    new_ref_name: string;
    pull_request: WorkspaceRecord["pull_request"];
    new_baselines: {
      path: string;
      base_mode: string | null;
      base_oid: string | null;
      base_snapshot_id: string | null;
      current_snapshot_id: string | null;
      delete_overlay: boolean;
    }[];
    expected_data_generation: number;
  }): Promise<WorkspaceRecord>;
  exportWorkspace(workspaceId: string): Promise<WorkspaceExportBundle>;
  importWorkspace(
    bundle: WorkspaceExportBundle,
    currentInstanceId: string,
    currentUserId: string,
  ): Promise<WorkspaceRecord>;
  forgetLocalData(instanceId: string, userId: string): Promise<number>;
  onEvent(handler: (event: BrowserStorageEvent) => void): () => void;
  close(): void;
}

export async function openIndexedDbStorage(): Promise<BrowserStorage> {
  const writerId = requireWebCryptoUuid();
  const db = await new Promise<IDBDatabase>((resolve, reject) => {
    const request = indexedDB.open(DB_NAME, DB_VERSION);
    request.onupgradeneeded = () => {
      const database = request.result;
      if (!database.objectStoreNames.contains(STORES.meta)) {
        database.createObjectStore(STORES.meta, { keyPath: "key" });
      }
      if (!database.objectStoreNames.contains(STORES.workspaces)) {
        const ws = database.createObjectStore(STORES.workspaces, { keyPath: "workspace_id" });
        ws.createIndex("account", ["instance_id", "user_id"], { unique: false });
        ws.createIndex("scope", ["instance_id", "user_id", "repository_id"], { unique: false });
      }
      if (!database.objectStoreNames.contains(STORES.snapshots)) {
        database.createObjectStore(STORES.snapshots, { keyPath: "id" });
      }
      if (!database.objectStoreNames.contains(STORES.documents)) {
        const docs = database.createObjectStore(STORES.documents, {
          keyPath: ["workspace_id", "path"],
        });
        docs.createIndex("workspace_id", "workspace_id", { unique: false });
      }
      if (!database.objectStoreNames.contains(STORES.journals)) {
        const journals = database.createObjectStore(STORES.journals, {
          keyPath: ["workspace_id", "writer_id"],
        });
        journals.createIndex("workspace_id", "workspace_id", { unique: false });
      }
      if (!database.objectStoreNames.contains(STORES.reconciliations)) {
        database.createObjectStore(STORES.reconciliations, { keyPath: "workspace_id" });
      }
      if (!database.objectStoreNames.contains(STORES.publications)) {
        const pubs = database.createObjectStore(STORES.publications, {
          keyPath: "publication_id",
        });
        pubs.createIndex("workspace_id", "workspace_id", { unique: false });
      }
    };
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => {
      const err = request.error;
      if (err?.name === "VersionError") {
        reject(
          new BackendError(
            "storage_schema_unsupported",
            "stored browser data uses a newer unsupported schema version; export or update before continuing",
          ),
        );
        return;
      }
      reject(new BackendError("storage_error", err?.message || "failed to open IndexedDB"));
    };
    request.onblocked = () => {
      reject(
        new BackendError(
          "storage_blocked",
          "browser storage upgrade is blocked by another open tab",
        ),
      );
    };
  });

  const channel =
    typeof BroadcastChannel !== "undefined" ? new BroadcastChannel(BROADCAST_CHANNEL_NAME) : null;
  const listeners = new Set<(event: BrowserStorageEvent) => void>();
  if (channel) {
    channel.onmessage = (event: MessageEvent<BrowserStorageEvent>) => {
      for (const listener of listeners) listener(event.data);
    };
  }

  function broadcast(event: BrowserStorageEvent): void {
    channel?.postMessage(event);
    for (const listener of listeners) listener(event);
  }

  async function readDataGen(tx: IDBTransaction): Promise<number> {
    const rec = (await reqToPromise(
      tx.objectStore(STORES.meta).get(DATA_GENERATION_KEY),
    )) as { key: string; value: number } | undefined;
    return typeof rec?.value === "number" ? rec.value : 0;
  }

  const storage: BrowserStorage = {
    writerId,

    async getDataGeneration() {
      const tx = openTransaction(db, [STORES.meta], "readonly");
      return readDataGen(tx);
    },

    async saveAccountMetadata(instanceId, user) {
      const tx = openTransaction(db, [STORES.meta], "readwrite");
      const record: AccountMetadataRecord = {
        key: `account:${instanceId}:${user.id}`,
        instance_id: instanceId,
        user,
        updated_at: Date.now(),
      };
      tx.objectStore(STORES.meta).put(record);
      await txDone(tx);
    },

    async listAccounts(instanceId) {
      const tx = openTransaction(db, [STORES.meta], "readonly");
      const all = (await reqToPromise(tx.objectStore(STORES.meta).getAll())) as (
        | AccountMetadataRecord
        | { key: string }
      )[];
      const prefix = `account:${instanceId}:`;
      return all.filter((r): r is AccountMetadataRecord => r.key.startsWith(prefix));
    },

    async listWorkspaces(instanceId, userId, repositoryId) {
      const tx = openTransaction(db, [STORES.workspaces], "readonly");
      const store = tx.objectStore(STORES.workspaces);
      const records = repositoryId
        ? await reqToPromise(
            store.index("scope").getAll([instanceId, userId, repositoryId]),
          )
        : await reqToPromise(store.index("account").getAll([instanceId, userId]));
      return (records as WorkspaceRecord[]).sort((a, b) => b.updated_at - a.updated_at);
    },

    async getWorkspace(workspaceId) {
      const tx = openTransaction(db, [STORES.workspaces], "readonly");
      return ((await reqToPromise(
        tx.objectStore(STORES.workspaces).get(workspaceId),
      )) as WorkspaceRecord | undefined) ?? null;
    },

    async createWorkspace(input) {
      const now = Date.now();
      const record: WorkspaceRecord = {
        ...input,
        draft_revision: 0,
        busy_publication_id: null,
        created_at: now,
        updated_at: now,
      };
      const tx = openTransaction(db, [STORES.workspaces, STORES.meta], "readwrite");
      const gen = await readDataGen(tx);
      tx.objectStore(STORES.workspaces).add(record);
      await txDone(tx);
      broadcast({
        kind: "workspace_changed",
        instance_id: record.instance_id,
        user_id: record.user_id,
        workspace_id: record.workspace_id,
        data_generation: gen,
      });
      return record;
    },

    async getSnapshot(snapshotId) {
      const tx = openTransaction(db, [STORES.snapshots], "readonly");
      const rec = (await reqToPromise(
        tx.objectStore(STORES.snapshots).get(snapshotId),
      )) as SnapshotRecord | undefined;
      return rec ? rec.bytes.slice() : null;
    },

    async putSnapshot(bytes) {
      const id = await sha256Hex(bytes);
      const record: SnapshotRecord = {
        id,
        bytes: bytes.slice(),
        byte_length: bytes.byteLength,
      };
      const tx = openTransaction(db, [STORES.snapshots], "readwrite");
      const existing = await reqToPromise(tx.objectStore(STORES.snapshots).get(id));
      if (!existing) {
        tx.objectStore(STORES.snapshots).put(record);
      }
      await txDone(tx);
      return record;
    },

    async getDocument(workspaceId, path) {
      const tx = openTransaction(db, [STORES.documents], "readonly");
      return ((await reqToPromise(
        tx.objectStore(STORES.documents).get([workspaceId, path]),
      )) as DocumentRecord | undefined) ?? null;
    },

    async listDocuments(workspaceId) {
      const tx = openTransaction(db, [STORES.documents], "readonly");
      return (await reqToPromise(
        tx.objectStore(STORES.documents).index("workspace_id").getAll(workspaceId),
      )) as DocumentRecord[];
    },

    async commitDocumentEdit(input) {
      validateRelativeMarkdownPath(input.path);
      const newSnap = input.new_bytes !== null ? await storage.putSnapshot(input.new_bytes) : null;
      const baseSnap =
        input.base_update && input.base_update.snapshot !== null
          ? await storage.putSnapshot(input.base_update.snapshot)
          : null;

      return withWorkspaceLock(input.scope, async () => {
        const tx = openTransaction(
          db,
          [STORES.meta, STORES.workspaces, STORES.documents, STORES.journals],
          "readwrite",
        );
        const gen = await readDataGen(tx);
        if (gen !== input.expected_data_generation) {
          tx.abort();
          throw new BackendError("data_deleted", "local data was cleared during this edit");
        }
        const ws = (await reqToPromise(
          tx.objectStore(STORES.workspaces).get(input.scope.workspace_id),
        )) as WorkspaceRecord | undefined;
        if (!ws) {
          tx.abort();
          throw new BackendError("not_found", "workspace no longer exists");
        }
        if (ws.busy_publication_id) {
          tx.abort();
          throw new BackendError(
            "workspace_frozen",
            "workspace is locked while a publication is in progress",
          );
        }
        if (ws.draft_revision !== input.expected_draft_revision) {
          tx.abort();
          throw new BackendError(
            "stale_content_token",
            "another tab updated this workspace; reload or recover",
          );
        }
        const existingDoc = (await reqToPromise(
          tx.objectStore(STORES.documents).get([input.scope.workspace_id, input.path]),
        )) as DocumentRecord | undefined;
        if (
          input.expected_token !== null &&
          existingDoc?.content_token &&
          existingDoc.content_token !== input.expected_token
        ) {
          tx.abort();
          throw new BackendError("stale_content_token", "document changed in another tab");
        }

        const now = Date.now();
        const nextDoc: DocumentRecord = {
          workspace_id: input.scope.workspace_id,
          path: input.path,
          base_mode: input.base_update
            ? input.base_update.mode
            : (existingDoc?.base_mode ?? null),
          base_oid: input.base_update
            ? input.base_update.oid
            : (existingDoc?.base_oid ?? null),
          base_snapshot_id: input.base_update
            ? (baseSnap?.id ?? null)
            : (existingDoc?.base_snapshot_id ?? null),
          current_snapshot_id: newSnap?.id ?? null,
          content_token: input.new_token,
          updated_at: now,
        };
        const nextWs: WorkspaceRecord = {
          ...ws,
          draft_revision: ws.draft_revision + 1,
          updated_at: now,
        };
        tx.objectStore(STORES.documents).put(nextDoc);
        tx.objectStore(STORES.workspaces).put(nextWs);

        if (
          input.submitted_local_revision !== undefined &&
          input.writer_id
        ) {
          const journal = (await reqToPromise(
            tx.objectStore(STORES.journals).get([input.scope.workspace_id, input.writer_id]),
          )) as JournalRecord | undefined;
          if (journal && journal.local_revision <= input.submitted_local_revision) {
            tx.objectStore(STORES.journals).put({
              ...journal,
              acknowledged_snapshot_id: newSnap?.id ?? null,
              acknowledged_token: input.new_token,
              pending_body: null,
              submitted_operation: null,
              updated_at: now,
            });
          }
        }
        await txDone(tx);
        broadcast({
          kind: "workspace_changed",
          instance_id: nextWs.instance_id,
          user_id: nextWs.user_id,
          workspace_id: nextWs.workspace_id,
          data_generation: gen,
        });
        return { workspace: nextWs, document: nextDoc, snapshot_id: newSnap?.id ?? null };
      });
    },

    async renameDocumentAtomic(input) {
      validateRelativeMarkdownPath(input.from);
      validateRelativeMarkdownPath(input.to);
      if (input.from === input.to) {
        throw new BackendError("invalid_input", "source and destination paths match");
      }
      const snap = await storage.putSnapshot(input.new_bytes);
      return withWorkspaceLock(input.scope, async () => {
        const tx = openTransaction(
          db,
          [STORES.meta, STORES.workspaces, STORES.documents],
          "readwrite",
        );
        const gen = await readDataGen(tx);
        if (gen !== input.expected_data_generation) {
          tx.abort();
          throw new BackendError("data_deleted", "local data was cleared");
        }
        const ws = (await reqToPromise(
          tx.objectStore(STORES.workspaces).get(input.scope.workspace_id),
        )) as WorkspaceRecord | undefined;
        if (!ws || ws.busy_publication_id) {
          tx.abort();
          throw new BackendError(
            ws ? "workspace_frozen" : "not_found",
            ws ? "workspace is frozen during publication" : "workspace missing",
          );
        }
        if (ws.draft_revision !== input.expected_draft_revision) {
          tx.abort();
          throw new BackendError("stale_content_token", "workspace revision changed");
        }
        const srcDoc = (await reqToPromise(
          tx.objectStore(STORES.documents).get([input.scope.workspace_id, input.from]),
        )) as DocumentRecord | undefined;
        const dstDoc = (await reqToPromise(
          tx.objectStore(STORES.documents).get([input.scope.workspace_id, input.to]),
        )) as DocumentRecord | undefined;
        if (dstDoc && dstDoc.current_snapshot_id !== null) {
          tx.abort();
          throw new BackendError("conflict", `destination already exists: ${input.to}`);
        }
        const now = Date.now();
        // If source never existed in base, remove its overlay completely so no
        // spurious deletion is ever emitted on publish.
        if (srcDoc && srcDoc.base_snapshot_id === null) {
          tx.objectStore(STORES.documents).delete([input.scope.workspace_id, input.from]);
        } else {
          tx.objectStore(STORES.documents).put({
            workspace_id: input.scope.workspace_id,
            path: input.from,
            base_mode: srcDoc?.base_mode ?? null,
            base_oid: srcDoc?.base_oid ?? null,
            base_snapshot_id: srcDoc?.base_snapshot_id ?? null,
            current_snapshot_id: null,
            content_token: null,
            updated_at: now,
          } satisfies DocumentRecord);
        }
        tx.objectStore(STORES.documents).put({
          workspace_id: input.scope.workspace_id,
          path: input.to,
          base_mode: dstDoc?.base_mode ?? null,
          base_oid: dstDoc?.base_oid ?? null,
          base_snapshot_id: dstDoc?.base_snapshot_id ?? null,
          current_snapshot_id: snap.id,
          content_token: input.new_token,
          updated_at: now,
        } satisfies DocumentRecord);
        const nextWs: WorkspaceRecord = {
          ...ws,
          draft_revision: ws.draft_revision + 1,
          updated_at: now,
        };
        tx.objectStore(STORES.workspaces).put(nextWs);
        await txDone(tx);
        broadcast({
          kind: "workspace_changed",
          instance_id: nextWs.instance_id,
          user_id: nextWs.user_id,
          workspace_id: nextWs.workspace_id,
          data_generation: gen,
        });
        return { workspace: nextWs };
      });
    },

    async saveJournal(entry, expectedDataGeneration) {
      const tx = openTransaction(db, [STORES.meta, STORES.journals], "readwrite");
      const gen = await readDataGen(tx);
      if (gen !== expectedDataGeneration) {
        tx.abort();
        throw new BackendError("data_deleted", "local data was cleared");
      }
      tx.objectStore(STORES.journals).put(entry);
      await txDone(tx);
    },

    async listJournals(workspaceId) {
      const tx = openTransaction(db, [STORES.journals], "readonly");
      return (await reqToPromise(
        tx.objectStore(STORES.journals).index("workspace_id").getAll(workspaceId),
      )) as JournalRecord[];
    },

    async deleteJournal(workspaceId, writerIdToDelete, expectedLocalRevision) {
      const tx = openTransaction(db, [STORES.journals], "readwrite");
      const existing = (await reqToPromise(
        tx.objectStore(STORES.journals).get([workspaceId, writerIdToDelete]),
      )) as JournalRecord | undefined;
      if (existing && existing.local_revision === expectedLocalRevision) {
        tx.objectStore(STORES.journals).delete([workspaceId, writerIdToDelete]);
      }
      await txDone(tx);
    },

    async getReconciliation(workspaceId) {
      const tx = openTransaction(db, [STORES.reconciliations], "readonly");
      return ((await reqToPromise(
        tx.objectStore(STORES.reconciliations).get(workspaceId),
      )) as ReconciliationRecord | undefined) ?? null;
    },

    async saveReconciliation(record, expectedDataGeneration) {
      const tx = openTransaction(db, [STORES.meta, STORES.reconciliations], "readwrite");
      const gen = await readDataGen(tx);
      if (gen !== expectedDataGeneration) {
        tx.abort();
        throw new BackendError("data_deleted", "local data was cleared");
      }
      tx.objectStore(STORES.reconciliations).put(record);
      await txDone(tx);
    },

    async applyReconciliationAtomic(input) {
      const preparedSnaps: { path: string; baseId: string | null; curId: string | null }[] = [];
      for (const u of input.updates) {
        const baseSnap = u.base_bytes !== null ? await storage.putSnapshot(u.base_bytes) : null;
        const curSnap =
          u.current_bytes !== null ? await storage.putSnapshot(u.current_bytes) : null;
        preparedSnaps.push({
          path: u.path,
          baseId: baseSnap?.id ?? null,
          curId: curSnap?.id ?? null,
        });
      }

      return withWorkspaceLock(input.scope, async () => {
        const tx = openTransaction(
          db,
          [STORES.meta, STORES.workspaces, STORES.documents, STORES.reconciliations],
          "readwrite",
        );
        const gen = await readDataGen(tx);
        if (gen !== input.expected_data_generation) {
          tx.abort();
          throw new BackendError("data_deleted", "local data was cleared");
        }
        const ws = (await reqToPromise(
          tx.objectStore(STORES.workspaces).get(input.scope.workspace_id),
        )) as WorkspaceRecord | undefined;
        if (!ws || ws.draft_revision !== input.expected_draft_revision) {
          tx.abort();
          throw new BackendError(
            "stale_content_token",
            "workspace changed before reconciliation could be applied",
          );
        }
        const now = Date.now();
        for (let i = 0; i < input.updates.length; i += 1) {
          const u = input.updates[i];
          const snapIds = preparedSnaps[i];
          if (!u || !snapIds) continue;
          if (u.delete_overlay) {
            tx.objectStore(STORES.documents).delete([input.scope.workspace_id, u.path]);
          } else {
            tx.objectStore(STORES.documents).put({
              workspace_id: input.scope.workspace_id,
              path: u.path,
              base_mode: u.base_mode,
              base_oid: u.base_oid,
              base_snapshot_id: snapIds.baseId,
              current_snapshot_id: snapIds.curId,
              content_token: u.content_token,
              updated_at: now,
            } satisfies DocumentRecord);
          }
        }
        tx.objectStore(STORES.reconciliations).delete(input.scope.workspace_id);
        const nextWs: WorkspaceRecord = {
          ...ws,
          base_head_oid: input.remote_head_oid,
          base_tree_oid: input.remote_tree_oid,
          draft_revision: ws.draft_revision + 1,
          updated_at: now,
        };
        tx.objectStore(STORES.workspaces).put(nextWs);
        await txDone(tx);
        broadcast({
          kind: "workspace_changed",
          instance_id: nextWs.instance_id,
          user_id: nextWs.user_id,
          workspace_id: nextWs.workspace_id,
          data_generation: gen,
        });
        return nextWs;
      });
    },

    async listPublications(workspaceId) {
      const tx = openTransaction(db, [STORES.publications], "readonly");
      const list = (await reqToPromise(
        tx.objectStore(STORES.publications).index("workspace_id").getAll(workspaceId),
      )) as PublicationRecord[];
      return list.sort((a, b) => b.created_at - a.created_at);
    },

    async getPublication(publicationId) {
      const tx = openTransaction(db, [STORES.publications], "readonly");
      return ((await reqToPromise(
        tx.objectStore(STORES.publications).get(publicationId),
      )) as PublicationRecord | undefined) ?? null;
    },

    async createPublicationAndFreeze(input) {
      return withWorkspaceLock(input.publication.scope, async () => {
        const tx = openTransaction(
          db,
          [STORES.meta, STORES.workspaces, STORES.publications, STORES.snapshots],
          "readwrite",
        );
        const gen = await readDataGen(tx);
        if (gen !== input.expected_data_generation) {
          tx.abort();
          throw new BackendError("data_deleted", "local data was cleared");
        }
        const ws = (await reqToPromise(
          tx.objectStore(STORES.workspaces).get(input.publication.workspace_id),
        )) as WorkspaceRecord | undefined;
        if (!ws) {
          tx.abort();
          throw new BackendError("not_found", "workspace missing");
        }
        if (ws.busy_publication_id) {
          tx.abort();
          throw new BackendError("workspace_frozen", "another publication is active");
        }
        if (ws.draft_revision !== input.expected_draft_revision) {
          tx.abort();
          throw new BackendError("stale_content_token", "workspace changed before publish");
        }
        for (const snap of input.snapshots) {
          tx.objectStore(STORES.snapshots).put(snap);
        }
        tx.objectStore(STORES.publications).put(input.publication);
        const nextWs: WorkspaceRecord = {
          ...ws,
          busy_publication_id: input.publication.publication_id,
          updated_at: Date.now(),
        };
        tx.objectStore(STORES.workspaces).put(nextWs);
        await txDone(tx);
        broadcast({
          kind: "publication_changed",
          instance_id: nextWs.instance_id,
          user_id: nextWs.user_id,
          workspace_id: nextWs.workspace_id,
          data_generation: gen,
        });
        return nextWs;
      });
    },

    async updatePublication(publication, releaseBusyIfTerminal = false) {
      const tx = openTransaction(
        db,
        [STORES.meta, STORES.publications, STORES.workspaces],
        "readwrite",
      );
      const gen = await readDataGen(tx);
      tx.objectStore(STORES.publications).put({
        ...publication,
        updated_at: Date.now(),
      });
      if (releaseBusyIfTerminal && (publication.phase === "failed" || publication.phase === "complete")) {
        const ws = (await reqToPromise(
          tx.objectStore(STORES.workspaces).get(publication.workspace_id),
        )) as WorkspaceRecord | undefined;
        if (ws && ws.busy_publication_id === publication.publication_id) {
          tx.objectStore(STORES.workspaces).put({
            ...ws,
            busy_publication_id: null,
            updated_at: Date.now(),
          });
        }
      }
      await txDone(tx);
      broadcast({
        kind: "publication_changed",
        instance_id: publication.scope.instance_id,
        user_id: publication.scope.user_id,
        workspace_id: publication.workspace_id,
        data_generation: gen,
      });
    },

    async finalizePublicationAtomic(input) {
      return withWorkspaceLock(input.publication.scope, async () => {
        const tx = openTransaction(
          db,
          [STORES.meta, STORES.workspaces, STORES.documents, STORES.publications],
          "readwrite",
        );
        const gen = await readDataGen(tx);
        if (gen !== input.expected_data_generation) {
          tx.abort();
          throw new BackendError("data_deleted", "local data was cleared");
        }
        const ws = (await reqToPromise(
          tx.objectStore(STORES.workspaces).get(input.publication.workspace_id),
        )) as WorkspaceRecord | undefined;
        if (!ws) {
          tx.abort();
          throw new BackendError("not_found", "workspace missing");
        }
        const now = Date.now();
        for (const base of input.new_baselines) {
          if (base.delete_overlay) {
            tx.objectStore(STORES.documents).delete([ws.workspace_id, base.path]);
          } else {
            tx.objectStore(STORES.documents).put({
              workspace_id: ws.workspace_id,
              path: base.path,
              base_mode: base.base_mode,
              base_oid: base.base_oid,
              base_snapshot_id: base.base_snapshot_id,
              current_snapshot_id: base.current_snapshot_id,
              content_token: null,
              updated_at: now,
            } satisfies DocumentRecord);
          }
        }
        tx.objectStore(STORES.publications).put({
          ...input.publication,
          phase: "complete",
          updated_at: now,
        });
        const nextWs: WorkspaceRecord = {
          ...ws,
          ref_id: input.new_ref_id,
          ref_name: input.new_ref_name,
          base_head_oid: input.new_head_oid,
          base_tree_oid: input.new_tree_oid,
          pull_request: input.pull_request,
          busy_publication_id: null,
          draft_revision: ws.draft_revision + 1,
          updated_at: now,
        };
        tx.objectStore(STORES.workspaces).put(nextWs);
        await txDone(tx);
        broadcast({
          kind: "publication_changed",
          instance_id: nextWs.instance_id,
          user_id: nextWs.user_id,
          workspace_id: nextWs.workspace_id,
          data_generation: gen,
        });
        return nextWs;
      });
    },

    async exportWorkspace(workspaceId) {
      const tx = openTransaction(
        db,
        [
          STORES.workspaces,
          STORES.documents,
          STORES.journals,
          STORES.reconciliations,
          STORES.publications,
          STORES.snapshots,
        ],
        "readonly",
      );
      const workspace = (await reqToPromise(
        tx.objectStore(STORES.workspaces).get(workspaceId),
      )) as WorkspaceRecord | undefined;
      if (!workspace) {
        throw new BackendError("not_found", "workspace not found");
      }
      const documents = (await reqToPromise(
        tx.objectStore(STORES.documents).index("workspace_id").getAll(workspaceId),
      )) as DocumentRecord[];
      const journals = (await reqToPromise(
        tx.objectStore(STORES.journals).index("workspace_id").getAll(workspaceId),
      )) as JournalRecord[];
      const reconciliation =
        ((await reqToPromise(
          tx.objectStore(STORES.reconciliations).get(workspaceId),
        )) as ReconciliationRecord | undefined) ?? null;
      const publications = (await reqToPromise(
        tx.objectStore(STORES.publications).index("workspace_id").getAll(workspaceId),
      )) as PublicationRecord[];

      const needed = new Set<string>();
      for (const doc of documents) {
        if (doc.base_snapshot_id) needed.add(doc.base_snapshot_id);
        if (doc.current_snapshot_id) needed.add(doc.current_snapshot_id);
      }
      for (const j of journals) {
        if (j.acknowledged_snapshot_id) needed.add(j.acknowledged_snapshot_id);
      }
      if (reconciliation) {
        for (const id of Object.values(reconciliation.clean_snapshot_ids)) {
          if (id) needed.add(id);
        }
        for (const c of reconciliation.conflicts) {
          if (c.base_snapshot_id) needed.add(c.base_snapshot_id);
          if (c.ours_snapshot_id) needed.add(c.ours_snapshot_id);
          if (c.theirs_snapshot_id) needed.add(c.theirs_snapshot_id);
        }
      }
      for (const p of publications) {
        for (const ch of p.changes) {
          if (ch.snapshot_id) needed.add(ch.snapshot_id);
        }
      }

      const snapshotsBase64: Record<string, string> = {};
      for (const id of needed) {
        const snap = (await reqToPromise(
          tx.objectStore(STORES.snapshots).get(id),
        )) as SnapshotRecord | undefined;
        if (snap) {
          snapshotsBase64[id] = bytesToBase64(snap.bytes);
        }
      }

      return {
        schema_version: 1,
        exported_at: Date.now(),
        workspace,
        snapshots_base64: snapshotsBase64,
        documents,
        journals,
        reconciliation,
        publications,
      };
    },

    async importWorkspace(bundle, currentInstanceId, currentUserId) {
      if (!bundle || bundle.schema_version !== 1 || !bundle.workspace) {
        throw new BackendError("invalid_import", "unsupported or malformed export bundle");
      }
      const snapshots: SnapshotRecord[] = [];
      let totalBytes = 0;
      for (const [id, b64] of Object.entries(bundle.snapshots_base64 ?? {})) {
        if (!/^[0-9a-f]{64}$/.test(id)) {
          throw new BackendError("invalid_import", `invalid snapshot id: ${id}`);
        }
        const bytes = base64ToBytes(b64);
        totalBytes += bytes.byteLength;
        if (totalBytes > MAX_EXPORT_TOTAL_BYTES) {
          throw new BackendError("payload_too_large", "import bundle exceeds maximum size");
        }
        const computed = await sha256Hex(bytes);
        if (computed !== id) {
          throw new BackendError("invalid_import", `snapshot checksum mismatch for ${id}`);
        }
        snapshots.push({ id, bytes, byte_length: bytes.byteLength });
      }
      const snapIds = new Set(snapshots.map((s) => s.id));
      for (const doc of bundle.documents ?? []) {
        validateRelativeMarkdownPath(doc.path);
        if (doc.base_snapshot_id && !snapIds.has(doc.base_snapshot_id)) {
          throw new BackendError("invalid_import", `missing base snapshot for ${doc.path}`);
        }
        if (doc.current_snapshot_id && !snapIds.has(doc.current_snapshot_id)) {
          throw new BackendError("invalid_import", `missing current snapshot for ${doc.path}`);
        }
      }

      // Always create a fresh workspace UUID; never overwrite an existing one.
      const newWorkspaceId = requireWebCryptoUuid();
      const otherOwner =
        bundle.workspace.instance_id !== currentInstanceId ||
        bundle.workspace.user_id !== currentUserId;
      const importedWs: WorkspaceRecord = {
        ...bundle.workspace,
        workspace_id: newWorkspaceId,
        instance_id: currentInstanceId,
        user_id: currentUserId,
        imported_from_other_owner: otherOwner || bundle.workspace.imported_from_other_owner,
        updated_at: Date.now(),
      };

      const tx = openTransaction(
        db,
        [
          STORES.meta,
          STORES.snapshots,
          STORES.workspaces,
          STORES.documents,
          STORES.journals,
          STORES.reconciliations,
          STORES.publications,
        ],
        "readwrite",
      );
      const gen = await readDataGen(tx);
      for (const snap of snapshots) {
        tx.objectStore(STORES.snapshots).put(snap);
      }
      tx.objectStore(STORES.workspaces).add(importedWs);
      for (const doc of bundle.documents ?? []) {
        tx.objectStore(STORES.documents).put({ ...doc, workspace_id: newWorkspaceId });
      }
      for (const j of bundle.journals ?? []) {
        tx.objectStore(STORES.journals).put({ ...j, workspace_id: newWorkspaceId });
      }
      if (bundle.reconciliation) {
        tx.objectStore(STORES.reconciliations).put({
          ...bundle.reconciliation,
          workspace_id: newWorkspaceId,
        });
      }
      for (const pub of bundle.publications ?? []) {
        tx.objectStore(STORES.publications).put({
          ...pub,
          publication_id: requireWebCryptoUuid(),
          workspace_id: newWorkspaceId,
          scope: {
            instance_id: currentInstanceId,
            user_id: currentUserId,
            repository_id: importedWs.repository_id,
            workspace_id: newWorkspaceId,
          },
        });
      }
      await txDone(tx);
      broadcast({
        kind: "workspace_changed",
        instance_id: currentInstanceId,
        user_id: currentUserId,
        workspace_id: newWorkspaceId,
        data_generation: gen,
      });
      return importedWs;
    },

    async forgetLocalData(instanceId, userId) {
      const tx = openTransaction(
        db,
        [
          STORES.meta,
          STORES.workspaces,
          STORES.documents,
          STORES.journals,
          STORES.reconciliations,
          STORES.publications,
          STORES.snapshots,
        ],
        "readwrite",
      );
      const nextGen = (await readDataGen(tx)) + 1;
      tx.objectStore(STORES.meta).put({ key: DATA_GENERATION_KEY, value: nextGen });
      tx.objectStore(STORES.meta).delete(`account:${instanceId}:${userId}`);

      const wsList = (await reqToPromise(
        tx.objectStore(STORES.workspaces).index("account").getAll([instanceId, userId]),
      )) as WorkspaceRecord[];
      const deletedIds = new Set(wsList.map((w) => w.workspace_id));
      for (const ws of wsList) {
        tx.objectStore(STORES.workspaces).delete(ws.workspace_id);
        tx.objectStore(STORES.reconciliations).delete(ws.workspace_id);
        const docs = (await reqToPromise(
          tx.objectStore(STORES.documents).index("workspace_id").getAll(ws.workspace_id),
        )) as DocumentRecord[];
        for (const doc of docs) {
          tx.objectStore(STORES.documents).delete([ws.workspace_id, doc.path]);
        }
        const journals = (await reqToPromise(
          tx.objectStore(STORES.journals).index("workspace_id").getAll(ws.workspace_id),
        )) as JournalRecord[];
        for (const j of journals) {
          tx.objectStore(STORES.journals).delete([ws.workspace_id, j.writer_id]);
        }
        const pubs = (await reqToPromise(
          tx.objectStore(STORES.publications).index("workspace_id").getAll(ws.workspace_id),
        )) as PublicationRecord[];
        for (const p of pubs) {
          tx.objectStore(STORES.publications).delete(p.publication_id);
        }
      }

      // Garbage-collect snapshots no longer referenced by any remaining workspace.
      const remainingDocs = (await reqToPromise(
        tx.objectStore(STORES.documents).getAll(),
      )) as DocumentRecord[];
      const remainingPubs = (await reqToPromise(
        tx.objectStore(STORES.publications).getAll(),
      )) as PublicationRecord[];
      const remainingJournals = (await reqToPromise(
        tx.objectStore(STORES.journals).getAll(),
      )) as JournalRecord[];
      const referenced = new Set<string>();
      for (const d of remainingDocs) {
        if (deletedIds.has(d.workspace_id)) continue;
        if (d.base_snapshot_id) referenced.add(d.base_snapshot_id);
        if (d.current_snapshot_id) referenced.add(d.current_snapshot_id);
      }
      for (const p of remainingPubs) {
        if (deletedIds.has(p.workspace_id)) continue;
        for (const ch of p.changes) {
          if (ch.snapshot_id) referenced.add(ch.snapshot_id);
        }
      }
      for (const j of remainingJournals) {
        if (deletedIds.has(j.workspace_id)) continue;
        if (j.acknowledged_snapshot_id) referenced.add(j.acknowledged_snapshot_id);
      }
      const allSnaps = (await reqToPromise(
        tx.objectStore(STORES.snapshots).getAll(),
      )) as SnapshotRecord[];
      for (const snap of allSnaps) {
        if (!referenced.has(snap.id)) {
          tx.objectStore(STORES.snapshots).delete(snap.id);
        }
      }

      await txDone(tx);
      broadcast({
        kind: "local_data_forgotten",
        instance_id: instanceId,
        user_id: userId,
        data_generation: nextGen,
      });
      return nextGen;
    },

    onEvent(handler) {
      listeners.add(handler);
      return () => listeners.delete(handler);
    },

    close() {
      channel?.close();
      db.close();
    },
  };

  return storage;
}

export function triggerDownload(filename: string, data: BlobPart, mimeType: string): void {
  const blob = new Blob([data], { type: mimeType });
  const url = URL.createObjectURL(blob);
  const anchor = document.createElement("a");
  anchor.href = url;
  anchor.download = filename;
  anchor.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}
