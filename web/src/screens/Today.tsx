import type { Situation, TodayView } from "../view";
import { pick, useView } from "../data/source";
import { Frame } from "../app/App";
import { Btn, Buttons, Head, summaryOf } from "../app/common";
import { Card, Panel } from "../parts/Panel";
import { StateBadge } from "../parts/Badge";
import { CountedList } from "../parts/CountedList";
import { Avatars, FidelityList, Figures, ItemList, Swatch } from "../parts/Lists";
import { Rich } from "../parts/Rich";

function SituationCard({ s }: { s: Situation }) {
  const simulated = s.choices.some((c) => c.estimate);
  return (
    <Card as="article" className="sit" aria-labelledby={`sit-${s.id}`}>
      <div className="sit-top">
        <StateBadge badge={s.due} />
        <h3 id={`sit-${s.id}`}>{s.title}</h3>
        <Avatars people={s.people} />
      </div>
      <p className="sit-why" data-why="">
        <Rich value={s.why} />
      </p>
      {simulated ? (
        <>
          <div className="choices">
            {s.choices.map((c) => (
              <div key={c.label} className={c.ahead ? "choice rec" : "choice"} data-ahead={c.ahead ? "" : undefined}>
                <div className="choice-h">
                  <Swatch series={c.series} />
                  <span>
                    {c.label}
                    {c.tag && <> <span className="tag tag-a">{c.tag}</span></>}
                  </span>
                </div>
                {c.detail && <p>{c.detail}</p>}
                {c.estimate && (
                  <div className="big">
                    <b>{c.estimate.value}</b>
                    <span>{c.estimate.label}</span>
                  </div>
                )}
              </div>
            ))}
          </div>
          <div className="sit-foot">
            <span className="src">{s.footnote}</span>
            {s.actions.map((a) => (
              <Btn key={a.label} action={a} />
            ))}
          </div>
        </>
      ) : (
        <div className="sit-foot min">
          {s.choices.map((c) => (
            <span key={c.label} className="chip">
              <Swatch series={c.series} />
              {c.label}
            </span>
          ))}
          <span className="src">{s.footnote}</span>
          {s.actions.map((a) => (
            <Btn key={a.label} action={a} />
          ))}
        </div>
      )}
    </Card>
  );
}

export function Today({ which }: { which: string }) {
  const vs = useView<TodayView>("today", undefined, which);
  const p = <T,>(f: (v: TodayView) => import("../view").Panel<T>) => pick(vs, f);
  return (
    <Frame vs={vs} title="Today" settings={vs.status === "ready" ? vs.view.settings : undefined}>
      <Head
        title="Today"
        summary={summaryOf(vs.status, () => (vs.status === "ready" ? vs.view.summary : ""), vs.status === "failed" ? vs.error : undefined)}
        actions={
          <>
            <Btn action={{ label: "Sync now" }} />
            <Btn action={{ label: "Describe a situation", primary: true }} />
          </>
        }
      />
      <div className="cols">
        <div className="stack">
          <Panel id="today.situations" title="Situations" bare className="stack" panel={p((v) => v.panels.situations)} isEmpty={(d) => d.items.length === 0} empty="No situation needs a decision today.">
            {(d) => d.items.map((s) => <SituationCard key={s.id} s={s} />)}
          </Panel>
          <Panel id="today.more" title="More situations" note="not among today's three" panel={p((v) => v.panels.more)} isEmpty={(d) => d.lists.every((l) => l.count === 0)} empty="Nothing is waiting, held back or missed.">
            {(d) =>
              d.lists.map((l) => (
                <CountedList key={l.name} name={l.name} count={l.count} note={l.note} open={l.open}>
                  {l.items.length ? <ItemList items={l.items} /> : <p className="src">None.</p>}
                </CountedList>
              ))
            }
          </Panel>
          <Panel
            id="today.actions"
            title="Action items"
            note="found in your records · nothing to tick"
            panel={p((v) => v.panels.actions)}
            isEmpty={(d) => d.youOwe.length + d.owedToYou.length + d.maybe.items.length === 0}
            empty="No promise is open in either direction."
          >
            {(d) => (
              <>
                <div className="ai2">
                  <div>
                    <h3 className="ai-h">You owe</h3>
                    {d.youOwe.length ? <ItemList items={d.youOwe} /> : <p className="src">Nothing.</p>}
                  </div>
                  <div>
                    <h3 className="ai-h">Owed to you</h3>
                    {d.owedToYou.length ? <ItemList items={d.owedToYou} /> : <p className="src">Nothing.</p>}
                  </div>
                </div>
                <p className="src" style={{ margin: "10px 0 0" }}>
                  {d.footnote}
                </p>
                <div className="hr" />
                <CountedList name="Maybe" count={d.maybe.count} note={d.maybe.note} open={d.maybe.open}>
                  <div className="prop">
                    {d.maybe.items.map((m) => (
                      <div key={m.title}>
                        <span>
                          <b>{m.title}</b>
                          <small>{m.detail}</small>
                        </span>
                        <Buttons labels={m.actions} />
                      </div>
                    ))}
                  </div>
                </CountedList>
              </>
            )}
          </Panel>
        </div>
        <aside className="stack" aria-label="Check-ins and model health">
          <Panel id="today.checkins" title="Check-ins" note="next 7 days" panel={p((v) => v.panels.checkins)} isEmpty={(d) => !d.question && d.upcoming.length === 0} empty="No check-in in the next 7 days.">
            {(d) => (
              <>
                {d.question && (
                  <div className="ask">
                    <h3 className="ai-h">{d.question.label}</h3>
                    <p>
                      <b>{d.question.question}</b> {d.question.body}
                    </p>
                    <Buttons labels={d.question.answers} />
                    <p className="src" style={{ margin: "8px 0 0" }}>
                      {d.question.footnote}
                    </p>
                  </div>
                )}
                {d.question && d.upcoming.length > 0 && <div className="hr" />}
                <ItemList items={d.upcoming} />
              </>
            )}
          </Panel>
          <Panel
            id="today.health"
            title="Model health"
            heading={(d) => ({ note: d.window })}
            panel={p((v) => v.panels.health)}
            isEmpty={(d) => d.figures.length === 0 && d.fidelity.length === 0}
            empty="No forecast has been scored yet, so there is no health to show."
          >
            {(d) => (
              <>
                <Figures figures={d.figures} />
                <div className="hr" />
                <FidelityList rows={d.fidelity} />
                <p className="src" style={{ margin: "10px 0 0" }}>
                  {d.fidelityNote}
                </p>
                {d.triggers.length > 0 && (
                  <>
                    <div className="hr" />
                    <h3 className="ai-h">Triggers</h3>
                    <ItemList items={d.triggers} />
                  </>
                )}
              </>
            )}
          </Panel>
          <Panel id="today.corrected" title="Corrected this week" note="no input asked" panel={p((v) => v.panels.corrected)} isEmpty={(d) => d.items.length === 0} empty="Nothing was corrected this week.">
            {(d) => <ItemList items={d.items} />}
          </Panel>
        </aside>
      </div>
    </Frame>
  );
}
