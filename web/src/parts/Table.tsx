import { useId, useLayoutEffect, useRef, useState, type ReactNode } from "react";

type Head = string | { label: ReactNode; className?: string };
type Hidden = "left" | "right" | "both" | null;

/** A table that scrolls sideways inside its panel, never the page. */
export function Table({ head, children, className, label }: { head: Head[]; children: ReactNode; className?: string; label?: string }) {
  const region = useRef<HTMLDivElement>(null);
  const table = useRef<HTMLTableElement>(null);
  const id = useId();
  const hint = `${id}-hint`;
  const [hidden, setHidden] = useState<Hidden>(null);

  useLayoutEffect(() => {
    const el = region.current!;
    function measure() {
      const max = el.scrollWidth - el.clientWidth;
      // scrollLeft can be fractional at browser zoom.
      if (max <= 0) setHidden(null);
      else if (el.scrollLeft < 1) setHidden("right");
      else if (max - el.scrollLeft < 1) setHidden("left");
      else setHidden("both");
    }
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    observer.observe(table.current!);
    el.addEventListener("scroll", measure);
    return () => {
      observer.disconnect();
      el.removeEventListener("scroll", measure);
    };
  }, []);

  // Reveal the next clipped column without moving the page back to the header.
  function reveal(direction: "left" | "right") {
    if (hidden !== "both" && hidden !== direction) return;
    const el = region.current!;
    const [identity, ...columns] = Array.from(table.current!.rows[0].cells, (cell) => cell.getBoundingClientRect());
    const right = el.getBoundingClientRect().right;
    if (direction === "right") {
      const next = columns.find((c) => c.right > right + 0.5);
      el.scrollBy(next ? next.right - right : el.clientWidth, 0);
    } else {
      const previous = columns.reverse().find((c) => c.left < identity.right - 0.5);
      el.scrollBy(previous ? previous.left - identity.right : -el.clientWidth, 0);
    }
  }

  return (
    <>
      {hidden && (
        <div className="tbl-tools">
          <span id={hint} aria-live="polite">
            More columns {hidden === "both" ? "on both sides" : `to the ${hidden}`}.{" "}
            <span>Swipe or use the arrow keys.</span>
          </span>
          <button type="button" className="btn" aria-label="Scroll left" aria-controls={id} aria-disabled={hidden === "right"} onClick={() => reveal("left")}>←</button>
          <button type="button" className="btn" aria-label="Scroll right" aria-controls={id} aria-disabled={hidden === "left"} onClick={() => reveal("right")}>→</button>
        </div>
      )}
      <div className="tbl-scroll" id={id} ref={region} tabIndex={hidden ? 0 : undefined} role="region" aria-label={label ?? "table"} aria-describedby={hidden ? hint : undefined}>
        <table
          ref={table}
          className={className}
          onFocusCapture={(event) => {
            // A partly visible interval can receive focus without native scrolling.
            if (hidden) event.target.closest("td")?.scrollIntoView({ block: "nearest", inline: "nearest" });
          }}
        >
          <thead>
            <tr>
              {head.map((h, i) => (typeof h === "string" ? <th key={i}>{h}</th> : <th key={i} className={h.className}>{h.label}</th>))}
            </tr>
          </thead>
          <tbody>{children}</tbody>
        </table>
      </div>
    </>
  );
}

/** A table row from a list of cells. */
export function Row({ cells, className }: { cells: Array<ReactNode | { content: ReactNode; className?: string }>; className?: string }) {
  return (
    <tr className={className}>
      {cells.map((c, i) =>
        c !== null && typeof c === "object" && "content" in (c as object) ? (
          <td key={i} className={(c as { className?: string }).className}>
            {(c as { content: ReactNode }).content}
          </td>
        ) : (
          <td key={i}>{c as ReactNode}</td>
        ),
      )}
    </tr>
  );
}
