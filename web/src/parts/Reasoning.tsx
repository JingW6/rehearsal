import type { ReactNode } from "react";
import { Pixel } from "./Pixel";
import "../styles/insights.css";

type Props = {
  known: ReactNode;
  source?: ReactNode;
  assumption: ReactNode;
  why: ReactNode;
  check: ReactNode;
  next: ReactNode;
};

export function Reasoning({ known, source, assumption, why, check, next }: Props) {
  return (
    <div className="insight-path">
      <div>
        <b>
          <Pixel icon="mail" />
          What we know
        </b>
        <p>{known}</p>
        {source && <small>{source}</small>}
      </div>
      <div>
        <b>
          <Pixel icon="map" />
          What we assume
        </b>
        <p>{assumption}</p>
        <small>
          <strong>Why this method</strong> · {why}
        </small>
      </div>
      <div>
        <b>
          <Pixel icon="compare" />
          What to check
        </b>
        <p>{check}</p>
        <small>
          <strong>Next step</strong> · {next}
        </small>
      </div>
    </div>
  );
}
