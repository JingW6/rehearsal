import type { Item, Panel, Person, Rich, ScreenBase, Text } from "./common";

export interface ChatMessage {
  from: "you" | "them";
  person?: Person;
  meta: Text;
  text: Text;
}

export interface IfThenPlan {
  title: Text;
  items: Item[];
  footnote: Text;
}

export interface Chat {
  heading: Text;
  note: Text;
  messages: ChatMessage[];
  placeholder: Text;
  /** The if-then plan offered after the last turn. */
  plan?: IfThenPlan;
}

export interface ReplyShare {
  label: Text;
  /**
   * @minimum 0
   * @TJS-type integer
   */
  count: number;
}

/** The spread of first replies across samples. The chat shows one of them. */
export interface Replies {
  heading: Text;
  /**
   * @minimum 1
   * @TJS-type integer
   */
  samples: number;
  rows: ReplyShare[];
  note: Text;
}

export interface WordingNotes {
  items: Array<{ title: Text; detail: Rich }>;
}

export interface Variations {
  chips: Text[];
}

export interface RehearseView extends ScreenBase {
  screen: "rehearse";
  title: Text;
  summary: Text;
  modes: Text[];
  panels: {
    chat: Panel<Chat>;
    replies: Panel<Replies>;
    notes: Panel<WordingNotes>;
    variations: Panel<Variations>;
  };
}
