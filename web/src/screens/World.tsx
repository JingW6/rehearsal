import type { Graph, Panel as PanelState, Proposal, WorldView } from "../view";
import { pick, useView } from "../data/source";
import { Frame } from "../app/App";
import { Btn, Buttons, Head, summaryOf } from "../app/common";
import { Panel } from "../parts/Panel";
import { GroundingBadge, StateBadge, TierBadge } from "../parts/Badge";
import { ItemList } from "../parts/Lists";

const NW = 130, NH = 40, DX = 200, DY = 85, PX = 45, PY = 20;

/** Entities on a grid, joined by labelled arrows. Assumed entities are dashed, not only coloured. */
function WorldGraph({ g }: { g: Graph }) {
  const cols = Math.max(...g.nodes.map((n) => n.col)) + 1;
  const rowsN = Math.max(...g.nodes.map((n) => n.row)) + 1;
  const W = PX * 2 + DX * (cols - 1) + NW, H = PY * 2 + DY * (rowsN - 1) + NH;
  const at = new Map(g.nodes.map((n) => [n.id, { x: PX + n.col * DX, y: PY + n.row * DY, n }]));
  return (
    <div className="wg-scroll" tabIndex={0} role="region" aria-label="Entities and relations">
      <svg className="wg" viewBox={`0 0 ${W} ${H}`} role="img" aria-label={g.description}>
        <defs>
          <marker id="arrow" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse">
            <path className="wa" d="M0 0L10 5L0 10z" />
          </marker>
        </defs>
        {g.edges.map((e) => {
          const a = at.get(e.from), b = at.get(e.to);
          if (!a || !b) return null;
          let d: string, lx: number, ly: number, anchor: "start" | "middle";
          if (a.n.row === b.n.row) {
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
          return (
            <g key={`${e.from}-${e.to}`}>
              <path className="we" d={d} markerEnd="url(#arrow)" />
              <text className="wl" x={lx} y={ly} textAnchor={anchor}>
                {e.label}
              </text>
            </g>
          );
        })}
        {[...at.values()].map(({ x, y, n }) => (
          <g key={n.id} data-node={n.id} data-scored={String(n.scored)}>
            <rect className={`wn${n.you ? " wn-a" : ""}${n.scored ? "" : " wn-d"}`} x={x} y={y} width={NW} height={NH} rx={6} />
            <text className="wt" x={x + NW / 2} y={y + 18} textAnchor="middle">
              {n.label}
            </text>
            <text className="wk" x={x + NW / 2} y={y + 32} textAnchor="middle">
              {n.scored ? n.kind : `${n.kind} · assumed`}
            </text>
          </g>
        ))}
      </svg>
    </div>
  );
}

function Proposals({ items }: { items: Proposal[] }) {
  return (
    <div className="prop">
      {items.map((it) => (
        <div key={it.name}>
          <span>
            <b>{it.name}</b>
            {it.kind && ` · ${it.kind}`}
            <small>{it.detail}</small>
          </span>
          {it.badge ? <StateBadge badge={it.badge} /> : it.actions ? <Buttons labels={it.actions} /> : null}
        </div>
      ))}
    </div>
  );
}

export function World({ which }: { which: string }) {
  const vs = useView<WorldView>("world", undefined, which);
  const p = <T,>(f: (v: WorldView) => PanelState<T>) => pick(vs, f);
  return (
    <Frame vs={vs} title="World" settings={vs.status === "ready" ? vs.view.settings : undefined}>
      <Head
        title="World"
        summary={summaryOf(vs.status, () => (vs.status === "ready" ? vs.view.summary : ""), vs.status === "failed" ? vs.error : undefined)}
        actions={
          <>
            <Btn action={{ label: "Open kind files" }} />
            <Btn action={{ label: "Add something", primary: true }} />
          </>
        }
      />
      <div className="stack">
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
                    </div>
                  ))}
                </div>
              )}
            </Panel>
            <Panel id="world.found" title="Found in your records" note="counted, not guessed" panel={p((v) => v.panels.found)} isEmpty={(d) => d.items.length + d.merges.length + d.unclassified.length === 0} empty="Nothing new found in your records.">
              {(d) => (
                <>
                  {d.items.length > 0 && <Proposals items={d.items} />}
                  {d.merges.length > 0 && (
                    <>
                      <div className="hr" />
                      <h3 className="ai-h">The same thing twice?</h3>
                      <Proposals items={d.merges} />
                    </>
                  )}
                  {d.unclassified.length > 0 && (
                    <>
                      <div className="hr" />
                      <h3 className="ai-h">Fits no kind</h3>
                      <Proposals items={d.unclassified} />
                    </>
                  )}
                </>
              )}
            </Panel>
            <Panel id="world.packs" title="Packs" note="tiers 3 and 4 are earned on your ledger" panel={p((v) => v.panels.packs)} isEmpty={(d) => d.items.length === 0} empty="No pack is installed.">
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
                  <Buttons labels={["Add a pack"]} />
                </>
              )}
            </Panel>
          </div>
          <div className="stack">
            <Panel id="world.intake" title="Intake" note="nothing is saved until you confirm" panel={p((v) => v.panels.intake)} isEmpty={(d) => d.messages.length === 0 && d.draft.length === 0} empty="No intake is open. “Add something” starts one.">
              {(d) => (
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
            <Panel id="world.methods" title="Methods" note="background the advisor may draw on" panel={p((v) => v.panels.methods)} isEmpty={(d) => d.items.length === 0 && d.playbook.length === 0} empty="No method is attached and the playbook is empty.">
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
            </Panel>
          </div>
        </div>
      </div>
    </Frame>
  );
}
