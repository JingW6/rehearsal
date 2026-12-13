# Rehearsal screens

The same React and TypeScript screens run in two modes. Use the [app quickstart](../README.md#quickstart) to import files or the [fixture preview](#fixture-preview) to explore all eight screens.

| How you start it | Where the data comes from |
|---|---|
| `rehearsal up` | The Rust server reads your local folder. Start on **Today**. Open **Compare**, **Runs** and **Rehearse** from a decision, or an entity card from **World**. |
| Vite or a standalone build of `dist/` | Every screen, including Sources and Ledger, reads invented JSON from `public/fixtures/`. Actions here leave the app's data folder untouched. |

Vite bundles scripts, styles and fonts in `dist/` so the screens can load entirely from `127.0.0.1`. The [server build](../crates/server/build.rs) embeds those files, excluding the fixtures. After a screen change, rebuild the web files first, then the binary. Node.js is only needed at build time.

Follow the private **Open the screens** link from `up`. Choose **World** to add someone or **Sources** to import a file. To try a decision, choose **Describe a situation** on **Today** and select a subject. The example questions are editable. Nothing runs until you choose **Add situation**.

Ledger's **Export CSV** downloads all Ledger rows, including corrections. The Sources preview shows **Export everything** and **Delete everything**. Those actions are planned in [#34](https://github.com/windoliver/rehearsal/issues/34) and hidden on the live screen.

## Fixture preview

Run these commands from `web/` with [Node.js and npm](../README.md#quickstart).

```sh
npm ci
npm run dev
```

Open [Today](http://127.0.0.1:5173/today) or use the port Vite prints. Use the paths in the [screenshots table](#screenshots) to jump to a screen. Stop Vite with Ctrl+C.

To follow the [video](../docs/media/README.md), find the Atlas delay on **Today**, choose **Compare choices**, then open **Rehearse** and **Ledger** in the sidebar. These screens show a fixed story. The standard app supports draft practice and past records. Maya’s sample replies are part of the preview.

The default state is `filled`. Append `?fixture=empty`, `?fixture=loading` or `?fixture=failed` to try other states. Compare also has `/s/atlas-slip?fixture=running` and `/s/atlas-slip?fixture=paused`. The app server always uses live data, even with a fixture query.

## Live browser example

To check that forecasts open and settle in a temporary data folder, run this from `web/` after `npm ci`. Playwright starts and stops the [example server](../crates/server/examples/live_screens.rs) on a free local port and removes the folder.

```sh
npx playwright install chromium
npm run build
cargo build --locked -p server --example live_screens
npm run e2e:live -- -g 'forecasts open'
```

The [test](e2e/live.spec.ts) imports `first.mbox` with an invented pack and two people. A fixed predictor supplies 62% for Maya and 27% for Dan. The test advances the clock and adds `later.mbox` through Sources. Ledger shows a reply after two hours for Maya and no reply for Dan. The [production engine](../README.md#where-the-forecast-numbers-come-from) computes its own probabilities.

## Screenshots

### Screen width

The screens support viewports from **390 CSS pixels** wide, including a 780 px window at 200% browser zoom. Below 720 px the navigation moves above the content. Wider windows keep the sidebar.

When columns are out of view, a note above the table tells you which way to scroll. Swipe across the table, use the arrow buttons, or Tab to the table and press the left or right arrow key. The first column stays in view so you can match a score or state to its row.

| Fixture preview | Light | Dark |
|---|---|---|
| Both ends of each table at 720 px | [Light](shots/width/tables-light.png) | [Dark](shots/width/tables-dark.png) |
| All screens at 390 px | [Light](shots/width/phone-light.png) | [Dark](shots/width/phone-dark.png) |

### Live Sources and Ledger

The first two rows show the current first launch and navigation. The remaining examples use invented records and predate the sidebar change in [#54](https://github.com/windoliver/rehearsal/issues/54) and the binary Brier score change in [#58](https://github.com/windoliver/rehearsal/issues/58).

| Screen | Light | Dark |
|---|---|---|
| First launch on Sources | [Light](shots/live/first-sources-light.png) | [Dark](shots/live/first-sources-dark.png) |
| Direct link to Today | [Light](shots/live/first-today-light.png) | [Dark](shots/live/first-today-dark.png) |
| Sources after import | [Light](shots/live/sources-after-light.png) | [Dark](shots/live/sources-after-dark.png) |
| Sources with stale data | [Light](shots/live/sources-stale-light.png) | [Dark](shots/live/sources-stale-dark.png) |
| Ledger with open forecasts | [Light](shots/live/ledger-open-light.png) | [Dark](shots/live/ledger-open-dark.png) |
| Ledger after settlement | [Light](shots/live/ledger-settled-light.png) | [Dark](shots/live/ledger-settled-dark.png) |
| Ledger with an earlier reply | [Light](shots/live/ledger-earlier-reply-light.png) | [Dark](shots/live/ledger-earlier-reply-dark.png) |
| Ledger with stale data | [Light](shots/live/ledger-stale-light.png) | [Dark](shots/live/ledger-stale-dark.png) |
| [Ledger history](e2e/ledger-history.md) | [Light](shots/live/ledger-history-light.png) | [Dark](shots/live/ledger-history-dark.png) |

### Fixture screens beside the design

Each pair compares the built preview with the [§09 mock-up](../docs/design.html). Compare has two examples.

| Screen | Preview path | Light | Dark |
|---|---|---|---|
| Today | `/today` | [Light](shots/today-light.png) | [Dark](shots/today-dark.png) |
| Compare · people | `/s/atlas-slip` | [Light](shots/compare-light.png) | [Dark](shots/compare-dark.png) |
| Compare · money | `/s/lease-renewal` | [Light](shots/compare-money-light.png) | [Dark](shots/compare-money-dark.png) |
| Runs | `/s/atlas-slip/runs/0417` | [Light](shots/runs-light.png) | [Dark](shots/runs-dark.png) |
| Rehearse | `/chat/maya` | [Light](shots/rehearse-light.png) | [Dark](shots/rehearse-dark.png) |
| World | `/world` | [Light](shots/world-light.png) | [Dark](shots/world-dark.png) |
| Entity card | `/world/person/maya` | [Light](shots/entity-light.png) | [Dark](shots/entity-dark.png) |
| Ledger | `/ledger` | [Light](shots/ledger-light.png) | [Dark](shots/ledger-dark.png) |
| Sources | `/sources` | [Light](shots/sources-light.png) | [Dark](shots/sources-dark.png) |

## Development

Run scripts with `npm run <script>` from `web/`. For the whole repository, run [`./preflight`](../README.md#verify-locally) from the root.

| Script | What it does |
|---|---|
| `build` | Type-checks with `tsc --noEmit` and builds `dist/` with Vite. |
| `schema` | Generates `schema/*.schema.json` from the view models in `src/view/`. |
| `test` | Checks schema freshness, fixtures, colours, contrast and shared components with Vitest. |
| `e2e` | Runs Chromium against `dist/` with off-machine requests blocked. Covers panel states, settings links, keyboard, touch, contrast and layouts from 390 to 1,440 px. |
| `check` | Runs `build`, `test` and `e2e`. Install Playwright's Chromium first. |
| `e2e:live` | Tests first launch with the production CLI and the forecast loop with `live_screens`. Build both the example and the CLI (`cargo build --locked -p cli`) after `npm run build`. |
| `shots` | Regenerates the fixture comparisons from `dist/` in both themes under `shots/`. |

[The data loader](src/data/source.ts) selects live views when the server marks the page with `rehearsal-data` set to `live`. Otherwise it reads `<state>.json` or `<key>.<state>.json` from the screen's fixture directory. [Screens](src/screens/) share [components](src/parts/) and [design tokens](src/styles/tokens.css). Charts and the World graph use SVG.
