import { useEffect, type ReactNode } from "react";
import type { NavEntry, ScreenId, ShellView } from "../view";
import { useView, variant, type ViewState } from "../data/source";
import { TipProvider } from "../parts/Tip";
import { Link } from "./Link";
import { match, useLocation, type Route } from "./router";
import { SettingsLinks } from "./common";
import { Today } from "../screens/Today";
import { Compare } from "../screens/Compare";
import { Runs } from "../screens/Runs";
import { Rehearse } from "../screens/Rehearse";
import { World } from "../screens/World";
import { Entity } from "../screens/Entity";
import { Ledger } from "../screens/Ledger";
import { Sources } from "../screens/Sources";
import type { SettingLine } from "../view";

const DEFAULT_NAV: NavEntry[] = [
  { screen: "today", label: "Today", href: "/today" },
  { screen: "compare", label: "Compare", href: "/s/atlas-slip" },
  { screen: "runs", label: "Runs", href: "/s/atlas-slip/runs/0417" },
  { screen: "rehearse", label: "Rehearse", href: "/chat/maya" },
  { screen: "world", label: "World", href: "/world" },
  { screen: "entity", label: "Entity card", href: "/world/person/maya" },
  { screen: "ledger", label: "Ledger", href: "/ledger" },
  { screen: "sources", label: "Sources", href: "/sources" },
];

function Side({ shell, current }: { shell: ViewState<ShellView>; current: ScreenId | "missing" }) {
  const nav = shell.status === "ready" ? shell.view.nav : DEFAULT_NAV;
  const foot = shell.status === "ready" ? shell.view.foot : ["Local only"];
  return (
    <div className="side">
      <Link className="brand" href="/today">
        Rehearsal
      </Link>
      <nav aria-label="Screens">
        <ul>
          {nav.map((n) => (
            <li key={n.screen}>
              <Link className="tab" href={n.href} aria-current={n.screen === current ? "page" : undefined}>
                {n.label}
                {n.count !== undefined && (
                  <span className="ct">
                    <span className="sr-only">, </span>
                    {n.count}
                  </span>
                )}
              </Link>
            </li>
          ))}
        </ul>
      </nav>
      <div className="side-foot">
        {foot.map((f) => (
          <p key={f}>{f}</p>
        ))}
      </div>
    </div>
  );
}

/** The frame of every screen: marks when its view model has been read, and ends with its settings. */
export function Frame({ vs, title, settings, children }: { vs: ViewState<unknown>; title: string; settings?: SettingLine[]; children: ReactNode }) {
  useEffect(() => {
    document.title = `${title} · Rehearsal`;
  }, [title]);
  return (
    <main className="screen" data-ready={vs.status !== "loading"}>
      {children}
      <SettingsLinks settings={settings} />
    </main>
  );
}

function Missing() {
  return (
    <main className="screen" data-ready="true">
      <div className="head">
        <div>
          <h1 tabIndex={-1}>No such screen</h1>
          <p>
            There are eight screens, listed on the left. <Link href="/today">Open Today</Link>.
          </p>
        </div>
      </div>
    </main>
  );
}

function Screen({ route, which }: { route: Route; which: string }) {
  switch (route.screen) {
    case "today":
      return <Today which={which} />;
    case "compare":
      return <Compare situation={route.key!} which={which} />;
    case "runs":
      return <Runs which={which} />;
    case "rehearse":
      return <Rehearse which={which} />;
    case "world":
      return <World which={which} />;
    case "entity":
      return <Entity which={which} />;
    case "ledger":
      return <Ledger which={which} />;
    case "sources":
      return <Sources which={which} />;
    default:
      return <Missing />;
  }
}

export function App() {
  const loc = useLocation();
  const route = match(loc.pathname);
  const shell = useView<ShellView>("shell", undefined, "filled");
  const which = variant(loc.search);
  return (
    <TipProvider>
      <div className="app">
        <Side shell={shell} current={route.screen} />
        <Screen key={`${loc.pathname}${loc.search}`} route={route} which={which} />
      </div>
    </TipProvider>
  );
}
