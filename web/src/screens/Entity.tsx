import type { CSSProperties } from "react";
import type { EntityView, Panel as PanelState } from "../view";
import { pick, useView } from "../data/source";
import { Frame } from "../app/App";
import { Btn, Head, summaryOf } from "../app/common";
import { Panel } from "../parts/Panel";
import { GroundingBadge, StateBadge } from "../parts/Badge";
import { Table } from "../parts/Table";
import { Avatar, Figures, ItemList } from "../parts/Lists";

export function Entity({ which }: { which: string }) {
  const vs = useView<EntityView>("entity", undefined, which);
  const p = <T,>(f: (v: EntityView) => PanelState<T>) => pick(vs, f);
  const v = vs.status === "ready" ? vs.view : null;
  const title = v?.name ?? "Entity card";
  return (
    <Frame vs={vs} title={title} settings={v?.settings}>
      <Head
        title={title}
        lead={v ? <Avatar person={{ initials: v.initials, name: v.name }} large /> : undefined}
        summary={summaryOf(
          vs.status,
          () =>
            v && (
              <>
                <span className="tag">{v.kind}</span> {v.summary}
                {v.modelled.map((m) => (
                  <span key={m.part}>
                    {" · "}
                    {m.part}: <GroundingBadge grounding={m.grounding} />
                  </span>
                ))}
              </>
            ),
          vs.status === "failed" ? vs.error : undefined,
        )}
        actions={
          <>
            <Btn action={{ label: "Rebuild card" }} />
            <Btn action={{ label: "Forget this person" }} />
          </>
        }
      />
      <div className="stack">
        <Panel id="entity.beliefs" title="What the model believes" heading={(d) => ({ note: d.note })} flush panel={p((x) => x.panels.beliefs)} isEmpty={(d) => d.rows.length === 0} empty="No beliefs yet. They are written once enough messages are read.">
          {(d) => (
            <>
              <Table className="beliefs" label="Beliefs" head={["When", "Then she", "Confidence", "Evidence", "Last seen", "State"]}>
                {d.rows.map((b) => (
                  <tr key={b.when}>
                    <td>{b.when}</td>
                    <td>{b.then}</td>
                    <td className="num">
                      <span className="conf" aria-hidden="true" style={{ "--v": Math.round(b.confidence * 100) } as CSSProperties}>
                        <i />
                      </span>
                      {b.confidence.toFixed(2)}
                    </td>
                    <td>{b.evidence}</td>
                    <td>{b.lastSeen}</td>
                    <td>
                      <StateBadge badge={b.state} />
                    </td>
                  </tr>
                ))}
              </Table>
              <div className="panel-f">
                {d.quote && (
                  <p style={{ margin: "0 0 6px" }}>
                    <q className="ev">{d.quote.text}</q> <span className="src">{d.quote.source}</span>
                  </p>
                )}
                <p className="src" style={{ margin: 0 }}>
                  {d.footnote}
                </p>
                <p className="src" style={{ margin: "8px 0 0" }}>
                  <b>{d.untested.count} untested.</b> {d.untested.text}
                </p>
              </div>
            </>
          )}
        </Panel>
        <Panel id="entity.goals" title="Stated goals" note="in her words, with dates · never guessed" panel={p((x) => x.panels.goals)} isEmpty={(d) => d.items.length === 0} empty="No goal stated in her own words yet. Goals are never guessed.">
          {(d) => <ItemList items={d.items.map((g) => ({ title: g.title, detail: [{ quote: g.quote }, ` ${g.source}`] }))} />}
        </Panel>
        <Panel id="entity.changes" title="Change log" note="automatic unless marked" panel={p((x) => x.panels.changes)} isEmpty={(d) => d.items.length === 0} empty="Nothing has changed on this card yet.">
          {(d) => <ItemList items={d.items} />}
        </Panel>
        <div className="three">
          <Panel id="entity.communicates" title="How she communicates" note="measured" panel={p((x) => x.panels.communicates)} isEmpty={(d) => d.figures.length === 0} empty="Nothing measured yet: no messages are read.">
            {(d) => {
              const top = d.hours.map((h, i) => [h, i] as const).sort((a, b) => b[0] - a[0]).slice(0, 3).map(([, i]) => `${String(i).padStart(2, "0")}:00`);
              return (
                <>
                  <Figures figures={d.figures} />
                  <div className="hours" role="img" aria-label={`Share of her messages by hour of day. Busiest hours: ${top.join(", ")}.`}>
                    {d.hours.map((h, i) => (
                      <i key={i} style={{ "--v": h } as CSSProperties} />
                    ))}
                  </div>
                  <div className="hours-ax" aria-hidden="true">
                    <span>00</span>
                    <span>06</span>
                    <span>12</span>
                    <span>18</span>
                    <span>23</span>
                  </div>
                  <p className="src" style={{ margin: "6px 0 0" }}>
                    Taller and darker = more of her messages sent in that hour.
                  </p>
                </>
              );
            }}
          </Panel>
          <Panel id="entity.between" title="Between you" panel={p((x) => x.panels.between)} isEmpty={(d) => d.figures.length === 0} empty="Nothing counted between you yet.">
            {(d) => <Figures figures={d.figures} />}
          </Panel>
          <Panel id="entity.fidelity" title="Fidelity" heading={(d) => ({ note: d.note })} panel={p((x) => x.panels.fidelity)} isEmpty={(d) => d.figures.length === 0} empty="Not tested yet: a person needs 300 replies before the backtest runs.">
            {(d) => <Figures figures={d.figures} />}
          </Panel>
        </div>
      </div>
    </Frame>
  );
}
