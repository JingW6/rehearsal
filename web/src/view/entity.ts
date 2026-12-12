import type { Figure, Grounding, Item, Panel, Percent, ScreenBase, StateBadge, Text } from "./common";

/** A belief, written as situation and behaviour. No type labels and no trait scores. */
export interface Belief {
  id?: Text;
  citations?: Text[];
  when: Text;
  then: Text;
  /**
   * @minimum 0
   * @maximum 1
   */
  confidence: number;
  evidence: Text;
  lastSeen: Text;
  /** Active, candidate, expiring, lowered. */
  state: StateBadge;
}

export interface Beliefs {
  note: Text;
  rows: Belief[];
  quote?: { text: Text; source: Text };
  footnote: Text;
  /** Forecasts that stopped you from asking, so there is no result to score. */
  untested?: {
    /**
     * @minimum 0
     * @TJS-type integer
     */
    count: number;
    text: Text;
  };
}

export interface Goal {
  title: Text;
  quote: Text;
  source: Text;
}

export interface Goals {
  items: Goal[];
}

export interface ChangeLog {
  items: Item[];
}

export interface Communicates {
  figures: Figure[];
  /**
   * Share of messages by hour of day, 24 values.
   * @minItems 24
   * @maxItems 24
   */
  hours: Percent[];
}

export interface Between {
  figures: Figure[];
}

export interface Fidelity {
  note: Text;
  figures: Figure[];
}

export interface EntityView extends ScreenBase {
  screen: "entity";
  name: Text;
  initials: Text;
  kind: Text;
  summary: Text;
  modelled: Array<{ part: Text; grounding: Grounding }>;
  panels: {
    beliefs: Panel<Beliefs>;
    goals: Panel<Goals>;
    changes: Panel<ChangeLog>;
    communicates: Panel<Communicates>;
    between: Panel<Between>;
    fidelity: Panel<Fidelity>;
  };
}

export type { Percent };
