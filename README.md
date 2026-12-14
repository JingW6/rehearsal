# Rehearsal

Compare your options before you act. Trace the evidence behind each choice, then check what actually happened.

**The Birthday Kite** · A birthday is two weeks away. Order the kite today or wait a week?

[![The Birthday Kite. Rewind a late delivery and compare two order dates across 120 simulated deliveries each.](docs/media/birthday-kite/birthday-kite.webp)](docs/media/birthday-kite/film.mp4?raw=1)

[Film with sound · 42s](docs/media/birthday-kite/film.mp4?raw=1) · [Watch the real app compare deliveries · 28s](docs/media/demos/order.md) · [All 14 demos](docs/media/demos/README.md)

## Quickstart

Open this repository and enter **one command in your agent chat**.

| Claude Code | Codex |
|---|---|
| `/rehearsal` | `$rehearsal` |

Your agent opens the app and asks where to start. Choose one Gmail, Outlook or Slack thread, share a file, or **try a sample**. You approve what gets imported.

The agent suggests one decision based on what it finds. [Trace the evidence](docs/media/demos/map.md), [compare choices](docs/media/demos/review.md) and [check the result](docs/media/demos/calibration.md). If another source could change the answer, the agent explains why and lets you skip it.

## Extend your world

Use the same chat. Replace the example names and files with yours.

| Goal | Claude Code | Codex |
|---|---|---|
| Try the demo | `/rehearsal demo` | `$rehearsal demo` |
| Preview a world | `/rehearsal world world.json` | `$rehearsal world world.json` |
| Add context | `/rehearsal intake notes.txt` | `$rehearsal intake notes.txt` |
| Define a type | `/rehearsal kind Relay` | `$rehearsal kind Relay` |
| Add an entity | `/rehearsal entity North Relay as Relay` | `$rehearsal entity North Relay as Relay` |
| Connect two entities | `/rehearsal link North Relay to Cedar Ridge` | `$rehearsal link North Relay to Cedar Ridge` |
| Inspect the evidence | `/rehearsal context Cedar Ridge` | `$rehearsal context Cedar Ridge` |
| Test a [hypothesis](docs/media/demos/hypothesis.md) | `/rehearsal hypothesis Does a signal check help?` | `$rehearsal hypothesis Does a signal check help?` |
| Review a [method](docs/media/demos/field.md) | `/rehearsal method guide.txt` | `$rehearsal method guide.txt` |
| Run a comparison | `/rehearsal simulate Upload now or wait?` | `$rehearsal simulate Upload now or wait?` |

**In the app**, press **/** or tap the **/** beside Rehearsal. Try `/world`, `/compare`, `/ledger` or `/agent`. [More commands and terminal examples](integrations/README.md#commands)

[Walkthroughs](docs/getting-started.md) · [How to read results](docs/model-coverage.md) · [Setup help](docs/getting-started.md#build-tools) · [Apache 2.0](LICENSE)
