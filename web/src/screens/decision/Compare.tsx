import { Link } from "../../app/Link";
import { navigate } from "../../app/router";
import { IntervalBar } from "../../parts/IntervalBar";
import { Swatch } from "../../parts/Lists";
import { Table } from "../../parts/Table";
import { type Base, type Choice, type Verdict, key, pretty, percent, series, practise, Pick, Screen, Section, useRemote } from "./shared";

export type Paths = { groups: { steps: string[]; runs: number; share: number; lead: number }[]; why?: string };
type Shares = Record<string, number>;
type Question = {
  template: string;
  shares: Shares;
  not_yet: number;
  void: number;
  spread?: { unit: string; low: number; median: number; high: number };
};
type Result = {
  choice: string;
  lead: { share: number; low: number; high: number };
  questions: Question[];
  failed: number;
  asked: number;
  done: number;
  seeds_done: number[];
  paths: Paths;
};
type Comparison = Base & {
  id: string;
  job?: string;
  subject: string;
  text: string;
  open: boolean;
  choices: Choice[];
  verdict?: Verdict;
  withheld?: string;
  note?: string;
  methods: { id: string; name: string; text: string; title: string; choices: string[] }[];
  progress?: { state: string; partial: boolean; budget?: string; runs: { asked: number; done: number; failed: number; stopped_early: boolean } };
  record?: { scored: number; compared: number; beats_baselines: boolean };
  weakest?: { name: string; why: string; replies: number };
  gaps?: { lead: string; other: string; gap: number; untested: boolean; why?: string }[];
  sensitivity?: string;
  shown?: { choices: Result[]; lead: { question: string; outcome: string }; anchor?: { shares: Shares; scored: number }; unread: string[] };
};
const number = new Intl.NumberFormat(undefined, { maximumFractionDigits: 2 });
function shares(s: Shares) {
  return Object.entries(s)
    .map(([k, v]) => pretty(k) + " " + percent(v) + "%")
    .join(" · ");
}
function Outcomes({ v }: { v: Comparison }) {
  const shown = v.shown!;
  const name = (id: string) => v.choices.find((c) => c.choice === id)?.about ?? pretty(id);
  const questions = [...new Set(shown.choices.flatMap((c) => c.questions.map((q) => q.template)))];
  const partial = v.progress?.partial ? "Partial · " : "";
  return (
    <Table
      className="cmp"
      label="Outcomes by choice"
      head={[
        "Outcome",
        ...shown.choices.map((c, i) => ({
          label: (
            <span className="oh">
              <Swatch series={series(i)} />
              {name(c.choice)}
            </span>
          ),
        })),
      ]}
    >
      <tr>
        <td>
          {pretty(shown.lead.question)} · {shown.lead.outcome}
          <small>Share of runs · 80% interval</small>
        </td>
        {shown.choices.map((c, i) => (
          <td key={c.choice}>
            {c.done ? (
              <>
                <div className="cell">
                  <IntervalBar
                    series={series(i)}
                    label={name(c.choice)}
                    estimate={percent(c.lead.share)}
                    lo={percent(c.lead.low)}
                    hi={percent(c.lead.high)}
                  />
                  <b>{percent(c.lead.share)}%</b>
                </div>
                <small>
                  {partial}
                  {percent(c.lead.low)}–{percent(c.lead.high)}% of runs
                </small>
              </>
            ) : (
              "Waiting"
            )}
          </td>
        ))}
      </tr>
      {questions.map((id) => (
        <tr key={id}>
          <td>
            {pretty(id)}
            <small>{partial}Across runs</small>
          </td>
          {shown.choices.map((c) => {
            const q = c.questions.find((q) => q.template === id);
            return (
              <td key={c.choice}>
                {!q ? (
                  "Not forecast"
                ) : !c.done ? (
                  "Waiting"
                ) : q.spread ? (
                  <>
                    {number.format(q.spread.median)} {q.spread.unit}
                    <small>
                      80% interval · {number.format(q.spread.low)}–{number.format(q.spread.high)}
                    </small>
                  </>
                ) : (
                  <>
                    {shares(q.shares)}
                    {q.not_yet > 0 && " · pending " + percent(q.not_yet) + "%"}
                    {q.void > 0 && " · void " + percent(q.void) + "%"}
                  </>
                )}
              </td>
            );
          })}
        </tr>
      ))}
      <tr>
        <td>
          Run failed<small>After one retry</small>
        </td>
        {shown.choices.map((c) => (
          <td key={c.choice}>
            {c.failed} of {c.asked} · {percent(c.failed / (c.asked || 1))}%
          </td>
        ))}
      </tr>
    </Table>
  );
}

export function LiveCompare({ id }: { id: string }) {
  const { vs, data: v, busy, post, notice } = useRemote<Comparison>("/view/compare/" + key(id), true);
  const shown = v?.shown,
    p = v?.progress;
  const name = (id: string) => v?.choices.find((c) => c.choice === id)?.about ?? pretty(id);
  const explain = (text?: string) => text?.replace(/^[Uu]ntested: /, "").replace(/\b[\w-]+\/[\w-]+/g, name);
  return (
    <Screen
      title="Compare choices"
      summary={v?.text}
      vs={vs}
      notice={notice}
      actions={
        <Link href="/today" className="btn">
          Today
        </Link>
      }
    >
      {v && (
        <div className="stack">
          <Section
            id="compare.outcomes"
            title="Outcomes across runs"
            note={p?.partial ? "Partial shares · simulation unfinished" : "Shares of runs · 80% interval"}
            flush
          >
            {shown && <Outcomes v={v} />}
            <div className="panel-b">
              {p && (
                <p className="src" role="status">
                  <b>
                    {p.partial ? "Partial · " : ""}
                    {pretty(p.state)}
                  </b>{" "}
                  · {p.runs.done} of {p.runs.asked} runs finished · {p.runs.failed} failed {p.runs.stopped_early && " · stopped early"}{" "}
                  {p.budget && " · Needs budget · " + p.budget}
                </p>
              )}
              {v.withheld ? (
                <p>{v.withheld}</p>
              ) : (
                <p>
                  <Pick verdict={v.verdict} choices={v.choices} />
                </p>
              )}
              {v.note && <p>{v.note}</p>}
              {shown?.unread.map((q) => (
                <p className="src" key={q}>
                  {pretty(q)} · not forecast
                </p>
              ))}
            </div>
          </Section>
          <div className="three">
            <Section id="compare.split" title="Why the runs split">
              <ul className="learn">
                {shown?.choices.map((c) => (
                  <li key={c.choice}>
                    <b>{name(c.choice)}</b>
                    <span>{explain(c.paths.why) ?? "No split among completed paths."}</span>
                  </li>
                ))}
              </ul>
              <h3 className="ai-h">Your own record</h3>
              <p>
                {shown?.anchor?.scored ? (
                  <>
                    {shown.anchor.scored} scored · {shares(shown.anchor.shares)}
                  </>
                ) : (
                  "No scored outcomes for this question yet."
                )}
              </p>
            </Section>
            <Section id="compare.trust" title="How far to trust this">
              {v.weakest && (
                <p>
                  <b>Weakest persona · {v.weakest.name}</b>
                  <br />
                  {v.weakest.replies} replies · {v.weakest.why}
                </p>
              )}
              {v.record && (
                <p>
                  {v.record.scored} scored forecasts under this setup.{" "}
                  {v.record.beats_baselines ? "Ahead of baselines." : "No demonstrated lead over baselines."}
                </p>
              )}
              {v.gaps?.map((g) => (
                <p key={g.other}>
                  {name(g.lead)} vs. {name(g.other)} · {percent(g.gap)} points {g.untested && <b className="tag">untested</b>}
                  <br />
                  {explain(g.why)}
                </p>
              ))}
            </Section>
            <Section id="compare.ranking" title="What would change the ranking">
              <p>{explain(v.sensitivity) ?? v.withheld ?? "Waiting for the sensitivity runs."}</p>
            </Section>
          </div>
          <Section id="compare.take" title="If you take a choice" note="Only the chosen forecasts go into the Ledger">
            {v.choices.map((c) => {
              const run = shown?.choices.find((r) => r.choice === c.choice)?.seeds_done[0];
              const methods = v.methods.filter((m) => m.choices.includes(c.choice));
              return (
                <form
                  key={c.choice}
                  className="decision-line"
                  onSubmit={async (e) => {
                    e.preventDefault();
                    const methods = new FormData(e.currentTarget).getAll("method");
                    if (
                      await post(
                        methods.length ? "/decision/" + key(id) + "/take" : "/situations/" + key(id) + "/take",
                        methods.length ? { choice: c.choice, methods } : { choice: c.choice },
                        false,
                      )
                    )
                      navigate("/ledger");
                  }}
                >
                  <div>
                    <b>{c.about}</b>
                    <p className="src">{explain(c.why)}</p>
                    {c.opens
                      .filter((q) => !q.forecast)
                      .map((q) => (
                        <p key={q.template}>
                          {pretty(q.template)} · Not forecast. {explain(q.why_not)}
                        </p>
                      ))}
                    {c.not_forecast.map((q) => (
                      <p key={q}>{pretty(q)} · Not forecast</p>
                    ))}
                    {v.open && methods.length > 0 && (
                      <details>
                        <summary>Guidance used</summary>
                        {methods.map((m) => (
                          <label key={m.id}>
                            <input type="checkbox" name="method" value={m.id} />
                            {m.name} · {m.title} · {m.text}
                          </label>
                        ))}
                      </details>
                    )}
                  </div>
                  <div className="actions">
                    {run !== undefined && (
                      <Link className="btn btn-s" href={"/s/" + key(id) + "/runs/" + run + "?job=" + key(v.job!)}>
                        Open the runs
                      </Link>
                    )}
                    {c.role !== "do_nothing" && (
                      <Link className="btn btn-s" href={practise(v.subject, id, c)}>
                        Rehearse
                      </Link>
                    )}
                    {v.open && (
                      <button className="btn btn-s" disabled={busy || (p != null && p.state !== "done")}>
                        I’m taking this
                      </button>
                    )}
                  </div>
                </form>
              );
            })}
            {!v.open && <Link href="/ledger">Open Ledger</Link>}
          </Section>
        </div>
      )}
    </Screen>
  );
}
