---------------------------- MODULE Hindsight ----------------------------
(* Shadow forecasts. Records are named by the time they happened, 1..T.     *)
(* Sources sync independently, so records can arrive in any order once      *)
(* they exist. Each arrival is forecast, stored, scored, and used to write  *)
(* a new belief version. A forecast must not be informed by anything that   *)
(* happened at or after its own target.                                     *)
EXTENDS Naturals, FiniteSets, Sequences
CONSTANTS T,
          AsOfView     \* fix: the forecast is made on view(as_of = target's event time)
VARIABLES now, ingested, inputs, scored, vers
vars == <<now, ingested, inputs, scored, vers>>
Recs == 1..T

Init == /\ now = 0
        /\ ingested = {}
        /\ inputs = [r \in Recs |-> {}]
        /\ scored = {}
        /\ vers = << [ev |-> {}, at |-> 0] >>   \* belief versions: evidence, and when recorded

Tick == /\ now < T + 1
        /\ now' = now + 1
        /\ UNCHANGED <<ingested, inputs, scored, vers>>

Last(s) == s[Len(s)]
Max(S) == CHOOSE x \in S : \A y \in S : y <= x
VersionFor(r) ==
  IF AsOfView
    THEN LET ok == {i \in 1..Len(vers) : vers[i].at < r} IN vers[Max(ok)]
    ELSE Last(vers)
VisibleFor(r) == IF AsOfView THEN {x \in ingested : x < r} ELSE ingested

Arrive(r) == /\ r \notin ingested
             /\ now >= r
             /\ inputs' = [inputs EXCEPT ![r] = VisibleFor(r) \cup VersionFor(r).ev]
             /\ ingested' = ingested \cup {r}
             /\ scored' = scored \cup {r}
             /\ vers' = Append(vers, [ev |-> Last(vers).ev \cup {r}, at |-> now])
             /\ UNCHANGED now

Next == Tick \/ \E r \in Recs : Arrive(r)
Spec == Init /\ [][Next]_vars

NoHindsight == \A r \in scored : \A x \in inputs[r] : x < r
=============================================================================
