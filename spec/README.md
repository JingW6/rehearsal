# Model check

Fourteen TLA+ specifications of the state machines in the design (section 08 of `docs/design.html`), and a runner.

Each specification is checked more than once. A "written" case models a rule as it was first worded and is expected to fail: TLC prints a counterexample. A "fixed" case turns the corrected rule on and is expected to pass. 46 cases in all: 31 fail as expected, 15 pass.

## Run it

Needs Java 11 or later and the TLA+ tools, release 1.8.0:

```
mkdir -p spec/tools
curl -L -o spec/tools/tla2tools.jar https://github.com/tlaplus/tlaplus/releases/download/v1.8.0/tla2tools.jar
shasum -a 256 spec/tools/tla2tools.jar
# 28db9aefb82351b746c3d87cfab58a9c82ae704ebcc9ee7544b79e68462d6f1b
```

```
python3 spec/check.py            # all 46 cases, about a minute
python3 spec/check.py Settle     # one specification
JAVA=/path/to/java python3 spec/check.py
```

TLC's full output for each case is written to `spec/out/`.

## What it shows, and what it does not

- Each flaw is real for the rule as worded: TLC printed the steps.
- The corrected rule has no such trace in any order of events the model allows.
- The models are small: 2 to 4 sessions, items or sources.
- These are rules, not code. Package 0.3 turns each property into a property test that the code must pass.
