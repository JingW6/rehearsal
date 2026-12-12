# web

Screen source, built to static files inside the binary (design §06, §09). Package 1.5 builds the eight screens on fixture data; embedding the files in the binary comes later.

TypeScript and React, built by Vite to `dist/`. Node is needed to build, never to run. Charts and the World graph are hand-drawn SVG. Fonts are bundled; the screens make no request off the machine.

## Screen width

The screens support viewports from 390 CSS pixels wide, including a 780 px window at 200% browser zoom. Below 720 px the navigation moves above the screen. Wider windows keep the sidebar.

When columns are out of view, a note above the table tells you which way to scroll. Swipe across the table, use the arrow buttons, or Tab to the table and press the left or right arrow key. The first column stays in view so you can match a score or state to its row.

## Commands

```bash
npm ci
```

```bash
npm run dev        # http://127.0.0.1:5173/today
```

```bash
npm run check      # typecheck, build, unit tests, e2e
```

| Script | What it does |
|---|---|
| `build` | `tsc --noEmit`, then `vite build` to `dist/` |
| `schema` | Writes `schema/*.schema.json` from the types in `src/view/` |
| `test` | Vitest: schemas are fresh and every fixture validates; token contrast and colour names; shared parts |
| `e2e` | Playwright over `dist/` on 127.0.0.1, any other request fails the test. Covers screens, four states, features, settings links, keyboard, touch, contrast and layouts from 390 to 1,440 px. |
| `shots` | Each screen beside the §09 mock-up, light and dark, into `shots/`. The committed copies are the review evidence for package 1.5; rerun after a visual change. |

`e2e` and `shots` read `dist/`, so build first. Playwright is pinned to 1.64.1 to match the Chromium already in `~/Library/Caches/ms-playwright`.

## Where things are

| Path | Contents |
|---|---|
| `src/styles/tokens.css` | The only file with colours, plus type and spacing. Light and dark use the same names. |
| `src/parts/` | Shared parts: card and panel, table, badges, interval bar, share bar, counted list, empty and failed states |
| `src/view/` | One view-model type per screen; `schema/` is generated from it |
| `src/screens/` | One file per screen |
| `src/data/source.ts` | The one place that loads a view model. Later packages swap fixtures for real data here. |
| `public/fixtures/` | The invented §09 example, one folder per screen, plus `settings.toml` |

## Fixtures

Each screen loads `public/fixtures/<screen>/filled.json`. Add `?fixture=empty`, `loading` or `failed` to see the other states. Compare also has `?fixture=running` and `?fixture=paused` for `/s/atlas-slip`.

Routes: `/today`, `/s/atlas-slip`, `/s/lease-renewal`, `/s/atlas-slip/runs/0417`, `/chat/maya`, `/world`, `/world/person/maya`, `/ledger`, `/sources`.
