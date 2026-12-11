import type { Panel, Percent, ScreenBase, Text } from "./common";

export interface Branch {
  label: Text;
  share: Percent;
  /**
   * @minimum 0
   * @TJS-type integer
   */
  count?: number;
  /** On the path of the run shown. */
  selected?: boolean;
  /** The run shown ended here. */
  thisRun?: boolean;
  children?: Branch[];
}

export interface RunTree {
  heading: Text;
  root: { label: Text; count: number };
  branches: Branch[];
  note: Text;
}

/** What the engine changed, printed in its own voice. */
export interface StateLine {
  label: "state" | "outcome";
  text: Text;
}

export interface YourEvent {
  kind: "yours";
  time: Text;
  glyph: Text;
  who: Text;
  channel: Text;
  text: Text;
}

export interface SimulatedEvent {
  kind: "simulated";
  time: Text;
  glyph: Text;
  who: Text;
  channel: Text;
  text: Text;
  /** What this simulated message is grounded in. Every simulated message cites it. */
  grounded: Text;
  state?: StateLine[];
}

export type RunEvent = YourEvent | SimulatedEvent;

export interface Run {
  heading: Text;
  note: Text;
  events: RunEvent[];
}

export interface RunsView extends ScreenBase {
  screen: "runs";
  title: Text;
  summary: Text;
  panels: {
    tree: Panel<RunTree>;
    run: Panel<Run>;
  };
}
