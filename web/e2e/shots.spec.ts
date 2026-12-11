// Done-when 7: each built screen beside the mock-up, in light and dark, for the pull
// request. Run with `npm run shots`; images go to web/shots/ (not committed).
// The mock-up asks Google for its fonts; those requests are answered here with the same
// font files the build bundles, so both sides use the same type and nothing leaves the machine.
import { test, expect } from "@playwright/test";
import { mkdirSync, readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { serve } from "./server";
import { DIST, PAGES } from "./support";

const DESIGN = join(import.meta.dirname, "..", "..", "docs", "design.html");
const OUT = join(import.meta.dirname, "..", "shots");
const MOCK: Record<string, string> = {
  today: "screen=today", compare: "screen=compare&cmp=people", "compare-money": "screen=compare&cmp=money", runs: "screen=run",
  rehearse: "screen=rehearse", world: "screen=world", entity: "screen=people", ledger: "screen=ledger", sources: "screen=sources",
};

function font(prefix: string) {
  const f = readdirSync(join(DIST, "assets")).find((n) => n.startsWith(prefix) && n.endsWith(".woff2"));
  if (!f) throw new Error(`no ${prefix} in dist/assets`);
  return f;
}
const FACES: Array<[string, string, string, string]> = [
  ["Archivo", "100 900", "normal", font("archivo-latin-wdth-normal")],
  ["IBM Plex Sans", "400", "normal", font("ibm-plex-sans-latin-400-normal")],
  ["IBM Plex Sans", "400", "italic", font("ibm-plex-sans-latin-400-italic")],
  ["IBM Plex Sans", "500", "normal", font("ibm-plex-sans-latin-500-normal")],
  ["IBM Plex Sans", "600", "normal", font("ibm-plex-sans-latin-600-normal")],
  ["IBM Plex Mono", "400", "normal", font("ibm-plex-mono-latin-400-normal")],
  ["IBM Plex Mono", "500", "normal", font("ibm-plex-mono-latin-500-normal")],
];
const FACE_CSS = FACES.map(([family, weight, style, file]) => `@font-face{font-family:"${family}";font-weight:${weight};font-style:${style};font-stretch:62% 125%;src:url(https://fonts.gstatic.com/local/${file}) format("woff2")}`).join("\n");

let site: { url: string; close: () => Promise<void> };
test.beforeAll(async () => {
  mkdirSync(OUT, { recursive: true });
  site = await serve(DIST);
});
test.afterAll(async () => site.close());

for (const theme of ["light", "dark"] as const) {
  for (const p of PAGES) {
    test(`${p.name} · ${theme}`, async ({ browser }) => {
      const ctx = await browser.newContext({ colorScheme: theme, viewport: { width: 1400, height: 900 }, deviceScaleFactor: 1 });
      await ctx.route("**/*", async (route) => {
        const url = new URL(route.request().url());
        if (url.protocol === "file:" || url.hostname === "127.0.0.1") return route.continue();
        if (url.hostname === "fonts.googleapis.com") return route.fulfill({ contentType: "text/css", body: FACE_CSS });
        if (url.hostname === "fonts.gstatic.com" && url.pathname.startsWith("/local/")) {
          return route.fulfill({ contentType: "font/woff2", headers: { "access-control-allow-origin": "*" }, body: readFileSync(join(DIST, "assets", url.pathname.slice(7))) });
        }
        return route.abort();
      });
      const page = await ctx.newPage();

      await page.goto(`file://${DESIGN}?${MOCK[p.name]}&theme=${theme}`);
      await page.evaluate(() => document.fonts.ready);
      const mock = await page.locator(".mock").screenshot();

      await page.setViewportSize({ width: 1080, height: 900 });
      await page.goto(`${site.url}${p.path}`);
      await expect(page.locator("main[data-ready='true']")).toBeVisible();
      await page.evaluate(() => document.fonts.ready);
      const built = await page.screenshot({ fullPage: true });

      const img = (b: Buffer) => `data:image/png;base64,${b.toString("base64")}`;
      await page.setViewportSize({ width: 2240, height: 900 });
      await page.setContent(`<!doctype html><style>
        body{margin:0;background:#fff;font:600 15px/1.3 system-ui,sans-serif;color:#222}
        .row{display:grid;grid-template-columns:1fr 1fr;gap:24px;padding:16px}
        .cap{padding:8px 0 10px}.cap small{font-weight:400;color:#555;margin-left:8px}
        img{display:block;width:100%;border:1px solid #bbb}
      </style><div class="row">
        <div><div class="cap">Mock-up · docs/design.html §09<small>${MOCK[p.name]} · ${theme}</small></div><img src="${img(mock)}"></div>
        <div><div class="cap">Built · web/dist<small>${p.path} · ${theme} · 1080 px</small></div><img src="${img(built)}"></div>
      </div>`);
      await page.locator("img").nth(1).evaluate((i: HTMLImageElement) => i.decode());
      await page.screenshot({ path: join(OUT, `${p.name}-${theme}.png`), fullPage: true });
      await ctx.close();
    });
  }
}
