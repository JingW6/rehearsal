// Issue 54: where `/` leads and what the sidebar lists, from the views the page names.
// Built alone, every screen is there, on its example. Served live, `/` opens Today once
// the server fills it and Sources until then, and the sidebar lists only screens the
// server fills that open without naming a situation, run or entity.
import { afterEach, describe, expect, it } from "vitest";
import { landing, match } from "../src/app/router";
import { liveNav } from "../src/app/App";

/** A page as the server serves it, naming these views; `null` for the built files alone. */
function page(views: string | null) {
  const meta: Record<string, string> = views === null ? {} : { "rehearsal-data": "live", "rehearsal-views": views };
  (globalThis as { document?: unknown }).document = {
    querySelector: (selector: string) => {
      const name = selector.match(/name="([^"]+)"/)?.[1] ?? "";
      return name in meta ? { getAttribute: () => meta[name] } : null;
    },
  };
}

afterEach(() => {
  delete (globalThis as { document?: unknown }).document;
});

describe("the first screen and the sidebar", () => {
  it("built alone: / opens Today", () => {
    page(null);
    expect(landing()).toBe("/today");
    expect(match("/").screen).toBe("today");
  });

  it("served live without Today: / opens Sources, and the sidebar holds Ledger and Sources", () => {
    page("ledger sources");
    expect(landing()).toBe("/sources");
    expect(match("/").screen).toBe("sources");
    expect(liveNav().map((n) => n.href)).toEqual(["/ledger", "/sources"]);
  });

  it("served live with Today: / opens Today, and no sidebar link names an example situation", () => {
    page("compare ledger sources today");
    expect(landing()).toBe("/today");
    expect(match("/").screen).toBe("today");
    expect(liveNav().map((n) => n.href)).toEqual(["/today", "/ledger", "/sources"]);
  });
});
