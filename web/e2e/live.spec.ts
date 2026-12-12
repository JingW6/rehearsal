// The Ledger and Sources screens on real data (package 2.4), served by the app's own
// server from inside its binary. Each test starts the example server `live_screens` on
// a fresh data folder: an invented pack and two invented people, a fixed model (62% that
// Maya replies, 27% that Dan does), one mailbox the app reads by itself, and a clock the
// test moves. The browser gets in by the link `rehearsal up` prints.
import { test as base, expect, type Page } from "@playwright/test";
import { execFileSync, spawn } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";

const ROOT = join(import.meta.dirname, "..", "..");
const EXAMPLE = join(ROOT, "target", "debug", "examples", "live_screens");
const FIXTURES = join(ROOT, "crates", "server", "tests", "fixtures");

type Live = { url: string; token: string; data: string };

const test = base.extend<{ live: Live; guard: void }>({
  live: async ({}, use) => {
    if (!existsSync(EXAMPLE)) throw new Error("build the live server first: cargo build -p server --example live_screens");
    const dir = mkdtempSync(join(tmpdir(), "rehearsal-live-"));
    const data = join(dir, "data");
    const child = spawn(EXAMPLE, [data, FIXTURES], { stdio: ["ignore", "pipe", "inherit"] });
    const exited = new Promise<void>((done) => child.once("exit", () => done()));
    const line = await new Promise<string>((ok, fail) => {
      createInterface({ input: child.stdout! }).once("line", ok);
      child.once("exit", (code) => fail(new Error(`live_screens stopped before it was ready: ${code}`)));
    });
    const [, url, token] = line.split(" ");
    await use({ url, token, data });
    // Our own child, by its process id.
    child.kill("SIGTERM");
    await exited;
    rmSync(dir, { recursive: true, force: true });
  },
  baseURL: async ({ live }, use) => use(live.url),
  // Nothing leaves 127.0.0.1, and nothing errs in the page.
  guard: [
    async ({ page }, use) => {
      const offsite: string[] = [];
      const errors: string[] = [];
      await page.route("**/*", (route) => {
        const url = new URL(route.request().url());
        if (url.hostname === "127.0.0.1") return route.continue();
        offsite.push(url.href);
        return route.abort("internetdisconnected");
      });
      page.on("pageerror", (e) => errors.push(String(e)));
      await use();
      expect(offsite, "requests that left 127.0.0.1").toEqual([]);
      expect(errors, "errors in the page").toEqual([]);
    },
    { auto: true },
  ],
});

const panel = (page: Page, screen: string, id: string) => page.locator(`[data-panel="${screen}.${id}"]`);
const row = (page: Page, text: RegExp) => panel(page, "ledger", "forecasts").getByRole("row", { name: text });

/** In by the link `up` prints: the token becomes a cookie, and the address loses it. */
async function enter(page: Page, live: Live, path: string) {
  await page.goto(`${path}?token=${live.token}`);
  await expect(page).toHaveURL(new RegExp(`${path}$`));
  await expect(page.locator("main[data-ready='true']")).toBeVisible();
}

/** Mark the page, so a later check can tell it was not reloaded. */
async function mark(page: Page) {
  await page.evaluate(() => ((window as unknown as { kept: boolean }).kept = true));
}

async function stillMarked(page: Page) {
  expect(await page.evaluate(() => (window as unknown as { kept?: boolean }).kept), "the page was reloaded").toBe(true);
}

test("done when 1 and 2: forecasts open from one archive and settle from a later one, at the probability committed", async ({ page, live }) => {
  await enter(page, live, "/ledger");
  await expect(panel(page, "ledger", "forecasts")).toHaveAttribute("data-state", "empty");
  await mark(page);

  // Import the archive, as `rehearsal add` does. The screen follows without a reload.
  const added = await page.request.post("/add", {
    data: { path: join(FIXTURES, "mail", "first.mbox"), format: "mbox", source: "mail", me: ["sam@example.com"] },
  });
  expect(added.ok(), await added.text()).toBe(true);
  const maya = row(page, /Maya: replies within a working day/);
  const dan = row(page, /Dan: replies within a working day/);
  await expect(maya).toContainText("62%");
  await expect(maya).toContainText("Open");
  await expect(dan).toContainText("27%");
  await stillMarked(page);

  // The probability on the screen is the one committed.
  const committed = (await (await page.request.get("/test/committed")).json()) as { subject: string; p: number; live: boolean }[];
  expect(committed).toHaveLength(2);
  for (const f of committed) {
    expect(f.live).toBe(true);
    const shown = row(page, new RegExp(`^${f.subject[0].toUpperCase()}${f.subject.slice(1)}:`));
    await expect(shown.locator("td.p").first()).toHaveText(`${Math.round(f.p * 1000) / 10}%`);
  }

  // Three days on, the later archive is dropped on Sources: Maya replied, Dan did not.
  expect((await page.request.post("/test/clock?at=2026-12-10T12:00:00Z")).ok()).toBe(true);
  await page.getByRole("link", { name: "Sources" }).click();
  await expect(page.getByRole("heading", { level: 1, name: "Sources" })).toBeVisible();
  await page.getByLabel("An export file to add").setInputFiles(join(FIXTURES, "mail", "later.mbox"));
  await expect(page.getByRole("status").filter({ hasText: "Read later.mbox into mail" })).toContainText("2 new records");
  await expect(panel(page, "sources", "sources").getByRole("row", { name: /^mail Export/ }).locator("td.num")).toHaveText("4");

  await page.getByRole("link", { name: "Ledger" }).click();
  await expect(maya).toContainText("Yes, 2 h");
  await expect(maya).toContainText("62%");
  // Brier, (p − y)²: 62% that came true scores 0.1444; 27% that did not, 0.0729.
  await expect(maya.locator("td[data-score]")).toContainText("0.14");
  await expect(maya.locator("td[data-score]")).toContainText("best baseline 0.25");
  await expect(dan).toContainText("No reply");
  await expect(dan.locator("td[data-score]")).toContainText("0.07");
  // The tile shows what `/view/ledger` says, which is what `rehearsal ledger` prints.
  const brier = panel(page, "ledger", "tiles").locator(".tile").filter({ hasText: "Brier score" });
  await expect(brier.locator("b")).toHaveText("0.109");
  await expect(brier.locator("small")).toHaveText("2 forecasts with named outcomes · best baseline 0.250 (global base rate) · lower is better");
  await expect(panel(page, "ledger", "reliability")).toHaveAttribute("data-state", "filled");
});

test("an earlier reply updates the same forecast in the browser, CSV and CLI", async ({ page, live }) => {
  await enter(page, live, "/ledger");
  const add = async (name: string) => {
    const response = await page.request.post("/add", {
      data: { path: join(FIXTURES, "mail", name), format: "mbox", source: "mail", me: ["sam@example.com"] },
    });
    expect(response.ok(), await response.text()).toBe(true);
  };
  await add("first.mbox");
  expect((await page.request.post("/test/clock?at=2026-12-10T12:00:00Z")).ok()).toBe(true);
  await add("later.mbox");
  const maya = row(page, /^Maya:/);
  await expect(maya).toContainText("Yes, 2 h");
  const tiles = panel(page, "ledger", "tiles");
  const before = await tiles.innerText();

  const drop = async () => {
    const data = readFileSync(join(FIXTURES, "mail", "earlier.mbox"));
    const response = await page.request.post("/drop?name=earlier.mbox", { data });
    expect(response.ok(), await response.text()).toBe(true);
    return (await response.json()).counts.added;
  };
  expect(await drop()).toBe(1);
  await expect(maya.first()).toContainText("Yes, 15 m");
  await expect(maya.first()).toContainText("score unchanged");
  // 62% that came true, (p − y)²: 0.1444, the same before and after the correction.
  await expect(maya.first().locator("[data-score]")).toContainText("0.14");
  await expect(maya.nth(1)).toContainText("Yes, 2 h");
  await expect(maya.nth(1).locator("s")).toHaveText("0.14");
  expect(await tiles.innerText()).toBe(before);
  await expect(panel(page, "ledger", "reliability")).toContainText("2 forecasts");

  const csv = async () => (await page.request.get("/export/ledger.csv")).text();
  const exported = await csv();
  expect(exported).toContain(',correction,yes,"Yes, 15 m",');
  expect(exported).toContain(',superseded,yes,"Yes, 2 h",');
  const cli = execFileSync(join(ROOT, "target", "debug", "rehearsal"), ["--data", live.data, "ledger"], { encoding: "utf8" });
  const lines = cli.split("\n").filter((line) => line.startsWith("Maya:"));
  expect(lines).toHaveLength(2);
  expect(lines[0]).toMatch(/Yes, 15 m.*0\.14.*correction/);
  expect(lines[1]).toMatch(/Yes, 2 h.*0\.14.*superseded/);

  expect(await drop()).toBe(0);
  expect(await csv()).toBe(exported);
});

test("done when 3: Sync now runs one sync and the screen updates without a reload", async ({ page, live }) => {
  await enter(page, live, "/sources");
  const mailbox = panel(page, "sources", "sources").getByRole("row", { name: /^mailbox / });
  await expect(mailbox).toContainText("Not read yet");
  await expect(mailbox.locator("td.num")).toHaveText("0");
  await mark(page);

  await page.getByRole("button", { name: "Sync now" }).click();
  await expect(page.getByRole("status").filter({ hasText: "Synced" })).toHaveText("Synced 1 source: 2 new records.");
  await expect(mailbox).toContainText("Synced");
  await expect(mailbox.locator("td.num")).toHaveText("2");
  await expect(mailbox).toContainText("just now");
  await stillMarked(page);
});

test("the ledger exports its rows as CSV, and its settings link to the server's settings.toml", async ({ page, live }) => {
  await enter(page, live, "/ledger");
  const csv = page.getByRole("link", { name: "Export CSV" });
  await expect(csv).toHaveAttribute("href", "/export/ledger.csv");
  const [download] = await Promise.all([page.waitForEvent("download"), csv.click()]);
  expect(download.suggestedFilename()).toBe("ledger.csv");

  const links = page.locator("[data-settings] a");
  await expect(links.first()).toHaveAttribute("href", /^\/settings\.toml#L\d+$/);
  const settings = await page.request.get("/settings.toml");
  expect(settings.ok()).toBe(true);
  expect(await settings.text()).toContain("[working_hours]");
});

test("served live, no screen shows the example data the screens were built with", async ({ page, live }) => {
  const asked: string[] = [];
  page.on("request", (r) => asked.push(new URL(r.url()).pathname));
  await enter(page, live, "/today");
  // Every view is asked of the server, none of the built-in examples.
  expect(asked).toContain("/view/today");
  expect(asked).toContain("/view/shell");
  expect(asked.filter((p) => p.startsWith("/fixtures/"))).toEqual([]);
  // Today is not filled from the store yet (package 3.4): it says so, and shows no
  // invented situation.
  await expect(page.locator("main")).toContainText("Could not load this screen. No such route.");
  await expect(page.locator(".side")).not.toContainText(/\d/);
  const fixture = await page.request.get("/fixtures/ledger/filled.json");
  expect(fixture.status()).toBe(404);
});

test("Ledger pages by forecast, keeps the reader in place on sync and reaches both ends by keyboard", async ({ page, live }) => {
  await enter(page, live, "/ledger");
  expect((await page.request.post("/test/history")).ok()).toBe(true);
  const forecasts = panel(page, "ledger", "forecasts");
  const rows = forecasts.locator("tbody tr");
  await expect(rows).toHaveCount(51);
  await expect(rows.first()).toContainText("Reader103:");
  await expect(rows.nth(49)).toContainText("correction");
  await expect(rows.last()).toHaveClass("was");
  const nav = forecasts.getByRole("navigation").first();
  const older = nav.getByRole("button", { name: "Older", exact: true });
  await older.focus();
  await page.keyboard.press("Enter");
  await expect(rows.first()).toContainText("Reader53:");
  await expect(rows.last()).toContainText("Reader4:");
  await expect(older).toBeFocused();
  await mark(page);
  await rows.nth(20).evaluate((r) => r.scrollIntoView({ block: "center" }));
  const y = await page.evaluate(() => window.scrollY);
  expect(y).toBeGreaterThan(400);
  expect((await page.request.post("/test/history?more")).ok()).toBe(true);
  await expect(nav).toContainText("52–101 of 104");
  await expect(rows.first()).toContainText("Reader53:");
  await expect(older).toBeFocused();
  expect(await page.evaluate(() => window.scrollY)).toBe(y);
  // A correction adds height above the reader. The same forecast must stay in view.
  const anchor = row(page, /^Reader33:/);
  const top = () => anchor.evaluate((r) => r.getBoundingClientRect().top);
  const before = await top();
  expect((await page.request.post("/test/history?correction")).ok()).toBe(true);
  await expect(rows).toHaveCount(51);
  await expect.poll(top).toBeCloseTo(before, 0);
  await expect(older).toBeFocused();
  await nav.getByRole("button", { name: "Oldest" }).press("Space");
  await expect(rows.last()).toContainText("Reader1:");
  await expect(older).toBeDisabled();
  await nav.getByRole("button", { name: "Newer" }).press("Enter");
  await expect(rows.first()).toContainText("Reader53:");
  await nav.getByRole("button", { name: "Newest" }).press("Enter");
  await expect(rows.first()).toContainText("Reader99999:");
  await stillMarked(page);
});

test("10,000 settled replies keep the live Ledger payload and DOM bounded", async ({ page, live }) => {
  test.setTimeout(180_000);
  // Populating the debug store is outside the measurement.
  const response = await page.request.post("/test/history?benchmark", {
    timeout: 150_000,
    headers: { Authorization: `Bearer ${live.token}` },
  });
  expect(response.ok()).toBe(true);
  const cdp = await page.context().newCDPSession(page);
  await cdp.send("Performance.enable");
  const ledger = page.waitForResponse((r) => new URL(r.url()).pathname === "/view/ledger");
  await enter(page, live, "/ledger");
  const measured = await page.evaluate(async () => {
    await document.fonts.ready;
    await new Promise<void>((done) => requestAnimationFrame(() => requestAnimationFrame(() => done())));
    const view = performance.getEntriesByType("resource").find((r) => r.name.endsWith("/view/ledger")) as PerformanceResourceTiming;
    return {
      elapsedMs: performance.now(),
      afterResponseMs: performance.now() - view.responseEnd,
      elements: document.querySelectorAll("*").length,
      height: document.documentElement.scrollHeight,
      rows: document.querySelectorAll(".led tbody tr").length,
    };
  });
  const metrics = (await cdp.send("Performance.getMetrics")).metrics;
  const heapBytes = metrics.find((m) => m.name === "JSHeapUsedSize")!.value;
  const bytes = (await (await ledger).body()).byteLength;
  console.log("Ledger, 10,000 forecasts", { ...measured, bytes, heapBytes });
  expect(measured.rows).toBe(51);
  expect(measured.elements).toBeLessThan(1200);
  expect(bytes).toBeLessThan(32_768);
  await expect(panel(page, "ledger", "tiles")).toContainText("9,999");
  await expect(panel(page, "ledger", "reliability")).toContainText("10,000 forecasts");
  await expect(row(page, /^Reader10000:/)).toBeVisible();
  await page.getByRole("button", { name: "Oldest" }).first().click();
  await expect(row(page, /^Reader1:/)).toBeVisible();
});
