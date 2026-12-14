import { Link } from "../app/Link";

// Carry only the kind of missing evidence across screens. A subject, quote,
// account or folder must never enter an agent launch URL.
export function SourceHint({ need }: { need: "conversation" | "measurement" | "evidence" }) {
  if (need === "conversation") return (
    <>Use one similar request and its reply from Gmail, Outlook or Slack, or a transcript.{" "}
      <Link href="/sources?need=conversation">Check one conversation</Link>.</>
  );
  if (need === "measurement") return (
    <>Compare the estimate with a dated log showing the actual value and units.{" "}
      <Link href="/sources?need=measurement">Check a measurement</Link>.</>
  );
  return (
    <>Look for a dated example that could contradict this assumption.{" "}
      <Link href="/sources?need=evidence">Review a source</Link>.</>
  );
}
