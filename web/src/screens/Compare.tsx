import type { CSSProperties } from "react";
import type { CompareOutcomesView, ComparePathsView, CompareView, FanChoice, Outcomes, Panel as PanelState, Paths } from "../view";
import { pick, useView, type ViewState } from "../data/source";
import { Frame } from "../app/App";
import { Btn, Head, summaryOf } from "../app/common";
import { Panel } from "../parts/Panel";
import { StateBadge } from "../parts/Badge";
import { IntervalBar } from "../parts/IntervalBar";
import { Table } from "../parts/Table";
import { FidelityList, Figures, ItemList, Swatch } from "../parts/Lists";
import { useTipSetter } from "../parts/Tip";
import { useState } from "react";

const JOB_TONE = { done: "good", running: "neutral", paused: "warn" } as const;

function OutcomeTable({ d }: { d: Outcomes }) {
  return (
    <>
      <Table className="cmp" label="Outcomes by choice" head={["Outcome within 10 working days", ...d.choices.map((c) => ({ label: <span className="oh"><span className={`sw s${c.series}`} aria-hidden="true" />{c.label}</span> }))]}>
        {d.rows.map((r) => (
          <tr key={r.label}>
            <td>
              {r.label}
              {r.sub && <small>{r.sub}</small>}
            </td>
            {r.kind === "interval" &&
              r.cells.map((c, i) => (
                <td key={i}>
                  <div className="cell">
                    <IntervalBar lo={c.lo} hi={c.hi} estimate={c.estimate} series={d.choices[i].series} label={`${d.choices[i].label}. ${r.short}`} tip={`${d.choices[i].label}\n${r.short}: ${c.estimate}%\n80% interval: ${c.lo} to ${c.hi}%`} />
                    <b>{c.estimate}%</b>
                  </div>
                </td>
              ))}
            {r.kind === "value" &&
              r.cells.map((c, i) => (
                <td key={i} className="num">
                  <b>{c.value}</b> {c.unit}
                </td>
              ))}
            {r.kind === "failed" &&
              r.cells.map((c, i) => (
                <td key={i}>
                  <div className="cell end">
                    <b>{c.value}</b>
                  </div>
                </td>
              ))}
          </tr>
        ))}
      </Table>
      <div className="panel-f">
        <div className="jobs" data-job={d.job.state}>
          <div>
            <StateBadge badge={{ text: d.job.badge, tone: JOB_TONE[d.job.state] }} />
            <span className="src">
              {d.job.text}
              {d.job.progress !== undefined && d.job.state !== "done" && (
                <>
                  {" "}
                  <span className="prog" role="progressbar" aria-label="Runs done" aria-valuemin={0} aria-valuemax={100} aria-valuenow={d.job.progress} style={{ "--v": d.job.progress } as CSSProperties}>
                    <i />
                  </span>
                </>
              )}
            </span>
          </div>
        </div>
      </div>
    </>
  );
}

function OutcomesScreen({ vs }: { vs: ViewState<CompareOutcomesView> }) {
  const p = <T,>(f: (v: CompareOutcomesView) => PanelState<T>) => pick(vs, f);
  return (
    <div className="stack">
      <Panel id="compare.outcomes" title="Outcomes" heading={(d) => ({ title: d.heading, note: d.note })} flush panel={p((v) => v.panels.outcomes)} isEmpty={(d) => d.rows.length === 0} empty="Not simulated yet. Outcomes appear here as runs finish.">
        {(d) => <OutcomeTable d={d} />}
      </Panel>
      <div className="three">
        <Panel id="compare.split" title="Why the runs split" panel={p((v) => v.panels.split)} isEmpty={(d) => d.items.length === 0 && !d.record} empty="No runs to explain yet.">
          {(d) => (
            <>
              <ul className="drivers">
                {d.items.map((it) => (
                  <li key={it.choice}>
                    <Swatch series={it.series} />
                    <span>
                      <b>{it.choice}:</b> {it.text}
                    </span>
                  </li>
                ))}
              </ul>
              {d.record && (
                <>
                  <div className="hr" />
                  <p style={{ margin: 0 }}>
                    <b>{d.record.headline}</b> {d.record.text} <span className="src">{d.record.source}</span>
                  </p>
                </>
              )}
            </>
          )}
        </Panel>
        <Panel id="compare.trust" title="How far to trust this" panel={p((v) => v.panels.trust)} isEmpty={(d) => d.people.length === 0} empty="No person in this decision has a fidelity score yet.">
          {(d) => (
            <>
              <FidelityList rows={d.people} />
              <p className="note">
                {d.note}
              </p>
            </>
          )}
        </Panel>
        <Panel id="compare.ranking" title="What would change the ranking" panel={p((v) => v.panels.ranking)} isEmpty={(d) => d.items.length === 0} empty="Nothing tested would change the ranking yet.">
          {(d) => <ItemList items={d.items} />}
        </Panel>
      </div>
      <Panel id="compare.take" title="If you take a choice" headless panel={p((v) => v.panels.take)} isEmpty={(d) => d.actions.length === 0} empty="Nothing to take yet: forecasts go into the ledger once a choice is simulated and taken.">
        {(d) => (
          <div className="take">
            <p>
              <b>{d.lead}</b> {d.text}
            </p>
            <div className="actions">
              {d.actions.map((a) => (
                <Btn key={a.label} action={a} />
              ))}
            </div>
          </div>
        )}
      </Panel>
    </div>
  );
}

/** Round steps for a value axis from `min` to `max`, about five of them. */
function ticks(min: number, max: number) {
  const raw = (max - min) / 5;
  const mag = 10 ** Math.floor(Math.log10(raw));
  const step = [1, 2, 2.5, 5, 10].map((m) => m * mag).find((s) => s >= raw)!;
  const out: number[] = [];
  for (let i = Math.ceil(min / step); i * step <= max; i++) out.push(i * step);
  return out;
}

function Fan({ c, d }: { c: FanChoice; d: Paths }) {
  const tip = useTipSetter();
  const [at, setAt] = useState<number | null>(null);
  const bottom = d.min ?? 0;
  const steps = ticks(bottom, d.max);
  // Room on the left for the longest value label.
  const longest = Math.max(...steps.map((v) => v.toLocaleString().length));
  const W = 300, H = 200, L = Math.max(34, 8 + 6.5 * longest), R = 46, T = 10, B = 26, pw = W - L - R, ph = H - T - B;
  const N = c.median.length - 1;
  const X = (t: number) => L + (pw * t) / N;
  const Y = (v: number) => T + ph * (1 - (v - bottom) / (d.max - bottom));
  const pt = (v: number, i: number) => `${X(i).toFixed(1)} ${Y(v).toFixed(1)}`;
  const band = `M${c.hi.map(pt).join("L")}L${c.lo.map(pt).reverse().join("L")}Z`;
  const every = Math.max(1, Math.ceil(N / 3));
  const end = c.median[N];
  const fmt = (v: number) => `${d.prefix}${Math.round(v).toLocaleString()}${d.suffix}`;
  return (
    <div>
      <h3>
        <Swatch series={c.series} />
        {c.label}
      </h3>
      <svg className={`viz s${c.series}`} viewBox={`0 0 ${W} ${H}`} role="img" aria-label={c.description}>
        {steps.map((v) => (
          <g key={v}>
            <line className="g" x1={L} x2={L + pw} y1={Y(v)} y2={Y(v)} />
            <text x={L - 6} y={Y(v) + 3.5} textAnchor="end">
              {v.toLocaleString()}
            </text>
          </g>
        ))}
        <line className="ax" x1={L} x2={L + pw} y1={Y(0)} y2={Y(0)} />
        {[0, every, 2 * every, 3 * every].filter((m) => m <= N).map((m) => (
          <text key={m} x={X(m)} y={H - 9} textAnchor="middle">
            {m === 0 ? "now" : `month ${m}`}
          </text>
        ))}
        <path className="band" d={band} />
        {d.floor && <line className="floor" x1={L} x2={L + pw} y1={Y(d.floor.value)} y2={Y(d.floor.value)} />}
        <path className="med" d={`M${c.median.map(pt).join("L")}`} />
        <circle className="dot" cx={X(N)} cy={Y(end)} r={4.5} />
        <text className="lab" x={X(N) + 8} y={Y(end) + 4}>
          {fmt(end)}
        </text>
        {at !== null && <line className="xh" x1={X(at)} x2={X(at)} y1={T} y2={T + ph} />}
        <rect
          className="hit"
          x={L}
          y={T}
          width={pw}
          height={ph}
          onMouseMove={(e) => {
            const r = (e.currentTarget.ownerSVGElement as SVGSVGElement).getBoundingClientRect();
            const x = ((e.clientX - r.left) * W) / r.width;
            const i = Math.max(0, Math.min(N, Math.round(((x - L) / pw) * N)));
            setAt(i);
            tip({ text: `Month ${i}\nMedian ${fmt(c.median[i])}\n80% of paths: ${fmt(c.lo[i])} to ${fmt(c.hi[i])}`, x: e.clientX, y: e.clientY });
          }}
          onMouseLeave={() => {
            setAt(null);
            tip(null);
          }}
        />
      </svg>
    </div>
  );
}

export function PathsScreen({ vs, editable = true }: { vs: ViewState<ComparePathsView>; editable?: boolean }) {
  const p = <T,>(f: (v: ComparePathsView) => PanelState<T>) => pick(vs, f);
  return (
    <div className="stack">
      <Panel id="compare.paths" title="Paths" heading={(d) => ({ title: d.heading, note: d.note })} panel={p((v) => v.panels.paths)} isEmpty={(d) => d.choices.length === 0} empty="No paths drawn yet: the money engine has not run for this decision.">
        {(d) => (
          <>
            <div className="legend">
              <span>
                <i className="lk" />
                median path
              </span>
              <span>
                <i className="lk band" />
                middle 80% of paths
              </span>
              {d.floor && (
                <span>
                  <i className="lk floor" />
                  {d.floor.label}
                </span>
              )}
            </div>
            <div className="fans">
              {d.choices.map((c) => (
                <Fan key={c.label} c={c} d={d} />
              ))}
            </div>
          </>
        )}
      </Panel>
      <Panel id="compare.table" title="Same paths as a table" heading={(d) => ({ title: d.heading })} flush panel={p((v) => v.panels.table)} isEmpty={(d) => d.rows.length === 0} empty="No figures yet.">
        {(d) => (
          <Table className="cmp ptable" label={d.heading} head={d.columns}>
            {d.rows.map((r) => (
              <tr key={r.label}>
                <td>
                  {r.label}
                  {r.sub && <small>{r.sub}</small>}
                </td>
                {r.values.map((v, i) => (
                  <td key={i} className="num">
                    <div className="mobile-label" aria-hidden="true">
                      {d.columns[i + 1]}
                    </div>
                    {r.strong?.includes(i) ? <strong>{v}</strong> : v}
                  </td>
                ))}
              </tr>
            ))}
          </Table>
        )}
      </Panel>
      <div className="three">
        <Panel id="compare.inputs" title="Inputs the engine used" note={editable ? "edit any" : undefined} panel={p((v) => v.panels.inputs)} isEmpty={(d) => d.figures.length === 0} empty="No inputs yet: no transactions are imported.">
          {(d) => (
            <>
              <Figures figures={d.figures} />
              <p className="src" style={{ margin: "10px 0 0" }}>
                {d.note}
              </p>
            </>
          )}
        </Panel>
        <Panel id="compare.moves" title="What moves the answer" panel={p((v) => v.panels.moves)} isEmpty={(d) => d.items.length === 0} empty="Nothing tested moves the answer yet.">
          {(d) => <ItemList items={d.items} />}
        </Panel>
        <Panel id="compare.about" title="What this is" panel={p((v) => v.panels.about)} isEmpty={(d) => !d.text} empty="Nothing has run yet.">
          {(d) => (
            <p style={{ fontSize: "var(--t-sm)", margin: 0 }}>{d.text}</p>
          )}
        </Panel>
      </div>
    </div>
  );
}

export function Compare({ situation, which }: { situation: string; which: string }) {
  const vs = useView<CompareView>("compare", situation, which);
  // Until the view model is read, the kind of decision is not known; outcomes is drawn.
  const kind = vs.status === "ready" ? vs.view.decision : "outcomes";
  return (
    <Frame vs={vs} title="Compare choices" settings={vs.status === "ready" ? vs.view.settings : undefined}>
      <Head title="Compare choices" summary={summaryOf(vs.status, () => (vs.status === "ready" ? vs.view.title : ""), vs.status === "failed" ? vs.error : undefined)} />
      {kind === "paths" ? <PathsScreen vs={vs as ViewState<ComparePathsView>} /> : <OutcomesScreen vs={vs as ViewState<CompareOutcomesView>} />}
    </Frame>
  );
}
