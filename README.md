# Rehearsal

A local decision simulator. It keeps an evidence-backed model of whatever a decision touches (people, projects, accounts, or any kind of thing you define), proposes next steps, plays each choice forward many times, and then grades its own predictions against what really happens. It runs on your machine and is started by a command from Claude Code or Codex.

"Rehearsal" is a working name.

## Status

Design only. No app code exists yet. Building starts from the issues.

| What | Where |
|---|---|
| The design | `docs/design.html` (open it in a browser) |
| The rules, model-checked | `spec/` (14 TLA+ specifications, 46 cases) |
| The build plan | 7 wave issues and 30 package issues, with dependencies recorded on them |
| Rules for building | `CLAUDE.md` |

## How the build is organised

Seven waves, 30 packages, one coding agent per package in its own worktree.

| Wave | Name | Ends when |
|---|---|---|
| 0 | Contract | the kernel, the store and the property-test harness exist |
| 1 | Parts | statistics and forms, file importers, model gateway, server and screen shells |
| 2 | Loop | the app imports, forecasts, settles and scores itself |
| 3 | Model | memory, learning, the people pack, intake, the fidelity gate and pack installs |
| 4 | Decide | simulation, recommendations, rehearsal, action items, check-ins and delivery, methods |
| 5 | Fields | work, money and a fourth pack; the kernel freezes at 1.0 |
| 6 | Reach | live connectors, inbox and audio, code packs, privacy, packaging |

Each package issue lists what it builds, the test that closes it, and the issues it is blocked by. Wave 0 is built in order by one owner. After that, any package whose blockers are closed can start.

## Target layout

```
rehearsal/
├─ Cargo.toml        one workspace, one binary
├─ crates/           kernel, store, stats, forms, scoring, ingest, memory, intake, advisor,
│                    commitments, learn, judge, gateway, schedule, privacy, wasm-host,
│                    sources, server, cli
├─ packs/            people, work, money, _toy
├─ web/              screen source, built into the binary
├─ spec/             TLA+ specifications, the runner, and the property tests
├─ integrations/     the Claude Code plugin and the Codex skills
├─ evals/            the date-split and fidelity harness
└─ docs/             the design
```

## The model check

```
python3 spec/check.py
```

`spec/README.md` has the one-line download for the TLA+ tools.
