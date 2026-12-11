// The one place the screens get their data. In this package every view model is a
// fixture file under /fixtures, read from 127.0.0.1 like any other built file. Later
// packages (2.4, 3.4, 4.5) point these functions at the server and change nothing else.
import { useEffect, useState } from "react";
import type { Panel } from "../view";

export type ViewState<V> = { status: "loading" } | { status: "failed"; error: string } | { status: "ready"; view: V };

/** Which fixture to show: ?fixture=empty, loading, failed, or another named variant. */
export function variant(search = window.location.search): string {
  const v = new URLSearchParams(search).get("fixture");
  return v && /^[\w-]+$/.test(v) ? v : "filled";
}

export function viewUrl(view: string, key: string | undefined, which: string): string {
  return key ? `/fixtures/${view}/${key}.${which}.json` : `/fixtures/${view}/${which}.json`;
}

/** The link to one line of settings.toml. */
export function settingsHref(line: number): string {
  return `/fixtures/settings.toml#L${line}`;
}

export async function loadView<V>(view: string, key?: string, which = variant()): Promise<V> {
  const res = await fetch(viewUrl(view, key, which), { headers: { accept: "application/json" } });
  if (!res.ok) throw new Error(`The view model was not found: ${res.status} ${res.statusText || "error"}.`);
  return (await res.json()) as V;
}

export function useView<V>(view: string, key?: string, which = variant()): ViewState<V> {
  const [state, setState] = useState<ViewState<V>>({ status: "loading" });
  useEffect(() => {
    let live = true;
    setState({ status: "loading" });
    loadView<V>(view, key, which).then(
      (v) => live && setState({ status: "ready", view: v }),
      (e: unknown) => live && setState({ status: "failed", error: e instanceof Error ? e.message : String(e) }),
    );
    return () => {
      live = false;
    };
  }, [view, key, which]);
  return state;
}

/** One panel of a view, or the view's own loading or failed state. */
export function pick<V, T>(vs: ViewState<V>, f: (v: V) => Panel<T>): Panel<T> {
  if (vs.status === "loading") return { status: "loading" };
  if (vs.status === "failed") return { status: "failed", error: vs.error };
  return f(vs.view);
}
