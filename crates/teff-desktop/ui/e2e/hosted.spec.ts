import { spawn, type ChildProcessWithoutNullStreams } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { test, expect } from "@playwright/test";

const here = dirname(fileURLToPath(import.meta.url));

interface FixtureInfo {
  router_a: string;
  router_b: string;
  provider: string;
  control_token: string;
}

let fixtureProc: ChildProcessWithoutNullStreams;
let fixture: FixtureInfo;

test.beforeAll(async () => {
  const repoRoot = resolve(here, "../../../..");
  const bin = resolve(repoRoot, "target/debug/teff-server-fixture");
  const assetsDir = resolve(here, "../dist-hosted");
  fixtureProc = spawn(bin, ["--assets-dir", assetsDir], {
    stdio: ["ignore", "pipe", "pipe"],
  });
  const line = await new Promise<string>((res, rej) => {
    let buf = "";
    fixtureProc.stdout.on("data", (chunk: Buffer) => {
      buf += chunk.toString();
      const idx = buf.indexOf("\n");
      if (idx >= 0) res(buf.slice(0, idx));
    });
    fixtureProc.on("error", rej);
    fixtureProc.on("exit", (code) => rej(new Error(`fixture exited ${code}`)));
  });
  fixture = JSON.parse(line) as FixtureInfo;
});

test.afterAll(() => {
  fixtureProc?.kill("SIGTERM");
});

test("hosted login, local draft ownership, stateless restart, and no private cache", async ({ page }) => {
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));

  // Bootstrap and start hosted app.
  await page.goto(fixture.router_a, { waitUntil: "networkidle" });
  await expect(page.getByRole("button", { name: "Sign in" })).toBeVisible();

  // Verify no horizontal overflow at 1280x900.
  const overflow = await page.evaluate(
    () => document.documentElement.scrollWidth > window.innerWidth,
  );
  expect(overflow).toBe(false);

  // Trigger GitHub login through the synthetic provider.
  await page.getByRole("button", { name: "Sign in" }).click();
  await page.getByRole("button", { name: "Sign in with GitHub" }).click();
  await page.getByRole("button", { name: "Authorize as alice" }).click();
  await page.waitForURL(`${fixture.router_a}/`);
  await expect(page.getByText("@alice")).toBeVisible();

  // Repository picker opens after login; start a draft on acme/docs main.
  await expect(page.getByText("Repositories & Browser Drafts")).toBeVisible();
  await page.getByRole("button", { name: "acme/docs" }).click();
  await page.getByRole("button", { name: "Start new draft" }).click();
  await expect(page.getByText("README.md").first()).toBeVisible();

  // Verify authenticated session and local workspace survive restarting router A (stateless!).
  const restartRes = await fetch(`${fixture.provider}/__fixture/restart/a`, {
    method: "POST",
    headers: { "x-teff-test-token": fixture.control_token },
  });
  expect(restartRes.ok).toBe(true);

  await page.reload({ waitUntil: "networkidle" });
  await expect(page.getByText("@alice")).toBeVisible();
  await expect(page.getByText("README.md").first()).toBeVisible();

  // Verify no private API responses entered Cache Storage.
  const cachedUrls = await page.evaluate(async () => {
    const names = await caches.keys();
    const urls: string[] = [];
    for (const name of names) {
      const cache = await caches.open(name);
      const keys = await cache.keys();
      for (const req of keys) urls.push(req.url);
    }
    return urls;
  });
  expect(cachedUrls.some((u) => u.includes("/api/session"))).toBe(false);
  expect(cachedUrls.some((u) => u.includes("/api/github"))).toBe(false);
  expect(cachedUrls.some((u) => u.includes("/api/auth/"))).toBe(false);
  expect(errors).toEqual([]);
});
