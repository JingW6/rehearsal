// First launch (issue 54): the production binary, `target/debug/rehearsal`, on an empty
// data folder, entered by the link `rehearsal up` prints. The screens open on one that
// works, link only to screens the server fills, and ask the server for no view it does
// not serve. A link to a screen this version does not fill explains once and leads
// back. Each test starts its own server with `up` and stops it with `down`, over its
// own port.
import { test as base, expect, type Page } from "@playwright/test";
import { execFile } from "node:child_process";
import { existsSync, mkdtempSync, rmSync } from "node:fs";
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

/** Sources on an empty folder, its first action, and a sidebar of the screens that work. */
async function firstScreen(page: Page) {
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Sources");
  const sources = panel(page, "sources", "sources");
  await expect(sources).toHaveAttribute("data-state", "empty");
  await expect(sources).toContainText("Add a source");
  // One primary action, and it works: it opens the file chooser.
  await expect(page.locator("main .btn-p")).toHaveText(["Add a source"]);
  await expect(page.getByRole("button", { name: "Add a source" })).toBeEnabled();
  // Nothing offered that does nothing yet.
  await expect(page.getByRole("button", { name: /everything/ })).toHaveCount(0);
  await expect(nav(page)).toHaveText(["Ledger", "Sources"]);
  await expect(nav(page).filter({ hasText: "Sources" })).toHaveAttribute("aria-current", "page");
  // No live link names an example situation, run or entity.
  const hrefs = await page.locator("a[href]").evaluateAll((as) => as.map((a) => a.getAttribute("href") ?? ""));
  expect(hrefs.filter((h) => /^\/(today|s|chat|world)(\/|$)/.test(h))).toEqual([]);
}

test("the link up prints opens Sources on an empty folder, with its first action, and survives a reload", async ({ page, up, seen }) => {
  await enter(page, up);
  await firstScreen(page);
  expect(views(seen)).toEqual(["/view/sources"]);
  expect(seen.failed, "requests the server refused").toEqual([]);

  await page.reload();
  await ready(page);
  await firstScreen(page);
  expect(views(seen)).toEqual(["/view/sources"]);
  expect(seen.failed, "requests the server refused").toEqual([]);
  expect(seen.asked.filter((p) => p.startsWith("/fixtures/"))).toEqual([]);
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
  expect(reached).toEqual(["Rehearsal", "Ledger", "Sources"]);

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
  await expect(page).toHaveURL(/\/sources$/);
  await firstScreen(page);
  expect(views(seen)).toEqual(["/view/ledger", "/view/sources"]);
  expect(seen.failed, "requests the server refused").toEqual([]);
});

test("a link to a screen this version does not fill explains once and leads back to one that works", async ({ page, up, seen }) => {
  await enter(page, up);
  const LINKS = [
    ["/today", "Today"],
    ["/s/q3-plan", "Compare"],
    ["/s/q3-plan/runs/1", "Runs"],
    ["/chat/someone", "Rehearse"],
    ["/world", "World"],
    ["/world/person/someone", "Entity card"],
  ] as const;
  for (const [path, name] of LINKS) {
    await page.goto(path);
    await ready(page);
    const main = page.locator("main");
    await expect(page.getByRole("heading", { level: 1 }), path).toHaveText(name);
    await expect(main.getByText("Not available yet"), path).toHaveCount(1);
    await expect(main, path).toContainText("this version fills Ledger and Sources from your records");
    await expect(main, path).not.toContainText("Could not load");
    await expect(main.locator("[data-panel]"), path).toHaveCount(0);
    await expect(main.locator("button, .btn"), path).toHaveCount(0);
    await expect(nav(page)).toHaveText(["Ledger", "Sources"]);
  }

  await page.goto("/today");
  await page.reload();
  await ready(page);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Today");
  await page.locator("main").getByRole("link", { name: "Open Sources" }).click();
  await expect(page).toHaveURL(/\/sources$/);
  await firstScreen(page);

  expect(views(seen)).toEqual(["/view/sources"]);
  expect(seen.failed, "requests the server refused").toEqual([]);
});

test("a view the server fills still shows its failure in words when it cannot be read", async ({ page, up, seen }) => {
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
