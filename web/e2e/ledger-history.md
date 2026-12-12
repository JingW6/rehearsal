# Ledger history benchmark · #70

The interactive view takes 50 live forecasts at a time, newest commit first.
The later append wins a tie. Each correction appears immediately above the
rows it replaced, so the first page here has 51 table rows. The cursor counts
forecasts from the oldest. An append leaves the cursor on the same forecast.

## Reproduce

From the repository root, after installing the web dependencies and Playwright Chromium, run

```sh
npm --prefix web run build
cargo build --locked -p server --example live_screens
npm --prefix web run e2e:live -- --workers=1 -g '10,000'
```

The example server writes invented forecasts, resolutions, scores and
observed events through the SQLite store before navigation. The fixture
shares replies among up to ten forecasts, erases the newest citation and
corrects the 50th forecast. It also interleaves a backtest forecast, excluded
throughout. Of 10,000 live forecasts, 9,999 have a current score in the
last 30 days. All 10,000 contribute to reliability.

## Local measurements

One run per cell on an Apple M5 Max, debug server, Chromium 156 at 1280 × 900.
Each page opened in a fresh browser context. The second page used the same
server and unchanged store. Timing ends after the ready marker, fonts and
two animation frames. The interval after the view response includes browser
scheduling and rendering. Times vary with machine load.

| Metric | 103, first read | 10,000, first read | 10,000, cached |
| --- | ---: | ---: | ---: |
| SQL SELECTs for the view | 8 | 8 | 3 |
| Of those, citation reads | 1 | 1 | 1 |
| JSON bytes | 13,815 | 14,027 | 14,027 |
| Rendered rows | 51 | 51 | 51 |
| DOM elements | 703 | 703 | 703 |
| Document height, px | 4,484 | 4,484 | 4,484 |
| View request, ms | 65 | 1,018 | 14 |
| After view response, ms | 101 | 165 | 93 |
| From navigation, ms | 232 | 1,288 | 143 |
| Used JS heap, bytes | 3,931,056 | 4,007,180 | 3,335,052 |
| Server RSS, KiB | 20,720 | 84,160 | 84,176 |

The browser test prints payload, layout, timing and CDP heap measurements.
For the SQL counts I temporarily traced the example server's SQLite connection
with `sqlite3_trace_v2(SQLITE_TRACE_STMT)` after seeding. Each view also
issued one data-version pragma and four source-book setup statements
(begin, two create-if-absent statements and commit). Jumping to Oldest used
three SELECTs. The CSV and CLI JSON exports each read citations once and
returned all 10,001 rows, including the superseded resolution. A separate run
compared each CSV question and outcome to both `rehearsal ledger` and
`rehearsal ledger --json`. All 10,001 matched in order, with the correction
and original in positions 50 and 51.

Server RSS came from `ps -o rss=` for the example process after each page
was ready. It was 17,792 KiB before the first request in both runs. The
server keeps one ledger snapshot per server for paging. Building it still
scales with history, including historical display thresholds and whole-ledger
aggregates. Writes, clock reversal, a future row becoming visible or a score
aging out invalidate the snapshot. Only selected groups are formatted and
sent to the browser. Full exports deliberately format the entire history.
