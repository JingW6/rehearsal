import { cloneElement, useEffect, useState, type ReactElement } from "react";

/** Playback only moves the highlight. The full record and the fork point stay intact. */
export function RunTimeline({ children }: { children: ReactElement<{ "aria-current"?: "step" }>[] }) {
  const [cursor, move] = useState(-1);
  const [playing, play] = useState(false);
  const last = children.length - 1;
  const index = Math.min(cursor, last);
  const active = playing && index < last;
  useEffect(() => {
    if (!active) return;
    const timer = window.setTimeout(() => {
      move(index + 1);
      if (index + 1 >= last) play(false);
    }, 2400);
    return () => window.clearTimeout(timer);
  }, [active, index, last]);
  function seek(i: number) {
    play(false);
    move(i);
  }
  return (
    <>
      {last > 0 && (
        <div className="run-player" role="group" aria-label="Timeline playback">
          <button type="button" className="btn" onClick={() => {
            if (index < 0 || index >= last) move(0);
            play(!active);
          }}>
            {active ? "Pause playback" : index === last ? "Replay steps" : index < 0 ? "Play steps" : "Resume playback"}
          </button>
          <button type="button" className="btn" disabled={index <= 0} onClick={() => seek(index - 1)}>Previous step</button>
          <button type="button" className="btn" disabled={index >= last} onClick={() => seek(index + 1)}>Next step</button>
          <span aria-live="polite">{index < 0 ? children.length + " steps" : "Step " + (index + 1) + " of " + children.length}</span>
        </div>
      )}
      <ol className="tl" data-playing={active}>
        {children.map((child, i) => cloneElement(child, { "aria-current": index === i ? "step" : undefined }))}
      </ol>
    </>
  );
}
