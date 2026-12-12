// #15 and #66: a wide table may scroll inside its panel. The page must fit,
// including a phone and the CSS viewport of a 780 × 900 window at 200% zoom.
import { PAGES, expect, open, test } from "./support";

for (const { width, height = 900, scale = 1 } of [
  { width: 390, height: 844 },
  { width: 390, height: 450, scale: 2 },
  { width: 720 }, { width: 1080 }, { width: 1440 },
]) {
  test.describe(`${width} px wide at ${scale}x`, () => {
    test.use({ viewport: { width, height }, deviceScaleFactor: scale });
    for (const p of PAGES) {
      test(p.name, async ({ page }) => {
        await open(page, p.path);
        await page.evaluate(() => document.fonts.ready);
        if (width < 720) {
          const nav = await page.getByRole("navigation", { name: "Screens" }).boundingBox();
          const main = await page.locator("main").boundingBox();
          expect(nav!.y + nav!.height, "navigation above the screen").toBeLessThanOrEqual(main!.y);
        }
        const m = await page.evaluate(() => ({
          scroll: document.documentElement.scrollWidth,
          inner: window.innerWidth,
          clip: [getComputedStyle(document.documentElement).overflowX, getComputedStyle(document.body).overflowX],
          // Anything wider than the window that is not inside a box that scrolls on its own.
          over: [...document.querySelectorAll("main *")]
            .filter((el) => {
              const r = el.getBoundingClientRect();
              if (r.width === 0 || r.right <= window.innerWidth + 0.5) return false;
              for (let a = el.parentElement; a; a = a.parentElement) {
                const ox = getComputedStyle(a).overflowX;
                if (ox === "auto" || ox === "scroll") return false;
              }
              return true;
            })
            .map((el) => `${el.tagName.toLowerCase()}.${(el as HTMLElement).className}`)
            .slice(0, 5),
        }));
        expect(m.clip, "the page must not hide its own overflow").toEqual(["visible", "visible"]);
        expect(m.over, "elements past the right edge").toEqual([]);
        expect(m.scroll).toBeLessThanOrEqual(m.inner);
      });
    }
  });
}

test("narrow screens do not direct readers to a nonexistent left column", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await open(page, "/missing");
  await expect(page.locator("main")).not.toContainText("on the left");
  await page.getByRole("link", { name: "Open Today" }).click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Today");

  await open(page, "/s/atlas-slip/runs/0417", "empty");
  const run = page.locator('[data-panel="runs.run"]');
  await expect(run).toContainText("No run is selected");
  await expect(run).not.toContainText("on the left");
});
