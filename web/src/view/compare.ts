import type { Action, FidelityRow, Figure, Item, Panel, Percent, ScreenBase, Series, Text } from "./common";

export interface ChoiceHead {
  label: Text;
  series: Series;
}

/** A share with its 80% interval. Intervals, not single numbers. */
export interface IntervalCell {
  estimate: Percent;
  lo: Percent;
  hi: Percent;
}

export interface IntervalRow {
  kind: "interval";
  label: Text;
  sub?: Text;
  /** The outcome's short name, used in the bar's label, such as "Cut approved". */
  short: Text;
  /** @minItems 1 */
  cells: IntervalCell[];
}

export interface ValueRow {
  kind: "value";
  label: Text;
  sub?: Text;
  cells: Array<{ value: Text; unit: Text }>;
}

/** The share of runs that failed, counted in no outcome above. */
export interface FailedRow {
  kind: "failed";
  label: Text;
  sub: Text;
  cells: Array<{ value: Text }>;
}

export type OutcomeRow = IntervalRow | ValueRow | FailedRow;

/** The job line: done, running or paused, with its failed and partial shares in words. */
export interface JobLine {
  state: "done" | "running" | "paused";
  /** The badge text, such as "Paused: needs budget". */
  badge: Text;
  text: Text;
  /** Progress while running, in percent. */
  progress?: Percent;
}

export interface Outcomes {
  heading: Text;
  note: Text;
  choices: ChoiceHead[];
  rows: OutcomeRow[];
  job: JobLine;
}

export interface Driver {
  series: Series;
  choice: Text;
  text: Text;
}

export interface Drivers {
  items: Driver[];
  /** The person's own past record, counted without a model. */
  record?: { headline: Text; text: Text; source: Text };
}

export interface Trust {
  people: FidelityRow[];
  /** Names the weakest persona. */
  note: Text;
}

export interface Ranking {
  items: Item[];
}

export interface TakeBar {
  lead: Text;
  text: Text;
  actions: Action[];
}

export interface CompareOutcomesView extends ScreenBase {
  screen: "compare";
  decision: "outcomes";
  title: Text;
  panels: {
    outcomes: Panel<Outcomes>;
    split: Panel<Drivers>;
    trust: Panel<Trust>;
    ranking: Panel<Ranking>;
    take: Panel<TakeBar>;
  };
}

export interface FanChoice {
  label: Text;
  series: Series;
  /** Describes the chart in words for a screen reader. */
  description: Text;
  /** Median path, one value per month from now. */
  median: number[];
  /** Lower edge of the middle 80% of paths. */
  lo: number[];
  /** Upper edge of the middle 80% of paths. */
  hi: number[];
}

export interface Paths {
  heading: Text;
  note: Text;
  /** Absent when no floor is set. */
  floor?: { value: number; label: Text };
  /** Top of the value axis. */
  max: number;
  /** Bottom of the value axis; 0 when absent. */
  min?: number;
  /** Prefix and suffix printed with values, such as "$" and "K". */
  prefix: Text;
  suffix: Text;
  choices: FanChoice[];
}

export interface PathTable {
  heading: Text;
  columns: Text[];
  rows: Array<{ label: Text; sub?: Text; values: Text[]; strong?: number[] }>;
}

export interface Inputs {
  figures: Figure[];
  note: Text;
}

export interface Moves {
  items: Item[];
}

export interface About {
  /** Absent when nothing has run yet. */
  text?: Text;
}

export interface ComparePathsView extends ScreenBase {
  screen: "compare";
  decision: "paths";
  title: Text;
  panels: {
    paths: Panel<Paths>;
    table: Panel<PathTable>;
    inputs: Panel<Inputs>;
    moves: Panel<Moves>;
    about: Panel<About>;
  };
}

export type CompareView = CompareOutcomesView | ComparePathsView;
