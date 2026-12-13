import { useState } from "react";
import { Link } from "../../app/Link";
import { navigate } from "../../app/router";
import { IntervalBar } from "../../parts/IntervalBar";
import { Swatch } from "../../parts/Lists";
import { Table } from "../../parts/Table";
import {
  type Base,
  type Choice,
  type Verdict,
  key,
  pretty,
  percent,
  series,
  sentence,
  rationale,
  simulationNote,
  pathSummary,
  fidelityReason,
  practise,
  Pick,
  Screen,
  Section,
  useRemote,
} from "./shared";
import { MoneyPaths, type Money } from "./Money";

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
  canRehearse: boolean;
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
  questionText?: Record<string, string>;
  shown?: { choices: Result[]; lead: { question: string; outcome: string }; anchor?: { shares: Shares; scored: number }; unread: string[] };
};
const number = new Intl.NumberFormat(undefined, { maximumFractionDigits: 2 });
function shares(s: Shares) {
  return Object.entries(s)
    .map(([k, v]) => pretty(k) + " " + percent(v) + "%")
    .join(" · ");
}
function answers(q: Question, except?: string) {
  return [
    ...Object.entries(q.shares)
      .filter(([name]) => name !== except)
      .map(([name, value]) => sentence(pretty(name)) + " " + percent(value) + "%"),
    q.not_yet > 0 && "Pending " + percent(q.not_yet) + "%",
    q.void > 0 && "Void " + percent(q.void) + "%",
  ]
    .filter(Boolean)
    .join(" · ");
}

function Outcomes({ v }: { v: Comparison }) {
  const [expanded, show] = useState(false);
  const shown = v.shown!;
  const name = (id: string) => sentence(v.choices.find((c) => c.choice === id)?.about ?? pretty(id));
  const question = (id: string) => sentence(v.questionText?.[id] ?? pretty(id));
  const questions = [...new Set(shown.choices.flatMap((c) => c.questions.map((q) => q.template)))];
  const other = questions.filter((id) => id !== shown.lead.question);
  const failures = shown.choices.some((c) => c.failed);
  const label = (c: Result, i: number) => (
    <span className="oh">
      <Swatch series={series(i)} />
      {name(c.choice)}
    </span>
  );
  // The same cells stack under their outcome on narrow screens. Keep the
  // choice beside each figure there so the reader never has to pan back.
  const row = (id: string, title: string, note: string, cell: (c: Result, i: number) => React.ReactNode) => (
    <tr key={id}>
      <td>
        <b>{title}</b>
        <small>{note}</small>
      </td>
      {shown.choices.map((c, i) => (
        <td key={c.choice}>
          <div className="mobile-label" aria-hidden="true">
            {label(c, i)}
          </div>
          {cell(c, i)}
        </td>
      ))}
    </tr>
  );
  return (
    <Table
      className={expanded ? "cmp expanded" : "cmp"}
      label="Outcomes by choice"
      head={["Outcome", ...shown.choices.map((c, i) => ({ label: label(c, i) }))]}
    >
      {row("lead", question(shown.lead.question), sentence(shown.lead.outcome) + " · share of runs", (c, i) =>
        c.done ? (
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
              80% interval · {percent(c.lead.low)}–{percent(c.lead.high)}%
            </small>
            {c.questions
              .filter((q) => q.template === shown.lead.question)
              .map((q) => (
                <small key={q.template}>{answers(q, shown.lead.outcome)}</small>
              ))}
          </>
        ) : (
          "Waiting"
        ),
      )}
      {(other.length > 0 || failures) && (
        <tr className="outcome-toggle">
          <td colSpan={shown.choices.length + 1}>
            <button className="btn" aria-expanded={expanded} onClick={() => show(!expanded)}>
              {expanded ? "Hide" : "Show"} other outcomes
            </button>
          </td>
        </tr>
      )}
      {other.map((id) => {
        const timing = shown.choices.some((c) => c.questions.some((q) => q.template === id && q.spread));
        return row(id, question(id), timing ? "Median across runs" : "Share of runs", (c) => {
          const q = c.questions.find((q) => q.template === id);
          if (!q) return "Not forecast";
          if (!c.done) return "Waiting";
          if (!q.spread) return answers(q);
          return (
            <>
              <b>
                {number.format(q.spread.median)} {q.spread.unit}
              </b>
              <small>
                80% interval · {number.format(q.spread.low)}–{number.format(q.spread.high)}
              </small>
            </>
          );
        });
      })}
      {failures &&
        row("failures", "Failed runs", "After one retry", (c) => (
          <>
            {c.failed} of {c.asked} · {percent(c.failed / (c.asked || 1))}%
          </>
        ))}
    </Table>
  );
}

export function LiveCompare({ id }: { id: string }) {
  const { vs, data: v, busy, post, notice } = useRemote<Comparison>("/view/compare/" + key(id), true);
  const shown = v?.shown,
    p = v?.progress;
  const name = (id: string) => v?.choices.find((c) => c.choice === id)?.about ?? pretty(id);
  const explain = (text?: string) => text?.replace(/^[Uu]ntested: /, "").replace(/\b[\w-]+\/[\w-]+/g, name);
  const sensitivity = explain(v?.sensitivity);
  const gapLeader = v?.gaps?.[0]?.lead;
  // A situation about an account is drawn in the money view, in place of the outcomes.
  const money = useRemote<Money>("/view/compare/" + key(id) + "/money");
  const paths = money.data?.decision === "paths" ? money.data : undefined;
  const outcomes = !paths && money.vs.status !== "loading";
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
        <div className="stack" data-job={p?.state}>
          {p && p.state !== "done" && p.runs.asked > 0 && (
            <div className="run-meter" role="progressbar" aria-label="Runs done" aria-valuemin={0}
              aria-valuemax={p.runs.asked} aria-valuenow={p.runs.done}>
              <i style={{ width: Math.min(100, 100 * p.runs.done / p.runs.asked) + "%" }} />
            </div>
          )}
          {paths && <MoneyPaths m={paths} />}
          {outcomes && (
          <Section
            id="compare.outcomes"
            title={v.job ? "Outcomes across runs" : "No simulation"}
            empty={v.job ? undefined : simulationNote(v.note || "There are no simulation results for these choices.")}
            note={
              p && (
                <span role="status">
                  {p.partial ? "Partial · " : ""}
                  {sentence(pretty(p.state))} · {number.format(p.runs.done)} of {number.format(p.runs.asked)} runs · {p.runs.failed} failed{" "}
                  {p.runs.stopped_early && " · stopped early"}
                </span>
              )
            }
            flush
          >
            {p?.budget && <p className="caveat">Needs budget · {p.budget}</p>}
            {shown && <Outcomes v={v} />}
            <div className="panel-b comparison-summary">
              <div>
                {v.withheld ?? <Pick verdict={v.verdict} choices={v.choices} />}
                {v.note && <p>{v.note}</p>}
                {!!shown?.unread.length && (
                  <small>Not forecast · {shown.unread.map((id) => id === "people/stance-v1" ? "whether they agree" : pretty(id)).join(", ")}</small>
                )}
              </div>
              {shown && (
                <div>
                  <b>Your own record</b>
                  <small>
                    {shown.anchor?.scored
                      ? shown.anchor.scored + " scored · " + shares(shown.anchor.shares)
                      : "No scored outcomes for this question yet."}
                  </small>
                </div>
              )}
              {shown?.choices.some((c) => c.done) && (
                <details className="comparison-guide">
                  <summary>How to read these numbers</summary>
                  <p>
                    The dot shows how often the outcome occurred in simulations of each choice. The bar shows the range of uncertainty.
                    A wider bar means a less precise estimate. Your own record shows what happened in the past.
                  </p>
                </details>
              )}
            </div>
          </Section>
          )}
          <Section
            id="compare.take"
            title={v.open ? "Choose a next step" : "Review choices"}
            note={v.open && (v.job ? "Taking a choice records it in the Ledger. Nothing is sent." : "Taking a choice records your decision without a forecast.")}
          >
            {v.choices.map((c, i) => {
              const run = shown?.choices.find((r) => r.choice === c.choice)?.seeds_done[0];
              const methods = v.methods.filter((m) => m.choices.includes(c.choice));
              return (
                <form
                  aria-label={sentence(c.about)}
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
                    <div className="choice-h">
                      <Swatch series={series(i)} />
                      {sentence(c.about)}
                    </div>
                    <details>
                      <summary>Forecast details</summary>
                      <p>{rationale(c)}</p>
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
                    </details>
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
                      <Link className="btn" href={"/s/" + key(id) + "/runs/" + run + "?job=" + key(v.job!)}>
                        Open the runs
                      </Link>
                    )}
                    {v.canRehearse && c.role !== "do_nothing" && (
                      <Link className="btn" href={practise(v.subject, id, c)}>
                        Rehearse
                      </Link>
                    )}
                    {v.open && (
                      <button className="btn btn-p" disabled={busy || (p != null && p.state !== "done")}>
                        I’m taking this
                      </button>
                    )}
                  </div>
                </form>
              );
            })}
            {!v.open && <Link href="/ledger">Open Ledger</Link>}
          </Section>
          {outcomes && v.job && (
          <div className="three">
            <Section id="compare.split" title="Why the runs split">
              {!shown && <p>{v.withheld ?? "Waiting for runs."}</p>}
              <ul className="learn">
                {shown?.choices.map((c) => (
                  <li key={c.choice}>
                    <b>{sentence(name(c.choice))}</b>
                    <span>{c.paths.why ? pathSummary(c.paths.why) : c.done ? "No split among completed paths." : "Waiting for runs."}</span>
                  </li>
                ))}
              </ul>
            </Section>
            <Section id="compare.trust" title="How far to trust this">
              {v.weakest && (
                <p>
                  <b>Least certain model · {sentence(v.weakest.name)}</b>
                  <br />
                  {v.weakest.replies} replies · {fidelityReason(v.weakest.why)}
                </p>
              )}
              {v.record && (
                <p>
                  {v.record.scored} scored forecasts under this setup.{" "}
                  {v.record.beats_baselines ? "More accurate than the simple estimates." : "No clear advantage over simple estimates yet."}
                </p>
              )}
              {gapLeader && <b>Gaps from “{sentence(name(gapLeader))}”</b>}
              {v.gaps?.map((g) => (
                <details key={g.other} className="comparison-gap">
                  <summary>
                    {sentence(name(g.other))} · {percent(g.gap)} points {g.untested && <b className="tag">untested</b>}
                  </summary>
                  {explain(g.why) ?? "Both choices have a settled record."}
                </details>
              ))}
            </Section>
            <Section id="compare.ranking" title="What would change the ranking">
              {sensitivity?.startsWith("nothing tried changes the lead") ? (
                <>
                  <p>The tests found no change in the lead.</p>
                  <details>
                    <summary>What was tested</summary>
                    {sentence(sensitivity)}
                  </details>
                </>
              ) : (
                <p>{sentence(sensitivity ?? v.withheld ?? "Waiting for the sensitivity runs.")}</p>
              )}
            </Section>
          </div>
          )}
        </div>
      )}
    </Screen>
  );
}
