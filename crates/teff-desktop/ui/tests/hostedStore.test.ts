import { describe, expect, it, vi } from "vitest";
import { createDemoBackend } from "../src/api/demoBackend";
import { BackendError, type HostedBackend, type HostedWorkspaceBackend } from "../src/api/backend";
import type { HostedTreeEntry, WorkspaceRecord } from "../src/api/hostedTypes";
import { TeffStore } from "../src/state/appStore.svelte";

function makeWorkspaceRecord(): WorkspaceRecord {
  return {
    workspace_id: "ws-1",
    instance_id: "inst-1",
    user_id: "4242",
    repository_id: "R_1",
    repository_full_name: "nilp0inter/teff",
    owner: "nilp0inter",
    name: "teff",
    ref_id: "REF_1",
    ref_name: "refs/heads/main",
    base_head_oid: "a".repeat(40),
    base_tree_oid: "b".repeat(40),
    draft_revision: 0,
    busy_publication_id: null,
    pull_request: null,
    imported_from_other_owner: false,
    created_at: 1,
    updated_at: 1,
  };
}

function makeFakeHostedWorkspace(
  trees: Record<string, HostedTreeEntry[]>,
  localDocs: string[] = [],
) {
  const ws = makeWorkspaceRecord();
  const listTree = vi.fn(async (dirPath = "") => trees[dirPath] ?? []);
  const workspaceBackend: HostedWorkspaceBackend = {
    workspace: ws,
    writerId: "writer-1",
    refreshWorkspaceRecord: vi.fn(async () => ws),
    listLocalDocs: vi.fn(async () => localDocs),
    listChangedPaths: vi.fn(async () => []),
    openDocument: vi.fn(async () => {
      throw new Error("not used");
    }),
    reloadDocument: vi.fn(async () => {
      throw new Error("not used");
    }),
    addComment: vi.fn(async () => {
      throw new Error("not used");
    }),
    reply: vi.fn(async () => {
      throw new Error("not used");
    }),
    reopen: vi.fn(async () => {
      throw new Error("not used");
    }),
    resolve: vi.fn(async () => {
      throw new Error("not used");
    }),
    suggest: vi.fn(async () => {
      throw new Error("not used");
    }),
    addSuggestion: vi.fn(async () => {
      throw new Error("not used");
    }),
    reattach: vi.fn(async () => {
      throw new Error("not used");
    }),
    decide: vi.fn(async () => {
      throw new Error("not used");
    }),
    applyAccepted: vi.fn(async () => {
      throw new Error("not used");
    }),
    review: vi.fn(async () => {
      throw new Error("not used");
    }),
    directEdit: vi.fn(async () => {
      throw new Error("not used");
    }),
    recoverDocument: vi.fn(async () => {
      throw new Error("not used");
    }),
    createDocument: vi.fn(async () => {
      throw new Error("not used");
    }),
    renameDocument: vi.fn(async () => {
      throw new Error("not used");
    }),
    listTree,
    history: vi.fn(async () => {
      throw new Error("not used");
    }),
    fetchAssetBlob: vi.fn(async () => null),
    reconcile: vi.fn(async () => {
      throw new Error("not used");
    }),
    applyReconciliation: vi.fn(async () => ws),
    getReconciliation: vi.fn(async () => null),
    listPublications: vi.fn(async () => []),
    publish: vi.fn(async () => {
      throw new Error("not used");
    }),
    recoverPublication: vi.fn(async () => {
      throw new Error("not used");
    }),
    exportBundle: vi.fn(async () => {
      throw new Error("not used");
    }),
    downloadRawMarkdown: vi.fn(async () => {}),
    checkRemoteHead: vi.fn(async () => ({
      changed: false,
      head_oid: ws.base_head_oid,
    })),
    saveJournalDraft: vi.fn(async () => {}),
    getPersistenceStatus: vi.fn(async () => ({
      supported: true,
      persisted: false,
      last_error: null,
    })),
    getRawDocumentBytes: vi.fn(async () => null),
    commitRecoveryBody: vi.fn(async () => {
      throw new Error("not used");
    }),
  };
  return { ws, workspaceBackend, listTree };
}

function treeEntry(
  path: string,
  kind: HostedTreeEntry["kind"],
): HostedTreeEntry {
  const parts = path.split("/");
  return {
    name: parts[parts.length - 1] ?? path,
    path,
    kind,
    mode: kind === "dir" ? "040000" : "100644",
    oid: "c".repeat(40),
    size: kind === "dir" ? null : 10,
  };
}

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

  it("lazily loads nested hosted directories, caches expansions, and preserves tree order", async () => {
    const { ws, workspaceBackend, listTree } = makeFakeHostedWorkspace(
      {
        "": [
          treeEntry("docs", "dir"),
          treeEntry("docs-old.md", "file"),
          treeEntry("README.md", "file"),
          treeEntry("src", "dir"),
        ],
        docs: [
          treeEntry("docs/guides", "dir"),
          treeEntry("docs/self-hosting.md", "file"),
          treeEntry("docs/diagram.png", "file"),
        ],
        "docs/guides": [treeEntry("docs/guides/setup.md", "file")],
        src: [treeEntry("src/main.rs", "file")],
      },
      ["notes/draft.md"],
    );
    const hb = makeFakeHostedBackend();
    hb.bindWorkspace = () => workspaceBackend;
    const store = new TeffStore(hb);
    store.hostedUser = { id: "4242", node_id: "U_4242", login: "octocat", actor: "github:4242" };
    // Avoid opening remote document content during this tree-only test.
    store.openDocument = vi.fn(async () => true);

    await store.selectHostedWorkspace(ws);

    expect(listTree).toHaveBeenCalledTimes(2);
    expect(listTree).toHaveBeenCalledWith("");
    expect(listTree).toHaveBeenCalledWith("notes");
    expect(store.isHostedDirExpanded("docs")).toBe(false);
    expect(store.isHostedDirExpanded("notes")).toBe(true);
    expect(store.workspace?.entries.map((e) => e.relative_path)).toEqual([
      "docs",
      "docs-old.md",
      "notes",
      "notes/draft.md",
      "README.md",
      "src",
    ]);

    // First expand fetches children and expands the folder.
    await store.toggleHostedDir("docs");
    expect(listTree).toHaveBeenCalledWith("docs");
    expect(store.isHostedDirExpanded("docs")).toBe(true);
    expect(store.isHostedDirExpanded("docs/guides")).toBe(false);
    expect(store.workspace?.entries.map((e) => e.relative_path)).toEqual([
      "docs",
      "docs/guides",
      "docs/self-hosting.md",
      "docs-old.md",
      "notes",
      "notes/draft.md",
      "README.md",
      "src",
    ]);

    // Collapse + re-expand uses cache without re-fetching.
    await store.toggleHostedDir("docs");
    expect(store.isHostedDirExpanded("docs")).toBe(false);
    await store.toggleHostedDir("docs");
    expect(store.isHostedDirExpanded("docs")).toBe(true);
    expect(listTree).toHaveBeenCalledTimes(3);

    // Expanding nested dir fetches it and keeps it nested under docs/guides.
    await store.toggleHostedDir("docs/guides");
    expect(listTree).toHaveBeenCalledWith("docs/guides");
    expect(store.workspace?.entries.map((e) => e.relative_path)).toEqual([
      "docs",
      "docs/guides",
      "docs/guides/setup.md",
      "docs/self-hosting.md",
      "docs-old.md",
      "notes",
      "notes/draft.md",
      "README.md",
      "src",
    ]);

    // Refresh re-fetches root and already-loaded dirs without losing expanded state.
    await store.refreshHostedTree();
    expect(listTree).toHaveBeenCalledTimes(8);
    expect(store.isHostedDirExpanded("docs")).toBe(true);
    expect(store.workspace?.entries.map((e) => e.relative_path)).toContain("docs/guides/setup.md");

    // Non-Markdown directory still marks itself loaded/expanded without re-fetching.
    await store.toggleHostedDir("src");
    expect(listTree).toHaveBeenCalledWith("src");
    expect(store.isHostedDirExpanded("src")).toBe(true);
    expect(store.workspace?.entries.map((e) => e.relative_path)).not.toContain("src/main.rs");
  });

  it("exposes statusActivity while fetching root tree and expanding folders", async () => {
    let resolveRoot!: (entries: HostedTreeEntry[]) => void;
    let resolveDocs!: (entries: HostedTreeEntry[]) => void;
    const { ws, workspaceBackend } = makeFakeHostedWorkspace({});
    workspaceBackend.listTree = vi.fn((dirPath = "") => {
      if (dirPath === "") {
        return new Promise<HostedTreeEntry[]>((resolve) => {
          resolveRoot = resolve;
        });
      }
      return new Promise<HostedTreeEntry[]>((resolve) => {
        resolveDocs = resolve;
      });
    });

    const hb = makeFakeHostedBackend();
    hb.bindWorkspace = () => workspaceBackend;
    const store = new TeffStore(hb);
    store.hostedUser = { id: "4242", node_id: "U_4242", login: "octocat", actor: "github:4242" };
    store.openDocument = vi.fn(async () => true);

    expect(store.statusActivity).toBe("");

    const selecting = store.selectHostedWorkspace(ws);
    await vi.waitFor(() => {
      expect(store.hostedTreeLoading).toBe(true);
    });
    expect(store.statusActivity).toBe("Fetching files from GitHub...");
    resolveRoot([treeEntry("docs", "dir")]);
    await selecting;
    expect(store.statusActivity).toBe("");

    const expanding = store.toggleHostedDir("docs");
    await vi.waitFor(() => {
      expect(store.isHostedDirLoading("docs")).toBe(true);
    });
    expect(store.statusActivity).toBe("Loading docs/...");
    resolveDocs([treeEntry("docs/a.md", "file")]);
    await expanding;
    expect(store.statusActivity).toBe("");
  });

  it("fetches auto-expanded remote parent folders for local drafts on reload and ignores missing local-only folders", async () => {
    const { ws, workspaceBackend } = makeFakeHostedWorkspace(
      {
        "": [treeEntry("docs", "dir"), treeEntry("README.md", "file")],
        docs: [
          treeEntry("docs/architecture.md", "file"),
          treeEntry("docs/self-hosting.md", "file"),
        ],
      },
      ["docs/self-hosting.md", "local-only/draft.md"],
    );
    const listTree = vi.fn(async (dirPath = "") => {
      if (dirPath === "local-only") {
        throw new BackendError("not_found", "directory not found");
      }
      if (dirPath === "") return [treeEntry("docs", "dir"), treeEntry("README.md", "file")];
      if (dirPath === "docs") {
        return [
          treeEntry("docs/architecture.md", "file"),
          treeEntry("docs/self-hosting.md", "file"),
        ];
      }
      return [];
    });
    workspaceBackend.listTree = listTree;

    const hb = makeFakeHostedBackend();
    hb.bindWorkspace = () => workspaceBackend;
    const store = new TeffStore(hb);
    store.hostedUser = { id: "4242", node_id: "U_4242", login: "octocat", actor: "github:4242" };
    store.openDocument = vi.fn(async () => true);

    await store.selectHostedWorkspace(ws);

    expect(listTree).toHaveBeenCalledWith("");
    expect(listTree).toHaveBeenCalledWith("docs");
    expect(store.isHostedDirExpanded("docs")).toBe(true);
    expect(store.workspace?.entries.map((e) => e.relative_path)).toEqual([
      "docs",
      "docs/architecture.md",
      "docs/self-hosting.md",
      "local-only",
      "local-only/draft.md",
      "README.md",
    ]);
    expect(store.toasts.filter((t) => t.kind === "error")).toHaveLength(0);
  });
});
