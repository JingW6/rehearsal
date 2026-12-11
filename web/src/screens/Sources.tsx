import { useRef, useState } from "react";
import type { DataHome, Panel as PanelState, SourcesView } from "../view";
import { pick, useView } from "../data/source";
import { Frame } from "../app/App";
import { Btn, Head } from "../app/common";
import { Panel } from "../parts/Panel";
import { StateBadge } from "../parts/Badge";
import { Table } from "../parts/Table";
import { Figures } from "../parts/Lists";

/** Export is one click. Delete asks twice and shows what will go. */
function Home({ d }: { d: DataHome }) {
  const [asking, setAsking] = useState(false);
  const [note, setNote] = useState<string | null>(null);
  const del = useRef<HTMLButtonElement>(null);
  const keep = useRef<HTMLButtonElement>(null);
  const close = () => {
    setAsking(false);
    setTimeout(() => del.current?.focus());
  };
  return (
    <>
      <Figures figures={d.figures} />
      <div className="hr" />
      <div className="actions">
        <button className="btn btn-s" type="button">
          Export everything
        </button>
        <button
          ref={del}
          className="btn btn-s"
          type="button"
          aria-expanded={asking}
          onClick={() => {
            setNote(null);
            setAsking(true);
            setTimeout(() => keep.current?.focus());
          }}
        >
          Delete everything
        </button>
      </div>
      {asking && (
        <div className="ask-twice" role="alertdialog" aria-labelledby="del-q" aria-describedby="del-what">
          <p id="del-q" style={{ margin: 0 }}>
            <b>This deletes, with no way back:</b>
          </p>
          <ul id="del-what">
            {d.deletes.map((x) => (
              <li key={x}>{x}</li>
            ))}
          </ul>
          <div className="actions">
            <button ref={keep} className="btn btn-s" type="button" onClick={close}>
              Keep everything
            </button>
            <button
              className="btn btn-s"
              type="button"
              onClick={() => {
                // Deleting belongs to a later package; this build runs on example data.
                setNote("Nothing was deleted: this build shows example data only.");
                close();
              }}
            >
              Delete everything for good
            </button>
          </div>
        </div>
      )}
      {note && (
        <p className="done-note" role="status">
          {note}
        </p>
      )}
    </>
  );
}

export function Sources({ which }: { which: string }) {
  const vs = useView<SourcesView>("sources", undefined, which);
  const p = <T,>(f: (v: SourcesView) => PanelState<T>) => pick(vs, f);
  return (
    <Frame vs={vs} title="Sources" settings={vs.status === "ready" ? vs.view.settings : undefined}>
      <Head
        title="Sources"
        summary={vs.status === "failed" ? `Could not load this screen. ${vs.error}` : "Read-only. Each source lists exactly which people and channels it may read."}
        actions={<Btn action={{ label: "Add a source" }} />}
      />
      <div className="stack">
        <Panel id="sources.sources" title="Sources" headless flush panel={p((v) => v.panels.sources)} isEmpty={(d) => d.rows.length === 0} empty="No source is connected. Add one, or drop an export into the inbox.">
          {(d) => (
            <>
              <Table className="srcs" label="Sources" head={["Source", "How it connects", "Scope", { label: "Records", className: "num" }, "Last sync", "State"]}>
                {d.rows.map((r) => (
                  <tr key={r.name}>
                    <td className="k">
                      {r.name}
                      {r.area && <small>{r.area}</small>}
                    </td>
                    <td>
                      {r.how}
                      {r.howNote && <small>{r.howNote}</small>}
                    </td>
                    <td>{r.scope}</td>
                    <td className="num">{r.records}</td>
                    <td>{r.lastSync}</td>
                    <td>
                      <StateBadge badge={r.state} />
                      {r.stateNote && <small>{r.stateNote}</small>}
                    </td>
                  </tr>
                ))}
              </Table>
              <div className="panel-f">
                <p className="src" style={{ margin: 0 }}>
                  {d.footnote}
                </p>
              </div>
            </>
          )}
        </Panel>
        <Panel id="sources.inbox" title="Inbox" note="drop a file, paste a link, or let a coding agent push records" panel={p((v) => v.panels.inbox)} isEmpty={(d) => d.items.length === 0} empty="The inbox is empty. Drop a file into ~/Rehearsal/inbox.">
          {(d) => (
            <div className="klist">
              {d.items.map((it) => (
                <div key={it.name}>
                  <b>
                    {it.name} <span>{it.type}</span>
                  </b>
                  <small>{it.detail}</small>
                  <StateBadge badge={it.badge} />
                </div>
              ))}
            </div>
          )}
        </Panel>
        <div className="two">
          <Panel id="sources.home" title="Where data lives" panel={p((v) => v.panels.home)} isEmpty={(d) => d.figures.length === 0} empty="No data is stored yet.">
            {(d) => <Home d={d} />}
          </Panel>
          <Panel id="sources.never" title="Never read" panel={p((v) => v.panels.never)} isEmpty={(d) => d.items.length === 0} empty="Nothing is excluded. Every source reads only the scope listed above.">
            {(d) => <p style={{ fontSize: "var(--t-sm)", margin: 0 }}>{d.items.join(" · ")}</p>}
          </Panel>
        </div>
      </div>
    </Frame>
  );
}
