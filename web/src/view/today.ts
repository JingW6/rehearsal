import type { Action, CountedList, FidelityRow, Figure, Item, Panel, Person, Quote, ScreenBase, Series, StateBadge, Text } from "./common";

export interface Choice {
  label: Text;
  series: Series;
  detail?: Text;
  /** The headline share for this choice, once simulated. */
  estimate?: { value: Text; label: Text };
  /** The choice that leads on the asked-for result, drawn with the accent edge. The tag says whether the lead earns a pick. */
  ahead?: boolean;
  /** A pick, or the reason there is none, such as "Ahead · no pick over B". */
  tag?: Text;
}

export interface Situation {
  id: Text;
  title: Text;
  due: StateBadge;
  people: Person[];
  /**
   * Why it surfaced, with the quoted evidence. Every situation says why.
   * @minItems 1
   */
  why: Array<Text | Quote>;
  /** @minItems 1 */
  choices: Choice[];
  /** Runs, horizon and the records behind them; or "not simulated yet". */
  footnote: Text;
  actions: Action[];
}

export interface Situations {
  items: Situation[];
}

export interface MoreSituations {
  /** The later, held-back and missed lists. */
  lists: CountedList[];
}

export interface MaybeItem {
  title: Text;
  detail: Text;
  actions: Text[];
}

export interface ActionItems {
  youOwe: Item[];
  owedToYou: Item[];
  footnote: Text;
  maybe: {
    /**
     * @minimum 0
     * @TJS-type integer
     */
    count: number;
    note: Text;
    open?: boolean;
    items: MaybeItem[];
  };
}

export interface CheckInQuestion {
  label: Text;
  question: Text;
  body: Text;
  /** Fixed answers. */
  answers: Text[];
  footnote: Text;
}

export interface CheckIns {
  question?: CheckInQuestion;
  upcoming: Item[];
}

export interface ModelHealth {
  window: Text;
  figures: Figure[];
  fidelity: FidelityRow[];
  fidelityNote: Text;
  /** Trigger notes: active, ranked down, off. */
  triggers: Item[];
}

export interface Corrections {
  items: Item[];
}

export interface TodayView extends ScreenBase {
  screen: "today";
  summary: Text;
  panels: {
    situations: Panel<Situations>;
    more: Panel<MoreSituations>;
    actions: Panel<ActionItems>;
    checkins: Panel<CheckIns>;
    health: Panel<ModelHealth>;
    corrected: Panel<Corrections>;
  };
}
