// Done-when 4, checked on the screens as drawn: every piece of text has at least 4.5 to 1
// against what is behind it, in both themes. The token test checks the file; this one
// checks that the screens only use pairs the file allows.
import { PAGES, expect, open, test } from "./support";

for (const scheme of ["light", "dark"] as const) {
  test.describe(scheme, () => {
    test.use({ colorScheme: scheme });
    for (const p of PAGES) {
      test(p.name, async ({ page }) => {
        await open(page, p.path);
        await page.locator("details:not([open]) > summary").evaluateAll((ss) => ss.forEach((s) => ((s.parentElement as HTMLDetailsElement).open = true)));
        const low = await page.evaluate(() => {
          const parse = (c: string) => {
            const m = c.match(/rgba?\(([^)]+)\)/);
            if (!m) return null;
            const [r, g, b, a = "1"] = m[1].split(/[ ,/]+/).filter(Boolean);
            return [Number(r), Number(g), Number(b), Number(a)];
          };
          const lum = ([r, g, b]: number[]) => {
            const f = (v: number) => ((v /= 255) <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
            return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b);
          };
          const over = (top: number[], under: number[]) => top.slice(0, 3).map((v, i) => v * top[3] + under[i] * (1 - top[3])).concat(1);
          const ground = (el: Element): number[] => {
            const layers: number[][] = [];
            for (let a: Element | null = el; a; a = a.parentElement) {
              const c = parse(getComputedStyle(a).backgroundColor);
              if (c && c[3] > 0) {
                layers.push(c);
                if (c[3] >= 1) break;
              }
            }
            let out = layers.pop() ?? [255, 255, 255, 1];
            while (layers.length) out = over(layers.pop()!, out);
            return out;
          };
          const bad: string[] = [];
          const walker = document.createTreeWalker(document.querySelector("#root")!, NodeFilter.SHOW_TEXT);
          for (let n = walker.nextNode(); n; n = walker.nextNode()) {
            if (!n.textContent!.trim()) continue;
            const el = n.parentElement!;
            const r = el.getBoundingClientRect();
            if (r.width === 0 || r.height === 0 || el.closest("[aria-hidden='true']")) continue;
            const cs = getComputedStyle(el);
            const isSvg = el instanceof SVGElement;
            const fg = parse(isSvg ? cs.fill : cs.color);
            if (!fg) continue;
            const bg = ground(isSvg ? el.closest("svg")!.parentElement! : el);
            const front = over(fg, bg);
            const [x, y] = [lum(front), lum(bg)];
            const ratio = (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05);
            if (ratio < 4.5) bad.push(`${ratio.toFixed(2)} “${n.textContent!.trim().slice(0, 30)}” in ${el.tagName.toLowerCase()}.${el.getAttribute("class") ?? ""}`);
          }
          return bad;
        });
        expect(low).toEqual([]);
      });
    }
  });
}
