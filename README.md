# Rehearsal

Rehearsal is the working name for a local decision simulator. You can import files, inspect what the app read and compare reply forecasts with what happened. The [design](docs/design.html) also covers recommendations and conversation rehearsal. You can preview those screens on invented data.

## What works today

| Part | Current behaviour |
|---|---|
| [CLI](crates/cli/) and [server](crates/server/) | `rehearsal up` starts or reuses one server per data folder on `127.0.0.1`. Use `status`, `down` and `set` to manage it. The binary embeds the built screens. |
| **Sources** · `/sources` | Add a file, inspect record counts and scope, or run **Sync now**. The CLI supports `add`, `ingest --stdin`, `scope` and `sync`. [Live connectors](https://github.com/windoliver/rehearsal/issues/32) are planned. |
| **Ledger** · `/ledger` | See open forecasts, outcomes, scores, baselines and corrections. `rehearsal ledger` and **Export CSV** include all Ledger rows. Full data export and deletion from Sources are still planned in [#34](https://github.com/windoliver/rehearsal/issues/34). |
| [Memory library](crates/memory/) | The library stores and retrieves episodes, beliefs and versioned cards. The server schedules consolidation and card rebuilds. Imports and Ledger corrections [do not yet update memory](https://github.com/windoliver/rehearsal/issues/56). |
| [Fixture previews](web/README.md#fixture-preview) | Today, Compare, Runs, Rehearse, World and Entity card are available only as previews. The standalone preview shows all eight screens, including example versions of Sources and Ledger. |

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

Follow the **Open the screens** link printed by `up`. It signs your browser in, so keep it private. A fresh folder opens on **Sources**. Use **Add a source** to choose a file, or try the CLI example below. Select **Ledger** to see forecasts.

If a saved link says “Not available yet”, choose **Open Sources**. On older builds that start on Today, select **Sources** in the sidebar ([#54](https://github.com/windoliver/rehearsal/issues/54)).

Use a window at least **390 CSS pixels** wide. Below 720 px, navigation moves above the content. Wide tables scroll within their panels and keep the first column visible. [See the screens in light and dark themes](web/README.md#screenshots).

### Import invented mail

```sh
./target/debug/rehearsal --data "$demo" add crates/server/tests/fixtures/mail/first.mbox --source mail --me sam@example.com
./target/debug/rehearsal --data "$demo" ledger
```

Sources should show **2 records** for `mail`. The `--me` flag identifies which messages count as sent.

Ledger should say **No forecasts yet**. A reply forecast needs a sent message to a modelled recipient and a pack with a reply question. A fresh folder [has neither the pack nor the people](https://github.com/windoliver/rehearsal/issues/71).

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
