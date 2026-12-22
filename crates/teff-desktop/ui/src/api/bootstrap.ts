// Runtime bootstrap for Teff (moved under src/api/bootstrap.ts per PLAN A5).
// - Tauri runtime selects DesktopBackend.
// - Hosted build (`import.meta.env.MODE === "hosted"`) requires browser
//   capabilities, public bootstrap (or cached bootstrap in explicit offline
//   mode), and the real WASM engine. A hosted error NEVER falls back to demo.
// - Other browser builds explicitly select DemoBackend.

import { AuthCoordinator } from "./authCoordinator";
import { createTauriBackend, isTauriRuntime, type HostedBackend, type TeffBackend } from "./backend";
import { createBrowserEngine } from "./browserEngine";
import {
  checkHostedBrowserCapabilities,
  checkPersistentStorage,
  openIndexedDbStorage,
} from "./browserStorage";
import { createDemoBackend } from "./demoBackend";
import { fetchBootstrap, GitHubProxyClient } from "./githubProxy";
import { createHostedBackend } from "./hostedBackend";
import type { HostedBootstrap } from "./hostedTypes";

const BOOTSTRAP_CACHE_KEY = "teff:public-bootstrap";

export interface BootstrapErrorState {
  code: string;
  message: string;
}

export type BootstrapResult =
  | { ok: true; backend: TeffBackend }
  | { ok: false; error: BootstrapErrorState };

function readCachedBootstrap(): HostedBootstrap | null {
  try {
    const raw = localStorage.getItem(BOOTSTRAP_CACHE_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw) as HostedBootstrap;
    if (
      parsed.mode === "hosted" &&
      typeof parsed.instance_id === "string" &&
      typeof parsed.engine_url === "string" &&
      parsed.engine_url.startsWith("/engine/")
    ) {
      return parsed;
    }
    return null;
  } catch {
    return null;
  }
}

function writeCachedBootstrap(bootstrap: HostedBootstrap): void {
  try {
    localStorage.setItem(BOOTSTRAP_CACHE_KEY, JSON.stringify(bootstrap));
  } catch {
    // Non-fatal; offline cold-start just needs network next time.
  }
}

export function isHostedBuild(): boolean {
  return import.meta.env.MODE === "hosted";
}

export async function bootstrapBackend(): Promise<BootstrapResult> {
  if (isTauriRuntime()) {
    return { ok: true, backend: createTauriBackend() };
  }
  if (!isHostedBuild()) {
    return { ok: true, backend: createDemoBackend() };
  }

  const caps = checkHostedBrowserCapabilities();
  if (!caps.ok) {
    return {
      ok: false,
      error: {
        code: "unsupported_browser",
        message: `Missing required browser capabilities for hosted mode: ${caps.missing.join(", ")}`,
      },
    };
  }

  let bootstrap: HostedBootstrap;
  let offline = false;
  try {
    bootstrap = await fetchBootstrap();
    writeCachedBootstrap(bootstrap);
  } catch {
    const cached = readCachedBootstrap();
    if (!cached) {
      return {
        ok: false,
        error: {
          code: "bootstrap_unavailable",
          message: "Unable to reach the Teff server and no cached instance configuration is available.",
        },
      };
    }
    bootstrap = cached;
    offline = true;
  }

  try {
    const [engine, storage, persistence] = await Promise.all([
      createBrowserEngine(bootstrap.engine_url),
      openIndexedDbStorage(),
      checkPersistentStorage(),
    ]);
    const auth = new AuthCoordinator(bootstrap.instance_id);
    const proxy = new GitHubProxyClient(auth);

    if (!offline) {
      // Handle OAuth callback first (strips code & state, runs under exclusive lock).
      await auth.completeCallbackFromLocation();
      const sess = await auth.loadSession();
      if (sess.user) {
        await storage.saveAccountMetadata(bootstrap.instance_id, sess.user);
      }
    }

    const backend: HostedBackend = createHostedBackend({
      bootstrap,
      offline,
      auth,
      proxy,
      engine,
      storage,
      persistence,
    });
    return { ok: true, backend };
  } catch (error) {
    const code = (error as { code?: string })?.code ?? "hosted_startup_error";
    const message = error instanceof Error ? error.message : String(error);
    return { ok: false, error: { code, message } };
  }
}
