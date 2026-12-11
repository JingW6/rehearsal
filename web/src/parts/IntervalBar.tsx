import type { CSSProperties } from "react";
import type { Series } from "../view";
import { useTip } from "./Tip";

interface Props {
  lo: number;
  hi: number;
  estimate: number;
  series: Series;
  /** What is estimated, such as "A · Tell Maya today. Cut approved". */
  label: string;
  /** Tooltip text; defaults to the label and figures. */
  tip?: string;
}

/** An estimate with its 80% interval, on a track from 0 to 100%. */
export function IntervalBar({ lo, hi, estimate, series, label, tip }: Props) {
  const figures = `${estimate}%. 80% interval: ${lo} to ${hi}%`;
  const handlers = useTip(tip ?? `${label}: ${estimate}%\n80% interval: ${lo} to ${hi}%`);
  const style = { "--lo": lo, "--hi": hi, "--m": estimate, "--c": `var(--s${series})` } as CSSProperties;
  return (
    <div className="ivl" role="img" aria-label={`${label}: ${figures}`} tabIndex={0} style={style} {...handlers}>
      <span className="ivl-r" />
      <span className="ivl-d" />
    </div>
  );
}
