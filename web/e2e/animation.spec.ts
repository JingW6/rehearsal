import { expect, open, test } from "./support";

test("run artwork follows the job while the count stays tied to the server", async ({ page }) => {
  await open(page, "/s/atlas-slip", "running");
  const scene = page.locator(".side .pixel-window");
  await expect(scene).toBeVisible({ timeout: 2500 });
  const motion = () => scene.evaluate(el => getComputedStyle(el, "::before").animationIterationCount);
  await expect.poll(motion).toBe("infinite");
  await expect(page.getByRole("progressbar")).toHaveAttribute("aria-valuenow", "70");
  await page.emulateMedia({ reducedMotion: "reduce" });
  await expect.poll(() => scene.evaluate(el => getComputedStyle(el, "::before").animationName)).toBe("none");
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await open(page, "/s/atlas-slip", "paused");
  await expect.poll(motion).not.toBe("infinite");
  await expect(page.getByRole("progressbar")).toHaveAttribute("aria-valuenow", "52");
});

test("a recorded run plays, pauses, and steps without losing its timeline", async ({ page }) => {
  await open(page, "/s/atlas-slip/runs/0417");
  const steps = page.locator(".tl li");
  const count = await steps.count();
  expect(count).toBeGreaterThan(1);
  await page.getByRole("button", { name: "Play steps" }).click({timeout: 2500});
  await expect(steps.nth(1)).toHaveAttribute("aria-current", "step");
  await page.getByRole("button", { name: "Pause playback" }).click();
  await page.getByRole("button", { name: "Previous step" }).click();
  await expect(steps.first()).toHaveAttribute("aria-current", "step");
  await page.getByRole("button", { name: "Next step" }).click();
  await expect(steps.nth(1)).toHaveAttribute("aria-current", "step");
  await expect(steps).toHaveCount(count);
});
