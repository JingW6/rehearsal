import type { Figure, Panel, ScreenBase, StateBadge, Text } from "./common";

export interface SourceRow {
  name: Text;
  area?: Text;
  how: Text;
  howNote?: Text;
  /** Scope is per person and per channel. */
  scope: Text;
  records: Text;
  lastSync: Text;
  /** Synced, stale, needs sign-in. A stale or signed-out source says so in words. */
  state: StateBadge;
  stateNote?: Text;
}

export interface SourceList {
  rows: SourceRow[];
  footnote: Text;
}

export interface InboxItem {
  name: Text;
  type: Text;
  /** The receipt: what the app made of it. */
  detail: Text;
  badge: StateBadge;
}

export interface Inbox {
  items: InboxItem[];
}

export interface DataHome {
  figures: Figure[];
  /** What "Delete everything" would remove, shown before the second ask. */
  deletes: Text[];
}

export interface NeverRead {
  items: Text[];
}

export interface SourcesView extends ScreenBase {
  screen: "sources";
  panels: {
    sources: Panel<SourceList>;
    inbox: Panel<Inbox>;
    home: Panel<DataHome>;
    never: Panel<NeverRead>;
  };
}
