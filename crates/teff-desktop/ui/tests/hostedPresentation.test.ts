import { describe, expect, it } from "vitest";
import {
  classifyHostedLink,
  githubBlobUrl,
  isAllowedImageExtension,
  resolveRepoRelativePath,
  sanitizeLinkHref,
} from "../src/editor/hostedPresentation";

describe("hostedPresentation policy", () => {
  it("blocks unsafe link schemes and preserves safe URLs", () => {
    expect(sanitizeLinkHref("javascript:alert(1)")).toBeNull();
    expect(sanitizeLinkHref("data:text/html,<script>")).toBeNull();
    expect(sanitizeLinkHref("vbscript:msgbox(1)")).toBeNull();
    expect(sanitizeLinkHref("https://example.com/page")).toBe("https://example.com/page");
    expect(sanitizeLinkHref("mailto:dev@example.com")).toBe("mailto:dev@example.com");
  });

  it("resolves repository-relative paths and blocks traversal", () => {
    expect(resolveRepoRelativePath("docs/guide/intro.md", "../img/a.png")).toBe("docs/img/a.png");
    expect(resolveRepoRelativePath("docs/intro.md", "./next.md")).toBe("docs/next.md");
    expect(resolveRepoRelativePath("docs/intro.md", "../../etc/passwd")).toBeNull();
    expect(resolveRepoRelativePath("docs/intro.md", "https://evil.test/x.png")).toBeNull();
    expect(resolveRepoRelativePath("docs/intro.md", "a\\b.png")).toBeNull();
  });

  it("allows only PNG, JPEG, GIF, WebP, and AVIF image extensions", () => {
    for (const ok of ["a.png", "b.jpg", "c.jpeg", "d.gif", "e.webp", "f.avif"]) {
      expect(isAllowedImageExtension(ok)).toBe(true);
    }
    for (const bad of ["a.svg", "b.html", "c.xhtml", "d.js"]) {
      expect(isAllowedImageExtension(bad)).toBe(false);
    }
  });

  it("classifies internal markdown, relative files, and external links", () => {
    expect(classifyHostedLink("./other.md", "acme/docs", "main", "guide/a.md")).toEqual({
      kind: "workspace_doc",
      href: "./other.md",
      targetPath: "guide/other.md",
    });
    expect(classifyHostedLink("../LICENSE", "acme/docs", "main", "guide/a.md")).toEqual({
      kind: "github_file",
      href: githubBlobUrl("acme/docs", "main", "LICENSE"),
      targetPath: "LICENSE",
    });
    expect(classifyHostedLink("https://github.com", "acme/docs", "main", "a.md")).toEqual({
      kind: "external",
      href: "https://github.com",
    });
    expect(classifyHostedLink("javascript:evil()", "acme/docs", "main", "a.md")).toEqual({
      kind: "blocked",
      href: null,
    });
  });
});
