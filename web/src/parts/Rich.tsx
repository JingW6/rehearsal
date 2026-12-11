import { Fragment } from "react";
import type { Quote, Text } from "../view";

/** Words with quoted evidence marked apart. */
export function Rich({ value }: { value: Array<Text | Quote> | undefined }) {
  if (!value) return null;
  return (
    <>
      {value.map((part, i) => (typeof part === "string" ? <Fragment key={i}>{part}</Fragment> : <q key={i} className="ev">{part.quote}</q>))}
    </>
  );
}
