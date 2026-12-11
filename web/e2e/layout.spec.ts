// Done-when 5: each screen works from 720 px wide up with no sideways scrolling of the
// page. A wide table may scroll inside its panel.
import { PAGES, expect, open, test } from "./support";

for (const width of [720, 1080, 1440]) {
  test.describe(`${width} px wide`, () => {
    test.use({ viewport: { width, height: 900 } });
    for (const p of PAGES) {
      test(p.name, async ({ page }) => {
        await open(page, p.path);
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
