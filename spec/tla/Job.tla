-------------------------------- MODULE Job --------------------------------
(* One simulation job: a set of runs, one per seed, for one choice. A model *)
(* call inside a run can fail or be cut short, and the server can crash     *)
(* part-way. As written the page gives no rule for either: a failed run is  *)
(* left out of the shares, and after a restart nothing picks the job up.    *)
(* Fix: a failed run is retried on the same seed, then lands in a visible   *)
(* "failed" bucket that the shares are reported against; the job table is   *)
(* persistent and a restart re-queues every run that was in flight.         *)
EXTENDS Naturals, FiniteSets
CONSTANTS Seeds, MaxTries, MaxCrashes,
          Retry,                  \* fix: retry on the same seed, then a visible bucket
          Resume                  \* fix: a restart re-queues runs that were in flight
VARIABLES st, tries, job, crashes, counted, shownFailed
vars == <<st, tries, job, crashes, counted, shownFailed>>

Init == /\ st = [s \in Seeds |-> "queued"]     \* queued | running | orphan | done | failed | dropped
        /\ tries = [s \in Seeds |-> 0]
        /\ job = "running"                      \* running | down | finished
        /\ crashes = 0
        /\ counted = {}                         \* seeds the reported shares are built from
        /\ shownFailed = {}                     \* seeds reported as failed

Start(s) == /\ job = "running" /\ st[s] = "queued"
            /\ st' = [st EXCEPT ![s] = "running"]
            /\ tries' = [tries EXCEPT ![s] = @ + 1]
            /\ UNCHANGED <<job, crashes, counted, shownFailed>>

Finish(s) == /\ job = "running" /\ st[s] = "running"
             /\ st' = [st EXCEPT ![s] = "done"]
             /\ UNCHANGED <<tries, job, crashes, counted, shownFailed>>

\* a model call fails, is refused or is cut short
Fail(s) == /\ job = "running" /\ st[s] = "running"
           /\ st' = [st EXCEPT ![s] =
                 IF ~Retry THEN "dropped"
                 ELSE IF tries[s] < MaxTries + crashes THEN "queued" ELSE "failed"]
           /\ UNCHANGED <<tries, job, crashes, counted, shownFailed>>

Crash == /\ job = "running" /\ crashes < MaxCrashes
         /\ job' = "down"
         /\ crashes' = crashes + 1
         /\ st' = [s \in Seeds |-> IF st[s] = "running" THEN "orphan" ELSE st[s]]   \* its worker is gone
         /\ UNCHANGED <<tries, counted, shownFailed>>

\* the server starts again; with the fix it re-queues what was in flight
Restart == /\ job = "down"
           /\ job' = "running"
           /\ st' = [s \in Seeds |-> IF Resume /\ st[s] = "orphan" THEN "queued" ELSE st[s]]
           /\ UNCHANGED <<tries, crashes, counted, shownFailed>>

Report == /\ job = "running"
          /\ \A s \in Seeds : st[s] \in {"done", "failed", "dropped"}
          /\ job' = "finished"
          /\ counted' = {s \in Seeds : st[s] = "done"}
          /\ shownFailed' = {s \in Seeds : st[s] = "failed"}
          /\ UNCHANGED <<st, tries, crashes>>

Next == Crash \/ Restart \/ Report \/ \E s \in Seeds : Start(s) \/ Finish(s) \/ Fail(s)
Spec == Init /\ [][Next]_vars
             /\ WF_vars(Restart) /\ WF_vars(Report)
             /\ \A s \in Seeds : WF_vars(Start(s)) /\ SF_vars(Finish(s))

\* every seed that was asked for is either in the shares or shown as failed
NoSilentDrop == job = "finished" => (counted \cup shownFailed = Seeds)
\* a seed is tried at most MaxTries times (one more after each crash it was caught in)
BoundedTries == \A s \in Seeds : tries[s] <= MaxTries + MaxCrashes
\* the job ends
Finishes == <>(job = "finished")
=============================================================================
