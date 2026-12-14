import { useState } from "react";
import "../../styles/thinking.css";

// Fixed replay of the CLI test in crates/cli/tests/fieldsite.rs (seed 17).
// No demo data or choices are written into the new owner's folder.
const steps = [
  [
    "Goal",
    "Can the survey arrive on time?",
    "Cedar Ridge has six hours before its relay shuts down. Success means the whole survey arrives before then.",
  ],
  [
    "Assumption",
    "Start with an estimate",
    "An upload might take four hours. Signal quality varies, so Rehearsal tries both faster and slower transfers.",
  ],
  [
    "Simulation",
    "Try the same choice 40 times",
    "Uploading now beats the deadline in 24 of 40 simulations. A signal check takes an hour. We have no evidence that it speeds up the transfer.",
  ],
  [
    "Evidence",
    "One transfer took longer",
    "A field log reports seven hours. Was the signal unusually weak? Check the conditions before using this as the new estimate.",
  ],
  [
    "Feedback",
    "Change one assumption and replay",
    "At seven hours, only 14 of 40 uploads arrive on time. That’s 10 fewer than before. The first run stays available for comparison.",
  ],
];

function Survey() {
  return (
    <svg viewBox="0 0 180 74" className="ridge" aria-hidden="true" shapeRendering="crispEdges">
      <path fill="var(--s1)" opacity=".09" d="M0 0h180v74H0z" />
      <path fill="var(--s2)" d="M143 10h12v3h3v12h-3v3h-12v-3h-3V13h3z" />
      <path fill="var(--surface)" d="M12 20h6v-4h10v4h7v4H12zm89-8h6V8h11v4h7v4h-24z" />
      <path
        fill="var(--s1)"
        opacity=".42"
        d="M0 44h12v-6h8v-6h8v-5h9v5h6v6h9v6h15v-5h33v-5h12v-7h9v-6h10v6h5v7h6v6h10v5h28v29H0z"
      />
      <path fill="var(--accent)" opacity=".68" d="M0 45h14v5h18v5h25v6h34v-7h29v-5h25v-4h16v-4h19v33H0z" />
      <path
        fill="var(--ink)"
        d="M0 67h35v-5h18v-6h48v5h32v5h25v-6h22v14H0zM76 35h3v21h-3zm-3 5h9v3h-9zm-3 7h15v3H70zm-2 3h3v6h-3zm16 0h3v6h-3zM47 48h19v12H47zm-3-3h25v3H44zm5-4h15v4H49z"
      />
      <path fill="var(--warn)" d="M51 50h4v4h-4zm8 0h4v4h-4z" />
      <path
        fill="var(--accent)"
        d="M75 29h5v6h-5zm-6-5h3v4h-3zm-3 4h3v8h-3zm17-4h3v4h-3zm3 4h3v8h-3zm-22-9h3v4h-3zm-4 4h4v15h-4zm28-4h3v4h-3zm3 4h4v15h-4z"
      />
    </svg>
  );
}

function Runs({ count, label }: { count: number; label: string }) {
  return (
    <div className="example-runs">
      <div>
        <b>{label}</b>
        <span>{count} of 40 on time</span>
      </div>
      <div className="dots" aria-hidden="true">
        {Array.from({ length: 40 }, (_, i) => (
          <i key={i} data-hit={i < count} />
        ))}
      </div>
    </div>
  );
}

export function Thinking() {
  const [step, go] = useState(0);
  const last = step === steps.length - 1;
  const [stage, title, body] = steps[step];
  return (
    <section className="card thinking" aria-label="How Rehearsal thinks">
      <header>
        <h2>How Rehearsal thinks</h2>
        <span>Example · Cedar Ridge · No data saved</span>
      </header>
      <ol>
        {steps.map(([name], i) => (
          <li key={name} aria-current={i === step ? "step" : undefined} data-done={i < step}>
            {name}
          </li>
        ))}
      </ol>
      <div className="thinking-step" aria-live="polite">
        <div>
          <small>
            {step + 1} / {steps.length} · {stage}
          </small>
          <h3>{title}</h3>
          <p>{body}</p>
        </div>
        <div className="illustration">
          {step < 2 ? (
            <>
              <Survey />
              <div className="relay-label">{step === 0 ? "6 h until shutdown" : "4 h estimated · 6 h available"}</div>
            </>
          ) : step === 3 ? (
            <div className="relay-log">
              <span>Relay log · Cedar Ridge</span>
              <strong>7 hours per upload</strong>
              <small>Earlier estimate · 4 hours</small>
            </div>
          ) : (
            <>
              <Runs count={24} label="4 hours" />
              {last && <Runs count={14} label="7 hours" />}
              <small>Each square is one simulated upload.</small>
            </>
          )}
        </div>
      </div>
      <div className="thinking-nav">
        <span>
          {last ? "Check the next real transfer against both estimates." : "Invented example · Your records stay separate."}
        </span>
        {step > 0 && (
          <button className="btn btn-s" onClick={() => go(step - 1)}>
            Back
          </button>
        )}
        <button className="btn" onClick={() => go(last ? 0 : step + 1)}>
          {last ? "Start over" : "Next · " + steps[step + 1][0]}
        </button>
      </div>
    </section>
  );
}
