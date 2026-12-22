// Typed client for the stateless Teff GitHub proxy (`POST /api/github`).
// Uses standard padded base64 for GitHub commit file additions and blob bytes.
// Never sends arbitrary URLs, GraphQL text, or Authorization headers.

import { AuthCoordinator, parseErrorResponse } from "./authCoordinator";
import { BackendError } from "./backend";
import type {
  HostedAssetResult,
  HostedBootstrap,
  HostedBranch,
  HostedDocumentResult,
  HostedHistoryResult,
  HostedInstallation,
  HostedPullRequestItem,
  HostedRefResult,
  HostedRepository,
  HostedRestCommitResult,
  HostedTreeEntry,
} from "./hostedTypes";

export function bytesToBase64(bytes: Uint8Array): string {
  let binary = "";
  const chunkSize = 0x8000;
  for (let i = 0; i < bytes.length; i += chunkSize) {
    const slice = bytes.subarray(i, i + chunkSize);
    binary += String.fromCharCode(...slice);
  }
  return btoa(binary);
}

export function base64ToBytes(encoded: string): Uint8Array {
  const cleaned = encoded.replace(/\s+/g, "");
  const binary = atob(cleaned);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i += 1) {
    bytes[i] = binary.charCodeAt(i);
  }
  return bytes;
}

export async function fetchBootstrap(): Promise<HostedBootstrap> {
  const response = await fetch("/api/bootstrap", {
    method: "GET",
    credentials: "same-origin",
    cache: "no-store",
  });
  if (!response.ok) {
    throw await parseErrorResponse(response);
  }
  const data = (await response.json()) as HostedBootstrap;
  if (
    data.mode !== "hosted" ||
    !data.instance_id ||
    !data.engine_url ||
    !data.engine_url.startsWith("/engine/")
  ) {
    throw new BackendError("invalid_bootstrap", "server returned invalid bootstrap metadata");
  }
  return data;
}

export class GitHubProxyClient {
  constructor(private readonly auth: AuthCoordinator) {}

  private async call<T>(expectedUserId: string, payload: Record<string, unknown>): Promise<T> {
    return this.auth.withProtectedRequest(expectedUserId, async (session) => {
      const response = await fetch("/api/github", {
        method: "POST",
        credentials: "same-origin",
        cache: "no-store",
        headers: {
          "content-type": "application/json",
          "x-csrf-token": session.csrf_token!,
          "x-teff-expected-user": expectedUserId,
        },
        body: JSON.stringify(payload),
      });
      if (!response.ok) {
        throw await parseErrorResponse(response);
      }
      return (await response.json()) as T;
    });
  }

  async installations(
    expectedUserId: string,
    page = 1,
    perPage = 50,
  ): Promise<{ total_count: number; installations: HostedInstallation[] }> {
    return this.call(expectedUserId, { op: "installations", page, per_page: perPage });
  }

  async repositories(
    expectedUserId: string,
    installationId: number,
    page = 1,
    perPage = 50,
  ): Promise<{ total_count: number; repositories: { node_id: string; name: string; full_name: string; owner: { login: string }; default_branch: string; archived: boolean; disabled: boolean }[] }> {
    return this.call(expectedUserId, {
      op: "repositories",
      installation_id: installationId,
      page,
      per_page: perPage,
    });
  }

  async repository(
    expectedUserId: string,
    target: { repository_id: string } | { owner: string; name: string },
  ): Promise<HostedRepository> {
    return this.call(expectedUserId, { op: "repository", ...target });
  }

  async branches(
    expectedUserId: string,
    repositoryId: string,
    page = 1,
    perPage = 50,
  ): Promise<{ repository: HostedRepository; branches: HostedBranch[]; has_next_page: boolean }> {
    return this.call(expectedUserId, {
      op: "branches",
      repository_id: repositoryId,
      page,
      per_page: perPage,
    });
  }

  async tree(
    expectedUserId: string,
    repositoryId: string,
    commitOid: string,
    path = "",
  ): Promise<{ repository_id: string; commit_oid: string; path: string; tree_oid: string; entries: HostedTreeEntry[] }> {
    return this.call(expectedUserId, {
      op: "tree",
      repository_id: repositoryId,
      commit_oid: commitOid,
      path,
    });
  }

  async document(
    expectedUserId: string,
    repositoryId: string,
    commitOid: string,
    path: string,
  ): Promise<HostedDocumentResult> {
    return this.call(expectedUserId, {
      op: "document",
      repository_id: repositoryId,
      commit_oid: commitOid,
      path,
    });
  }

  async asset(
    expectedUserId: string,
    repositoryId: string,
    commitOid: string,
    path: string,
  ): Promise<HostedAssetResult> {
    return this.call(expectedUserId, {
      op: "asset",
      repository_id: repositoryId,
      commit_oid: commitOid,
      path,
    });
  }

  async history(
    expectedUserId: string,
    repositoryId: string,
    refName: string,
    options?: { path?: string; limit?: number; cursor?: string },
  ): Promise<HostedHistoryResult> {
    return this.call(expectedUserId, {
      op: "history",
      repository_id: repositoryId,
      ref_name: refName,
      path: options?.path,
      limit: options?.limit,
      cursor: options?.cursor,
    });
  }

  async ref(
    expectedUserId: string,
    repositoryId: string,
    refName: string,
  ): Promise<HostedRefResult> {
    return this.call(expectedUserId, {
      op: "ref",
      repository_id: repositoryId,
      ref_name: refName,
    });
  }

  async compare(
    expectedUserId: string,
    repositoryId: string,
    baseOid: string,
    headOid: string,
  ): Promise<Record<string, unknown>> {
    return this.call(expectedUserId, {
      op: "compare",
      repository_id: repositoryId,
      base_oid: baseOid,
      head_oid: headOid,
    });
  }

  async commit(
    expectedUserId: string,
    repositoryId: string,
    commitOid: string,
    includeTree = false,
  ): Promise<HostedRestCommitResult> {
    return this.call(expectedUserId, {
      op: "commit",
      repository_id: repositoryId,
      commit_oid: commitOid,
      include_tree: includeTree,
    });
  }

  async pullRequests(
    expectedUserId: string,
    repositoryId: string,
    options?: { head_ref?: string; base_ref?: string; state?: "open" | "closed" | "all"; page?: number; per_page?: number },
  ): Promise<{ repository_id: string; pull_requests: HostedPullRequestItem[] }> {
    return this.call(expectedUserId, {
      op: "pull_requests",
      repository_id: repositoryId,
      head_ref: options?.head_ref,
      base_ref: options?.base_ref,
      state: options?.state ?? "all",
      page: options?.page ?? 1,
      per_page: options?.per_page ?? 50,
    });
  }

  async createRef(
    expectedUserId: string,
    repositoryId: string,
    expectedParentOid: string,
    target: { publication_id: string } | { ref_name: string },
  ): Promise<{ repository_id: string; ref_id: string; name: string; head_oid: string }> {
    return this.call(expectedUserId, {
      op: "create_ref",
      repository_id: repositoryId,
      expected_parent_oid: expectedParentOid,
      ...target,
    });
  }

  async createCommit(
    expectedUserId: string,
    input: {
      repository_id: string;
      ref_id: string;
      expected_head_oid: string;
      headline: string;
      body?: string;
      additions: { path: string; bytes: Uint8Array }[];
      deletions: { path: string }[];
    },
  ): Promise<{ repository_id: string; commit_oid: string; url: string }> {
    return this.call(expectedUserId, {
      op: "create_commit",
      repository_id: input.repository_id,
      ref_id: input.ref_id,
      expected_head_oid: input.expected_head_oid,
      headline: input.headline,
      body: input.body ?? "",
      additions: input.additions.map((a) => ({
        path: a.path,
        contents_base64: bytesToBase64(a.bytes),
      })),
      deletions: input.deletions,
    });
  }

  async createPullRequest(
    expectedUserId: string,
    input: {
      repository_id: string;
      base_ref_name: string;
      head_ref_name: string;
      title: string;
      body: string;
    },
  ): Promise<{
    repository_id: string;
    pull_request_id: string;
    number: number;
    url: string;
    state: "OPEN" | "CLOSED" | "MERGED";
  }> {
    return this.call(expectedUserId, {
      op: "create_pull_request",
      ...input,
    });
  }
}
