import { Methods } from "./decision/Library";
import type { Graph, Panel as PanelState, Proposal, WorldView } from "../view";
import { useState } from "react";
import { AddPack } from "./AddPack";
import { Interview, useIntake, type Start } from "./intake";
import { Link } from "../app/Link";
import { isLive, pick, served, useView } from "../data/source";
import { Frame } from "../app/App";
import { Btn, Buttons, Head, summaryOf } from "../app/common";
import { Panel } from "../parts/Panel";
import { GroundingBadge, StateBadge, TierBadge } from "../parts/Badge";
import { ItemList } from "../parts/Lists";

const NW = 130, NH = 40, PX = 45;

/** Entities on a grid, joined by labelled arrows. Assumed entities are dashed, not only coloured. */
function WorldGraph({ g }: { g: Graph }) {
  const live = isLive();
  const DX = live ? 235 : 200;
  const DY = live ? 112 : 85;
  const PY = live && g.edges.length ? 51 : 20;
  const cols = Math.max(...g.nodes.map((n) => n.col)) + 1;
  const rowsN = Math.max(...g.nodes.map((n) => n.row)) + 1;
  const W = PX * 2 + DX * (cols - 1) + NW, H = PY * 2 + DY * (rowsN - 1) + NH;
  const at = new Map(g.nodes.map((n) => [n.id, { x: PX + n.col * DX, y: PY + n.row * DY, n }]));
  return (
    <div className="wg-scroll" tabIndex={0} role="region" aria-label="Entities and relations">
      <svg className="wg" style={live ? { width: W, minWidth: W, margin: "auto" } : undefined} viewBox={`0 0 ${W} ${H}`} role={live ? "group" : "img"} aria-label={g.description}>
        <defs>
          <marker id="arrow" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse">
            <path className="wa" d="M0 0L10 5L0 10z" />
          </marker>
        </defs>
        {g.edges.map((e, index) => {
          const a = at.get(e.from), b = at.get(e.to);
          if (!a || !b) return null;
          let d: string, lx: number, ly: number, anchor: "start" | "middle";
          if (live && a.n.row === b.n.row && Math.abs(a.n.col - b.n.col) > 1) {
            // Route a long edge above the intervening nodes.
            const y = a.y - 21 - (index % 2) * 12;
            const x1 = a.x + NW / 2, x2 = b.x + NW / 2;
            d = `M${x1} ${a.y}V${y}H${x2}V${b.y - 2}`;
            [lx, ly, anchor] = [(x1 + x2) / 2, y - 6, "middle"];
          } else if (a.n.row === b.n.row) {
            const right = b.x > a.x;
            const x1 = right ? a.x + NW : a.x, x2 = right ? b.x - 2 : b.x + NW + 2, y = a.y + NH / 2;
            d = `M${x1} ${y}H${x2}`;
            [lx, ly, anchor] = [(x1 + x2) / 2, y - 6, "middle"];
          } else if (a.n.col === b.n.col) {
            const down = b.y > a.y;
            const y1 = down ? a.y + NH : a.y, y2 = down ? b.y - 2 : b.y + NH + 2, x = a.x + NW / 2;
            d = `M${x} ${y1}V${y2}`;
            [lx, ly, anchor] = [x + 8, (y1 + y2) / 2 + 4, "start"];
          } else {
            const down = b.y > a.y;
            const x1 = a.x + NW / 2, y1 = down ? a.y + NH : a.y, x2 = b.x + NW / 2, y2 = down ? b.y - 2 : b.y + NH + 2;
            d = `M${x1} ${y1}L${x2} ${y2}`;
            [lx, ly, anchor] = [(x1 + x2) / 2 + 8, (y1 + y2) / 2, "start"];
          }
          const label = live ? e.label.split(" · ")[0] : e.label;
          return (
            <g key={`${e.from}-${e.to}-${index}`}>
              <path className="we" d={d} markerEnd="url(#arrow)" />
              <text className="wl" x={lx} y={ly} textAnchor={anchor}>
                {live && label.length > 14 ? label.slice(0, 13) + "…" : label}
              </text>
            </g>
          );
        })}
        {[...at.values()].map(({ x, y, n }) => (
          <a key={n.id} href={live ? `/world/${n.kind}/${n.id}` : undefined} aria-label={live ? n.label : undefined}>
          {live && <title>{n.label} · {n.kind}</title>}
          <g data-node={n.id} data-scored={String(n.scored)}>
            <rect className={`wn${n.you ? " wn-a" : ""}${n.scored ? "" : " wn-d"}`} x={x} y={y} width={NW} height={NH} rx={6} />
            <text className="wt" x={x + NW / 2} y={y + 18} textAnchor="middle">
              {live && n.label.length > 18 ? n.label.slice(0, 17) + "…" : n.label}
            </text>
            <text className="wk" x={x + NW / 2} y={y + 32} textAnchor="middle">
              {live && n.kind.length > 10 && !n.scored ? `${n.kind.slice(0, 9)}… · assumed` : n.scored ? n.kind : `${n.kind} · assumed`}
            </text>
          </g>
          </a>
        ))}
      </svg>
      {live && g.edges.length > 0 && <div className="src relation-list">{g.edges.map((e, index) => {
        const a = at.get(e.from)?.n, b = at.get(e.to)?.n;
        return a && b && <div key={index}><Link href={`/world/${a.kind}/${a.id}`}>{a.label}</Link> → {b.label} · {e.label}</div>;
      })}</div>}
    </div>
  );
}

function Proposals({ items, decide }: { items: Proposal[]; decide: (item: Proposal, label: string) => void }) {
  return (
    <div className="prop">
      {items.map((it) => (
        <div key={it.id ?? it.name}>
          <span>
            <b>{it.name}</b>
            {it.kind && ` · ${it.kind}`}
            <small>{it.detail}</small>
          </span>
          {it.badge ? <StateBadge badge={it.badge} /> : it.actions && it.id ? (
            <span className="actions">{it.actions.map((label) => <button key={label} type="button" className="btn btn-s" onClick={() => decide(it, label)}>{label}</button>)}</span>
          ) : it.actions ? <Buttons labels={it.actions} /> : null}
        </div>
      ))}
    </div>
  );
}

export function World({ which }: { which: string }) {
  const live = isLive();
  const { act, busy, notice } = useIntake();
  const [start, setStart] = useState<Start>();
  const [showFolder, setShowFolder] = useState(false);
  function open(s?: Start) {
    setStart(s);
    if (s) requestAnimationFrame(() => document.querySelector('[data-panel="world.intake"]')?.scrollIntoView({ block: "nearest" }));
  }
  function decide(item: Proposal, label: string) {
    if (label === "Define a kind") return open({ id: item.id, name: item.name });
    const action = label === "Add" ? "confirm" : label === "Merge" ? "merge" : label === "Undo merge" ? "undo" : "ignore";
    void act(action, { id: item.id });
  }
  const vs = useView<WorldView>("world", undefined, which);
  const p = <T,>(f: (v: WorldView) => PanelState<T>) => pick(vs, f);
  const graph = p((v) => v.panels.graph);
  const intake = p((v) => v.panels.intake);
  const packs = (
    <Panel id="world.packs" title="Packs" note="tiers 3 and 4 are earned on your ledger" panel={p((v) => v.panels.packs)} isEmpty={(d) => !live && d.items.length === 0} empty="No pack is installed.">
      {(d) => (
        <>
          <div className="klist">
            {d.items.map((k) => (
              <div key={k.name}>
                <b>
                  {k.name} {k.version && <span>{k.version}</span>}
                </b>
                <small>{k.detail}</small>
                <TierBadge tier={k.tier} name={k.tierName} />
              </div>
            ))}
          </div>
          <div className="hr" />
          {live ? <AddPack /> : <Buttons labels={["Add a pack"]} />}
        </>
      )}
    </Panel>
  );
  return (
    <Frame vs={vs} title="World" settings={vs.status === "ready" ? vs.view.settings : undefined}>
      <Head
        title="World"
        summary={summaryOf(vs.status, () => (vs.status === "ready" ? vs.view.summary : ""), vs.status === "failed" ? vs.error : undefined)}
        actions={
          <>
            {live ? <>
              <button className="btn" type="button" aria-expanded={showFolder} onClick={() => setShowFolder(!showFolder)}>Kind files</button>
              <button className="btn btn-p" type="button" onClick={() => open({})}>Add something</button>
            </> : <>
              <Btn action={{ label: "Open kind files" }} />
              <Btn action={{ label: "Add something", primary: true }} />
            </>}
          </>
        }
      />
      <div className="stack">
        {showFolder && intake.status === "ready" && <div className="src">Edit YAML in <code>{intake.data.folder}</code>. Reload World to validate your changes.</div>}
        {!start && notice}
        <Panel id="world.graph" title="Entities and relations" note="solid box: scored or exact · dashed box: assumed, not scored yet" panel={p((v) => v.panels.graph)} isEmpty={(d) => d.nodes.length === 0} empty="No entities yet. Add a source or describe something to add.">
          {(d) => <WorldGraph g={d} />}
        </Panel>
        <div className="two">
          <div className="stack">
            <Panel id="world.kinds" title="Kinds" note="how each is modelled" panel={p((v) => v.panels.kinds)} isEmpty={(d) => d.items.length === 0} empty="No kinds yet. A pack or intake adds them.">
              {(d) => (
                <div className="klist">
                  {d.items.map((k) => (
                    <div key={k.name}>
                      <b>
                        {k.name} <span>{k.count}</span>
                      </b>
                      <small className="modelled">
                        {k.modelled.map((m, i) => (
                          <span key={m.part}>
                            {i > 0 && "· "}
                            {m.part}: <GroundingBadge grounding={m.grounding} />
                            {m.detail && ` ${m.detail}`}
                          </span>
                        ))}
                      </small>
                      <StateBadge badge={k.badge} />
                      {k.about && <small>{k.about}</small>}
                      {k.notes?.map((note) => <small key={note} className="hygiene">{note}</small>)}
                      {!!k.attributes?.length && <details className="kind-attributes"><summary>{k.attributes.length} {k.attributes.length === 1 ? "attribute" : "attributes"}</summary>
                        {k.attributes.map((a) => <p key={a.label}><b>{a.label}</b> · {a.value}</p>)}
                      </details>}
                    </div>
                  ))}
                </div>
              )}
            </Panel>
            <Panel id="world.found" title="Found in your records" note="counted, not guessed" panel={p((v) => v.panels.found)} isEmpty={(d) => d.items.length + d.merges.length + d.unclassified.length === 0} empty="Nothing new found in your records.">
              {(d) => (
                <>
                  {d.items.length > 0 && <Proposals decide={decide} items={d.items} />}
                  {d.merges.length > 0 && (
                    <>
                      <div className="hr" />
                      <h3 className="ai-h">The same thing twice?</h3>
                      <Proposals decide={decide} items={d.merges} />
                    </>
                  )}
                  {d.unclassified.length > 0 && (
                    <>
                      <div className="hr" />
                      <h3 className="ai-h">Fits no kind</h3>
                      <Proposals decide={decide} items={d.unclassified} />
                    </>
                  )}
                </>
              )}
            </Panel>
            {!live && packs}
          </div>
          <div className="stack">
            <Panel id="world.intake" title="Intake" note={live ? "drafts stay out of forecasts" : "nothing is saved until you confirm"} panel={p((v) => v.panels.intake)} isEmpty={(d) => !live && d.messages.length === 0 && d.draft.length === 0} empty="No intake is open. “Add something” starts one.">
              {(d) => live ? <>
                {start && notice}
                <Interview key={start?.draft?.id ?? start?.id ?? (start ? "new" : "review")} nodes={graph.status === "ready" ? graph.data.nodes : []}
                  intake={d} start={start} open={open} act={act} busy={busy} />
              </> : (
                <>
                  <div className="chat">
                    {d.messages.map((m, i) => (
                      <div key={i} className={m.from === "you" ? "msg me" : "msg"}>
                        <div className="meta">
                          <b>{m.from === "you" ? "You" : "Rehearsal"}</b>
                          {m.meta && <span>{m.meta}</span>}
                        </div>
                        <p>{m.text}</p>
                      </div>
                    ))}
                  </div>
                  <dl className="draft" aria-label="Draft">
                    {d.draft.map((r) => (
                      <div key={r.term} style={{ display: "contents" }}>
                        <dt>{r.term}</dt>
                        <dd>
                          {r.term === "behaviour" && r.grounding ? (
                            <>
                              <GroundingBadge grounding={r.grounding} /> {r.value}
                            </>
                          ) : (
                            r.value
                          )}
                          {r.tag && (
                            <>
                              {" "}
                              <span className="tag">{r.tag}</span>
                            </>
                          )}
                          {r.sub && <small>{r.sub}</small>}
                        </dd>
                      </div>
                    ))}
                  </dl>
                  <div className="hr" />
                  <div className="foot-row">
                    <span className="src">{d.footnote}</span>
                    <span className="actions">
                      <Btn action={{ label: "Discard" }} />
                      <Btn action={{ label: "Edit" }} />
                      <Btn action={{ label: "Confirm", primary: true }} />
                    </span>
                  </div>
                </>
              )}
            </Panel>
            {live && packs}
            {live && served("today") && <Methods />}
            {!live && <Panel id="world.methods" title="Methods" note="background the advisor may draw on" panel={p((v) => v.panels.methods)} isEmpty={(d) => d.items.length === 0 && d.playbook.length === 0} empty="No method is attached and the playbook is empty.">
              {(d) => (
                <>
                  <div className="klist">
                    {d.items.map((k) => (
                      <div key={k.name}>
                        <b>
                          {k.name} <span>{k.source}</span>
                        </b>
                        <small>{k.detail}</small>
                        <StateBadge badge={k.badge} />
                      </div>
                    ))}
                  </div>
                  <div className="hr" />
                  <Buttons labels={["Add a method"]} />
                  {d.playbook.length > 0 && (
                    <>
                      <div className="hr" />
                      <h3 className="ai-h">Playbook · lessons with their record</h3>
                      <ItemList items={d.playbook} />
                    </>
                  )}
                </>
              )}
            </Panel>}
          </div>
        </div>
      </div>
    </Frame>
  );
}
