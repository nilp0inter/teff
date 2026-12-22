import { describe, expect, it } from "vitest";
import { base64ToBytes, bytesToBase64 } from "../src/api/githubProxy";
import {
  checkHostedBrowserCapabilities,
  workspaceLockName,
} from "../src/api/browserStorage";
import { AuthCoordinator } from "../src/api/authCoordinator";

describe("hostedBackend contracts", () => {
  it("uses standard padded base64 for GitHub payloads", () => {
    const sample = new TextEncoder().encode("Ünïcödé 🌍\n");
    const encoded = bytesToBase64(sample);
    expect(encoded.includes("-")).toBe(false);
    expect(encoded.includes("_")).toBe(false);
    expect(encoded.endsWith("=")).toBe(true);
    expect(base64ToBytes(encoded)).toEqual(sample);
  });

  it("derives deterministic workspace and auth Web Lock names", () => {
    const auth = new AuthCoordinator("abc123");
    expect(auth.lockName).toBe("teff-auth:abc123");
    expect(
      workspaceLockName({
        instance_id: "inst",
        user_id: "42",
        repository_id: "R_1",
        workspace_id: "ws-1",
      }),
    ).toBe("teff-workspace:inst:42:ws-1");
  });

  it("reports missing browser capabilities honestly in Node", () => {
    const caps = checkHostedBrowserCapabilities();
    expect(caps.ok).toBe(false);
    if (!caps.ok) {
      expect(caps.missing).toContain("IndexedDB");
    }
  });
});
