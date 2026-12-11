---------------------------- MODULE Server ----------------------------
(* `rehearsal up`, `rehearsal down` and ~/Rehearsal/server.json.            *)
(* As written in section 10: read the file; if the recorded pid is alive    *)
(* and healthy, reuse it; otherwise bind a free port, write the file.       *)
(* `down` signals the stored pid.                                           *)
EXTENDS Naturals, FiniteSets
CONSTANTS Launchers,      \* processes that run `rehearsal up`; each has its own pid
          UseLock,        \* fix: an exclusive OS lock held for the server's whole life
          VerifyOnDown,   \* fix: `down` proves the pid is ours before signalling it
          None
VARIABLES pc, seen, file, alive, lock, foreign, killedForeign
vars == <<pc, seen, file, alive, lock, foreign, killedForeign>>

Init == /\ pc = [p \in Launchers |-> "idle"]
        /\ seen = [p \in Launchers |-> None]
        /\ file = None
        /\ alive = {}
        /\ lock = None
        /\ foreign = {}              \* pids the OS has handed to unrelated programs
        /\ killedForeign = FALSE

Healthy(x) == x # None /\ x \in alive

Read(p) == /\ pc[p] = "idle"
           /\ seen' = [seen EXCEPT ![p] = file]
           /\ pc' = [pc EXCEPT ![p] = "read"]
           /\ UNCHANGED <<file, alive, lock, foreign, killedForeign>>

Reuse(p) == /\ pc[p] = "read"
            /\ Healthy(seen[p])
            /\ pc' = [pc EXCEPT ![p] = "idle"]
            /\ UNCHANGED <<seen, file, alive, lock, foreign, killedForeign>>

Bind(p) == /\ pc[p] = "read"
           /\ ~Healthy(seen[p])
           /\ (UseLock => lock = None)
           /\ lock' = (IF UseLock THEN p ELSE lock)
           /\ alive' = alive \cup {p}
           /\ pc' = [pc EXCEPT ![p] = "bound"]
           /\ UNCHANGED <<seen, file, foreign, killedForeign>>

Retry(p) == /\ pc[p] = "read"
            /\ ~Healthy(seen[p])
            /\ UseLock /\ lock # None
            /\ pc' = [pc EXCEPT ![p] = "idle"]
            /\ UNCHANGED <<seen, file, alive, lock, foreign, killedForeign>>

Write(p) == /\ pc[p] = "bound"
            /\ file' = p
            /\ pc' = [pc EXCEPT ![p] = "serving"]
            /\ UNCHANGED <<seen, alive, lock, foreign, killedForeign>>

Crash(p) == /\ p \in alive
            /\ alive' = alive \ {p}
            /\ lock' = (IF lock = p THEN None ELSE lock)   \* the OS drops the lock
            /\ pc' = [pc EXCEPT ![p] = "dead"]
            /\ UNCHANGED <<seen, file, foreign, killedForeign>>

PidReuse(p) == /\ pc[p] = "dead"
               /\ p \notin foreign
               /\ foreign' = foreign \cup {p}
               /\ UNCHANGED <<pc, seen, file, alive, lock, killedForeign>>

Down == /\ file # None
        /\ IF file \in alive
             THEN /\ alive' = alive \ {file}
                  /\ lock' = (IF lock = file THEN None ELSE lock)
                  /\ pc' = [pc EXCEPT ![file] = "dead"]
                  /\ UNCHANGED killedForeign
             ELSE /\ killedForeign' = (killedForeign \/ (file \in foreign /\ ~VerifyOnDown))
                  /\ UNCHANGED <<alive, lock, pc>>
        /\ file' = None
        /\ UNCHANGED <<seen, foreign>>

Next == \/ \E p \in Launchers : Read(p) \/ Reuse(p) \/ Bind(p) \/ Retry(p)
                                 \/ Write(p) \/ Crash(p) \/ PidReuse(p)
        \/ Down
Spec == Init /\ [][Next]_vars

OneServer == Cardinality(alive) <= 1        \* one server per data folder
NoForeignKill == ~killedForeign             \* never signal a process that is not ours
=============================================================================
