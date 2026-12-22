/// <reference lib="webworker" />
// Engine worker: loads the bundled WASM module and serves one document
// operation per message. Each response carries the request id so the client
// can bind it. Result bytes arrive as fresh Uint8Array views and are
// transferred (not copied) back because they are disposable.

interface EngineModule {
  /** Generated wasm-bindgen init; resolves the wasm file next to the module. */
  default: (options?: { module_or_path?: string | URL }) => Promise<void>;
  document_view(path: string, raw: Uint8Array): unknown;
  check(path: string, raw: Uint8Array, strict: boolean): unknown;
  validate_for_commit(path: string, raw: Uint8Array, expectedToken: string): boolean;
  prepare(
    path: string,
    raw: Uint8Array,
    expectedToken: string,
    kind: string,
    request: unknown,
  ): unknown;
  recover(
    path: string,
    raw: Uint8Array,
    expectedToken: string,
    request: unknown,
    restore: Uint8Array | undefined,
  ): unknown;
  semantic_merge(path: string, base: Uint8Array, ours: Uint8Array, theirs: Uint8Array): unknown;
  resolve_semantic_conflicts(
    path: string,
    base: Uint8Array,
    ours: Uint8Array,
    theirs: Uint8Array,
    plan: unknown,
  ): Uint8Array;
}

interface WorkerMessage {
  id?: number;
  generation?: number;
  engineUrl?: string;
}

let enginePromise: Promise<EngineModule> | null = null;

async function loadEngine(engineUrl: string): Promise<EngineModule> {
  if (!enginePromise) {
    const url = new URL(engineUrl, self.location.href);
    if (url.origin !== self.location.origin) {
      throw new Error("engine module must be same-origin");
    }
    enginePromise = (import(/* @vite-ignore */ url.href) as Promise<EngineModule>).then(
      async (module) => {
        await module.default();
        return module;
      },
    );
  }
  return enginePromise;
}

function errorInfo(error: unknown): { code: string; message: string } {
  if (error && typeof error === "object" && "code" in error && "message" in error) {
    const shaped = error as { code: unknown; message: unknown };
    if (typeof shaped.code === "string" && typeof shaped.message === "string") {
      return { code: shaped.code, message: shaped.message };
    }
  }
  return {
    code: "engine_error",
    message: error instanceof Error ? error.message : String(error),
  };
}

function normalizeWasmValue<T>(value: T): T {
  // Older/default serde-wasm-bindgen builds serialize Option::None as
  // undefined and maps as ES6 Map. Match serde_json's wire contract (null for
  // missing fields, plain objects for maps) while keeping Uint8Array intact.
  if (value === undefined || value === null) return null as T;
  if (value instanceof Uint8Array) return value;
  if (Array.isArray(value)) {
    return value.map((item) => normalizeWasmValue(item)) as T;
  }
  if (value instanceof Map) {
    const out: Record<string, unknown> = {};
    for (const [key, entry] of value.entries()) {
      out[String(key)] = normalizeWasmValue(entry);
    }
    return out as T;
  }
  if (typeof value === "object") {
    const out: Record<string, unknown> = {};
    for (const [key, entry] of Object.entries(value as Record<string, unknown>)) {
      out[key] = normalizeWasmValue(entry);
    }
    return out as T;
  }
  return value;
}

function responseBytes(value: unknown): Uint8Array | null {
  if (value instanceof Uint8Array) return value;
  if (
    value &&
    typeof value === "object" &&
    "merged" in value &&
    value.merged instanceof Uint8Array
  ) {
    return value.merged;
  }
  return null;
}

self.onmessage = (event: MessageEvent<WorkerMessage & Record<string, unknown>>) => {
  const request = event.data;
  void handle(request);
};

async function handle(request: WorkerMessage & Record<string, unknown>): Promise<void> {
  if (request.id === undefined) return;
  const generation = typeof request.generation === "number" ? request.generation : 0;
  try {
    const module = await loadEngine(String(request.engineUrl ?? ""));
    let response: unknown;
    let transfer: Transferable[] = [];
    switch (request.kind) {
      case "view":
        response = {
          id: request.id,
          generation,
          ok: true,
          kind: "view",
          view: normalizeWasmValue(
            module.document_view(String(request.path), request.raw as Uint8Array),
          ),
        };
        break;
      case "check":
        response = {
          id: request.id,
          generation,
          ok: true,
          kind: "check",
          check: normalizeWasmValue(
            module.check(
              String(request.path),
              request.raw as Uint8Array,
              Boolean(request.strict),
            ),
          ),
        };
        break;
      case "validate":
        module.validate_for_commit(
          String(request.path),
          request.raw as Uint8Array,
          String(request.token),
        );
        response = { id: request.id, generation, ok: true, kind: "validate" };
        break;
      case "prepare": {
        const mutation = normalizeWasmValue(
          module.prepare(
            String(request.path),
            request.raw as Uint8Array,
            String(request.token),
            String(request.operation),
            request.request,
          ) as { bytes: Uint8Array; preview: boolean; view: unknown },
        );
        transfer = [mutation.bytes.buffer];
        response = {
          id: request.id,
          generation,
          ok: true,
          kind: "prepare",
          mutation,
        };
        break;
      }
      case "recover": {
        const recovery = normalizeWasmValue(
          module.recover(
            String(request.path),
            request.raw as Uint8Array,
            String(request.token),
            request.request,
            (request.restore as Uint8Array | null) ?? undefined,
          ) as { bytes: Uint8Array; view: unknown; receipt: unknown },
        );
        transfer = [recovery.bytes.buffer];
        response = {
          id: request.id,
          generation,
          ok: true,
          kind: "recover",
          recovery,
        };
        break;
      }
      case "merge": {
        const result = normalizeWasmValue(
          module.semantic_merge(
            String(request.path),
            request.base as Uint8Array,
            request.ours as Uint8Array,
            request.theirs as Uint8Array,
          ) as { merged: Uint8Array | null },
        );
        const merged = responseBytes(result);
        if (merged) transfer = [merged.buffer];
        response = {
          id: request.id,
          generation,
          ok: true,
          kind: "merge",
          result,
        };
        break;
      }
      case "resolve": {
        const bytes = module.resolve_semantic_conflicts(
          String(request.path),
          request.base as Uint8Array,
          request.ours as Uint8Array,
          request.theirs as Uint8Array,
          request.plan,
        );
        transfer = [bytes.buffer];
        response = { id: request.id, generation, ok: true, kind: "resolve", bytes };
        break;
      }
      default:
        response = {
          id: request.id,
          generation,
          ok: false,
          kind: "error",
          code: "invalid_input",
          message: `unknown engine request kind ${String(request.kind)}`,
        };
    }
    (self as unknown as Worker).postMessage(response, transfer);
  } catch (error) {
    // A module-load failure poisons the cached promise; reset so the next
    // request can retry the import.
    enginePromise = null;
    const info = errorInfo(error);
    (self as unknown as Worker).postMessage({
      id: request.id,
      generation,
      ok: false,
      kind: "error",
      code: info.code,
      message: info.message,
    });
  }
}
