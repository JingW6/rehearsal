import { useState } from "react";
import type { Panel as PanelState, RehearseView } from "../view";
import { pick, useView } from "../data/source";
import { Frame } from "../app/App";
import { Btn, Head, summaryOf } from "../app/common";
import { Panel } from "../parts/Panel";
import { ShareBar } from "../parts/ShareBar";
import { Avatar, ItemList } from "../parts/Lists";
import { Rich } from "../parts/Rich";

export function Rehearse({ which }: { which: string }) {
  const vs = useView<RehearseView>("rehearse", undefined, which);
  const p = <T,>(f: (v: RehearseView) => PanelState<T>) => pick(vs, f);
  const [mode, setMode] = useState(0);
  const [picked, setPicked] = useState<string[]>([]);
  const title = vs.status === "ready" ? vs.view.title : "Rehearse";
  const modes = vs.status === "ready" ? vs.view.modes : [];
  return (
    <Frame vs={vs} title={title} settings={vs.status === "ready" ? vs.view.settings : undefined}>
      <Head
        title={title}
        summary={summaryOf(vs.status, () => (vs.status === "ready" ? vs.view.summary : ""), vs.status === "failed" ? vs.error : undefined)}
        actions={
          <>
            {modes.length > 0 && (
              <span className="seg" role="group" aria-label="Mode">
                {modes.map((m, i) => (
                  <button key={m} type="button" aria-pressed={mode === i} onClick={() => setMode(i)}>
                    {m}
                  </button>
                ))}
              </span>
            )}
            <Btn action={{ label: "Copy my draft" }} />
          </>
        }
      />
      <div className="cols cols-w">
        <Panel id="rehearse.chat" title="Conversation" heading={(d) => ({ title: d.heading, note: d.note })} panel={p((v) => v.panels.chat)} isEmpty={(d) => d.messages.length === 0} empty="Type a first message to start. Nothing is sent to anyone.">
          {(d) => (
            <>
              <div className="chat">
                {d.messages.map((m, i) => (
                  <div key={i} className={m.from === "you" ? "msg me" : "msg"}>
                    <div className="meta">
                      {m.person && <Avatar person={m.person} />}
                      <b>{m.from === "you" ? "You" : m.person?.name}</b>
                      <span>{m.meta}</span>
                    </div>
                    <p>{m.text}</p>
                  </div>
                ))}
              </div>
              <div className="composer">
                <label>
                  <span className="sr-only">Your next message, to the simulation only</span>
                  <textarea rows={1} placeholder={d.placeholder} />
                </label>
                <Btn action={{ label: "Fork here" }} />
                <Btn action={{ label: "Send to the simulation", primary: true }} />
              </div>
              {d.plan && (
                <>
                  <div className="hr" />
                  <div className="ask">
                    <h3 className="ai-h">{d.plan.title}</h3>
                    <ItemList items={d.plan.items} />
                    <div className="actions" style={{ marginTop: 10 }}>
                      <Btn action={{ label: "Edit the plan" }} small />
                      <Btn action={{ label: "I'm taking this", primary: true }} small />
                    </div>
                    <p className="src" style={{ margin: "8px 0 0" }}>
                      {d.plan.footnote}
                    </p>
                  </div>
                </>
              )}
            </>
          )}
        </Panel>
        <aside className="stack" aria-label="Spread and notes">
          <Panel id="rehearse.replies" title="First replies" heading={(d) => ({ title: d.heading })} panel={p((v) => v.panels.replies)} isEmpty={(d) => d.rows.length === 0} empty="No samples yet. The spread appears after your first message.">
            {(d) => (
              <>
                <div className="dist">
                  {d.rows.map((r) => (
                    <ShareBar key={r.label} label={r.label} share={Math.round((100 * r.count) / d.samples)} detail={`${r.count} of ${d.samples} samples`} />
                  ))}
                </div>
                <p className="src" style={{ margin: "10px 0 0" }}>
                  {d.note}
                </p>
              </>
            )}
          </Panel>
          <Panel id="rehearse.notes" title="Notes on your wording" panel={p((v) => v.panels.notes)} isEmpty={(d) => d.items.length === 0} empty="No notes on your wording yet.">
            {(d) => (
              <ul className="learn">
                {d.items.map((n) => (
                  <li key={n.title}>
                    <b>{n.title}</b>
                    <span>
                      <Rich value={n.detail} />
                    </span>
                  </li>
                ))}
              </ul>
            )}
          </Panel>
          <Panel id="rehearse.variations" title="Try a variation" panel={p((v) => v.panels.variations)} isEmpty={(d) => d.chips.length === 0} empty="Variations are offered after the first samples.">
            {(d) => (
              <div className="chips">
                {d.chips.map((c) => (
                  <button key={c} type="button" className="chip" aria-pressed={picked.includes(c)} onClick={() => setPicked((x) => (x.includes(c) ? x.filter((y) => y !== c) : [...x, c]))}>
                    {c}
                  </button>
                ))}
                <Btn action={{ label: "Re-run 20 samples" }} small />
              </div>
            )}
          </Panel>
        </aside>
      </div>
    </Frame>
  );
}
