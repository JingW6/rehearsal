import type { ReactNode } from "react";
import type { Caveat, Panel as PanelState } from "../view";

export type PanelShown = "filled" | "empty" | "loading" | "failed";

/** A card: the bordered surface every panel, situation and tile sits on. */
export function Card({ as: Tag = "div", className = "", children, ...rest }: { as?: "div" | "article" | "section"; className?: string; children: ReactNode } & Record<string, unknown>) {
  return (
    <Tag className={`card ${className}`.trim()} {...rest}>
      {children}
    </Tag>
  );
}

export function LoadingState() {
  return (
    <div className="state-loading" role="status">
      <i aria-hidden="true" />
      <i aria-hidden="true" />
      <i aria-hidden="true" />
      <p>Loading…</p>
    </div>
  );
}

export function EmptyState({ text }: { text: string }) {
  return (
    <p className="state-empty" data-empty="">
      {text}
    </p>
  );
}

export function FailedState({ error }: { error: string }) {
  return (
    <div className="state-failed">
      <b>Could not load this panel.</b>
      {error}
    </div>
  );
}

export function CaveatLine({ caveat }: { caveat: Caveat }) {
  return (
    <p className="caveat" data-caveat={caveat.kind}>
      <b>{caveat.kind === "partial" ? "Partial:" : "Stale:"}</b> {caveat.text}
    </p>
  );
}

export function shownState<T>(panel: PanelState<T>, isEmpty: (d: T) => boolean): PanelShown {
  if (panel.status === "loading") return "loading";
  if (panel.status === "failed") return "failed";
  return isEmpty(panel.data) ? "empty" : "filled";
}

interface Props<T> {
  /** `screen.panel`, such as today.health. */
  id: string;
  title: string;
  note?: ReactNode;
  /** Title and note that depend on the data, once it is there. */
  heading?: (d: T) => { title?: string; note?: ReactNode };
  panel: PanelState<T>;
  isEmpty: (d: T) => boolean;
  /** What the empty state says. */
  empty: string;
  children: (d: T) => ReactNode;
  /** Filled, the content draws its own cards: no frame, and the title is for screen readers. */
  bare?: boolean;
  /** Filled, the title is for screen readers only. */
  headless?: boolean;
  /** Filled, the content runs to the frame's edges (tables). */
  flush?: boolean;
  className?: string;
}

/** A panel with its four states: filled, empty, loading, failed. */
export function Panel<T>({ id, title, note, heading, panel, isEmpty, empty, children, bare, headless, flush, className = "" }: Props<T>) {
  const state = shownState(panel, isEmpty);
  const titleId = `${id.replace(".", "-")}-title`;
  const head = panel.status === "ready" && heading ? { title, note, ...heading(panel.data) } : { title, note };
  const caveat = panel.status === "ready" && panel.caveat ? <CaveatLine caveat={panel.caveat} /> : null;
  const common = { "data-panel": id, "data-state": state, "aria-labelledby": titleId, "aria-busy": state === "loading" ? true : undefined };

  if (state === "filled" && bare) {
    return (
      <section {...common} className={className || undefined}>
        <h2 id={titleId} className="sr-only">{head.title}</h2>
        {caveat}
        {children((panel as { data: T }).data)}
      </section>
    );
  }
  const hidden = state === "filled" && headless;
  return (
    <section {...common} className={`panel ${className}`.trim()}>
      <h2 id={titleId} className={hidden ? "sr-only" : "panel-h"}>
        {head.title}
        {head.note ? <span>{head.note}</span> : null}
      </h2>
      {caveat}
      {state === "loading" && <LoadingState />}
      {state === "failed" && <FailedState error={(panel as { error: string }).error} />}
      {state === "empty" && <EmptyState text={empty} />}
      {state === "filled" && (flush ? children((panel as { data: T }).data) : <div className="panel-b">{children((panel as { data: T }).data)}</div>)}
    </section>
  );
}
