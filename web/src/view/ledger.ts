import type { Figure, Panel, Percent, ScreenBase, Text } from "./common";

export interface Tile {
  label: Text;
  value: Text;
  note: Text;
}

export interface Tiles {
  tiles: Tile[];
}

/** What the forecast said, in its answer shape. */
export type Said =
  | { shape: "outcomes"; p: Percent }
  | { shape: "number"; lo: number; hi: number; unit: Text };

interface RowBase {
  text: Text;
  context?: Text;
  said: Said;
  due: Text;
}

export interface OpenRow extends RowBase {
  result: "open";
}

/** A forecast for a choice not taken: closed as void, never scored. */
export interface VoidRow extends RowBase {
  result: "void";
  reason: Text;
}

export interface ScoredRow extends RowBase {
  /** `value`: a number question, settled on the value read. */
  result: "yes" | "no" | "silent" | "value";
  outcome: Text;
  outcomeNote?: Text;
  score: Text;
  /** The best baseline's score on the same forecast, and which baseline it is. */
  baseline?: Text;
  changed: Text;
  /** A correction that replaced an earlier row in every score. */
  correction?: boolean;
  /** Kept, but no longer scored: replaced by a correction. */
  superseded?: boolean;
}

export type LedgerRow = OpenRow | VoidRow | ScoredRow;

export interface Forecasts {
  rows: LedgerRow[];
}

export interface Bin {
  stated: Percent;
  observed: Percent;
  /**
   * @minimum 0
   * @TJS-type integer
   */
  n: number;
}

export interface Reliability {
  note: Text;
  bins: Bin[];
  caption: Text;
}

export interface Detection {
  /** Absent until a choice is detected. */
  text?: Text;
}

/** One judged result in twenty, put to you. */
export interface Judge {
  /** Absent when no judged result is waiting for a check. */
  reading?: Text;
  quote?: Text;
  answers: Text[];
  figures: Figure[];
}

export interface LedgerView extends ScreenBase {
  screen: "ledger";
  panels: {
    tiles: Panel<Tiles>;
    forecasts: Panel<Forecasts>;
    reliability: Panel<Reliability>;
    detection: Panel<Detection>;
    judge: Panel<Judge>;
  };
}
