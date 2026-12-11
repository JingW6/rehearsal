import type { ReactNode } from "react";

type Head = string | { label: ReactNode; className?: string };

/** A table that scrolls sideways inside its panel, never the page. */
export function Table({ head, children, className, label }: { head: Head[]; children: ReactNode; className?: string; label?: string }) {
  return (
    <div className="tbl-scroll" tabIndex={0} role="region" aria-label={label ?? "table"}>
      <table className={className}>
        <thead>
          <tr>
            {head.map((h, i) => (typeof h === "string" ? <th key={i}>{h}</th> : <th key={i} className={h.className}>{h.label}</th>))}
          </tr>
        </thead>
        <tbody>{children}</tbody>
      </table>
    </div>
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
