import { useRef, useState, type DragEvent } from "react";
import type { DataHome, Panel as PanelState, SourcesView } from "../view";
import { isLive, pick, useView } from "../data/source";
import { Frame } from "../app/App";
import { Btn, Head } from "../app/common";
import { Panel } from "../parts/Panel";
import { StateBadge } from "../parts/Badge";
import { Table } from "../parts/Table";
import { Figures } from "../parts/Lists";

/**
 * Export is one click. Delete asks twice and shows what will go. Served live, neither is
 * offered until it works (package 6.3): a screen offers only what it can do.
 */
function Home({ d, live }: { d: DataHome; live: boolean }) {
  const [asking, setAsking] = useState(false);
  const [note, setNote] = useState<string | null>(null);
  const del = useRef<HTMLButtonElement>(null);
  const keep = useRef<HTMLButtonElement>(null);
  const close = () => {
    setAsking(false);
    setTimeout(() => del.current?.focus());
  };
  if (live) return <Figures figures={d.figures} />;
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

/** What the server said, in words: its `error`, or the status. */
async function refusal(res: Response): Promise<string> {
  const said = await res.json().then(
    (b: { error?: unknown }) => (typeof b?.error === "string" ? b.error : null),
    () => null,
  );
  return said ?? `the server answered ${res.status}`;
}

type Count = { added?: number };

/** "Sync now": one sync of every source the app reads by itself. The view follows by itself. */
async function syncNow(): Promise<string> {
  const res = await fetch("/sync", { method: "POST", headers: { "content-type": "application/json" }, body: "{}" });
  if (!res.ok) return `Sync failed: ${await refusal(res)}.`;
  const r = (await res.json()) as { sources?: { source: string; counts: Count }[]; failed?: [string, string][] };
  const read = r.sources ?? [];
  const failed = r.failed ?? [];
  const added = read.reduce((n, s) => n + (s.counts.added ?? 0), 0);
  if (failed.length > 0) return `Sync failed for ${failed.map(([s]) => s).join(", ")}.`;
  if (read.length === 0) return "Synced: no source reads by itself yet. Add an export file to bring in more.";
  return `Synced ${read.length} ${read.length === 1 ? "source" : "sources"}: ${added} new ${added === 1 ? "record" : "records"}.`;
}

function isMail(file: File) {
  return /\.(mbox|pst)$/i.test(file.name);
}

/** Read a dropped or chosen export using the importer for its file extension. */
async function dropFile(f: File, addresses: string): Promise<string> {
  const headers = new Headers();
  if (addresses && isMail(f)) headers.set("X-Rehearsal-Me", addresses);
  const res = await fetch(`/drop?name=${encodeURIComponent(f.name)}`, { method: "POST", headers, body: f });
  if (!res.ok) return `${f.name} was not read: ${await refusal(res)}.`;
  const r = (await res.json()) as { source: string; counts: Count };
  const added = r.counts.added ?? 0;
  return `Read ${f.name} into ${r.source}: ${added} new ${added === 1 ? "record" : "records"}.`;
}

export function Sources({ which }: { which: string }) {
  const vs = useView<SourcesView>("sources", undefined, which);
  const p = <T,>(f: (v: SourcesView) => PanelState<T>) => pick(vs, f);
  const live = isLive();
  const [note, setNote] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [over, setOver] = useState(false);
  const chooser = useRef<HTMLInputElement>(null);
  const email = useRef<HTMLInputElement>(null);
  const run = async (work: () => Promise<string>) => {
    setBusy(true);
    setNote(null);
    try {
      setNote(await work());
    } catch (e) {
      setNote(`The server did not answer: ${e instanceof Error ? e.message : String(e)}.`);
    } finally {
      setBusy(false);
    }
  };
  const files = (list: FileList | null) => {
    const all = Array.from(list ?? []);
    if (all.some(isMail) && email.current && !email.current.reportValidity()) return;
    const addresses = email.current?.value.trim() ?? "";
    if (all.length > 0) run(async () => (await Promise.all(all.map((file) => dropFile(file, addresses)))).join(" "));
  };
  const drop = live
    ? {
        onDragOver: (e: DragEvent) => {
          e.preventDefault();
          setOver(true);
        },
        onDragLeave: () => setOver(false),
        onDrop: (e: DragEvent) => {
          e.preventDefault();
          setOver(false);
          files(e.dataTransfer.files);
        },
      }
    : {};
  return (
    <Frame vs={vs} title="Sources" settings={vs.status === "ready" ? vs.view.settings : undefined}>
      <Head
        title="Sources"
        summary={vs.status === "failed" ? `Could not load this screen. ${vs.error}` : live
          ? "Read-only. For mail, enter your email addresses in Inbox before choosing Add a source."
          : "Read-only. Each source lists exactly which people and channels it may read."}
        actions={
          <>
            <button
              className="btn"
              type="button"
              disabled={busy}
              onClick={() => (live ? run(syncNow) : setNote("Nothing was synced: this build shows example data only."))}
            >
              Sync now
            </button>
            {live ? (
              <>
                <button className="btn btn-p" type="button" disabled={busy} onClick={() => chooser.current?.click()}>
                  Add a source
                </button>
                <input
                  ref={chooser}
                  type="file"
                  hidden
                  multiple
                  aria-label="An export file to add"
                  onChange={(e) => {
                    files(e.currentTarget.files);
                    e.currentTarget.value = "";
                  }}
                />
              </>
            ) : (
              <Btn action={{ label: "Add a source" }} />
            )}
          </>
        }
      />
      {note && (
        <p className="done-note" role="status" data-note="">
          {note}
        </p>
      )}
      <div className="stack">
        <Panel id="sources.sources" title="Sources" headless flush panel={p((v) => v.panels.sources)} isEmpty={(d) => d.rows.length === 0} empty={live ? "No source yet. Start with Add a source: choose a mail, calendar or bank export, and it is read at once." : "No source is connected. Add one, or drop an export into the inbox."}>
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
        <div className={over ? "drop over" : "drop"} data-drop={live ? "" : undefined} {...drop}>
          <Panel
            id="sources.inbox"
            title="Inbox"
            note={live ? "drop a file here or choose Add a source" : "drop a file, paste a link, or let a coding agent push records"}
            panel={p((v) => v.panels.inbox)}
            isEmpty={(d) => !live && d.items.length === 0}
            empty="The inbox is empty. Drop a file into ~/Rehearsal/inbox."
          >
            {(d) => live ? (
              <div className="inbox-import">
                <p>Mail, calendar and bank exports are read at once. Only unrestricted sources keep a copy in the inbox folder.</p>
                <div className="actions">
                  <label htmlFor="mail-addresses">Your email addresses</label>
                  <input id="mail-addresses" ref={email} type="email" multiple disabled={busy}
                    autoComplete="off" placeholder="you@example.com" aria-describedby="mail-hint" />
                  <span id="mail-hint">Optional. Separate addresses with commas to identify new mail you sent.</span>
                </div>
              </div>
            ) : (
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
        </div>
        <div className="two">
          <Panel id="sources.home" title="Where data lives" panel={p((v) => v.panels.home)} isEmpty={(d) => d.figures.length === 0} empty="No data is stored yet.">
            {(d) => <Home d={d} live={live} />}
          </Panel>
          <Panel id="sources.never" title="Never read" panel={p((v) => v.panels.never)} isEmpty={(d) => d.items.length === 0} empty="Nothing is excluded. Every source reads only the scope listed above.">
            {(d) => <p style={{ fontSize: "var(--t-sm)", margin: 0 }}>{d.items.join(" · ")}</p>}
          </Panel>
        </div>
      </div>
    </Frame>
  );
}
