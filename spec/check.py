#!/usr/bin/env python3
"""Run the TLC model checker over every case in CASES and print one line each.

Each spec is checked twice or more: "written" cases model the design as it was
worded before 10 Dec 2026 and are expected to FAIL (TLC finds a counterexample);
"fixed" cases turn the fixes on and are expected to PASS.

    python3 check.py            # run everything
    python3 check.py Server     # run one spec
    JAVA=/path/to/java python3 check.py

Needs Java 11 or later. tools/tla2tools.jar is the official TLA+ tools release
v1.8.0 from https://github.com/tlaplus/tlaplus/releases.
"""
import os
import re
import shutil
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
TLA = os.path.join(HERE, "tla")
OUT = os.path.join(HERE, "out")
JAR = os.path.join(HERE, "tools", "tla2tools.jar")
JAVA = os.environ.get("JAVA") or shutil.which("java") or "/opt/homebrew/opt/openjdk/bin/java"
if not os.path.exists(JAVA) or "Unable to locate" in subprocess.run(
        [JAVA, "-version"], capture_output=True, text=True).stderr:
    JAVA = "/opt/homebrew/opt/openjdk/bin/java"

if not os.path.exists(JAR):
    sys.exit("spec/tools/tla2tools.jar is missing. spec/README.md has the one-line download.")

# (spec, case, expected, constants, invariants, properties)
CASES = [
    ("Server", "written.one-server", "FAIL",
     "Launchers = {p1, p2, p3}\nUseLock = FALSE\nVerifyOnDown = FALSE\nNone = None", ["OneServer"], []),
    ("Server", "written.foreign-kill", "FAIL",
     "Launchers = {p1, p2, p3}\nUseLock = FALSE\nVerifyOnDown = FALSE\nNone = None", ["NoForeignKill"], []),
    ("Server", "fixed", "PASS",
     "Launchers = {p1, p2, p3, p4}\nUseLock = TRUE\nVerifyOnDown = TRUE\nNone = None", ["OneServer", "NoForeignKill"], []),

    ("Sync", "written.cursor-first", "FAIL",
     'N = 2\nRoutes = {r1}\nOrder = "cursor_first"\nContentKey = FALSE', ["NoLoss"], []),
    ("Sync", "written.two-routes", "FAIL",
     'N = 2\nRoutes = {r1, r2}\nOrder = "write_first"\nContentKey = FALSE', ["CountedOnce"], []),
    ("Sync", "fixed", "PASS",
     'N = 3\nRoutes = {r1, r2, r3}\nOrder = "atomic"\nContentKey = TRUE', ["NoLoss", "CountedOnce"], []),

    ("Hindsight", "written", "FAIL", "T = 3\nAsOfView = FALSE", ["NoHindsight"], []),
    ("Hindsight", "fixed", "PASS", "T = 5\nAsOfView = TRUE", ["NoHindsight"], []),

    ("Settle", "written", "FAIL",
     "Sources = {s1, s2}\nD = 2\nTmax = 3\nGrace = 1\nUseWatermark = FALSE\nUseCorrection = FALSE\nLateSources = {}\nNoReply = NoReply",
     ["Truthful"], []),
    ("Settle", "watermark-only.late-source", "FAIL",
     "Sources = {s1, s2}\nD = 2\nTmax = 3\nGrace = 1\nUseWatermark = TRUE\nUseCorrection = FALSE\nLateSources = {s2}\nNoReply = NoReply",
     ["TruthfulOnceRead"], []),
    ("Settle", "fixed", "PASS",
     "Sources = {s1, s2, s3}\nD = 2\nTmax = 4\nGrace = 1\nUseWatermark = TRUE\nUseCorrection = TRUE\nLateSources = {}\nNoReply = NoReply",
     ["Truthful"], ["Closes"]),
    ("Settle", "fixed.late-source", "PASS",
     "Sources = {s1, s2, s3}\nD = 2\nTmax = 4\nGrace = 1\nUseWatermark = TRUE\nUseCorrection = TRUE\nLateSources = {s3}\nNoReply = NoReply",
     ["TruthfulOnceRead"], ["Closes"]),

    ("Evidence", "written.activation", "FAIL",
     "Threads = {t1, t2}\nPerThread = 2\nQuestions = {timing, stance}\nCountByRecord = FALSE",
     ["ActiveNeedsThreeRecords"], []),
    ("Evidence", "written.step", "FAIL",
     "Threads = {t1, t2}\nPerThread = 2\nQuestions = {timing, stance}\nCountByRecord = FALSE",
     ["OneStepPerRecord"], []),
    ("Evidence", "fixed", "PASS",
     "Threads = {t1, t2}\nPerThread = 2\nQuestions = {timing, stance}\nCountByRecord = TRUE",
     ["ActiveNeedsThreeRecords", "OneStepPerRecord"], []),

    ("Revise", "written.edit-loop", "FAIL",
     "MaxEv = 2\nWeeks = 4\nDwell = 2\nUseMemo = FALSE\nUseDwell = FALSE", ["AppliedOncePerEvidence"], []),
    ("Revise", "written.flap", "FAIL",
     "MaxEv = 2\nWeeks = 4\nDwell = 2\nUseMemo = FALSE\nUseDwell = FALSE", ["NoFlap"], []),
    ("Revise", "fixed", "PASS",
     "MaxEv = 2\nWeeks = 4\nDwell = 2\nUseMemo = TRUE\nUseDwell = TRUE", ["AppliedOncePerEvidence", "NoFlap"], []),

    ("Nudge", "written.silent-expiry", "FAIL",
     "Items = {i1, i2}\nLimit = 1\nDueDay = 2\nDays = 4\nFixed = FALSE", ["NoSilentExpiry"], []),
    ("Nudge", "written.late-check-in", "FAIL",
     "Items = {i1, i2}\nLimit = 1\nDueDay = 2\nDays = 4\nFixed = FALSE", ["CheckInBeforeDate"], []),
    ("Nudge", "written.duplicate", "FAIL",
     "Items = {i1, i2}\nLimit = 1\nDueDay = 2\nDays = 4\nFixed = FALSE", ["OneSituation"], []),
    ("Nudge", "fixed", "PASS",
     "Items = {i1, i2, i3}\nLimit = 1\nDueDay = 3\nDays = 5\nFixed = TRUE",
     ["NoSilentExpiry", "CheckInBeforeDate", "OneSituation"], []),

    ("ActionItem", "written.double-count", "FAIL",
     "Mentions = {m1, m2}\nD1 = 1\nD2 = 2\nTmax = 5\nGrace = 1\nFixed = FALSE\nCKey = CKey\nRKey = RKey",
     ["CountedOnce"], []),
    ("ActionItem", "written.agreed-move", "FAIL",
     "Mentions = {m1, m2}\nD1 = 1\nD2 = 2\nTmax = 5\nGrace = 1\nFixed = FALSE\nCKey = CKey\nRKey = RKey",
     ["AgreedMoveIsNotBroken"], []),
    ("ActionItem", "written.never-ends", "FAIL",
     "Mentions = {m1, m2}\nD1 = 1\nD2 = 2\nTmax = 5\nGrace = 1\nFixed = FALSE\nCKey = CKey\nRKey = RKey",
     [], ["Ends"]),
    ("ActionItem", "fixed", "PASS",
     "Mentions = {m1, m2}\nD1 = 1\nD2 = 2\nTmax = 5\nGrace = 1\nFixed = TRUE\nCKey = CKey\nRKey = RKey",
     ["CountedOnce", "AgreedMoveIsNotBroken"], ["Ends"]),

    ("Budget", "written.overspend", "FAIL",
     "Workers = {w1, w2}\nB = 1\nReserve = FALSE\nFirstWins = FALSE\nNone = None", ["WithinBudget"], []),
    ("Budget", "written.replay", "FAIL",
     "Workers = {w1, w2}\nB = 2\nReserve = FALSE\nFirstWins = FALSE\nNone = None", ["ReplayFaithful"], []),
    ("Budget", "fixed", "PASS",
     "Workers = {w1, w2, w3}\nB = 2\nReserve = TRUE\nFirstWins = TRUE\nNone = None",
     ["WithinBudget", "ReplayFaithful"], []),

    ("Erase", "written.append-only", "FAIL",
     'People = {a, b}\nMode = "append_only"\nErased = Erased', ["NothingLeft"], []),
    ("Erase", "written.delete.rows-vanish", "FAIL",
     'People = {a, b}\nMode = "delete"\nErased = Erased', [], ["RowsStay"]),
    ("Erase", "written.delete.copies-remain", "FAIL",
     'People = {a, b}\nMode = "delete"\nErased = Erased', ["NothingLeft"], []),
    ("Erase", "written.delete.replay", "FAIL",
     'People = {a, b}\nMode = "delete"\nErased = Erased', ["ReplayHonest"], []),
    ("Erase", "fixed", "PASS",
     'People = {a, b}\nMode = "tombstone"\nErased = Erased', ["NothingLeft", "ReplayHonest"], ["RowsStay", "ScoresStay"]),

    ("Trust", "written.tier", "FAIL", "MaxV = 2\nNeed = 2\nPerFrame = FALSE\nPinAllow = FALSE", ["ShownMeansScoredHere"], []),
    ("Trust", "written.code-allow", "FAIL", "MaxV = 2\nNeed = 2\nPerFrame = FALSE\nPinAllow = FALSE", ["RunsOnlyAllowedCommit"], []),
    ("Trust", "fixed", "PASS", "MaxV = 3\nNeed = 2\nPerFrame = TRUE\nPinAllow = TRUE",
     ["ShownMeansScoredHere", "RunsOnlyAllowedCommit"], []),

    ("Shadow", "written.silence-unscored", "FAIL",
     'Stimuli = {m1, m2}\nWindow = 1\nTmax = 4\nOpenOn = "reply"', ["SilenceIsScored"], []),
    ("Shadow", "written.after-the-answer", "FAIL",
     'Stimuli = {m1, m2}\nWindow = 1\nTmax = 4\nOpenOn = "reply"', ["ForecastFirst"], []),
    ("Shadow", "fixed", "PASS",
     'Stimuli = {m1, m2, m3}\nWindow = 2\nTmax = 6\nOpenOn = "stimulus"', ["SilenceIsScored", "ForecastFirst"], ["AllScored"]),

    ("Job", "written.silent-drop", "FAIL",
     "Seeds = {s1, s2}\nMaxTries = 2\nMaxCrashes = 1\nRetry = FALSE\nResume = FALSE", ["NoSilentDrop"], []),
    ("Job", "written.never-finishes", "FAIL",
     "Seeds = {s1, s2}\nMaxTries = 2\nMaxCrashes = 1\nRetry = FALSE\nResume = FALSE", [], ["Finishes"]),
    ("Job", "fixed", "PASS",
     "Seeds = {s1, s2, s3}\nMaxTries = 2\nMaxCrashes = 2\nRetry = TRUE\nResume = TRUE", ["NoSilentDrop", "BoundedTries"], ["Finishes"]),

    ("Situation", "written.never-ends", "FAIL",
     "Listed = {cA, cB}\nWait = Wait\nOther = Other\nNoneYet = NoneYet\nDeadline = 2\nTmax = 4\nFixed = FALSE", [], ["Ends"]),
    ("Situation", "written.scored-twice", "FAIL",
     "Listed = {cA, cB}\nWait = Wait\nOther = Other\nNoneYet = NoneYet\nDeadline = 2\nTmax = 4\nFixed = FALSE", ["NudgeScoredOnce"], []),
    ("Situation", "fixed", "PASS",
     "Listed = {cA, cB}\nWait = Wait\nOther = Other\nNoneYet = NoneYet\nDeadline = 2\nTmax = 4\nFixed = TRUE",
     ["AtMostOneSettles", "NudgeScoredOnce"], ["Ends", "NudgeGetsScored"]),
]


def run(spec, case, expected, constants, invs, props):
    cfg = os.path.join(TLA, f"{spec}.{case}.cfg")
    with open(cfg, "w") as fh:
        fh.write("SPECIFICATION Spec\nCHECK_DEADLOCK FALSE\nCONSTANTS\n")
        fh.write("".join("  " + line + "\n" for line in constants.splitlines()))
        for i in invs:
            fh.write(f"INVARIANT {i}\n")
        for p in props:
            fh.write(f"PROPERTY {p}\n")
    meta = tempfile.mkdtemp(prefix="tlc-")
    try:
        r = subprocess.run(
            [JAVA, "-XX:+UseParallelGC", "-cp", JAR, "tlc2.TLC", "-config", cfg,
             "-metadir", meta, "-workers", "2", "-nowarning", "-noGenerateSpecTE", f"{spec}.tla"],
            cwd=TLA, capture_output=True, text=True, timeout=600)
    finally:
        shutil.rmtree(meta, ignore_errors=True)
    out = r.stdout + r.stderr
    os.makedirs(OUT, exist_ok=True)
    with open(os.path.join(OUT, f"{spec}.{case}.txt"), "w") as fh:
        fh.write(out)
    m = re.search(r"(\d[\d,]*) states generated, (\d[\d,]*) distinct states found", out)
    states = m.group(2) if m else "?"
    if "No error has been found" in out:
        got, what = "PASS", ""
    else:
        v = re.search(r"Error: (Invariant (\S+) is violated|Temporal propert(?:y|ies) (\S+)? ?w(?:as|ere) violated|"
                      r"Action property (\S+) is violated)", out)
        if v:
            got = "FAIL"
            what = v.group(2) or v.group(3) or v.group(4) or "temporal property"
        else:
            got, what = "ERROR", (re.search(r"Error: (.*)", out) or [None, "see output"])[1][:90]
    ok = "as expected" if got == expected else "UNEXPECTED"
    print(f"{spec:<11} {case:<28} expect {expected}  got {got:<5} {states:>7} states  {what}  [{ok}]")
    return got == expected


if __name__ == "__main__":
    want = sys.argv[1:]
    results = [run(*c) for c in CASES if not want or c[0] in want]
    print(f"\n{sum(results)} of {len(results)} cases behaved as expected")
    sys.exit(0 if all(results) else 1)
