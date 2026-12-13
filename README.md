# Rehearsal

Rehearsal is a local decision simulator. Compare your options, practise what to say, then check the forecast against what actually happened.

[![Your project is two weeks behind. See how comparing three options and practising a conversation with Maya helps you prepare a written plan.](docs/media/rehearsal.gif)](docs/media/rehearsal.mp4)

[Watch the 30-second video](docs/media/rehearsal.mp4) · [Read the story](docs/media/README.md) · [Explore the example](web/README.md#fixture-preview)

Maya and the results are fictional. The video shows example replies from the preview. The standard build lets you practise a draft and check past messages. It never sends the draft.

## What works today

| Part | Current behaviour |
|---|---|
| [CLI](crates/cli/) and [server](crates/server/) | `rehearsal up` starts or reuses one server per data folder on `127.0.0.1`. Use `status`, `down` and `set` to manage it. The binary embeds the built screens. |
| **Today** · `/today` | Choose **Describe a situation**. Pick a person, project or account to see example questions from the installed packs. Edit a question, then choose **Add situation**. |
| **Compare** and **Runs** | Compare how often an outcome occurred for each option. Open **How to read these numbers** for help with the chart or **Open the runs** to follow one example. |
| **Rehearse** | Write a draft. Use **Ask about** to check previous messages and their sources. Choose **Back to draft** to keep the evidence at hand while you edit. |
| **Sources** · `/sources` | Add a file or [connect a source](https://github.com/windoliver/rehearsal/issues/32), inspect record counts and scope, or run **Sync now**. |
| **Ledger** · `/ledger` | See open forecasts, outcomes, scores, baselines and corrections. `rehearsal ledger` and **Export CSV** include all Ledger rows. Full data export and deletion from Sources are still planned in [#34](https://github.com/windoliver/rehearsal/issues/34). |
| **World** · `/world` | Add a person or project. Open a card to see what the model believes and which [records](crates/memory/) support it. |
| [Example data](web/README.md#fixture-preview) | Try all eight screens with invented data separate from the local app. The [design](docs/design.html) explains the simulation and its limits. |

## Quickstart

You need Rust 1.89 or later with Cargo, a C compiler and linker, and Node.js with npm. These steps were tested on macOS with Rust 1.100 and Node.js 26.

From the repository root in Bash or zsh, build the screens **before** the binary. Without `web/dist/`, Cargo can build a CLI that serves no screens.

```sh
npm --prefix web ci
npm --prefix web run build
cargo build --locked -p cli
```

Start the app in a new temporary folder. Keep using the same terminal for the following commands.

```sh
demo=$(mktemp -d)
./target/debug/rehearsal --data "$demo" up
./target/debug/rehearsal --data "$demo" status
```

Follow the **Open the screens** link printed by `up`. It signs your browser in, so keep it private. A fresh folder opens on **Today**. Choose **World** to add someone or **Add a source** to import a file. Select **Ledger** to see forecasts.

Use a window at least **390 CSS pixels** wide. Below 720 px, navigation moves above the content. Wide tables scroll within their panels and keep the first column visible. [See the screens in light and dark themes](web/README.md#screenshots).

### Import invented mail

```sh
./target/debug/rehearsal --data "$demo" add crates/server/tests/fixtures/mail/first.mbox --source mail --me sam@example.com
./target/debug/rehearsal --data "$demo" ledger
```

Sources should show **2 records** for `mail`. The `--me` flag identifies which messages count as sent.

Ledger should say **No forecasts yet**. A reply forecast needs a sent message to a modelled recipient and a compatible reply question. [Importing the example file alone](https://github.com/windoliver/rehearsal/issues/71) does not set up those recipients.

When finished, stop the server and remove only this temporary folder.

```sh
./target/debug/rehearsal --data "$demo" down && rm -r -- "$demo"
```

### Where the forecast numbers come from

The [live browser example](web/README.md#live-browser-example) supplies a test pack, two invented recipients and a controlled clock. Its fixed predictor always assigns **62%** to Maya replying and **27%** to Dan replying. These values check that Ledger displays the probabilities it stored.

The [production engine](crates/server/src/wire.rs) simulates pack behaviours 40 times per forecast. Packs can now react to and emit `message` events ([#49](https://github.com/windoliver/rehearsal/issues/49), fixed). The [engine test](crates/scoring/tests/engine_reply.rs) exercises that behaviour.

## Verify locally

After the build above, install Playwright's Chromium with `npx --prefix web playwright install chromium`. The model checks also need Python 3, Java 11+ and [TLA+ Tools v1.8.0](https://github.com/tlaplus/tlaplus/releases/tag/v1.8.0). Save `tla2tools.jar` under `spec/tools/` and verify its SHA-256 against the release asset.

Run the full check from the repository root.

```sh
./preflight
```

It builds the workspace and screens, runs Rust and browser tests, and checks [46 cases across 14 TLA+ specifications](spec/README.md). Tests use invented data and replay stored model responses. They need no live accounts or model credentials.

## Roadmap

Each wave links to its package issues and dependencies. See [CLAUDE.md](CLAUDE.md) for the build rules.

| Wave | Scope |
|---|---|
| [0 · Contract](https://github.com/windoliver/rehearsal/issues/1) | Kernel, store and property tests |
| [1 · Parts](https://github.com/windoliver/rehearsal/issues/2) | Statistics, forms, file importers, model gateway, server and screens |
| [2 · Loop](https://github.com/windoliver/rehearsal/issues/3) | Import, forecast, settle and score |
| [3 · Model](https://github.com/windoliver/rehearsal/issues/4) | Memory, learning, people pack, intake, fidelity checks and pack installation |
| [4 · Decide](https://github.com/windoliver/rehearsal/issues/5) | Simulation, recommendations, rehearsal, action items, check-ins and methods |
| [5 · Fields](https://github.com/windoliver/rehearsal/issues/6) | Work, money, a fourth pack and the kernel freeze |
| [6 · Reach](https://github.com/windoliver/rehearsal/issues/7) | Live connectors, inbox, audio, code packs, privacy and packaging |
