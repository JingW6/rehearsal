---------------------------- MODULE Evidence ----------------------------
(* "Three independent outcomes, from more than one thread, before a belief  *)
(* changes state." One message settles several questions (timing, stance),  *)
(* and every settled forecast cites the belief.                             *)
EXTENDS Naturals, FiniteSets
CONSTANTS Threads, PerThread, Questions,
          CountByRecord   \* fix: evidence is a set of records, not a count of outcomes
VARIABLES settled, outcomes, steps, state
vars == <<settled, outcomes, steps, state>>
Records == Threads \X (1..PerThread)

Init == /\ settled = {}
        /\ outcomes = 0
        /\ steps = [r \in Records |-> 0]     \* times the belief moved because of r
        /\ state = "candidate"

RecsOf(S) == {r \in Records : \E q \in Questions : <<r, q>> \in S}
ThreadsOf(S) == {r[1] : r \in RecsOf(S)}
Enough(S, n) == /\ (IF CountByRecord THEN Cardinality(RecsOf(S)) ELSE n) >= 3
                /\ Cardinality(ThreadsOf(S)) >= 2

Settle(r, q) == /\ <<r, q>> \notin settled
                /\ settled' = settled \cup {<<r, q>>}
                /\ outcomes' = outcomes + 1
                /\ steps' = [steps EXCEPT ![r] = IF CountByRecord THEN 1 ELSE @ + 1]
                /\ state' = IF Enough(settled', outcomes') THEN "active" ELSE state

Next == \E r \in Records, q \in Questions : Settle(r, q)
Spec == Init /\ [][Next]_vars

ActiveNeedsThreeRecords == state = "active" => Cardinality(RecsOf(settled)) >= 3
OneStepPerRecord == \A r \in Records : steps[r] <= 1
=============================================================================
