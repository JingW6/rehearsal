// First launch (issue 54): the production binary, `target/debug/rehearsal`, on an empty
// data folder, entered by the link `rehearsal up` prints. The screens open on one that
// works, link only to screens the server fills, and ask the server for no view it does
// not serve. An unknown situation or person explains once and leads
// back. Each test starts its own server with `up` and stops it with `down`, over its
// own port.
import { test as base, expect, type Page } from "@playwright/test";
import { execFile, execFileSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { promisify } from "node:util";

const run = promisify(execFile);
const ROOT = join(import.meta.dirname, "..", "..");
const BINARY = join(ROOT, "target", "debug", "rehearsal");

type Up = { link: string; origin: string };
/** What the page asked of the server, what failed, and what went wrong in the page. */
type Seen = { asked: string[]; failed: string[]; errors: string[] };

const test = base.extend<{ up: Up; seen: Seen }>({
  up: async ({}, use) => {
    if (!existsSync(BINARY)) throw new Error("build the binary first: cargo build -p cli");
    const dir = mkdtempSync(join(tmpdir(), "rehearsal-first-"));
    const data = join(dir, "data");
    const rehearsal = (...args: string[]) => run(BINARY, ["--data", data, ...args], { timeout: 90_000 });
    try {
      const { stdout } = await rehearsal("up");
      const link = stdout
        .split("\n")
        .find((l) => l.startsWith("Open the screens: "))
        ?.slice("Open the screens: ".length);
      if (!link) throw new Error(`rehearsal up printed no link: ${stdout}`);
      await use({ link, origin: new URL(link).origin });
    } finally {
      await rehearsal("down").catch(() => undefined);
      rmSync(dir, { recursive: true, force: true });
    }
  },
  baseURL: async ({ up }, use) => use(up.origin),
  // Nothing leaves 127.0.0.1, and nothing errs in the page or the console.
  seen: [
    async ({ page }, use) => {
      const seen: Seen = { asked: [], failed: [], errors: [] };
      const offsite: string[] = [];
      await page.route("**/*", (route) => {
        const url = new URL(route.request().url());
        if (url.hostname === "127.0.0.1") return route.continue();
        offsite.push(url.href);
        return route.abort("internetdisconnected");
      });
      page.on("request", (r) => seen.asked.push(new URL(r.url()).pathname));
      page.on("response", (r) => {
        if (r.status() >= 400) seen.failed.push(`${r.status()} ${new URL(r.url()).pathname}`);
      });
      page.on("pageerror", (e) => seen.errors.push(String(e)));
      page.on("console", (m) => {
        if (m.type() === "error") seen.errors.push(m.text());
      });
      await use(seen);
      expect(offsite, "requests that left 127.0.0.1").toEqual([]);
      expect(seen.errors, "errors in the page").toEqual([]);
    },
    { auto: true },
  ],
});

const panel = (page: Page, screen: string, id: string) => page.locator(`[data-panel="${screen}.${id}"]`);
const nav = (page: Page) => page.getByRole("navigation", { name: "Screens" }).getByRole("link");
const ready = (page: Page) => expect(page.locator("main[data-ready='true']")).toBeVisible();
const views = (seen: Seen) => [...new Set(seen.asked.filter((p) => p.startsWith("/view/")))].sort();

/** In by the link `up` printed: the token becomes a cookie, and the address loses it. */
async function enter(page: Page, up: Up) {
  await page.goto(up.link);
  await expect(page).toHaveURL(`${up.origin}/`);
  expect(page.url()).not.toContain("token");
  await ready(page);
}

/** A first decision needs no upload. Import is still available. */
async function firstScreen(page: Page) {
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Today");
  const first = panel(page, "today", "situations");
  await expect(first.getByRole("link", { name: "Add a person" })).toBeVisible();
  await expect(first).toContainText("Compare choices");
  await expect(page.locator("main .btn-p")).toHaveCount(1);
  await expect(page.locator("main")).not.toContainText("0 to decide");
  await expect(nav(page)).toHaveText(["Today", "World", "Ledger", "Sources"]);
  await expect(nav(page).filter({ hasText: "Today" })).toHaveAttribute("aria-current", "page");
  await expect(page.locator("main").getByRole("link", { name: "Add a source" })).toHaveAttribute("href", "/sources");
  await expect(page.locator('a[href^="/s/"],a[href^="/chat/"],a[href^="/world/"]')).toHaveCount(0);
}

async function sourcesScreen(page: Page) {
  const sources = panel(page, "sources", "sources");
  await expect(sources).toHaveAttribute("data-state", "empty");
  await expect(sources).toContainText("Add a source");
  // One primary action, and it works: it opens the file chooser.
  await expect(page.locator("main .btn-p")).toHaveText(["Add a source"]);
  await expect(page.getByRole("button", { name: "Add a source" })).toBeEnabled();
  // Nothing offered that does nothing yet: Where data lives exports and deletes (package 6.3).
  await expect(page.getByRole("button", { name: /everything/ })).toHaveText(["Export everything", "Delete everything"]);
  await expect(nav(page)).toHaveText(["Today", "World", "Ledger", "Sources"]);
  await expect(nav(page).filter({ hasText: "Sources" })).toHaveAttribute("aria-current", "page");
  // No live link names an example situation, run or entity.
  const hrefs = await page.locator("a[href]").evaluateAll((as) => as.map((a) => a.getAttribute("href") ?? ""));
  expect(hrefs.filter((h) => h !== "/world" && h !== "/today" && /^\/(today|s|chat|world)(\/|$)/.test(h))).toEqual([]);
}

test("the link up prints opens Today on an empty folder, with its first action, and survives a reload", async ({ page, up, seen }) => {
  await enter(page, up);
  await firstScreen(page);
  await expect(page.getByRole("button", { name: "Add situation" })).toHaveCount(0);
  expect(views(seen)).toEqual(["/view/today"]);
  expect(seen.failed, "requests the server refused").toEqual([]);

  await page.reload();
  await ready(page);
  await firstScreen(page);
  expect(views(seen)).toEqual(["/view/today"]);
  expect(seen.failed, "requests the server refused").toEqual([]);
  expect(seen.asked.filter((p) => p.startsWith("/fixtures/"))).toEqual([]);
});

test("add a person by keyboard, review the draft and describe the first decision on a phone", async ({ page, up, seen }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await enter(page, up);
  await page.getByRole("link", { name: "Add a person" }).press("Enter");
  const intake = panel(page, "world", "intake");
  await expect(intake.getByLabel("What are you adding")).toHaveValue("person");
  await expect(intake.getByLabel(/Describe it/)).toBeFocused();
  await intake.getByLabel(/Describe it/).fill("Maya reviews the river survey.");
  await intake.getByLabel("Name", { exact: true }).fill("Maya");
  await intake.getByLabel(/recent exchange/).fill("I asked for a review.");
  await intake.getByLabel(/situation/).fill("When the draft was ready");
  await intake.getByLabel(/What did they do/).fill("Replied that afternoon");
  await intake.getByLabel(/address/).fill("maya@example.org");
  await intake.getByLabel(/evidence/).fill("mail");
  await intake.getByRole("button", { name: "Save draft" }).press("Enter");
  const confirm = intake.getByRole("button", { name: "Confirm" });
  await expect(confirm).toBeVisible();
  await page.reload();
  await expect(confirm).toBeInViewport();
  await expect(panel(page, "world", "graph")).not.toContainText("Maya");
  await confirm.press("Enter");
  await expect(page.getByLabel("Situation in your words")).toBeFocused();
  await expect(page.getByLabel("About whom")).toHaveValue("maya");
  await page.getByLabel("Situation in your words").fill("Should I ask for a review today?");
  await page.getByRole("button", { name: "Add situation" }).press("Enter");
  await expect(page.getByRole("article").getByRole("link", { name: "Compare choices" })).toBeVisible({ timeout: 15_000 });
  await expect(page.getByRole("link", { name: "Add a person" })).toHaveCount(0);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  expect(seen.failed).toEqual([]);
});

async function withLauncher(page: Page, mode: "personal" | "demo" | "calibration", check: (personal: string) => Promise<void>) {
  test.setTimeout(180_000);
  const dir = mkdtempSync(join(tmpdir(), "rehearsal demo "));
  const capture = join(dir, "opened");
  const personal = join(dir, "personal");
  // Capture the operating system's browser handoff. Run the actual CLI and screens.
  for (const opener of ["open", "xdg-open"]) {
    writeFileSync(join(dir, opener), '#!/bin/sh\nprintf "%s" "$1" > "$CAPTURE"\n', { mode: 0o700 });
  }
  try {
    const { stdout, stderr } = await run(join(ROOT, "start"), mode === "personal" ? [] : [mode], {
      cwd: dir,
      env: { ...process.env, TMPDIR: dir, PATH: dir + ":" + process.env.PATH, CAPTURE: capture, REHEARSAL_HOME: personal, REHEARSAL_BIN: BINARY },
    });
    const link = readFileSync(capture, "utf8");
    const token = new URL(link).searchParams.get("token");
    expect(token).toBeTruthy();
    expect(stdout + stderr).not.toContain(token);
    expect(stdout).toContain("down");
    expect(existsSync(personal)).toBe(mode === "personal");
    if (mode === "personal") expect(stdout).toContain(`Data folder: ${personal}\n`);
    await page.goto(link);
    await expect(page).not.toHaveURL(/token=/);
    await check(personal);
  } finally {
    await page.close();
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      if (entry.isDirectory()) await run(BINARY, ["--data", join(dir, entry.name), "down"]);
    }
    rmSync(dir, { recursive: true, force: true });
  }
}

test("the agent opens a personal folder without importing examples and leaves a proposed person for review", async ({ page, seen }) => {
  await withLauncher(page, "personal", async (folder) => {
    await firstScreen(page);
    await page.getByRole("link", { name: "Sources", exact: true }).click();
    await sourcesScreen(page);
    const input = [
      "Rae reviews the newsletter.", "person", "Rae", "We discussed the first draft.",
      "When a draft was ready", "Returned notes", "rae@example.org", "My notes", "keep", "",
    ].join("\n");
    // Model the same handoff used by the project skill, without a model or a connector.
    execFileSync(BINARY, ["--data", folder, "intake"], { input });
    await page.getByRole("link", { name: "World", exact: true }).click();
    await expect(panel(page, "world", "intake")).toContainText("Rae");
    await expect(panel(page, "world", "graph")).not.toContainText("Rae");
    await expect(panel(page, "world", "intake").getByRole("button", { name: "Confirm" })).toBeVisible();
    expect(seen.failed).toEqual([]);
  });
});

test("the calibration demo compares three months of scored forecasts and exposes drift", async ({ page, seen }) => {
  await withLauncher(page, "calibration", async () => {
    await expect(page.getByRole("heading", { level: 1 })).toHaveText("Ledger");
    const chart = panel(page, "ledger", "reliability");
    await expect(chart).toContainText("180 scored");
    await expect(chart).toContainText(/replies within a working day/i);
    await expect(chart).toContainText("30.0 pp");
    await expect(chart).toContainText("0.6 pp");
    await expect(chart).toContainText("29.7 pp");
    for (const [month, p, observed, score] of [
      ["Sep", "90%", "60%", "0.330"], ["Oct", "59.4%", "60%", "0.240"], ["Nov", "59.7%", "30%", "0.298"],
    ]) {
      const select = chart.getByRole("button", { name: new RegExp(month + " 2026") });
      await select.press("Enter");
      await expect(select).toHaveAttribute("aria-pressed", "true");
      await expect(select).toContainText(score);
      const result = chart.getByRole("status");
      await expect(result).toContainText(p);
      await expect(result).toContainText(observed);
      if (process.env.CALIBRATION_SHOTS) {
        await select.click();
        await page.evaluate(() => document.fonts.ready);
        for (const theme of ["light", "dark"] as const) {
          await page.emulateMedia({ colorScheme: theme });
          await chart.screenshot({ path: join(ROOT, "web/shots/live/calibration-" + month.toLowerCase() + "-" + theme + ".png") });
        }
      }
    }
    await page.setViewportSize({ width: 390, height: 844 });
    await page.reload();
    await expect(chart.getByRole("button", { name: /Nov 2026/ })).toHaveAttribute("aria-pressed", "true");
    await expect(chart.getByRole("status")).toContainText("30%");
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
    if (process.env.CALIBRATION_SHOTS) {
      await page.emulateMedia({ colorScheme: "light" });
      await page.evaluate(() => document.fonts.ready);
      await chart.screenshot({ path: join(ROOT, "web/shots/live/calibration-nov-phone.png") });
    }
    await chart.getByRole("button", { name: /Sep 2026/ }).click();
    await expect(chart.getByRole("status")).toContainText("90%");
    await page.getByRole("button", { name: "Oldest" }).first().click();
    await expect(panel(page, "ledger", "forecasts")).toContainText("90%");
    await expect(chart).toContainText("180 scored");
    expect(seen.failed).toEqual([]);
  });
});

test("the agent demo opens a private, isolated decision, practises a draft and records a choice", async ({ page, seen }) => {
  await withLauncher(page, "demo", async () => {
    const capture = async (name: string, selector: string) => {
      if (!process.env.AGENT_SHOTS) return;
      await page.evaluate(() => document.fonts.ready);
      for (const theme of ["light", "dark"] as const) {
        await page.emulateMedia({ colorScheme: theme });
        await page.locator(selector).screenshot({ path: join(ROOT, "web/shots/live/" + name + "-" + theme + ".png") });
      }
    };
    await expect(page.getByRole("heading", { level: 1 })).toHaveText("Today");
    const compare = page.getByRole("article").getByRole("link", { name: "Compare choices" });
    await expect(compare).toBeVisible();
    await expect(page.locator("main")).toContainText("Maya");
    await compare.click();
    await expect(page.locator(".cmp")).toContainText(/reply within two days/i, { timeout: 120_000 });
    await expect(page.getByRole("button", { name: "I’m taking this" }).first()).toBeEnabled({ timeout: 120_000 });
    await page.getByRole("link", { name: "Today", exact: true }).first().click();
    await expect(page.locator("main")).toContainText("Recommendation held back");
    await expect(page.locator("main")).not.toContainText("No situation needs a decision");
    await compare.click();
    const send = page.getByRole("form", { name: /send them the message now/i });
    await send.getByRole("link", { name: "Rehearse" }).click();
    await expect(page.locator("main")).toContainText("Nothing is sent");
    await expect(page.locator("main")).toContainText("Personal replies are unavailable");
    await page.getByLabel("Your draft").fill("Could you review section two by Friday?");
    await page.getByRole("button", { name: "Ask about Maya" }).click();
    const question = page.getByLabel("Question about past records");
    await question.fill("What did Maya say about the river survey?");
    await question.press("Enter");
    const evidence = page.getByRole("region", { name: "Past evidence" });
    await expect(evidence).toContainText("Please send the river survey one section at a time.");
    await expect(evidence).toContainText("demo-mail");
    await capture("tour-evidence", '[data-panel="rehearse.chat"]');
    await page.getByRole("button", { name: "Back to draft" }).click();
    await expect(page.getByLabel("Your draft")).toHaveValue("Could you review section two by Friday?");
    await page.getByRole("button", { name: "Practise draft" }).click();
    await expect(page.locator(".msg.me")).toContainText("section two");
    await expect(page.locator(".msg:not(.me)")).toHaveCount(0);
    await page.getByRole("link", { name: "Compare choices" }).click();
    await send.getByRole("button", { name: "I’m taking this" }).click();
    await expect(panel(page, "ledger", "forecasts")).toContainText(/Maya.*reply within two days/i);
    await page.reload();
    await expect(panel(page, "ledger", "forecasts")).toContainText(/Maya.*reply within two days/i);
    await page.getByRole("link", { name: "Sources", exact: true }).click();
    const handed = page.getByRole("row").filter({ hasText: "demo-mail" });
    await expect(handed).toContainText("Handed in by a coding agent");
    await expect(handed).toContainText("1 person");
    await expect(handed.locator(".num")).toHaveText("2");
    await expect(handed).toContainText("Imported");
    await expect(handed).not.toContainText("Not read yet");
    await page.getByText("Use a connector in Claude Code or Codex").click();
    const prompt = page.getByLabel("Copy this request to your agent");
    await expect(prompt).toHaveValue(/last 7 days/);
    await prompt.focus();
    expect(await prompt.evaluate((el: HTMLTextAreaElement) => el.selectionEnd - el.selectionStart)).toBe((await prompt.inputValue()).length);
    await prompt.press("Tab");
    await capture("tour-handoff", ".agent-import");
    await page.getByRole("link", { name: "World", exact: true }).click();
    const graph = panel(page, "world", "graph");
    await expect(graph.locator(".relation-list")).toContainText("Maya → Cedar · Reviews");
    await expect(graph).toContainText("Cedar Mill");
    await expect(graph).toContainText("Adds delay");
    await capture("tour-graph", '[data-panel="world.graph"]');
    await graph.getByRole("link", { name: "Packing time" }).first().click();
    await expect(page.locator("main")).toContainText("Minutes per crate · 8 to 32, best 20");
    expect(seen.failed).toEqual([]);
  });
});

test("the sidebar works by keyboard, holds only screens that work, and a reload keeps the screen", async ({ page, up, seen }) => {
  await enter(page, up);
  // Tab from the top of the page through the sidebar.
  const reached: string[] = [];
  for (;;) {
    await page.keyboard.press("Tab");
    const at = await page.evaluate(() => {
      const el = document.activeElement as HTMLElement | null;
      return el?.closest(".side") ? (el.textContent ?? "").trim() : null;
    });
    if (at === null) break;
    reached.push(at);
  }
  expect(reached).toEqual(["Rehearsal", "Today", "World", "Ledger", "Sources"]);

  await nav(page).filter({ hasText: "Ledger" }).focus();
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(/\/ledger$/);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Ledger");
  await expect(page.getByRole("heading", { level: 1 })).toBeFocused();
  await expect(nav(page).filter({ hasText: "Ledger" })).toHaveAttribute("aria-current", "page");
  await expect(panel(page, "ledger", "forecasts")).toHaveAttribute("data-state", "empty");

  await page.reload();
  await ready(page);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Ledger");
  await expect(panel(page, "ledger", "forecasts")).toHaveAttribute("data-state", "empty");

  // The name at the top leads back to the first screen.
  await page.getByRole("link", { name: "Rehearsal" }).focus();
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(/\/today$/);
  await firstScreen(page);
  expect(views(seen)).toEqual(["/view/ledger", "/view/today"]);
  expect(seen.failed, "requests the server refused").toEqual([]);
});

test("Today leads to the first import and unknown decision links offer a way back", async ({ page, up, seen }) => {
  await enter(page, up);
  await page.locator("main").getByRole("link", { name: "Add a source" }).click();
  await sourcesScreen(page);
  expect(views(seen)).toEqual(["/view/sources", "/view/today"]);
  expect(seen.failed).toEqual([]);
  // Count one failed read per unknown URL. A late stream hello can refresh the view.
  await page.route("**/events", (route) => route.fulfill({ status: 204 }));
  for (const path of ["/s/q3-plan", "/s/q3-plan/runs/1", "/chat/someone"]) {
    await page.goto(path);
    await ready(page);
    await page.getByRole("link", { name: "Return to Today" }).click();
    await firstScreen(page);
  }
  expect(seen.failed).toEqual(["400 /view/compare/q3-plan", "400 /view/runs/q3-plan/1", "400 /view/rehearse/someone"]);
  expect(seen.errors.every((e) => e.includes("400"))).toBe(true);
  seen.errors.length = 0;
});

test("a view the server fills still shows its failure in words when it cannot be read", async ({ page, up, seen }) => {
  // Isolate the failed read. A late stream hello would correctly request a second read.
  await page.route("**/events", (route) => route.fulfill({ status: 204 }));
  await enter(page, up);
  await page.route("**/view/ledger", (route) =>
    route.fulfill({ status: 500, contentType: "application/json", body: JSON.stringify({ error: "the store could not be read" }) }),
  );
  await nav(page).filter({ hasText: "Ledger" }).click();
  await ready(page);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Ledger");
  await expect(page.locator("main")).toContainText("Could not load this screen. The store could not be read.");
  await expect(panel(page, "ledger", "forecasts")).toHaveAttribute("data-state", "failed");
  await expect(page.locator("main")).not.toContainText("Not available yet");
  // The one error expected here is the browser's own note of the 500.
  expect(seen.errors).toEqual([expect.stringContaining("500")]);
  seen.errors.length = 0;
});

test("configure a work source, inspect its scope and keep sensitive hand-off off", async ({ page, up }) => {
  await enter(page, up);
  await page.getByRole("link", { name: "Sources", exact: true }).click();
  await page.getByLabel("Source type").selectOption("handoff");
  await page.getByRole("button", { name: "Add a source" }).click();
  await page.getByLabel("Source name").fill("office");
  await page.getByLabel("Account").fill("me@example.test");
  await page.getByLabel("Read access").selectOption("person");
  await page.getByLabel("Allowed person").fill("ann@example.test");
  await page.getByLabel("Sensitive").check();
  await expect(page.getByLabel("Model endpoint")).toHaveValue("local");
  await page.getByRole("button", { name: "Save source" }).click();
  const row = page.getByRole("row").filter({ hasText: "office" });
  await expect(row).toContainText("1 person");
  await expect(row).toContainText("Off");
  await expect(row).toContainText("sensitive");
  const never = panel(page, "sources", "never");
  await expect(never).toContainText("office by hand-off: sensitive");
  await expect(never).not.toContainText("until you enable it");
  await expect(page.locator("[data-note]")).toContainText(/hand-off is blocked/i);
  await expect(row.getByRole("button", { name: "Turn on" })).toHaveCount(0);
  await page.reload();
  await expect(row).toContainText("Hand-off");
  await expect(row).toContainText("local");
  await page.getByRole("button", { name: "Sync now" }).click();
  await expect(row).toContainText("Off");
});

test("sign-in stays on the local screen until approved and has recovery instructions", async ({ page, up }) => {
  await enter(page, up);
  await page.getByRole("link", { name: "Sources", exact: true }).click();
  await page.getByLabel("Source type").selectOption("graph_mail");
  await page.getByRole("button", { name: "Add a source" }).click();
  await page.getByLabel("Source name").fill("work-inbox");
  await page.getByLabel("Account").fill("me@example.test");
  await page.getByLabel("Entra client ID").fill("invented-app");
  await page.getByRole("button", { name: "Continue to sign-in" }).click();
  const href = await page.getByRole("link", { name: "Sign in to Outlook" }).getAttribute("href");
  expect(new URL(href!).searchParams.get("scope")).toBe("offline_access Mail.Read");
  const row = page.getByRole("row").filter({ hasText: "work-inbox" });
  await expect(row).toContainText("Sign-in needed");
  await expect(row).toContainText("Off");
  await page.getByRole("button", { name: "Done", exact: true }).click();
  await row.getByText("Turn on").click();
  await page.getByRole("button", { name: "Sync now" }).click();
  await expect(row).toContainText("Needs attention");
  await expect(row).toContainText("reconnect");
  await expect(page.locator("body")).not.toContainText("invented-app");
});

test("the export chooser explains sender recognition and routes other files to the Inbox help", async ({ page, up, seen }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await enter(page, up);
  await page.getByRole("link", { name: "Sources", exact: true }).click();
  const inbox = panel(page, "sources", "inbox");
  const input = page.getByLabel("An export file to add");
  await page.getByLabel("Your email addresses").fill("sam@example.com");
  const request = page.waitForRequest((req) => new URL(req.url()).pathname === "/drop");
  await input.setInputFiles(join(ROOT, "crates", "server", "tests", "fixtures", "mail", "first.mbox"));
  expect((await request).headers()["x-rehearsal-me"]).toBe("sam@example.com");
  await expect(page.locator("[data-note]")).toContainText("Read first.mbox into mail: 2 new records");
  await expect(inbox).toContainText(/Export file.*\.mbox.*\.ics.*\.ofx/i);
  await expect(inbox).toContainText(/paste/i);
  await input.setInputFiles({ name: "guide.txt", mimeType: "text/plain", buffer: Buffer.from("Use a short agenda.") });
  await expect(page.locator("[data-note]")).toContainText(/drop.*Inbox/i);
  expect(seen.asked.filter((path) => path === "/drop")).toHaveLength(1);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
});
