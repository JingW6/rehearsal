import { test, expect } from "@playwright/test";
import { pathToFileURL } from "node:url";
import { join } from "node:path";

test("the offline tour covers the whole loop, with readable examples and working screen links", async ({ page }) => {
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  await page.route(/^https?:/, (route) => {
    errors.push(route.request().url());
    return route.abort();
  });
  await page.goto(pathToFileURL(join(import.meta.dirname, "../../docs/tour.html")).href);
  const stories = page.getByRole("navigation", { name: "Stories" }).getByRole("link");
  await expect(stories).toHaveCount(6);
  for (const width of [1280, 390, 320]) {
    await page.emulateMedia({ colorScheme: width === 390 ? "dark" : "light" });
    await page.setViewportSize({ width, height: 844 });
    for (const story of await stories.all()) {
      await story.click();
      await expect(story).toHaveAttribute("aria-current", "page");
      const slide = page.locator("main");
      await expect(slide.getByRole("heading", { level: 1 })).toBeVisible();
      const steps = slide.getByRole("navigation", { name: "Steps" }).getByRole("link");
      expect(await steps.count()).toBeGreaterThan(1);
      for (const step of await steps.all()) {
        await step.click();
        await expect(step).toHaveAttribute("aria-current", "step");
        const shot = slide.locator("img");
        await expect(shot).toBeVisible();
        await expect.poll(() => shot.evaluate((n: HTMLImageElement) => n.naturalWidth)).toBeGreaterThan(0);
        expect(await page.evaluate(() => document.documentElement.scrollWidth), page.url()).toBeLessThanOrEqual(width);
      }
    }
  }
  await page.getByRole("link", { name: "Commands", exact: true }).click();
  await expect(page.locator("main")).toContainText("rehearsal simulate");
  await page.reload();
  await expect(page.locator("main")).toContainText("rehearsal context");
  await page.getByRole("link", { name: "How it works" }).click();
  await page.getByRole("button", { name: /Source/ }).press("Enter");
  await page.getByRole("link", { name: /See the example/ }).click();
  await expect(page.getByRole("heading", { name: /connector your agent/ })).toBeVisible();
  await page.getByRole("link", { name: /5 .*Past messages/ }).click();
  await expect(page.locator("main")).toContainText("one section at a time");
  await page.getByRole("link", { name: "How it works" }).click();
  await page.getByRole("button", { name: /Belief/ }).press("Enter");
  await expect(page.locator("output")).toContainText("next morning");
  await page.getByRole("button", { name: /Score/ }).click();
  await expect(page.locator("output")).toContainText("0.1444");
  await page.getByRole("link", { name: /See the example/ }).click();
  await expect(page.getByRole("heading", { name: /scoring twice/ })).toBeVisible();
  const earlier = page.getByRole("checkbox", { name: "Include the earlier reply" });
  await earlier.uncheck({ timeout: 3000 });
  await expect(page.locator("img")).toHaveAttribute("src", /ledger-settled/);
  await expect(page.getByRole("status")).toContainText("2 hours");
  await earlier.check();
  await expect(page.locator("img")).toHaveAttribute("src", /ledger-earlier-reply/);
  await expect(page.getByRole("status")).toContainText("15 minutes");
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(320);
  await page.getByRole("link", { name: "How it works" }).click();
  await page.getByRole("button", { name: /Calibration/ }).click();
  await page.getByRole("link", { name: /See the example/ }).click();
  await expect(page).toHaveURL(/#calibration$/);
  await expect(page.locator("main")).toContainText("90%");
  await page.getByRole("link", { name: /2 .*October/ }).click();
  await expect(page.locator("main")).toContainText("59.4%");
  await page.getByRole("link", { name: /3 .*November/ }).click();
  await expect(page.locator("main")).toContainText("29.7");
  expect(errors).toEqual([]);
});

test("Monday lets you replay each choice offline and change your mind", async ({ page }) => {
  const errors: string[] = [];
  page.on("pageerror", e => errors.push(e.message));
  await page.route(/^https?:/, route => { errors.push(route.request().url()); return route.abort(); });
  await page.goto(pathToFileURL(join(import.meta.dirname, "../../docs/tour.html")).href);
  await page.getByRole("link", {name: "Play Monday"}).click({timeout: 2500});
  for (const [name, chance] of [["Ask Daniel first","22%"], ["Wait until Thursday","47%"], ["Tell Maya today","4%"]]) {
    await page.getByRole("button", {name}).click();
    await expect(page.locator(".monday-result")).toContainText(chance);
    await expect(page.getByRole("button", {name})).toHaveAttribute("aria-pressed", "true");
  }
  await page.getByRole("button", {name: "Practise a draft"}).click();
  await expect(page.locator(".monday-result")).toContainText("9 of 20");
  await page.getByRole("button", {name: "See what happened"}).click();
  await expect(page.locator(".monday-result")).toContainText("plan in writing first");
  await page.getByRole("button", {name: "Rewind"}).click();
  await expect(page.locator(".monday button[aria-pressed=true]")).toHaveCount(0);
  await page.emulateMedia({reducedMotion: "reduce",colorScheme: "dark"});
  await page.setViewportSize({width: 320, height: 740});
  await page.getByRole("button", {name: "Tell Maya today"}).press("Enter");
  await expect(page.locator(".monday-result")).toContainText("4%");
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(320);
  expect(await page.locator(".monday").evaluate(el => el.getAnimations({subtree:true}).length)).toBe(0);
  expect(errors).toEqual([]);
});
