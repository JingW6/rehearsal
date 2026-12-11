import type { Text } from "./common";

export type ScreenId = "today" | "compare" | "runs" | "rehearse" | "world" | "entity" | "ledger" | "sources";

export interface NavEntry {
  screen: ScreenId;
  label: Text;
  href: Text;
  /**
   * @minimum 0
   * @TJS-type integer
   */
  count?: number;
}

/** The sidebar: the eight screens, their counts and the lines under them. */
export interface ShellView {
  view: "shell";
  /**
   * @minItems 8
   * @maxItems 8
   */
  nav: NavEntry[];
  foot: Text[];
}
