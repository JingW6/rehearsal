import { useEffect, useState } from "react";
import type { ScreenId } from "../view";
import { served } from "../data/source";

export interface Route {
  screen: ScreenId | "missing";
  /** The situation, run or entity the screen is about. */
  key?: string;
  run?: string;
}

/** Where `/` leads, the link `rehearsal up` prints: Today, or Sources while the server
 * does not fill Today. */
export function landing(): string {
  return served("today") ? "/today" : "/sources";
}

/** The paths of the mock-up's address bar (design section 09). `/` is the landing screen. */
export function match(pathname: string): Route {
  const p = pathname.replace(/\/+$/, "") || "/";
  let m: RegExpMatchArray | null;
  if (p === "/") return match(landing());
  if (p === "/today") return { screen: "today" };
  if ((m = p.match(/^\/s\/([\w-]+)$/))) return { screen: "compare", key: m[1] };
  if ((m = p.match(/^\/s\/([\w-]+)\/runs\/([\w-]+)$/))) return { screen: "runs", key: m[1], run: m[2] };
  if ((m = p.match(/^\/chat\/((?:[\w.-]|%[a-fA-F0-9]{2})+)$/))) {
    try {
      return { screen: "rehearse", key: decodeURIComponent(m[1]) };
    } catch {
      return { screen: "missing" };
    }
  }
  if (p === "/world") return { screen: "world" };
  if ((m = p.match(/^\/world\/([\w-]+)\/([\w-]+)$/))) return { screen: "entity", key: m[2] };
  if (p === "/ledger") return { screen: "ledger" };
  if (p === "/sources") return { screen: "sources" };
  return { screen: "missing" };
}

const listeners = new Set<() => void>();

export function navigate(href: string) {
  window.history.pushState(null, "", href);
  listeners.forEach((l) => l());
}

export function useLocation() {
  const [loc, setLoc] = useState(() => ({ pathname: window.location.pathname, search: window.location.search }));
  useEffect(() => {
    const update = () => setLoc({ pathname: window.location.pathname, search: window.location.search });
    listeners.add(update);
    window.addEventListener("popstate", update);
    return () => {
      listeners.delete(update);
      window.removeEventListener("popstate", update);
    };
  }, []);
  return loc;
}
