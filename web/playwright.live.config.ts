import { defineConfig, devices } from "@playwright/test";

// The screens served by the app's own server (package 2.4), on real data: each test
// starts the example server `live_screens` (crates/server/examples) on a fresh data
// folder and a free port on 127.0.0.1, so runs in other worktrees never clash. Build it
// and the screens first: `npm run build`, then `cargo build -p server --example
// live_screens` (the binary embeds dist/).
export default defineConfig({
  testDir: "e2e",
  testMatch: /live\.spec\.ts/,
  fullyParallel: true,
  workers: 2,
  reporter: [["list"]],
  forbidOnly: true,
  use: { ...devices["Desktop Chrome"], viewport: { width: 1280, height: 900 }, trace: "off" },
});
