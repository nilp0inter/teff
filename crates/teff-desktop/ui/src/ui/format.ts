import type { SpanView } from "../api/types";
import { decodeUtf8, encodeUtf8, type ByteRange } from "../editor/offsets";

export function shortId(value: string, length = 8): string {
  if (value.length <= length) return value;
  return `${value.slice(0, length)}...`;
}

export function shortHash(value: string | null): string {
  if (value === null || value.length === 0) return "none";
  return shortId(value, 12);
}

export function formatSpan(span: SpanView | null): string {
  if (span === null) return "no span";
  return `raw ${span.start}-${span.end}`;
}

export function formatRange(range: ByteRange): string {
  return `body bytes ${range.start}-${range.end}`;
}

export function fragmentText(body: string, range: ByteRange): string {
  try {
    const bytes = encodeUtf8(body);
    if (range.end > bytes.length || range.start > range.end) return "";
    return decodeUtf8(bytes.slice(range.start, range.end));
  } catch {
    return "";
  }
}

export function compactSnippet(text: string, limit = 120): string {
  const compact = text.replace(/\s+/g, " ").trim();
  if (compact.length <= limit) return compact;
  return `${compact.slice(0, limit - 3)}...`;
}

export function parsePathLines(value: string): string[] {
  return value
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter((line) => line.length > 0);
}

export function relativePathWithin(root: string, path: string): string | null {
  const normalize = (input: string): string => {
    const slash = input.replace(/\\/g, "/").replace(/\/+/g, "/");
    return slash.length > 1 && slash.endsWith("/") ? slash.slice(0, -1) : slash;
  };
  const rootNorm = normalize(root);
  const pathNorm = normalize(path);
  if (rootNorm.length === 0 || pathNorm.length === 0) return null;
  if (pathNorm === rootNorm) return "";
  const prefix = rootNorm.endsWith("/") ? rootNorm : `${rootNorm}/`;
  if (!pathNorm.startsWith(prefix)) return null;
  return pathNorm.slice(prefix.length);
}

export function joinRepoFilePath(repoRoot: string, relativePath: string): string | null {
  if (relativePath.length === 0) return null;
  if (relativePath.startsWith("/") || /^[A-Za-z]:[\\/]/.test(relativePath)) {
    return null;
  }
  const segments = relativePath.split(/[\\/]+/);
  if (segments.some((segment) => segment === "" || segment === "." || segment === "..")) {
    return null;
  }
  const root = repoRoot.replace(/[\\/]+$/, "");
  return root.length === 0 ? relativePath : `${root}/${relativePath}`;
}

export function normalizePath(path: string): string {
  const normalized = path.replace(/\\/g, "/").replace(/\/+/g, "/");
  if (normalized.length > 1 && normalized.endsWith("/")) {
    return normalized.slice(0, -1);
  }
  return normalized;
}

export function dirname(path: string): string {
  const normalized = path.replace(/\\/g, "/").replace(/\/+$/, "");
  const index = normalized.lastIndexOf("/");
  if (index < 0) return ".";
  if (index === 0) return "/";
  return normalized.slice(0, index);
}
