// Coordinates stateless cookie-based OAuth sessions across browser tabs.
// Uses Web Lock `teff-auth:<instance_id>`:
// - Every proxy request holds a SHARED lock until its response completes.
// - start, complete, refresh, logout, and disconnect hold an EXCLUSIVE lock.
// - Never acquires an exclusive lock while holding a shared lock.
// - Refreshes within 120s of access_expires_at, re-reading /api/session first.

import { BackendError } from "./backend";
import type { HostedSession } from "./hostedTypes";

export const REFRESH_WINDOW_SECS = 120;

export interface AuthErrorBody {
  code?: string;
  message?: string;
  details?: unknown;
}

export async function parseErrorResponse(response: Response): Promise<BackendError> {
  const retryAfter = response.headers.get("retry-after");
  let code = `http_${response.status}`;
  let message = response.statusText || `HTTP ${response.status}`;
  try {
    const body = (await response.json()) as AuthErrorBody;
    if (typeof body.code === "string" && body.code.length > 0) code = body.code;
    if (typeof body.message === "string" && body.message.length > 0) message = body.message;
  } catch {
    // Non-JSON error body; keep status summary only.
  }
  if (retryAfter && code === "github_rate_limited") {
    message = `${message} (retry after ${retryAfter}s)`;
  }
  return new BackendError(code, message);
}

type LockMode = "shared" | "exclusive";

async function withAuthLock<T>(
  lockName: string,
  mode: LockMode,
  fn: () => Promise<T>,
): Promise<T> {
  if (typeof navigator !== "undefined" && navigator.locks?.request) {
    return navigator.locks.request(lockName, { mode }, fn);
  }
  return fn();
}

export class AuthCoordinator {
  readonly instanceId: string;
  readonly lockName: string;
  private cachedSession: HostedSession = { user: null };
  private readonly listeners = new Set<(session: HostedSession) => void>();

  constructor(instanceId: string) {
    this.instanceId = instanceId;
    this.lockName = `teff-auth:${instanceId}`;
  }

  get session(): HostedSession {
    return this.cachedSession;
  }

  onSessionChanged(listener: (session: HostedSession) => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  private setSession(next: HostedSession): HostedSession {
    this.cachedSession = next;
    for (const listener of this.listeners) listener(next);
    return next;
  }

  private async readSessionUnlocked(): Promise<HostedSession> {
    const response = await fetch("/api/session", {
      method: "GET",
      credentials: "same-origin",
      cache: "no-store",
    });
    if (!response.ok) {
      throw await parseErrorResponse(response);
    }
    const data = (await response.json()) as HostedSession;
    return this.setSession(data);
  }

  async loadSession(): Promise<HostedSession> {
    return withAuthLock(this.lockName, "shared", () => this.readSessionUnlocked());
  }

  async startAuth(): Promise<string> {
    return withAuthLock(this.lockName, "exclusive", async () => {
      const response = await fetch("/api/auth/start", {
        method: "POST",
        credentials: "same-origin",
        cache: "no-store",
        headers: {
          "x-teff-client": "browser",
        },
      });
      if (!response.ok) throw await parseErrorResponse(response);
      const data = (await response.json()) as { authorize_url: string };
      return data.authorize_url;
    });
  }

  /**
   * Completes the OAuth callback under the exclusive auth lock.
   * Strips `code` and `state` from the URL bar before issuing the request.
   */
  async completeCallbackFromLocation(): Promise<HostedSession | null> {
    if (typeof window === "undefined") return null;
    const url = new URL(window.location.href);
    if (url.pathname !== "/auth/github/callback") return null;
    const code = url.searchParams.get("code");
    const state = url.searchParams.get("state");
    // Remove code and state from the address bar before further work.
    window.history.replaceState({}, document.title, "/");
    if (!code || !state) {
      throw new BackendError("auth_required", "OAuth callback missing code or state");
    }
    return withAuthLock(this.lockName, "exclusive", async () => {
      const response = await fetch("/api/auth/complete", {
        method: "POST",
        credentials: "same-origin",
        cache: "no-store",
        headers: {
          "content-type": "application/json",
          "x-teff-client": "browser",
        },
        body: JSON.stringify({ code, state }),
      });
      if (!response.ok) throw await parseErrorResponse(response);
      const session = (await response.json()) as HostedSession;
      return this.setSession(session);
    });
  }

  private needsRefresh(session: HostedSession): boolean {
    if (!session.user) return false;
    if (session.refresh_required) return true;
    const now = Math.floor(Date.now() / 1000);
    return (
      typeof session.access_expires_at === "number" &&
      session.access_expires_at <= now + REFRESH_WINDOW_SECS
    );
  }

  private async refreshUnlocked(): Promise<HostedSession> {
    // Re-read /api/session under the exclusive lock; another tab may have refreshed.
    const latest = await this.readSessionUnlocked();
    if (!latest.user || !latest.csrf_token) {
      throw new BackendError("auth_required", "sign-in required");
    }
    if (!this.needsRefresh(latest)) {
      return latest;
    }
    const response = await fetch("/api/auth/refresh", {
      method: "POST",
      credentials: "same-origin",
      cache: "no-store",
      headers: {
        "x-csrf-token": latest.csrf_token,
        "x-teff-expected-user": latest.user.id,
      },
    });
    if (!response.ok) {
      if (response.status === 401) {
        this.setSession({ user: null });
      }
      throw await parseErrorResponse(response);
    }
    const refreshed = (await response.json()) as HostedSession;
    return this.setSession(refreshed);
  }

  async ensureFreshSession(): Promise<HostedSession> {
    const current = await this.loadSession();
    if (!current.user) {
      throw new BackendError("auth_required", "sign-in required");
    }
    if (!this.needsRefresh(current)) {
      return current;
    }
    return withAuthLock(this.lockName, "exclusive", () => this.refreshUnlocked());
  }

  /**
   * Executes one protected proxy request under a SHARED lock.
   * Refreshes first under an EXCLUSIVE lock if needed, never upgrading from shared.
   * Never automatically repeats a request after denial or timeout.
   */
  async withProtectedRequest<T>(
    expectedUserId: string,
    executor: (session: HostedSession) => Promise<T>,
  ): Promise<T> {
    if (this.needsRefresh(this.cachedSession)) {
      await withAuthLock(this.lockName, "exclusive", () => this.refreshUnlocked());
    }
    return withAuthLock(this.lockName, "shared", async () => {
      const session = this.cachedSession;
      if (!session.user || !session.csrf_token) {
        throw new BackendError("auth_required", "sign-in required");
      }
      if (session.user.id !== expectedUserId) {
        throw new BackendError(
          "session_changed",
          "active browser session belongs to a different GitHub account",
        );
      }
      return executor(session);
    });
  }

  /**
   * Local browser sign-out only. Does not revoke GitHub authorization or
   * delete browser drafts. Throws if the proxy is unreachable.
   */
  async logout(): Promise<{ signed_out: boolean; github_revoked: false }> {
    return withAuthLock(this.lockName, "exclusive", async () => {
      const current = await this.readSessionUnlocked().catch(() => this.cachedSession);
      const headers: Record<string, string> = {
        "x-teff-client": "browser",
      };
      if (current.user && current.csrf_token) {
        headers["x-csrf-token"] = current.csrf_token;
        headers["x-teff-expected-user"] = current.user.id;
      }
      const response = await fetch("/api/logout", {
        method: "POST",
        credentials: "same-origin",
        cache: "no-store",
        headers,
      });
      if (!response.ok) {
        throw await parseErrorResponse(response);
      }
      this.setSession({ user: null });
      return { signed_out: true, github_revoked: false };
    });
  }

  /**
   * Disconnects this GitHub App across all devices. Refreshes under the
   * exclusive lock if the access token expired before calling /api/disconnect.
   */
  async disconnect(confirmAllDevices: boolean): Promise<{ disconnected: boolean; github_revoked: true }> {
    if (!confirmAllDevices) {
      throw new BackendError("invalid_input", "explicit confirmation is required");
    }
    return withAuthLock(this.lockName, "exclusive", async () => {
      let current = await this.readSessionUnlocked();
      if (!current.user || !current.csrf_token) {
        throw new BackendError("auth_required", "sign-in required");
      }
      if (this.needsRefresh(current)) {
        current = await this.refreshUnlocked();
      }
      const response = await fetch("/api/disconnect", {
        method: "POST",
        credentials: "same-origin",
        cache: "no-store",
        headers: {
          "content-type": "application/json",
          "x-csrf-token": current.csrf_token!,
          "x-teff-expected-user": current.user!.id,
        },
        body: JSON.stringify({ confirm_all_devices: true }),
      });
      if (!response.ok) {
        throw await parseErrorResponse(response);
      }
      this.setSession({ user: null });
      return { disconnected: true, github_revoked: true };
    });
  }
}
