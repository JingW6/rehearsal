// #23 · an invented supplier, an estimate and the link between them, on a fresh store.
import { test, expect } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

test("model a supplier, review a link and open the estimate from the phone graph", async ({ page }) => {
  const data = mkdtempSync(join(tmpdir(), "rehearsal-world-"));
  const binary = join(import.meta.dirname, "../../target/debug/rehearsal");
  const cli = (command: string) => execFileSync(binary, ["--data", data, command], { encoding: "utf8" });
  const graph = page.locator('[data-panel="world.graph"]');
  const intake = page.locator('[data-panel="world.intake"]');
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  async function describe(mode: string, name: string, description: string) {
    await button("Add something").click();
    await intake.getByLabel("What are you adding").selectOption(mode);
    await intake.getByLabel("Describe it").fill(description);
    await intake.getByLabel("Name", { exact: true }).fill(name);
  }
  try {
    await page.setViewportSize({ width: 390, height: 844 });
    await page.goto(cli("up").match(/Open the screens: (\S+)/)![1]);
    await page.getByRole("link", { name: "World", exact: true }).click();

    await describe("thing", "Cedar Mill", "Supplies wooden boxes.");
    const kind = intake.getByLabel("What kind is it?");
    await expect(kind).toHaveAccessibleDescription(/work\/project/);
    await expect(intake.locator('datalist option[value="work/project"]')).toHaveCount(1);
    await kind.fill("vendor");
    await intake.getByLabel(/can happen/).fill("Dispatches an order");
    await intake.getByLabel(/depend on/).fill("Number in stock");
    await intake.getByLabel(/want to predict/).fill("When an order ships");
    await intake.getByLabel(/evidence/).fill("Purchase orders");
    await button("Save draft").click();
    await button("Confirm").click();
    await expect(graph).toContainText("Cedar Mill");
    await expect(graph).toBeInViewport();

    await describe("number", "Packing time", "Time to pack a crate.");
    await kind.fill("delay");
    await intake.getByLabel(/number do you/).fill("Minutes per crate");
    await intake.getByLabel(/lowest/).fill("10");
    await intake.getByLabel(/highest/).fill("30");
    await intake.getByLabel(/best guess/).fill("20");
    await intake.getByLabel(/how sure/i).fill("80");
    await button("Save draft").click();
    await expect(intake).toContainText("10%");
    await expect(graph).not.toContainText("Packing time");
    await button("Confirm").click();
    await expect(graph).toContainText("Packing time");

    // Mill Road sorts between the two names. The graph should still group the linked pair.
    await describe("thing", "Mill Road", "A second supplier.");
    await kind.fill("vendor");
    await intake.getByLabel(/can happen/).fill("Confirms a quote");
    await intake.getByLabel(/depend on/).fill("Availability");
    await intake.getByLabel(/want to predict/).fill("Delivery time");
    await intake.getByLabel(/evidence/).fill("Quotes");
    await button("Save draft").click();
    await button("Confirm").click();
    await expect(graph).toContainText("Mill Road");

    await describe("link", "Adds delay", "The supplier can increase packing time.");
    await intake.getByLabel("From").selectOption({ label: "Cedar Mill" });
    await expect(intake.locator('select[name="to"] option[value="cedar-mill"]')).toHaveJSProperty("disabled", true);
    await intake.getByRole("combobox", { name: "To", exact: true }).selectOption({ label: "Packing time" });
    await intake.getByLabel(/which way/i).selectOption("up");
    await intake.getByLabel(/how strongly/i).selectOption("strong");
    await button("Save draft").click();
    await expect(intake).toContainText("Cedar Mill → Packing time");
    await button("Confirm").click();
    await expect(graph).toContainText("Adds delay");
    await page.reload();
    await expect(graph.locator(".relation-list")).toContainText("up strong");
    const target = graph.locator("svg").getByRole("link", { name: "Packing time" });
    await expect(target).toBeInViewport({ ratio: 1 });
    await expect(graph.locator(".relation-list").getByRole("link")).toHaveCount(2);
    await target.press("Enter");
    await expect(page.getByRole("heading", { level: 1 })).toHaveText("Packing time");
    await expect(page.locator("main")).toContainText("Minutes per crate · 8 to 32, best 20");
    await expect(page.locator("main")).toContainText("assumed");
    await expect(page.locator("main")).not.toContainText(/Fidelity|Between you|in their own words|enough messages/i);
  } finally {
    cli("down");
    rmSync(data, { recursive: true, force: true });
  }
});
