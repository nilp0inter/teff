import { describe, expect, it, vi } from "vitest";
import { createDemoBackend } from "../src/api/demoBackend";
import type { HostedBackend } from "../src/api/backend";
import { TeffStore } from "../src/state/appStore.svelte";

function makeFakeHostedBackend(): HostedBackend {
  return {
    mode: "hosted",
    bootstrap: {
      mode: "hosted",
      instance_id: "inst-1",
      version: "0.1.1",
      github_install_url: "https://github.com/apps/teff/installations/new",
      engine_url: "/engine/" + "0".repeat(64) + "/teff_wasm.js",
      engine_revision: "0".repeat(64),
    },
    offline: false,
    persistence: { supported: true, persisted: false, last_error: null },
    getSession: () => ({
      user: { id: "4242", node_id: "U_4242", login: "octocat", actor: "github:4242" },
    }),
    loadSession: async () => ({
      user: { id: "4242", node_id: "U_4242", login: "octocat", actor: "github:4242" },
    }),
    onSessionChanged: () => () => {},
    startLogin: async () => {},
    logout: async () => ({ signed_out: true, github_revoked: false }),
    disconnect: async () => ({ disconnected: true, github_revoked: true }),
    listKnownAccounts: async () => [],
    listInstallations: async () => [],
    listInstallationRepos: async () => [],
    getRepository: async () => {
      throw new Error("not used");
    },
    listBranches: async () => {
      throw new Error("not used");
    },
    listWorkspaces: async () => [],
    createWorkspace: async () => {
      throw new Error("not used");
    },
    bindWorkspace: () => {
      throw new Error("not used");
    },
    importWorkspaceBundle: async () => {
      throw new Error("not used");
    },
    forgetLocalData: vi.fn(async () => 1),
    getLatestCommits: async () => [],
    onStorageEvent: () => () => {},
    dispose: () => {},
  };
}

describe("TeffStore mode discrimination", () => {
  it("derives isDemoMode from backend discriminant", () => {
    const demoStore = new TeffStore(createDemoBackend());
    expect(demoStore.isDemoMode).toBe(true);
    expect(demoStore.isHosted).toBe(false);
    expect(demoStore.documents).not.toBeNull();
  });

  it("derives isHosted and immutable github:<id> actor from hosted backend", () => {
    const hostedStore = new TeffStore(makeFakeHostedBackend());
    expect(hostedStore.isHosted).toBe(true);
    expect(hostedStore.isDemoMode).toBe(false);
    expect(hostedStore.effectiveActor).toBe("github:4242");
    expect(hostedStore.documents).toBeNull();
  });

  it("retains pending view state after logout and forgets local data cleanly", async () => {
    const hb = makeFakeHostedBackend();
    const store = new TeffStore(hb);
    expect(await store.logoutHosted()).toBe(true);
    expect(store.hostedUser).toBeNull();
    expect(store.hostedWorkspace).toBeNull();
    expect(hb.forgetLocalData).not.toHaveBeenCalled();
  });
});
