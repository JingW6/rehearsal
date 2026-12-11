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

## Property tests

The same properties as Rust state-machine property tests (`proptest`), in the `spec` crate. Each `src/<specification>.rs` holds the specification's actions, its properties, a `System` trait that real code implements, and a reference model with one switch per corrected flaw.

```
cargo test -p spec               # the 31 first wordings and 15 corrected cases, seconds
```

- `tests/first_wording.rs`: one test per written case of `check.py`. With that flaw's switch on, the search finds a run that breaks the property; with it off, it finds none.
- `tests/corrected.rs`: one test per fixed case of `check.py`, with every property the case checks.

A crate that implements a `System` runs the same search on its own code, in its own tests:

```
spec::sync::check(&spec::sync::Config::fixed(), spec::sync::Property::ALL, |config| ...)
```

`./preflight` at the repository root runs these, every other test and `check.py`.

## What it shows, and what it does not

- Each flaw is real for the rule as worded: TLC printed the steps.
- The corrected rule has no such trace in any order of events the model allows.
- The models are small: 2 to 4 sessions, items or sources.
- These are rules, not code. The property tests above carry each property to the code that implements it.
