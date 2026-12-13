// Keep local paths, account details and record text out of external URLs.
const requests = {
  method:
    "Help me review a guide in Rehearsal. Check my goal and the file I approve. Extract up to seven useful ideas with exact supporting passages. Map them to assumptions, possible choices, triggers or measurable outcomes. Show what is missing and leave the proposals for me to review. Never infer personal traits from a guide.",
  intake:
    "Help me compare my first decision in Rehearsal. Ask before importing anything. Use one approved conversation, transcript or file. Draft the people, links and one decision with supporting excerpts. Ask only about gaps. Show me the assumptions and compare choices after I confirm.",
  monitor:
    "Keep one conversation current in Rehearsal. Show me the account, approved scope, export location, refresh schedule and stop date. Wait for my approval before reading or scheduling anything. Use the checkout’s connector-watch guide and a private local snapshot. Check scope on every refresh, report important changes and stop if access changes. Never send a message.",
  import:
    "Help me import a conversation into Rehearsal. Use my selected file or existing mail or Slack connector. Show me the folder and scope before reading. Limit connected messages to one conversation from the last 7 days. Draft people, projects and links with evidence in World. Ask only about gaps.",
};

export function AgentRequest({ task }: { task: keyof typeof requests }) {
  const prompt = requests[task];
  const encoded = encodeURIComponent(prompt);
  return (
    <>
      <label htmlFor="agent-request">Copy this request to your agent</label>
      <textarea id="agent-request" readOnly rows={4} onFocus={(event) => event.currentTarget.select()} value={prompt} />
      <p>Or open a draft below. Check that the Rehearsal repository is selected before you send it.</p>
      <div className="actions">
        <a className="btn" rel="noreferrer" href={`claude-cli://open?repo=windoliver/rehearsal&q=${encoded}`}>
          Open in Claude Code
        </a>
        <a
          className="btn"
          rel="noreferrer"
          href={`codex://new?originUrl=https%3A%2F%2Fgithub.com%2Fwindoliver%2Frehearsal.git&prompt=${encoded}`}
        >
          Open in Codex
        </a>
      </div>
    </>
  );
}
