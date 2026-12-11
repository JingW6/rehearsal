---------------------------- MODULE ActionItem ----------------------------
(* One real promise, due at D1. It is stated in more than one record. It    *)
(* may be moved to D2 by agreement. A later record may show it done, or     *)
(* no record may ever show it.                                              *)
EXTENDS Naturals, FiniteSets
CONSTANTS Mentions, D1, D2, Tmax, Grace,
          Fixed,
          CKey, RKey          \* item keys: the commitment itself; the renegotiation record
VARIABLES now, st, due, said, moved, doneAt
vars == <<now, st, due, said, moved, doneAt>>
Keys == IF Fixed THEN {CKey} ELSE Mentions \cup {RKey}
KeyOf(m) == IF Fixed THEN CKey ELSE m

Init == /\ now = 0
        /\ st = [k \in Keys |-> "none"]
        /\ due = [k \in Keys |-> D1]
        /\ said = {}
        /\ moved = FALSE
        /\ doneAt = 0                      \* 0: no record of it being done

Tick == /\ now < Tmax
        /\ now' = now + 1
        /\ UNCHANGED <<st, due, said, moved, doneAt>>

Mention(m) == /\ m \notin said /\ doneAt = 0 /\ now <= D1
              /\ said' = said \cup {m}
              /\ st' = IF st[KeyOf(m)] = "none" THEN [st EXCEPT ![KeyOf(m)] = "open"] ELSE st
              /\ UNCHANGED <<now, due, moved, doneAt>>

\* "Can I get it to you on D2 instead?" "Fine."
Renegotiate == /\ ~moved /\ said # {} /\ doneAt = 0 /\ now <= D1
               /\ moved' = TRUE
               /\ IF Fixed
                    THEN /\ due' = [due EXCEPT ![CKey] = D2]
                         /\ UNCHANGED st
                    ELSE /\ st' = [st EXCEPT ![RKey] = "open"]
                         /\ due' = [due EXCEPT ![RKey] = D2]
               /\ UNCHANGED <<now, said, doneAt>>

GoLate(k) == /\ st[k] = "open" /\ now > due[k]
             /\ st' = [st EXCEPT ![k] = "late"]
             /\ UNCHANGED <<now, due, said, moved, doneAt>>

Done == /\ doneAt = 0 /\ now >= 1 /\ said # {}
        /\ doneAt' = now
        /\ st' = [k \in Keys |-> IF st[k] \in {"open", "late"}
                                   THEN (IF now <= due[k] THEN "kept" ELSE "slipped")
                                   ELSE st[k]]
        /\ UNCHANGED <<now, due, said, moved>>

Unobserved(k) == /\ Fixed
                 /\ st[k] = "late" /\ now > due[k] + Grace
                 /\ st' = [st EXCEPT ![k] = "unobserved"]
                 /\ UNCHANGED <<now, due, said, moved, doneAt>>

\* "No need any more." The other side lets it go.
Release(k) == /\ Fixed
              /\ st[k] \in {"open", "late"}
              /\ st' = [st EXCEPT ![k] = "released"]
              /\ UNCHANGED <<now, due, said, moved, doneAt>>

Next == \/ Tick \/ Renegotiate \/ Done
        \/ \E m \in Mentions : Mention(m)
        \/ \E k \in Keys : GoLate(k) \/ Unobserved(k) \/ Release(k)
Spec == Init /\ [][Next]_vars
             /\ WF_vars(Tick) /\ \A k \in Keys : WF_vars(GoLate(k)) /\ WF_vars(Unobserved(k))

Tallied == {k \in Keys : st[k] \in {"kept", "slipped"}}
CountedOnce == Cardinality(Tallied) <= 1
AgreedMoveIsNotBroken == (moved /\ doneAt # 0 /\ doneAt <= D2) => \A k \in Keys : st[k] # "slipped"
Terminal == \A k \in Keys : st[k] \in {"none", "kept", "slipped", "unobserved", "released"}
Ends == <>[]Terminal
=============================================================================
