---------------------------- MODULE Erase ----------------------------
(* Guarantee 1 says observed events, forecasts and scores are never edited  *)
(* or deleted. Section 07 says "forget this person" is a real delete across *)
(* every store. Cards are files in a git repository, which keeps history.   *)
EXTENDS Naturals, FiniteSets
CONSTANTS People,
          Mode,          \* "append_only" | "delete" | "tombstone" (the fix)
          Erased
VARIABLES rows, copies, runs, forgotten, nextId
vars == <<rows, copies, runs, forgotten, nextId>>
MaxRows == 3
Places == {"git history", "response cache"}   \* also: snapshots, search and vector indexes, call logs
Kinds == {"event", "forecast", "score"}

Init == rows = {} /\ copies = {} /\ runs = {} /\ forgotten = {} /\ nextId = 1

Add(p, k) == /\ nextId <= MaxRows /\ p \notin forgotten
             /\ rows' = rows \cup {[id |-> nextId, who |-> p, kind |-> k, text |-> (k = "event")]}
             /\ nextId' = nextId + 1
             /\ UNCHANGED <<copies, runs, forgotten>>

Copy(p, pl) == /\ p \notin forgotten /\ <<p, pl>> \notin copies
               /\ copies' = copies \cup {<<p, pl>>}
               /\ UNCHANGED <<rows, runs, forgotten, nextId>>

Run(p) == /\ p \notin forgotten /\ \E r \in rows : r.who = p
          /\ runs' = runs \cup {[who |-> p, replayable |-> TRUE]}
          /\ UNCHANGED <<rows, copies, forgotten, nextId>>

Forget(p) == /\ p \notin forgotten
             /\ forgotten' = forgotten \cup {p}
             /\ CASE Mode = "append_only" -> UNCHANGED <<rows, copies, runs>>
                  [] Mode = "delete" -> /\ rows' = {r \in rows : r.who # p}   \* the five stores
                                        /\ UNCHANGED <<copies, runs>>
                  [] Mode = "tombstone" ->
                        /\ rows' = {IF r.who = p THEN [r EXCEPT !.who = Erased, !.text = FALSE] ELSE r : r \in rows}
                        /\ copies' = {c \in copies : c[1] # p}
                        /\ runs' = {IF r.who = p THEN [r EXCEPT !.who = Erased, !.replayable = FALSE] ELSE r : r \in runs}
             /\ UNCHANGED nextId

Next == \E p \in People : \/ \E k \in Kinds : Add(p, k)
                          \/ \E pl \in Places : Copy(p, pl)
                          \/ Run(p) \/ Forget(p)
Spec == Init /\ [][Next]_vars

Ids(R) == {r.id : r \in R}
Scores(R) == {r \in R : r.kind = "score"}
NothingLeft == \A p \in forgotten :
                 /\ (\A x \in rows : x.who # p)
                 /\ (\A c \in copies : c[1] # p)
                 /\ (\A y \in runs : y.who # p)
ReplayHonest == \A y \in runs : y.replayable => (y.who \notin forgotten /\ y.who # Erased)
RowsStay == [][Ids(rows) \subseteq Ids(rows')]_vars
ScoresStay == [][Cardinality(Scores(rows)) <= Cardinality(Scores(rows'))]_vars
=============================================================================
