# Rehearsal

**What changed? What do I know? What happens if I wait?**

Rehearsal turns messages, notes and records into a local map of the people and things you track. Inspect the evidence, compare your options and check the result when it arrives.

## Quickstart

Open this repository in **Claude Code or Codex** and paste one request.

> Set up Rehearsal for me. Open it in my browser and help me compare my first decision. Ask before importing anything.

Your agent builds the app and opens an empty personal folder on first use. No plugin or model key is required. Share a file or approve one conversation when you’re ready.

[![A map connects Maya’s words, a project, an assumption and a decision, with the original message alongside.](web/shots/live/knowledge-map-light.png)](docs/getting-started.md#explore-the-knowledge-map)

## How Rehearsal thinks

[Follow a decision in five steps](docs/tour.html#thinking) · **Goal → Assumption → Simulation → Evidence → Revision**

A relay closes in six hours. At an estimated four hours per upload, 24 of 40 simulated uploads arrive on time. A log shows one took seven hours. Review that estimate and replay the same choices. Now 14 arrive on time. [Reproduce the example](docs/custom-scenario.md)

## Try it with sample data

Ask your agent to **“Show me the Rehearsal demo”** or pick a story. Each live demo uses a separate temporary folder and invented records.

| Story | What you’ll see | Run it |
|---|---|---|
| [Should I follow up with Maya?](docs/getting-started.md#mayas-decision) | Try sending, asking first or waiting. See why a recommendation might be held back. | `./start demo` |
| [What did Maya actually ask for?](docs/getting-started.md#explore-the-knowledge-map) | Trace a statement to her message. The demo starts a comparison in the background. Inspect the card independently. | `./start map` |
| [Will the crates be ready?](docs/model-coverage.md#try-three-examples) | A supplier reports 25 minutes per crate. Review the old estimate of 20 and correct it. | `./start updates` |
| [Can a field station beat the deadline?](docs/custom-scenario.md) | Compare four actions, revise the upload time and replay the decision. | `./start field` |
| [Why did accuracy fall?](web/README.md#calibration-over-time) | Explore 180 scored forecasts. Two people’s reply patterns shift while the overall rate stays flat. | `./start calibration` |

**Prefer a tour?** Run `./start tour` or open [the tour](docs/tour.html) from your checkout. Seven guided stories include a new policy, corrected evidence and a cash-buffer decision. No build required.

## With your own data

- **Connect.** Use [an approved connector or export](integrations/README.md#use-an-existing-connector). To keep one conversation current, [watch a private snapshot](docs/connector-watch.md). Your agent controls the export schedule.
- **For you.** On **Today**, choose a priority. Get one suggestion based on open decisions, your commitments or your last recorded choice. **My connections** shows your conversations on the map. [See what counts](docs/model-coverage.md#your-own-activity)
- **Review.** Open a card in **World** to inspect assumptions, missing information and relationships. Give the agent an article to draft guidance in **Methods**.
- **Follow up.** **Today** flags changes. **Compare** shows simulated outcomes. **Ledger** checks actual results. The app never sends your draft or moves money.

[How models and feedback work](docs/model-coverage.md) · [Step-by-step guide](docs/getting-started.md) · [Agent skill](integrations/skills/rehearsal/SKILL.md)

## Build tools

The source build uses Bash, Rust 1.89+, a C/C++ toolchain, Node.js with npm (20.19+ on Node 20 or 22.12+) and macOS or Linux. [Manual setup and troubleshooting](docs/getting-started.md#build-tools)

## Verify locally

Run `./preflight` for the workspace, browser scenarios and model checks. [Test prerequisites](docs/getting-started.md#verify-locally) · [Design](docs/design.html) · [Open issues](https://github.com/windoliver/rehearsal/issues)

## License

[Apache License 2.0](LICENSE)
