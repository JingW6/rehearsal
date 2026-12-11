import type { CSSProperties, ReactNode } from "react";
import { useTip } from "./Tip";

interface Props {
  label: string;
  share: number;
  /** Extra words for the tooltip and screen readers, such as "9 of 20 samples". */
  detail?: string;
  /** dist: label and figure over a bar; tree: label, bar, figure in one line. */
  variant?: "dist" | "tree";
  className?: string;
  marker?: ReactNode;
}

/** A share of a whole, drawn as a bar and printed as a percentage. */
export function ShareBar({ label, share, detail, variant = "dist", className = "", marker }: Props) {
  const handlers = useTip(detail ?? "");
  const focusable = detail ? { role: "img", "aria-label": `${label}: ${share}%, ${detail}`, tabIndex: 0, ...handlers } : {};
  const bar = <i aria-hidden="true" style={{ "--v": share } as CSSProperties} />;
  return (
    <div className={`share ${variant} ${className}`.trim()} {...focusable}>
      <span>
        {label}
        {marker}
      </span>
      {variant === "tree" && bar}
      <b>{share}%</b>
      {variant === "dist" && bar}
    </div>
  );
}
