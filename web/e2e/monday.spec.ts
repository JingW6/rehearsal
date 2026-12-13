import { test, expect } from "@playwright/test";
import { pathToFileURL } from "node:url";
import { join } from "node:path";

test("Monday lets you replay each choice offline and change your mind", async ({ page }) => {
  const errors: string[] = [];
  page.on("pageerror", e => errors.push(e.message));
  await page.route(/^https?:/, route => { errors.push(route.request().url()); return route.abort(); });
  await page.goto(pathToFileURL(join(import.meta.dirname, "../../docs/monday.html")).href);
  for (const [name, chance] of [["Ask Daniel first","22%"], ["Wait until Thursday","47%"], ["Tell Maya today","4%"]]) {
    await page.getByRole("button", {name}).click();
    await expect(page.locator(".monday-result")).toContainText(chance);
    await expect(page.getByRole("button", {name})).toHaveAttribute("aria-pressed", "true");
  }
  await page.getByRole("button", {name: /Watch the film/}).click();
  await expect(page.locator("video")).toBeVisible();
  await expect(page.locator("video")).toHaveAttribute("src", "./media/rehearsal.mp4");
  await page.getByRole("button", {name: "Back to the decision"}).click();
  await expect(page.getByRole("button", {name: "Tell Maya today"})).toHaveAttribute("aria-pressed", "true");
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
