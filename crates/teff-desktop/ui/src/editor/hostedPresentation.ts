// Hosted presentation policy for both editor surfaces (`TeffEditor` and
// `ReviewPreview.svelte`). Keeps stored Markdown and source-byte mapping
// unchanged while enforcing:
// - `safeReviewLink` on rendering, paste, and toolbar links
// - External images, HTML, and SVG remain inert placeholders
// - Repository-relative images resolve against the document directory and
//   pinned commit through checked Blob URLs, revoked on context change
// - Internal Markdown links navigate inside the workspace
// - Other relative links open the corresponding GitHub file
// - External links use `noopener noreferrer`

import { safeReviewLink } from "./reviewMarkdown";

export interface HostedPresentationPolicy {
  readonly mode: "hosted";
  readonly repositoryFullName: string;
  readonly refName: string;
  readonly documentPath: string;
  /** Resolve a repository-relative image path to a checked Blob URL, or null if blocked. */
  resolveImage(relativePath: string): Promise<string | null>;
  /** Navigate to a workspace Markdown path. */
  navigateDocument(relativePath: string): void;
  /** Revoke all created Blob URLs (called on context change / destroy). */
  dispose(): void;
}

export function sanitizeLinkHref(raw: string | null | undefined): string | null {
  if (!raw) return null;
  return safeReviewLink(raw);
}

export function isExternalUrl(href: string): boolean {
  return /^(https?|mailto):/i.test(href.trim());
}

/**
 * Resolves a relative link or image path against the current document's
 * directory inside the repository. Returns null for traversal (`..` escaping
 * root), absolute paths, backslashes, or control characters.
 */
export function resolveRepoRelativePath(documentPath: string, rawTarget: string): string | null {
  const trimmed = rawTarget.trim();
  if (!trimmed || trimmed.includes("\\")) return null;
  if (/[\u0000-\u001f\u007f]/.test(trimmed)) return null;
  if (/^[a-z][a-z0-9+.-]*:/i.test(trimmed)) return null;
  if (trimmed.startsWith("//")) return null;

  const withoutQuery = trimmed.split("#")[0]?.split("?")[0] ?? "";
  if (!withoutQuery) return null;

  const baseSegments = withoutQuery.startsWith("/")
    ? []
    : documentPath.split("/").slice(0, -1);
  const relSegments = withoutQuery.replace(/^\/+/, "").split("/");
  const out = [...baseSegments];
  for (const seg of relSegments) {
    if (!seg || seg === ".") continue;
    if (seg === "..") {
      if (out.length === 0) return null;
      out.pop();
      continue;
    }
    out.push(seg);
  }
  return out.length > 0 ? out.join("/") : null;
}

export function isMarkdownRelativePath(path: string): boolean {
  const lower = path.toLowerCase();
  return lower.endsWith(".md") || lower.endsWith(".markdown");
}

export function isAllowedImageExtension(path: string): boolean {
  const lower = path.toLowerCase();
  return (
    lower.endsWith(".png") ||
    lower.endsWith(".jpg") ||
    lower.endsWith(".jpeg") ||
    lower.endsWith(".gif") ||
    lower.endsWith(".webp") ||
    lower.endsWith(".avif")
  );
}

export function githubBlobUrl(
  repositoryFullName: string,
  refName: string,
  repoPath: string,
): string {
  const encodedPath = repoPath.split("/").map(encodeURIComponent).join("/");
  return `https://github.com/${repositoryFullName}/blob/${encodeURIComponent(refName)}/${encodedPath}`;
}

export interface LinkClassification {
  kind: "blocked" | "fragment" | "workspace_doc" | "github_file" | "external";
  href: string | null;
  targetPath?: string;
}

export function classifyHostedLink(
  rawHref: string,
  repositoryFullName: string,
  refName: string,
  documentPath: string,
): LinkClassification {
  const safe = sanitizeLinkHref(rawHref);
  if (!safe) return { kind: "blocked", href: null };
  if (safe.startsWith("#")) return { kind: "fragment", href: safe };
  if (isExternalUrl(safe)) return { kind: "external", href: safe };
  const resolved = resolveRepoRelativePath(documentPath, safe);
  if (!resolved) return { kind: "blocked", href: null };
  if (isMarkdownRelativePath(resolved)) {
    return { kind: "workspace_doc", href: safe, targetPath: resolved };
  }
  return {
    kind: "github_file",
    href: githubBlobUrl(repositoryFullName, refName, resolved),
    targetPath: resolved,
  };
}

/**
 * Applies hosted link and image policies to a rendered ProseMirror container
 * (used by both `DocumentCanvas` and `ReviewPreview.svelte`).
 * Images with external URLs, SVG, or disallowed paths stay inert placeholders.
 */
export function applyHostedPresentationToElement(
  container: HTMLElement,
  policy: HostedPresentationPolicy,
): () => void {
  let cancelled = false;

  // Sanitize links.
  const links = container.querySelectorAll<HTMLAnchorElement>("a[href]");
  for (const anchor of links) {
    const raw = anchor.getAttribute("href") ?? "";
    const result = classifyHostedLink(
      raw,
      policy.repositoryFullName,
      policy.refName,
      policy.documentPath,
    );
    if (result.kind === "blocked") {
      anchor.removeAttribute("href");
      anchor.classList.add("teff-review-link-blocked");
      continue;
    }
    if (result.kind === "external" || result.kind === "github_file") {
      if (result.href) anchor.setAttribute("href", result.href);
      anchor.setAttribute("rel", "noopener noreferrer");
      anchor.setAttribute("target", "_blank");
      continue;
    }
    if (result.kind === "workspace_doc" && result.targetPath) {
      const target = result.targetPath;
      anchor.onclick = (event) => {
        event.preventDefault();
        policy.navigateDocument(target);
      };
    }
  }

  // Replace unsafe images with inert placeholders; load allowed repo images via Blob URLs.
  const images = container.querySelectorAll<HTMLImageElement>("img");
  for (const img of images) {
    const rawSrc = img.getAttribute("data-teff-src") ?? img.getAttribute("src") ?? "";
    img.setAttribute("data-teff-src", rawSrc);
    const resolved = resolveRepoRelativePath(policy.documentPath, rawSrc);
    if (!resolved || !isAllowedImageExtension(resolved)) {
      const placeholder = document.createElement("span");
      placeholder.className = "teff-review-image";
      placeholder.setAttribute("role", "img");
      const alt = img.getAttribute("alt")?.trim() || "blocked image";
      placeholder.setAttribute("aria-label", alt);
      placeholder.textContent = `[Image: ${alt}]`;
      img.replaceWith(placeholder);
      continue;
    }
    img.removeAttribute("src");
    void policy.resolveImage(resolved).then((blobUrl) => {
      if (cancelled || !img.isConnected) return;
      if (blobUrl) {
        img.setAttribute("src", blobUrl);
      } else {
        const placeholder = document.createElement("span");
        placeholder.className = "teff-review-image";
        placeholder.textContent = `[Image: ${img.getAttribute("alt")?.trim() || resolved}]`;
        img.replaceWith(placeholder);
      }
    });
  }

  return () => {
    cancelled = true;
  };
}

/**
 * Helper that builds a `HostedPresentationPolicy` with automatic Blob URL
 * caching and revocation when disposed.
 */
export function createHostedPresentationPolicy(options: {
  repositoryFullName: string;
  refName: string;
  documentPath: string;
  fetchAssetBlob: (repoPath: string) => Promise<Blob | null>;
  navigateDocument: (repoPath: string) => void;
}): HostedPresentationPolicy {
  const objectUrls = new Map<string, string>();
  let disposed = false;

  return {
    mode: "hosted",
    repositoryFullName: options.repositoryFullName,
    refName: options.refName,
    documentPath: options.documentPath,
    async resolveImage(relativePath) {
      if (disposed) return null;
      const resolved = resolveRepoRelativePath(options.documentPath, relativePath);
      if (!resolved || !isAllowedImageExtension(resolved)) return null;
      const existing = objectUrls.get(resolved);
      if (existing) return existing;
      const blob = await options.fetchAssetBlob(resolved);
      if (!blob || disposed) return null;
      if (!/^image\/(png|jpeg|gif|webp|avif)$/i.test(blob.type)) return null;
      const url = URL.createObjectURL(blob);
      objectUrls.set(resolved, url);
      return url;
    },
    navigateDocument(relativePath) {
      options.navigateDocument(relativePath);
    },
    dispose() {
      disposed = true;
      for (const url of objectUrls.values()) {
        URL.revokeObjectURL(url);
      }
      objectUrls.clear();
    },
  };
}
