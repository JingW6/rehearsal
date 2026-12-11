// Sentence 10: one view model per screen, a JSON Schema, and fixtures that validate.
// Sentence 6, in part: the schema itself refuses a situation with no reason, a share
// with no interval, a simulated message with no grounding, and a score on a void row.
import { describe, expect, it } from "vitest";
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import Ajv from "ajv";
// @ts-expect-error: a plain ES module without types
import { schemas, VIEWS } from "../scripts/schema.mjs";

const root = join(import.meta.dirname, "..");
const fixtures = join(root, "public/fixtures");
const views = Object.keys(VIEWS as Record<string, string>);

function validator(view: string) {
  const ajv = new Ajv({ allErrors: true, strict: true });
  const schema = JSON.parse(readFileSync(join(root, "schema", `${view}.schema.json`), "utf8"));
  return ajv.compile(schema);
}
function fixture(view: string, name: string) {
  return JSON.parse(readFileSync(join(fixtures, view, `${name}.json`), "utf8"));
}

describe("view-model schemas", () => {
  it("are up to date with the types in src/view", () => {
    const fresh = schemas() as Record<string, string>;
    for (const view of views) {
      const committed = readFileSync(join(root, "schema", `${view}.schema.json`), "utf8");
      expect(committed, `schema/${view}.schema.json is stale: run npm run schema`).toBe(fresh[view]);
    }
  });

  for (const view of views) {
    const files = readdirSync(join(fixtures, view)).filter((f) => f.endsWith(".json"));
    it(`${view}: every fixture validates (${files.length} files)`, () => {
      expect(files.length).toBeGreaterThan(0);
      const validate = validator(view);
      for (const f of files) {
        const ok = validate(JSON.parse(readFileSync(join(fixtures, view, f), "utf8")));
        expect(ok, `${view}/${f}: ${JSON.stringify(validate.errors, null, 1)}`).toBe(true);
      }
    });
  }

  it("every screen has filled, empty, loading and failed fixtures", () => {
    for (const view of views.filter((v) => v !== "shell")) {
      const names = readdirSync(join(fixtures, view));
      for (const state of ["filled", "empty", "loading", "failed"]) {
        expect(names.some((n) => n.endsWith(`${state}.json`)), `${view} has no ${state} fixture`).toBe(true);
      }
    }
  });
});

describe("the schemas keep each screen's design choice", () => {
  it("Today: a situation must say why it surfaced", () => {
    const v = fixture("today", "filled");
    v.panels.situations.data.items[0].why = [];
    expect(validator("today")(v)).toBe(false);
  });

  it("Compare: a share without its interval is refused", () => {
    const v = fixture("compare", "atlas-slip.filled");
    delete v.panels.outcomes.data.rows[0].cells[0].lo;
    expect(validator("compare")(v)).toBe(false);
  });

  it("Runs: a simulated message must cite what it is grounded in", () => {
    const v = fixture("runs", "filled");
    const sim = v.panels.run.data.events.find((e: { kind: string }) => e.kind === "simulated");
    delete sim.grounded;
    expect(validator("runs")(v)).toBe(false);
  });

  it("Ledger: a forecast for a choice not taken cannot carry a score", () => {
    const v = fixture("ledger", "filled");
    const row = v.panels.forecasts.data.rows.find((r: { result: string }) => r.result === "void");
    row.score = "0.10";
    expect(validator("ledger")(v)).toBe(false);
  });

  it("Entity card: a belief carries no trait score", () => {
    const v = fixture("entity", "filled");
    v.panels.beliefs.data.rows[0].trait = "conscientious";
    expect(validator("entity")(v)).toBe(false);
  });

  it("Settings lines name a key and a line number", () => {
    const v = fixture("sources", "filled");
    v.settings[0].line = 0;
    expect(validator("sources")(v)).toBe(false);
  });
});
