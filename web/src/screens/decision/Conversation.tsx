import { useState } from "react";
import { Link } from "../../app/Link";
import { navigate } from "../../app/router";
import { ShareBar } from "../../parts/ShareBar";
import { type Base, date, key, percent, pretty, rehearsal, Screen, Section, useRemote } from "./shared";
import type { Paths } from "./Compare";

type Rehearsal = { person: string; rehearsal: string };
type Predictions = {
  samples: number;
  draw: number;
  failed: number;
  shown?: { says: string; sample: number; means: string };
  spread: { count: number; means: string }[];
};
type Turn = {
  n: number;
  draft: string;
  at: string;
  channel: string;
  notes: { note: string; words?: string }[];
  timing: { expect?: string; within: string; delay?: string; basis: string };
  reply: { predictions?: Predictions; why?: string };
};
type Step =
  | { at: string; engine: string; who: string[]; fields: Record<string, unknown> }
  | { at: string; speaker: string; speech: string; trigger: string; cites: string[] };
type Chat = Base &
  Partial<Rehearsal> & {
    why: string;
    mode: string;
    turns: Turn[];
    choice?: string;
    situation?: string;
    plan?: { text: string; ask: string; cue: object; expires: string; basis: string };
    planned?: boolean;
    take?: { open: boolean; why?: string };
    forecasts?: { state: string; reason?: string };
    resample?: { allowed: boolean };
    variations: { variation: string; label: string }[];
    prefix?: Step[];
    prefixWhy?: string;
  };
type Simulation = Base & {
  id: string;
  job: string;
  seed: number;
  seeds?: number[];
  choice: string;
  text: string;
  person: string;
  paths?: Paths;
  steps?: Step[];
  failed: number;
  asked: number;
  partial: boolean;
  withheld?: string;
};
type Citation = { record: string; text?: string; at: string };
type Answer = { answer: string; rows: { line: string; records: Citation[] }[]; words: Citation[]; basis: string };
function Evidence({ lines }: { lines: Citation[] }) {
  return (
    <>
      {lines.map((c) => (
        <p key={c.record}>
          <span className="src">
            {date(c.at)} · {c.record}
          </span>{" "}
          {c.text && <q className="ev">{c.text}</q>}
        </p>
      ))}
    </>
  );
}
function Timeline({ steps }: { steps: Step[] }) {
  return (
    <ol className="tl">
      {steps.map((e, i) => (
        <li key={i} data-kind={"engine" in e ? "engine" : "simulated"}>
          <time>{date(e.at)}</time>
          <span className="glyph" aria-hidden="true">
            {i + 1}
          </span>
          {"engine" in e ? (
            <div className="gm" data-state-line="">
              <b>Engine · {pretty(e.engine)}</b> {e.who.join(", ")}
              {Object.entries(e.fields).map(([k, v]) => (
                <span key={k}>
                  {" "}
                  · {pretty(k)} = {String(v)}
                </span>
              ))}
            </div>
          ) : (
            <div>
              <b>{e.speaker} · simulated</b>
              <p>{e.speech}</p>
              <span className="src" data-grounded="">
                Grounded in {pretty(e.trigger)} · {e.cites.join(", ") || "simulation rules only"}
              </span>
            </div>
          )}
        </li>
      ))}
    </ol>
  );
}
function Messages({ turns, actions }: { turns: Turn[]; actions?: (t: Turn) => React.ReactNode }) {
  return (
    <div className="chat">
      {turns.map((t) => {
        const p = t.reply.predictions;
        return (
          <div key={t.n}>
            <div className="msg me">
              <div className="meta">
                <b>You</b> · draft {t.n} · {t.channel}
              </div>
              <p>{t.draft}</p>
            </div>
            {p?.shown && (
              <div className="msg">
                <div className="meta">
                  <b>
                    Simulated · sample {p.shown.sample} of {p.samples}
                  </b>
                </div>
                <p>{p.shown.says}</p>
                <span className="src" data-grounded="">
                  Grounded in the person’s card and your draft at {date(t.at)} · {p.shown.means}
                </span>
              </div>
            )}
            {t.reply.why && <p className="src">{t.reply.why}</p>}
            <p className="src">
              {t.timing.expect && (
                <b>
                  {t.timing.expect} within {t.timing.within} {t.timing.delay && " · " + t.timing.delay} ·{" "}
                </b>
              )}
              {t.timing.basis}
            </p>
            {actions?.(t)}
          </div>
        );
      })}
    </div>
  );
}
function Spread({ p }: { p: Predictions }) {
  return (
    <div className="dist">
      {p.spread.map((r) => (
        <ShareBar key={r.means} label={r.means} share={percent(r.count / p.samples)} detail={r.count + " of " + p.samples + " samples"} />
      ))}
      <p className="src">
        Draw {p.draw + 1} · {p.samples} samples · {p.failed} failed
      </p>
    </div>
  );
}
function go(result?: Rehearsal) {
  if (result) navigate(rehearsal(result.person, result.rehearsal));
}

export function LiveRehearse({ person }: { person: string }) {
  const query = new URLSearchParams(window.location.search);
  const id = query.get("id"),
    sit = query.get("situation"),
    choice = query.get("choice");
  const { vs, data: v, busy, post, notice } = useRemote<Chat>("/view/rehearse/" + key(person) + (id ? "/" + key(id) : ""), true);
  const [draft, edit] = useState(""),
    [channel, via] = useState("message");
  const [ask, tab] = useState(false),
    [answer, show] = useState<Answer>();
  const [copied, copy] = useState("");
  const last = v?.turns.at(-1),
    p = last?.reply.predictions;
  const base = "/rehearse/" + key(id ?? "");
  const plan = v?.plan;
  const canTake = v?.take?.open && last;
  const take = async () => {
    if (v?.choice && v.situation) await post("/situations/" + key(v.situation) + "/take", { choice: v.choice });
  };
  const actions = (
    <>
      <span className="seg" role="group" aria-label="Mode">
        <button aria-pressed={!ask} onClick={() => tab(false)}>
          Talk to {person}
        </button>
        <button aria-pressed={ask} onClick={() => tab(true)}>
          Ask about {person}
        </button>
      </span>
      {!ask && (
        <button
          className="btn"
          disabled={!draft && !last}
          onClick={async () => {
            try {
              await navigator.clipboard.writeText(draft || last!.draft);
              copy("Copied");
            } catch {
              copy("Copy unavailable");
            }
          }}
        >
          Copy my draft
        </button>
      )}
      <span role="status" className="src">
        {copied}
      </span>
    </>
  );
  return (
    <Screen
      vs={vs}
      title={"Rehearse · " + person}
      actions={actions}
      notice={notice}
      summary={
        v && (
          <>
            {v.mode === "practice" ? "Draft practice" : "Simulated replies"} · {v.why}. Nothing is sent.
          </>
        )
      }
    >
      {v && (
        <div className="cols cols-w">
          <Section
            id="rehearse.chat"
            title={ask ? "Ask about " + person : "Conversation"}
            note={v.choice || choice ? pretty((v.choice || choice)!) : "No choice attached"}
          >
            {ask ? (
              <>
                <form
                  className="interview"
                  onSubmit={async (e) => {
                    e.preventDefault();
                    show(undefined);
                    show(await post<Answer>("/rehearse/ask", { person, question: new FormData(e.currentTarget).get("question") }, false));
                  }}
                >
                  <label>
                    Question about past records
                    <input name="question" required />
                  </label>
                  <div>
                    <button className="btn btn-p" disabled={busy}>
                      Ask
                    </button>
                  </div>
                </form>
                {answer && (
                  <>
                    <p>{answer.answer}</p>
                    {answer.rows.map((r, i) => (
                      <div key={i}>
                        <b>{r.line}</b>
                        <Evidence lines={r.records} />
                      </div>
                    ))}
                    <Evidence lines={answer.words} />
                    <p className="src">{answer.basis}</p>
                  </>
                )}
              </>
            ) : (
              <>
                {v.prefixWhy && <p>{v.prefixWhy}</p>}
                {v.prefix && <Timeline steps={v.prefix} />}
                <Messages
                  turns={v.turns}
                  actions={(t) => (
                    <div className="actions">
                      <button
                        className="btn btn-s"
                        onClick={() => {
                          edit(t.draft);
                          via(t.channel);
                        }}
                      >
                        Edit draft
                      </button>
                      <button
                        className="btn btn-s"
                        disabled={busy}
                        onClick={async () => go(await post<Rehearsal>(base + "/fork", { from: t.n }, false))}
                      >
                        Fork here
                      </button>
                      <Link href={"/s/" + key(id!) + "/runs/" + t.n}>Open in Runs</Link>
                    </div>
                  )}
                />
                <form
                  className="composer"
                  onSubmit={async (e) => {
                    e.preventDefault();
                    const result = await post<Rehearsal>(
                      id ? base + "/turn" : "/rehearse",
                      id ? { draft, channel } : { person, draft, channel, situation: sit, choice },
                      !!id,
                    );
                    if (result) {
                      edit("");
                      copy("");
                      if (!id) go(result);
                    }
                  }}
                >
                  <label>
                    <span className="sr-only">Your draft</span>
                    <textarea
                      rows={3}
                      required
                      placeholder="Write your draft…"
                      value={draft}
                      onChange={(e) => {
                        edit(e.target.value);
                        copy("");
                      }}
                    />
                  </label>
                  <select aria-label="Channel" value={channel} onChange={(e) => via(e.target.value)}>
                    <option value="message">Message</option>
                    <option value="email">Email</option>
                  </select>
                  <button disabled={busy || !draft.trim()} className="btn btn-p">
                    Practise draft
                  </button>
                </form>
                {last && v.take && (
                  <div className="ask">
                    <div className="hr" />
                    <h3 className="ai-h">If-then plan</h3>
                    {plan && (
                      <>
                        <p>{plan.text}</p>
                        <p className="src">{plan.basis}</p>
                      </>
                    )}
                    <p>
                      Rehearsing commits no forecast.{" "}
                      {v.forecasts?.state === "committed" ? "Choice taken." : v.forecasts?.reason || "Taking the choice commits its forecasts."}
                    </p>
                    {canTake && (
                      <button disabled={busy} className="btn btn-p" onClick={take}>
                        I’m taking this
                      </button>
                    )}
                    {v.forecasts?.state === "committed" && (
                      <div className="actions">
                        {plan && !v.planned && (
                          <button
                            className="btn"
                            disabled={busy}
                            onClick={() =>
                              post("/situations/" + key(v.situation!) + "/plan", { cue: plan.cue, ask: plan.ask, expires: plan.expires })
                            }
                          >
                            Accept plan
                          </button>
                        )}
                        {v.planned && <span>Plan saved</span>}
                        <Link href="/ledger">Open Ledger</Link>
                      </div>
                    )}
                  </div>
                )}
              </>
            )}
          </Section>
          {!ask && (
            <aside className="stack">
              {p && (
                <Section id="rehearse.replies" title="Replies by stance">
                  <Spread p={p} />
                </Section>
              )}
              <Section
                id="rehearse.notes"
                title="Notes on your wording"
                empty={!last ? "Practise a draft to get wording notes." : !last.notes.length ? "No wording changes suggested." : undefined}
              >
                <ul className="learn">
                  {last?.notes.map((n, i) => (
                    <li key={i}>
                      {n.words && <q className="ev">{n.words}</q>} {n.note}
                    </li>
                  ))}
                </ul>
              </Section>
              <Section id="rehearse.variations" title="Try a variation" empty={!last ? "Practise a draft to try other wording." : undefined}>
                <div className="chips">
                  {v.variations.map((x) => (
                    <button
                      className="chip"
                      key={x.variation}
                      disabled={busy}
                      onClick={async () => {
                        const variation = await post<{ draft: string; channel: string }>(base + "/vary", { variation: x.variation }, false);
                        if (variation) {
                          edit(variation.draft);
                          via(variation.channel);
                        }
                      }}
                    >
                      {x.label}
                    </button>
                  ))}
                  {v.mode === "simulated" && v.resample?.allowed && (
                    <button className="btn btn-s" disabled={busy} onClick={() => post(base + "/resample")}>
                      Re-run 20 samples
                    </button>
                  )}
                </div>
              </Section>
            </aside>
          )}
        </div>
      )}
    </Screen>
  );
}

export function LiveRuns({ id, seed }: { id: string; seed: string }) {
  const job = new URLSearchParams(window.location.search).get("job");
  const {
    vs,
    data: v,
    busy,
    post,
    notice,
  } = useRemote<Chat | Simulation>("/view/runs/" + key(id) + "/" + key(seed) + (job ? "?job=" + key(job) : ""), true);
  const [chosen, choose] = useState<number>();
  const run = v && "seed" in v ? v : undefined;
  const chat = v && "turns" in v ? v : undefined;
  const count = chat?.turns.length ?? run?.steps?.length ?? 0;
  const step = Math.min(chosen ?? count, count);
  const seeds = run?.seeds ?? [],
    index = seeds.indexOf(Number(seed));
  const p = chat?.turns.at(-1)?.reply.predictions;
  const actions = v && (
    <>
      {[index - 1, index + 1].map(
        (n, i) =>
          seeds[n] !== undefined && (
            <Link className="btn" key={n} href={"/s/" + key(id) + "/runs/" + seeds[n] + "?job=" + key(run!.job)}>
              {i ? "Next run" : "Previous run"}
            </Link>
          ),
      )}
      {count > 0 && (
        <select aria-label="Through step" value={step} onChange={(e) => choose(Number(e.target.value))}>
          {Array.from({ length: count }, (_, i) => (
            <option key={i} value={i + 1}>
              Step {i + 1}
            </option>
          ))}
        </select>
      )}
      <button
        className="btn btn-p"
        disabled={busy}
        onClick={async () => go(await post<Rehearsal>("/runs/" + key(id) + "/" + key(seed) + "/fork", { step, job: run?.job }, false))}
      >
        Fork from a step
      </button>
    </>
  );
  return (
    <Screen
      vs={vs}
      title="Runs"
      notice={notice}
      actions={actions}
      summary={run ? run.text : chat && (chat.mode === "practice" ? "Draft practice" : "Saved rehearsal") + " · " + chat.why}
    >
      {v && (
        <div className="cols cols-l">
          <Section id="runs.tree" title="Where the runs went" note={run?.partial ? "Partial" : undefined}>
            {run && (
              <>
                <p>
                  {pretty(run.choice)} · {run.asked} runs · {run.failed} failed
                </p>
                {run.withheld ? (
                  <p>{run.withheld}</p>
                ) : (
                  <div className="dist">
                    {run.paths?.groups.map((g, i) => (
                      <ShareBar
                        key={i}
                        label={g.steps.map(pretty).join(" → ") || "No change"}
                        share={percent(g.share)}
                        detail={g.runs + " runs · " + percent(g.lead) + "% reached the lead outcome"}
                      />
                    ))}
                  </div>
                )}
                <Link href={"/s/" + key(id)}>Compare choices</Link>
              </>
            )}
            {chat && (p ? <Spread p={p} /> : <p>Draft practice · {chat.why}</p>)}
          </Section>
          <Section id="runs.run" title={run ? "Run " + seed : "Through turn " + seed} note={run ? "Seed " + seed : chat?.person}>
            {chat && (
              <>
                <Timeline steps={chat.prefix ?? []} />
                <Messages turns={chat.turns} />
              </>
            )}
            {run && (run.steps?.length ? <Timeline steps={run.steps} /> : <p>{run.withheld ?? "Nothing changed in this run."}</p>)}
          </Section>
        </div>
      )}
    </Screen>
  );
}
