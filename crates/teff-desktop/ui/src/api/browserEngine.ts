// Hosted browser engine client. All document computation runs in a dedicated
// worker that loads the bundled same-origin WASM engine. Every response is
// bound to its request id. Input byte buffers are copied before transfer so
// the caller's in-memory copy of unsaved work is never detached; result byte
// buffers are disposable. A worker failure keeps the browser journal intact
// and surfaces as an engine error.

import type {
  DocumentConflictReportView,
  DocumentView,
  FileCheckView,
  RecoveryReceipt,
  RecoveryRequest,
  SemanticConflictPlan,
} from "./types";
import { BackendError } from "./backend";

export type EngineOperationKind =
  | "add_comment"
  | "reply"
  | "reopen"
  | "resolve"
  | "suggest"
  | "add_suggestion"
  | "reattach"
  | "decide"
  | "apply_accepted"
  | "direct_edit"
  | "desktop_direct_edit"
  | "review";

export interface EngineMutation {
  bytes: Uint8Array;
  preview: boolean;
  view: DocumentView;
}

export interface EngineRecovery {
  bytes: Uint8Array;
  view: DocumentView;
  receipt: RecoveryReceipt;
}

export interface EngineMergeResult {
  path: string;
  status: string;
  merged: Uint8Array | null;
  conflict_report: DocumentConflictReportView | null;
}

export type EngineRequest =
  | { id: number; generation: number; engineUrl?: string; kind: "view"; path: string; raw: Uint8Array }
  | {
      id: number;
      generation: number;
      engineUrl?: string;
      kind: "check";
      path: string;
      raw: Uint8Array;
      strict: boolean;
    }
  | {
      id: number;
      generation: number;
      engineUrl?: string;
      kind: "validate";
      path: string;
      raw: Uint8Array;
      token: string;
    }
  | {
      id: number;
      generation: number;
      engineUrl?: string;
      kind: "prepare";
      path: string;
      raw: Uint8Array;
      token: string;
      operation: EngineOperationKind;
      request: unknown;
    }
  | {
      id: number;
      generation: number;
      engineUrl?: string;
      kind: "recover";
      path: string;
      raw: Uint8Array;
      token: string;
      request: RecoveryRequest;
      restore: Uint8Array | null;
    }
  | {
      id: number;
      generation: number;
      engineUrl?: string;
      kind: "merge";
      path: string;
      base: Uint8Array;
      ours: Uint8Array;
      theirs: Uint8Array;
    }
  | {
      id: number;
      generation: number;
      engineUrl?: string;
      kind: "resolve";
      path: string;
      base: Uint8Array;
      ours: Uint8Array;
      theirs: Uint8Array;
      plan: SemanticConflictPlan;
    };

export type EngineResponse =
  | { id: number; generation: number; ok: true; kind: "view"; view: DocumentView }
  | { id: number; generation: number; ok: true; kind: "check"; check: FileCheckView }
  | { id: number; generation: number; ok: true; kind: "validate" }
  | { id: number; generation: number; ok: true; kind: "prepare"; mutation: EngineMutation }
  | { id: number; generation: number; ok: true; kind: "recover"; recovery: EngineRecovery }
  | { id: number; generation: number; ok: true; kind: "merge"; result: EngineMergeResult }
  | { id: number; generation: number; ok: true; kind: "resolve"; bytes: Uint8Array }
  | { id: number; generation: number; ok: false; kind: "error"; code: string; message: string };

export interface EngineHandle {
  currentGeneration(): number;
  advanceGeneration(): number;
  view(path: string, raw: Uint8Array, generation?: number): Promise<DocumentView>;
  check(path: string, raw: Uint8Array, strict: boolean, generation?: number): Promise<FileCheckView>;
  validateForCommit(
    path: string,
    raw: Uint8Array,
    token: string,
    generation?: number,
  ): Promise<boolean>;
  prepare(
    path: string,
    raw: Uint8Array,
    token: string,
    operation: EngineOperationKind,
    request: unknown,
    generation?: number,
  ): Promise<EngineMutation>;
  recover(
    path: string,
    raw: Uint8Array,
    token: string,
    request: RecoveryRequest,
    restore: Uint8Array | null,
    generation?: number,
  ): Promise<EngineRecovery>;
  merge(
    path: string,
    base: Uint8Array,
    ours: Uint8Array,
    theirs: Uint8Array,
    generation?: number,
  ): Promise<EngineMergeResult>;
  resolveConflicts(
    path: string,
    base: Uint8Array,
    ours: Uint8Array,
    theirs: Uint8Array,
    plan: SemanticConflictPlan,
    generation?: number,
  ): Promise<Uint8Array>;
  terminate(): void;
}

interface Waiter {
  generation: number;
  resolve: (response: EngineResponse) => void;
  reject: (error: Error) => void;
}

/**
 * Starts the engine worker and loads the generated ES module from the bundled
 * same-origin engine manifest URL. Cross-origin engine URLs are refused.
 */
export async function createBrowserEngine(engineUrl: string): Promise<EngineHandle> {
  const origin = self.location?.origin ?? "http://localhost/";
  const url = new URL(engineUrl, origin);
  if (self.location && url.origin !== self.location.origin) {
    throw new BackendError("engine_unavailable", "engine URL must be same-origin");
  }
  const lockedEngineUrl = url.href;
  const worker = new Worker(new URL("./browserEngine.worker.ts", import.meta.url), {
    type: "module",
    name: "teff-engine",
  });
  const pending = new Map<number, Waiter>();
  let nextId = 1;
  let workspaceGeneration = 0;
  let failure: Error | null = null;

  worker.onmessage = (event: MessageEvent<EngineResponse>) => {
    const waiter = pending.get(event.data.id);
    if (!waiter) return;
    pending.delete(event.data.id);
    if (event.data.generation !== waiter.generation) {
      waiter.reject(new BackendError("stale_context", "engine response generation mismatch"));
      return;
    }
    waiter.resolve(event.data);
  };
  worker.onerror = (event) => {
    failure = new BackendError("engine_error", event.message || "engine worker failed");
    for (const waiter of pending.values()) waiter.reject(failure);
    pending.clear();
    worker.terminate();
  };

  function send(request: EngineRequest, transfer: Transferable[]): Promise<EngineResponse> {
    if (failure) return Promise.reject(failure);
    let resolve!: (response: EngineResponse) => void;
    let reject!: (error: Error) => void;
    const promise = new Promise<EngineResponse>((settlersResolve, settlersReject) => {
      resolve = settlersResolve;
      reject = settlersReject;
    });
    pending.set(request.id, { generation: request.generation, resolve, reject });
    worker.postMessage(request, transfer);
    return promise;
  }

  /**
   * Sends one request. Byte inputs are replaced by disposable copies whose
   * buffers are transferred, so the caller keeps every unsaved byte intact.
   */
  async function call<T extends EngineResponse["kind"]>(
    kind: T,
    request: Omit<Extract<EngineRequest, { kind: T }>, "engineUrl" | "generation">,
    bytes: Uint8Array[],
    requestedGeneration?: number,
  ): Promise<Extract<EngineResponse, { kind: T }>> {
    const generation = requestedGeneration ?? workspaceGeneration;
    const copies = bytes.map((value) => value.slice());
    // The spread adds the required engineUrl and generation; TypeScript cannot
    // track the request discriminant through Omit, so re-attach the union here.
    const merged = {
      ...request,
      generation,
      engineUrl: lockedEngineUrl,
    } as unknown as EngineRequest;
    const index = byteSlots(request);
    copies.forEach((copy, position) => {
      const slot = index[position];
      if (slot) (merged as unknown as Record<string, Uint8Array>)[slot] = copy;
    });
    const response = await send(merged, copies.map((copy) => copy.buffer));
    if (generation !== workspaceGeneration && requestedGeneration === undefined) {
      throw new BackendError("stale_context", "workspace changed while engine was running");
    }
    if (!response.ok) throw new BackendError(response.code, response.message);
    if (response.kind !== kind) {
      throw new BackendError("engine_error", `engine returned a mismatched ${kind} response`);
    }
    return response as Extract<EngineResponse, { kind: T }>;
  }

  // Load the engine module before serving real work.
  await call("view", { id: nextId++, kind: "view", path: "", raw: new Uint8Array(0) }, []);

  return {
    currentGeneration() {
      return workspaceGeneration;
    },
    advanceGeneration() {
      workspaceGeneration += 1;
      for (const [id, waiter] of pending.entries()) {
        if (waiter.generation < workspaceGeneration) {
          pending.delete(id);
          waiter.reject(new BackendError("stale_context", "workspace changed"));
        }
      }
      return workspaceGeneration;
    },
    async view(path, raw, generation) {
      const response = await call(
        "view",
        { id: nextId++, kind: "view", path, raw: raw },
        [raw],
        generation,
      );
      return response.view;
    },
    async check(path, raw, strict, generation) {
      const response = await call(
        "check",
        { id: nextId++, kind: "check", path, raw: raw, strict },
        [raw],
        generation,
      );
      return response.check;
    },
    async validateForCommit(path, raw, token, generation) {
      await call(
        "validate",
        { id: nextId++, kind: "validate", path, raw: raw, token },
        [raw],
        generation,
      );
      return true;
    },
    async prepare(path, raw, token, operation, request, generation) {
      const response = await call(
        "prepare",
        { id: nextId++, kind: "prepare", path, raw: raw, token, operation, request },
        [raw],
        generation,
      );
      return response.mutation;
    },
    async recover(path, raw, token, request, restore, generation) {
      const response = await call(
        "recover",
        { id: nextId++, kind: "recover", path, raw: raw, token, request, restore: restore },
        restore ? [raw, restore] : [raw],
        generation,
      );
      return response.recovery;
    },
    async merge(path, base, ours, theirs, generation) {
      const response = await call(
        "merge",
        { id: nextId++, kind: "merge", path, base: base, ours: ours, theirs: theirs },
        [base, ours, theirs],
        generation,
      );
      return response.result;
    },
    async resolveConflicts(path, base, ours, theirs, plan, generation) {
      const response = await call(
        "resolve",
        {
          id: nextId++,
          kind: "resolve",
          path,
          base: base,
          ours: ours,
          theirs: theirs,
          plan,
        },
        [base, ours, theirs],
        generation,
      );
      return response.bytes;
    },
    terminate() {
      for (const waiter of pending.values()) {
        waiter.reject(new BackendError("engine_error", "engine terminated"));
      }
      pending.clear();
      worker.terminate();
    },
  };
}

/** Field names, in the order byte buffers appear in each request's byte list. */
function byteSlots(request: { kind: string }): string[] {
  switch (request.kind) {
    case "view":
    case "check":
    case "validate":
    case "prepare":
      return ["raw"];
    case "recover":
      return ["raw", "restore"];
    case "merge":
    case "resolve":
      return ["base", "ours", "theirs"];
    default:
      return [];
  }
}
