import { expect, type Page } from "@playwright/test";

// Inspect the OS handoff without opening another application from a browser test.
export async function checkAgentLinks(page: Page, request: RegExp) {
  const prompt = page.getByLabel("Copy this request to your agent");
  await expect(prompt).toBeVisible();
  await expect(prompt).toHaveValue(request);
  const text = await prompt.inputValue();
  const encoded = encodeURIComponent(text);
  await expect(page.getByRole("link", { name: "Open in Claude Code" })).toHaveAttribute(
    "href",
    `claude-cli://open?repo=windoliver/rehearsal&q=${encoded}`,
  );
  await expect(page.getByRole("link", { name: "Open in Codex" })).toHaveAttribute(
    "href",
    `codex://new?originUrl=https%3A%2F%2Fgithub.com%2Fwindoliver%2Frehearsal.git&prompt=${encoded}`,
  );
  expect(text).not.toMatch(/token=|127\.0\.0\.1|demo-mail|@example\.|\/Users\/|\/tmp\//);
}
