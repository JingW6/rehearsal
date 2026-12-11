import type { LedgerRow, LedgerView, Panel as PanelState, Reliability, Said } from "../view";
import { isLive, pick, useView } from "../data/source";
import { Frame } from "../app/App";
import { Btn, Buttons, Head } from "../app/common";
import { Card, Panel } from "../parts/Panel";
import { StateBadge } from "../parts/Badge";
import { Table } from "../parts/Table";
import { Figures } from "../parts/Lists";

/** What a forecast said, in its answer shape: a probability, or a range. */
function said(s: Said) {
  return s.shape === "outcomes" ? `${s.p}%` : `${s.lo} to ${s.hi} ${s.unit}`;
}

function Result({ r }: { r: LedgerRow }) {
  if (r.result === "open") return <StateBadge badge={{ text: "Open", tone: "neutral" }} />;
  if (r.result === "void") return <span className="src">{r.reason}</span>;
  const mark =
    r.result === "yes" ? (
      <svg viewBox="0 0 14 14" aria-hidden="true">
        <path className="yes" d="M2.5 7.5l3 3 6-7" />
      </svg>
    ) : r.result === "no" ? (
      <svg viewBox="0 0 14 14" aria-hidden="true">
        <path className="no" d="M3 3l8 8M11 3l-8 8" />
      </svg>
    ) : null;
  return (
    <>
      <span className="res">
        {mark}
        {r.outcome}
      </span>
      {r.outcomeNote && <small>{r.outcomeNote}</small>}
    </>
  );
}

function ReliabilityChart({ d }: { d: Reliability }) {
  const W = 300, H = 230, L = 56, R = 14, T = 12, B = 40, pw = W - L - R, ph = H - T - B;
  const X = (p: number) => L + (pw * p) / 100;
  const Y = (p: number) => T + ph * (1 - p / 100);
  return (
    <svg className="viz" viewBox={`0 0 ${W} ${H}`} role="img" aria-label={`Reliability diagram: observed frequency against stated probability in ${d.bins.length} bins. ${d.caption}`}>
      {[0, 25, 50, 75, 100].map((v) => (
        <g key={v}>
          <line className="g" x1={L} x2={L + pw} y1={Y(v)} y2={Y(v)} />
          <text x={L - 6} y={Y(v) + 3.5} textAnchor="end">
            {v}%
          </text>
          <text x={X(v)} y={T + ph + 15} textAnchor="middle">
            {v}%
          </text>
        </g>
      ))}
      <line className="ax" x1={L} x2={L + pw} y1={Y(0)} y2={Y(0)} />
      <line className="ax" x1={X(0)} y1={Y(0)} x2={X(100)} y2={Y(100)} />
      <text x={L + pw / 2} y={H - 6} textAnchor="middle">
        stated probability
      </text>
      <text x={10} y={T + ph / 2} textAnchor="middle" transform={`rotate(-90 10 ${T + ph / 2})`}>
        came true
      </text>
      <path className="rel" d={`M${d.bins.map((b) => `${X(b.stated).toFixed(1)} ${Y(b.observed).toFixed(1)}`).join("L")}`} />
      {d.bins.map((b) => (
        <circle key={b.stated} className="reldot" cx={X(b.stated)} cy={Y(b.observed)} r={4.5}>
          <title>{`Stated about ${b.stated}%, came true ${b.observed}%, ${b.n} forecasts`}</title>
        </circle>
      ))}
    </svg>
  );
}

export function Ledger({ which }: { which: string }) {
  const vs = useView<LedgerView>("ledger", undefined, which);
  const p = <T,>(f: (v: LedgerView) => PanelState<T>) => pick(vs, f);
  return (
    <Frame vs={vs} title="Ledger" settings={vs.status === "ready" ? vs.view.settings : undefined}>
      <Head
        title="Ledger"
        summary={vs.status === "failed" ? `Could not load this screen. ${vs.error}` : "Every prediction the app makes is written down before the answer is known, then scored when the answer arrives."}
        actions={
          isLive() ? (
            <a className="btn" href="/export/ledger.csv" download="ledger.csv">
              Export CSV
            </a>
          ) : (
            <Btn action={{ label: "Export CSV" }} />
          )
        }
      />
      <div className="stack">
        <Panel id="ledger.tiles" title="Scores at a glance" bare className="tiles" panel={p((v) => v.panels.tiles)} isEmpty={(d) => d.tiles.length === 0} empty="No forecast has been written yet.">
          {(d) =>
            d.tiles.map((t) => (
              <Card key={t.label} className="tile">
                <span>{t.label}</span>
                <b>{t.value}</b>
                <small>{t.note}</small>
              </Card>
            ))
          }
        </Panel>
        <Panel id="ledger.forecasts" title="Forecasts" note="newest first" flush panel={p((v) => v.panels.forecasts)} isEmpty={(d) => d.rows.length === 0} empty="No forecasts yet. Each prediction is written here before its answer is known.">
          {(d) => (
            <Table className="led" label="Forecasts" head={["Forecast", { label: "Said", className: "num" }, "Due", "Result", { label: "Score", className: "num" }, "What changed"]}>
              {d.rows.map((r, i) => {
                const scored = r.result !== "open" && r.result !== "void";
                return (
                  <tr key={i} className={scored && r.superseded ? "was" : undefined}>
                    <td>
                      {r.text}
                      {r.context && <span className="src"> {r.context}</span>}
                      {scored && r.correction && (
                        <>
                          {" "}
                          <span className="tag">correction</span>
                        </>
                      )}
                    </td>
                    <td className="p">{said(r.said)}</td>
                    <td>{r.due}</td>
                    <td>
                      <Result r={r} />
                    </td>
                    <td className="p" data-score="">
                      {scored ? r.superseded ? <s>{r.score}</s> : r.score : ""}
                      {scored && r.baseline && <small>{r.baseline}</small>}
                    </td>
                    <td>{scored ? r.changed : ""}</td>
                  </tr>
                );
              })}
            </Table>
          )}
        </Panel>
        <div className="two">
          <Panel id="ledger.reliability" title="Said versus happened" heading={(d) => ({ note: d.note })} panel={p((v) => v.panels.reliability)} isEmpty={(d) => d.bins.length === 0} empty="Nothing to plot until forecasts are scored.">
            {(d) => (
              <>
                <ReliabilityChart d={d} />
                <p className="src" style={{ margin: "6px 0 0" }}>
                  {d.caption}
                </p>
              </>
            )}
          </Panel>
          <div className="stack">
            <Panel id="ledger.detection" title="How your choice was detected" panel={p((v) => v.panels.detection)} isEmpty={(d) => !d.text} empty="No choice has been detected from your messages yet.">
              {(d) => <p style={{ fontSize: "var(--t-sm)", margin: 0 }}>{d.text}</p>}
            </Panel>
            <Panel id="ledger.judge" title="Check the judge" note="1 judged result in 20 · one tap" panel={p((v) => v.panels.judge)} isEmpty={(d) => !d.reading} empty="No judged result is waiting for a check.">
              {(d) => (
                <>
                  <p style={{ fontSize: "var(--t-sm)", margin: "0 0 6px" }}>{d.reading}</p>
                  {d.quote && (
                    <p style={{ fontSize: "var(--t-sm)", margin: "0 0 10px" }}>
                      <q className="ev">{d.quote}</q>
                    </p>
                  )}
                  <Buttons labels={d.answers} />
                  {d.figures.length > 0 && (
                    <>
                      <div className="hr" />
                      <Figures figures={d.figures} />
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
