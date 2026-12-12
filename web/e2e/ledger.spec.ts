import { expect, open, test } from "./support";
import fixture from "../public/fixtures/ledger/filled.json" with { type: "json" };

test("the long fixture renders only one page and keeps correction pairs together", async ({ page }) => {
  const { forecasts } = fixture.panels;
  const sample = forecasts.data.rows;
  const rows = Array.from({ length: 10_000 }, (_, index) => {
    const r = sample[index % sample.length];
    return { ...r, text: `${index} ${r.text}` };
  });
  await page.route("**/fixtures/ledger/filled.json", (route) => route.fulfill({
    json: { ...fixture, panels: { ...fixture.panels, forecasts: { ...forecasts, data: { rows } } } },
  }));
  await open(page, "/ledger");
  const rendered = page.locator(".led tbody tr");
  expect(await rendered.count()).toBeLessThan(100);
  await expect(rendered.first()).toHaveText(/^0 /);
  await page.getByRole("button", { name: "Older", exact: true }).first().click();
  await expect(rendered.first()).not.toHaveClass("was");
  await page.getByRole("button", { name: "Oldest" }).first().click();
  await expect(rendered.last()).toHaveText(/^9999 /);
});
