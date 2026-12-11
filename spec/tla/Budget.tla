---------------------------- MODULE Budget ----------------------------
(* Concurrent simulation runs share one model budget and one response       *)
(* cache keyed by prompt hash. Two workers ask for the same key.            *)
EXTENDS Naturals, FiniteSets
CONSTANTS Workers, B,
          Reserve,        \* fix: check and spend in one step
          FirstWins,      \* fix: the first stored response is the one every run uses
          None
VARIABLES pc, spent, cache, used
vars == <<pc, spent, cache, used>>

Init == /\ pc = [w \in Workers |-> "start"]
        /\ spent = 0
        /\ cache = None
        /\ used = [w \in Workers |-> None]

Hit(w) == /\ pc[w] = "start" /\ cache # None
          /\ used' = [used EXCEPT ![w] = cache]
          /\ pc' = [pc EXCEPT ![w] = "done"]
          /\ UNCHANGED <<spent, cache>>

Check(w) == /\ ~Reserve /\ pc[w] = "start" /\ cache = None
            /\ spent < B
            /\ pc' = [pc EXCEPT ![w] = "checked"]
            /\ UNCHANGED <<spent, cache, used>>

Pay(w) == /\ ~Reserve /\ pc[w] = "checked"
          /\ spent' = spent + 1
          /\ pc' = [pc EXCEPT ![w] = "called"]
          /\ UNCHANGED <<cache, used>>

Take(w) == /\ Reserve /\ pc[w] = "start" /\ cache = None
           /\ spent < B
           /\ spent' = spent + 1
           /\ pc' = [pc EXCEPT ![w] = "called"]
           /\ UNCHANGED <<cache, used>>

Refuse(w) == /\ pc[w] = "start" /\ cache = None /\ spent >= B
             /\ pc' = [pc EXCEPT ![w] = "refused"]
             /\ UNCHANGED <<spent, cache, used>>

\* the response arrives; every call returns a different text
Store(w) == /\ pc[w] = "called"
            /\ IF FirstWins /\ cache # None
                 THEN /\ used' = [used EXCEPT ![w] = cache]
                      /\ UNCHANGED cache
                 ELSE /\ cache' = w
                      /\ used' = [used EXCEPT ![w] = w]
            /\ pc' = [pc EXCEPT ![w] = "done"]
            /\ UNCHANGED spent

Next == \E w \in Workers : Hit(w) \/ Check(w) \/ Pay(w) \/ Take(w) \/ Refuse(w) \/ Store(w)
Spec == Init /\ [][Next]_vars

WithinBudget == spent <= B
ReplayFaithful == \A w \in Workers : pc[w] = "done" => used[w] = cache
=============================================================================
