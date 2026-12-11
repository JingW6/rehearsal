import { defineConfig, devices } from "@playwright/test";

// Runs against dist/, built first by `npm run build`. Each worker serves dist/ on its
// own free port on 127.0.0.1 (e2e/server.ts), so runs in other worktrees never clash.
export default defineConfig({
  testDir: "e2e",
  fullyParallel: true,
  workers: 4,
  reporter: [["list"]],
  forbidOnly: true,
  use: { ...devices["Desktop Chrome"], viewport: { width: 1280, height: 900 }, trace: "off" },
  projects: [{ name: "chromium", testIgnore: [/shots\.spec\.ts/, /live\.spec\.ts/] }, { name: "shots", testMatch: /shots\.spec\.ts/ }],
});
