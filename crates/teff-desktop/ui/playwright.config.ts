import { defineConfig } from "@playwright/test";

export default defineConfig({
  testDir: "./e2e",
  workers: 1,
  retries: 0,
  timeout: 60_000,
  use: {
    viewport: { width: 1280, height: 900 },
    screenshot: "only-on-failure",
    launchOptions: process.env.TEFF_CHROMIUM_EXECUTABLE
      ? { executablePath: process.env.TEFF_CHROMIUM_EXECUTABLE }
      : undefined,
  },
});
