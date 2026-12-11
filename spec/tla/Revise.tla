---------------------------- MODULE Revise ----------------------------
(* Two changes that can be undone: a card edit (kept if replay passes,      *)
(* rolled back when live skill is lost) and a behaviour class (promoted     *)
(* when the next class scores better, demoted when it scores worse).        *)
(* An undone change must not come straight back.                            *)
EXTENDS Naturals, FiniteSets
CONSTANTS MaxEv, Weeks, Dwell,
          UseMemo,    \* fix: a rolled-back edit needs new evidence to be tried again
          UseDwell    \* fix: no promotion within Dwell weeks of a demotion
VARIABLES ev, applied, applies, memo, week, class, lastDemote, flap
vars == <<ev, applied, applies, memo, week, class, lastDemote, flap>>

Init == /\ ev = 0 /\ applied = FALSE
        /\ applies = [e \in 0..MaxEv |-> 0]
        /\ memo = {}
        /\ week = 1 /\ class = 1 /\ lastDemote = 0 /\ flap = FALSE

Apply == /\ ~applied
         /\ applies[ev] < 2
         /\ (UseMemo => ev \notin memo)
         /\ applied' = TRUE
         /\ applies' = [applies EXCEPT ![ev] = @ + 1]
         /\ UNCHANGED <<ev, memo, week, class, lastDemote, flap>>

Rollback == /\ applied
            /\ applied' = FALSE
            /\ memo' = (IF UseMemo THEN memo \cup {ev} ELSE memo)
            /\ UNCHANGED <<ev, applies, week, class, lastDemote, flap>>

NewEvidence == /\ ev < MaxEv
               /\ ev' = ev + 1
               /\ UNCHANGED <<applied, applies, memo, week, class, lastDemote, flap>>

NextWeek == /\ week < Weeks
            /\ week' = week + 1
            /\ UNCHANGED <<ev, applied, applies, memo, class, lastDemote, flap>>

TooSoon == lastDemote # 0 /\ week - lastDemote < Dwell

Promote == /\ class < 3
           /\ (UseDwell => ~TooSoon)
           /\ flap' = (flap \/ TooSoon)
           /\ class' = class + 1
           /\ UNCHANGED <<ev, applied, applies, memo, week, lastDemote>>

Demote == /\ class > 1                 \* lost skill demotes at once, with no wait
          /\ class' = class - 1
          /\ lastDemote' = week
          /\ UNCHANGED <<ev, applied, applies, memo, week, flap>>

Next == Apply \/ Rollback \/ NewEvidence \/ NextWeek \/ Promote \/ Demote
Spec == Init /\ [][Next]_vars

AppliedOncePerEvidence == \A e \in 0..MaxEv : applies[e] <= 1
NoFlap == ~flap
=============================================================================
