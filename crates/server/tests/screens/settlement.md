# Import and settlement measurements for #60

Each arrow goes from full replay to the optimized import. A 400-message import with
two open forecasts read observed history once, down from 400 times. Moving
the same batch to a closed Ledger had the same effect. A late reply required
one more pass, which wrote one correction and its score.

## What the numbers measure

Both debug builds used the same base (`3d8a170`), local HTTP `POST /add`,
the server tests' invented world and fixed model, and SQLite built with
`LIBSQLITE3_FLAGS=-DSQLITE_ENABLE_STMT_SCANSTATUS`. Each run used a new
process and database. Each pair ran back to back, switching which build
went first on the second of three runs. Other builds ran on the machine.
Timings and peak memory are medians and can vary with load. Some smaller
closed batches took longer despite the drop in SQL work. These observations
are useful for comparison, with no wall-time threshold in the tests.

- **Reads** counts executions of SQL beginning with `SELECT` during the
  request, using `SQLITE_TRACE_PROFILE`. **Visits** sums
  `SQLITE_SCANSTAT_NVISIT` over their loops, resetting after each execution.
  A row can count many times, including inside a subquery.
- **Passes** counts full observed-log reads at the settlement cut.
- **Peak** is the process high-water RSS in MiB from macOS `/usr/bin/time -l`.
  **Wall** is elapsed seconds for the batch request alone. **CPU** sums user
  and system seconds for the test process, including fixture setup and checks.

| Messages | Case | Reads | Visits | Passes | Peak (MiB) | Wall (s) | CPU (s) |
| ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 25 | none | 213 → 213 | 761 → 209 | 0 → 0 | 20.8 → 20.8 | 1.955 → 0.642 | 0.16 → 0.15 |
| 25 | open | 463 → 224 | 8,690 → 386 | 25 → 1 | 21.3 → 21.4 | 0.563 → 0.417 | 0.18 → 0.16 |
| 25 | closed | 463 → 224 | 1,957 → 469 | 25 → 1 | 21.7 → 21.5 | 0.590 → 0.608 | 0.20 → 0.17 |
| 25 | late | 467 → 238 | 2,019 → 554 | 25 → 2 | 21.5 → 21.4 | 0.998 → 0.622 | 0.22 → 0.22 |
| 100 | none | 813 → 813 | 10,286 → 584 | 0 → 0 | 22.5 → 22.6 | 3.916 → 1.827 | 0.41 → 0.43 |
| 100 | open | 1,813 → 824 | 380,665 → 1,136 | 100 → 1 | 23.4 → 23.3 | 6.834 → 2.691 | 0.81 → 0.52 |
| 100 | closed | 1,813 → 824 | 11,182 → 1,369 | 100 → 1 | 23.4 → 23.2 | 3.254 → 3.465 | 0.74 → 0.50 |
| 100 | late | 1,817 → 838 | 11,392 → 1,529 | 100 → 2 | 23.3 → 23.5 | 4.089 → 2.000 | 0.75 → 0.46 |
| 400 | none | 3,213 → 3,213 | 160,886 → 2,084 | 0 → 0 | 29.2 → 29.2 | 11.396 → 7.712 | 1.61 → 1.56 |
| 400 | open | 7,213 → 3,224 | 22,062,315 → 4,136 | 400 → 1 | 30.0 → 29.5 | 22.238 → 13.041 | 7.23 → 1.89 |
| 400 | closed | 7,213 → 3,224 | 104,332 → 4,969 | 400 → 1 | 30.2 → 29.7 | 16.437 → 12.257 | 5.02 → 1.92 |
| 400 | late | 7,217 → 3,238 | 105,142 → 5,429 | 400 → 2 | 29.7 → 29.3 | 20.803 → 15.726 | 5.20 → 1.91 |

## Fixture and checks

Use source `mail`, format `mbox`, owner `sam@example.com` and a manual clock
starting at 2026-12-07 10:30 UTC in the server tests' `screens_server`.
Run with `TZ=America/Los_Angeles`.

1. **none** starts with an empty Ledger.
2. **open** first imports `mail/first.mbox`, opening two forecasts.
3. **closed** starts as in **open**, sets the clock to 2026-12-10 12:00 UTC
   and imports `mail/later.mbox`. Maya replied and Dan was scored silent.
4. **late** starts as in **closed**, replacing the message at zero-based
   index `N / 2` in the timed batch with Dan's reply to `<s1.sam@example.com>`.

Import one batch of N distinct messages from `other@example.org` to
`sam@example.com`, one second apart from 2026-12-07 10:01:00 UTC. Give
each a unique Message-ID and body. Verify N additions, identical committed
forecasts before and after, unchanged Ledger rows for the first three
cases and a single correction in the last.

The regression tests use no timing thresholds. Run
`cargo test --locked -p server --test screens settlement::` for replay,
cursor, interruption and invalidation checks and
`cargo test --locked -p ingest --test order` for append order and cursor
lookup cost.
