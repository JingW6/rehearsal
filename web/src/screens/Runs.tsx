import type { Branch, Panel as PanelState, RunsView } from "../view";
import { pick, useView } from "../data/source";
import { Frame } from "../app/App";
import { Btn, Head, summaryOf } from "../app/common";
import { Panel } from "../parts/Panel";
import { ShareBar } from "../parts/ShareBar";
import { RunTimeline } from "../parts/RunTimeline";

/** The paths, flattened in order: each branch, then its children, indented. */
function rows(items: Branch[], level: 1 | 2): Array<{ b: Branch; level: 1 | 2 }> {
  return items.flatMap((b) => [{ b, level }, ...(b.children ? rows(b.children, 2) : [])]);
}

function Branches({ items, root }: { items: Branch[]; root: number }) {
  return (
    <>
      {rows(items, 1).map(({ b, level }, i) => (
        <div key={i} role="listitem">
          <ShareBar
            variant="tree"
            className={`l${level}${b.selected ? " sel" : ""}`}
            label={b.label}
            share={b.share}
            detail={b.count !== undefined ? `${b.count} of ${root} runs` : undefined}
            marker={b.thisRun ? <em>this run</em> : undefined}
          />
        </div>
      ))}
    </>
  );
}

export function Runs({ which }: { which: string }) {
  const vs = useView<RunsView>("runs", undefined, which);
  const p = <T,>(f: (v: RunsView) => PanelState<T>) => pick(vs, f);
  const title = vs.status === "ready" ? vs.view.title : "Runs";
  return (
    <Frame vs={vs} title={title} settings={vs.status === "ready" ? vs.view.settings : undefined}>
      <Head
        title={title}
        summary={summaryOf(vs.status, () => (vs.status === "ready" ? vs.view.summary : ""), vs.status === "failed" ? vs.error : undefined)}
        actions={
          <>
            <Btn action={{ label: "Previous run" }} />
            <Btn action={{ label: "Next run on this path" }} />
            <Btn action={{ label: "Fork from a step", primary: true }} />
          </>
        }
      />
      <div className="cols cols-l">
        <Panel id="runs.tree" title="Where the runs went" heading={(d) => ({ title: d.heading })} panel={p((v) => v.panels.tree)} isEmpty={(d) => d.branches.length === 0} empty="No run has finished yet.">
          {(d) => (
            <>
              <div className="tree" role="list" aria-label={d.heading}>
                <div className="tree-root" role="listitem">
                  <span>{d.root.label}</span>
                  <b>{d.root.count}</b>
                </div>
                <Branches items={d.branches} root={d.root.count} />
              </div>
              <p className="src" style={{ margin: "12px 0 0" }}>
                {d.note}
              </p>
            </>
          )}
        </Panel>
        <Panel id="runs.run" title="Run" heading={(d) => ({ title: d.heading, note: d.note })} panel={p((v) => v.panels.run)} isEmpty={(d) => d.events.length === 0} empty="No run is selected.">
          {(d) => (
            <RunTimeline>
              {d.events.map((e, i) => (
                <li key={i} data-kind={e.kind}>
                  <time>{e.time}</time>
                  <span className="glyph" aria-hidden="true">
                    {e.glyph}
                  </span>
                  <div>
                    <span className="who">
                      {e.who} <small>· {e.channel}</small>
                    </span>
                    <p>{e.text}</p>
                    {e.kind === "simulated" && (
                      <>
                        <span className="src" data-grounded="">
                          {e.grounded}
                        </span>
                        {e.state && e.state.length > 0 && (
                          <div className="gm" data-state-line="">
                            {e.state.map((s, j) => (
                              <span key={j}>
                                {j > 0 && " · "}
                                <b>{s.label}</b> {s.text}
                              </span>
                            ))}
                          </div>
                        )}
                      </>
                    )}
                  </div>
                </li>
              ))}
            </RunTimeline>
          )}
        </Panel>
      </div>
    </Frame>
  );
}
