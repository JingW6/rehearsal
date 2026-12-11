---------------------------- MODULE Sync ----------------------------
(* A connector fetches a record, stores it and moves its cursor, and can    *)
(* crash between any two steps. The same real item can also arrive by a     *)
(* second route (an API and an export file, or an agent hand-off).          *)
EXTENDS Naturals, FiniteSets
CONSTANTS N,            \* real items in the source, in source order
          Routes,       \* ways the same items reach the app
          Order,        \* "cursor_first" | "write_first" | "atomic"
          ContentKey    \* fix: rows are keyed by what the item is, not by how it came
VARIABLES cursor, pc, batch, store, counted
vars == <<cursor, pc, batch, store, counted>>
Items == 1..N
Key(r, i) == IF ContentKey THEN <<"item", i>> ELSE <<r, i>>

Init == /\ cursor = [r \in Routes |-> 0]
        /\ pc = [r \in Routes |-> "idle"]
        /\ batch = [r \in Routes |-> 0]
        /\ store = {}
        /\ counted = [i \in Items |-> 0]     \* times item i became evidence

Fetch(r) == /\ pc[r] = "idle"
            /\ cursor[r] < N
            /\ batch' = [batch EXCEPT ![r] = cursor[r] + 1]
            /\ pc' = [pc EXCEPT ![r] = "fetched"]
            /\ UNCHANGED <<cursor, store, counted>>

Put(r) == /\ store' = store \cup {Key(r, batch[r])}
          /\ counted' = IF Key(r, batch[r]) \in store THEN counted
                        ELSE [counted EXCEPT ![batch[r]] = @ + 1]

Write1(r) == /\ Order = "write_first" /\ pc[r] = "fetched"
             /\ Put(r)
             /\ pc' = [pc EXCEPT ![r] = "wrote"]
             /\ UNCHANGED <<cursor, batch>>
Write2(r) == /\ Order = "write_first" /\ pc[r] = "wrote"
             /\ cursor' = [cursor EXCEPT ![r] = batch[r]]
             /\ batch' = [batch EXCEPT ![r] = 0]
             /\ pc' = [pc EXCEPT ![r] = "idle"]
             /\ UNCHANGED <<store, counted>>
Cursor1(r) == /\ Order = "cursor_first" /\ pc[r] = "fetched"
              /\ cursor' = [cursor EXCEPT ![r] = batch[r]]
              /\ pc' = [pc EXCEPT ![r] = "advanced"]
              /\ UNCHANGED <<batch, store, counted>>
Cursor2(r) == /\ Order = "cursor_first" /\ pc[r] = "advanced"
              /\ Put(r)
              /\ batch' = [batch EXCEPT ![r] = 0]
              /\ pc' = [pc EXCEPT ![r] = "idle"]
              /\ UNCHANGED cursor
Atomic(r) == /\ Order = "atomic" /\ pc[r] = "fetched"
             /\ Put(r)
             /\ cursor' = [cursor EXCEPT ![r] = batch[r]]
             /\ batch' = [batch EXCEPT ![r] = 0]
             /\ pc' = [pc EXCEPT ![r] = "idle"]
Crash(r) == /\ pc[r] # "idle"
            /\ pc' = [pc EXCEPT ![r] = "idle"]
            /\ batch' = [batch EXCEPT ![r] = 0]
            /\ UNCHANGED <<cursor, store, counted>>

Next == \E r \in Routes : Fetch(r) \/ Write1(r) \/ Write2(r) \/ Cursor1(r)
                          \/ Cursor2(r) \/ Atomic(r) \/ Crash(r)
Spec == Init /\ [][Next]_vars

NoLoss == \A r \in Routes : pc[r] = "idle" => \A i \in 1..cursor[r] : Key(r, i) \in store
CountedOnce == \A i \in Items : counted[i] <= 1
=============================================================================
