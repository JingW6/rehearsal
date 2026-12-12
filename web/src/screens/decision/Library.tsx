import { useState } from "react";
import { Panel } from "../../parts/Panel";
import { key, pretty, useRemote } from "./shared";

type Counts = { text: string; helped: number; harmed: number };
type Library = {
  statements: (Counts & { id: string; kind: string; label: string; name: string; passage?: string; state: string; title: string })[];
  templates: Record<string, string[]>;
  lessons: (Counts & { origin: string; retired: boolean })[];
};
export function Methods() {
  const { vs, post, busy, notice } = useRemote<Library>("/methods");
  const [given, fromText] = useState(true);
  const [adding, open] = useState(false);
  return (
    <Panel
      id="world.methods"
      title="Methods"
      note="Guidance stays separate from evidence"
      panel={vs.status === "ready" ? { status: "ready", data: vs.view } : vs}
      isEmpty={() => false}
      empty=""
    >
      {(v) => (
        <>
          {notice}
          {!v.statements.length && <p className="src">Add a text or review guidance recalled from memory. Each statement starts as a draft.</p>}
          {v.statements.map((s) => (
            <div key={s.id} className="method">
              <b>
                {s.name} · {s.kind}
              </b>{" "}
              <span className="tag">{s.state === "in_use" ? s.title : pretty(s.state)}</span>
              <p>{s.text}</p>
              <p className="src">
                {s.label} {s.passage && <q className="ev">{s.passage}</q>}
              </p>
              <p className="src">
                Helped {s.helped} · harmed {s.harmed}
              </p>
              {s.state === "draft" && (
                <form
                  className="interview"
                  onSubmit={(e) => {
                    e.preventDefault();
                    void post("/methods/" + key(s.id), { accept: true, target: new FormData(e.currentTarget).get("target") || undefined });
                  }}
                >
                  {s.kind !== "claim" && (
                    <label>
                      Pack template
                      <select name="target">
                        <option value="">Match by ID or keep as a note</option>
                        {v.templates[s.kind]?.map((k) => <option key={k}>{k}</option>)}
                      </select>
                    </label>
                  )}
                  <div className="actions">
                    <button className="btn btn-p" disabled={busy}>
                      Accept
                    </button>
                    <button disabled={busy} type="button" className="btn btn-s" onClick={() => post("/methods/" + key(s.id), { accept: false })}>
                      Reject
                    </button>
                  </div>
                </form>
              )}
            </div>
          ))}
          {adding ? (
            <form
              className="interview"
              onSubmit={async (e) => {
                e.preventDefault();
                if (await post("/methods", Object.fromEntries(new FormData(e.currentTarget)))) open(false);
              }}
            >
              <label>
                Method name
                <input name="name" required autoFocus />
              </label>
              <label>
                Source of guidance
                <select name="origin" onChange={(e) => fromText(e.target.value === "given")}>
                  <option value="given">From the text</option>
                  <option value="named">Named text · recalled</option>
                  <option value="model">Model · no source</option>
                </select>
              </label>
              <label>
                Text or recalled guidance
                <textarea required={given} name="text" rows={5} />
              </label>
              <span className="src">
                {!given && "With a connected model, leave this blank to recall guidance. "}Use one statement per line. You can start each with
                Claim, Move, Cue or Measure followed by a colon.
              </span>
              <div className="actions">
                <button className="btn btn-p" disabled={busy}>
                  Draft statements
                </button>
                <button type="button" className="btn" onClick={() => open(false)}>
                  Cancel
                </button>
              </div>
            </form>
          ) : (
            <button
              className="btn"
              onClick={() => {
                fromText(true);
                open(true);
              }}
            >
              Add a method
            </button>
          )}
          <div className="hr" />
          <h3 className="ai-h">Playbook · lessons with their record</h3>
          {!v.lessons.length && <p className="src">No lessons yet.</p>}
          <ul className="learn">
            {v.lessons.map((l, i) => (
              <li key={i}>
                <b>{l.text}</b>
                <span>
                  {l.origin} · Helped {l.helped} · harmed {l.harmed}
                  {l.retired && " · retired"}
                </span>
              </li>
            ))}
          </ul>
        </>
      )}
    </Panel>
  );
}

type Check = { id: string; about: string; reply?: string; record: string; outcome: string; outcomes: { outcome: string; means: string }[] };
export function SpotCheck() {
  const { vs, post, busy, notice } = useRemote<{ checks: Check[] }>("/judge/checks");
  return (
    <Panel
      id="ledger.judge"
      title="Check the judge"
      note="1 judged result in 20"
      panel={vs.status === "ready" ? { status: "ready", data: vs.view } : vs}
      isEmpty={(d) => !d.checks.length}
      empty="No judged result is waiting for a check."
    >
      {({ checks: [c] }) => (
        <div className="ask">
          {notice}
          <p>
            <b>{c.about}</b> · Judge read {c.outcome}
          </p>
          <p>{c.reply ? <q className="ev">{c.reply}</q> : "Record " + c.record + " · reply unavailable"}</p>
          <p>How would you rate this reply?</p>
          {c.outcomes.map((o) => (
            <button
              key={o.outcome}
              disabled={busy}
              className="btn judge-answer"
              onClick={() => post("/judge/checks/" + key(c.id), { said: o.outcome })}
            >
              <b>{o.outcome}</b> <span>{o.means}</span>
            </button>
          ))}
        </div>
      )}
    </Panel>
  );
}
