---------------------------- MODULE Situation ----------------------------
(* One surfaced situation with its listed choices and "do nothing". Each    *)
(* choice carries a decision forecast. Surfacing it was itself a forecast   *)
(* that a decision was due (the nudge), scored from what you then did.      *)
EXTENDS Naturals, FiniteSets
CONSTANTS Listed,                 \* the choices shown, not counting "do nothing"
          Wait, Other, NoneYet,
          Deadline, Tmax,
          Fixed
VARIABLES now, taken, fc, card, nudgeScores
vars == <<now, taken, fc, card, nudgeScores>>
Choices == Listed \cup {Wait}

Init == /\ now = 0
        /\ taken = NoneYet
        /\ fc = [c \in Choices |-> "open"]
        /\ card = "shown"
        /\ nudgeScores = 0               \* times the nudge has been scored

Tick == /\ now < Tmax
        /\ now' = now + 1
        /\ UNCHANGED <<taken, fc, card, nudgeScores>>

\* your sent messages show what you did: a listed choice, or something else
Act(c) == /\ taken = NoneYet /\ now <= Deadline /\ card \in {"shown", "dismissed"}
          /\ taken' = c
          /\ fc' = [x \in Choices |-> IF x = c THEN fc[x] ELSE "void"]
          /\ card' = "acted"
          /\ nudgeScores' = nudgeScores + 1
          /\ UNCHANGED now

Dismiss == /\ card = "shown"
           /\ card' = "dismissed"
           /\ nudgeScores' = (IF Fixed THEN nudgeScores ELSE nudgeScores + 1)
           /\ UNCHANGED <<now, taken, fc>>

\* it closed by itself: someone else answered, the date moved
SelfClose == /\ taken = NoneYet /\ now <= Deadline /\ card \in {"shown", "dismissed"}
             /\ card' = "selfclosed"
             /\ fc' = (IF Fixed THEN [x \in Choices |-> "void"] ELSE fc)
             /\ nudgeScores' = (IF Fixed /\ nudgeScores >= 1 THEN nudgeScores ELSE nudgeScores + 1)
             /\ UNCHANGED <<now, taken>>

\* fix: the deadline passes and nothing was done, so "do nothing" was the choice
AtDeadline == /\ Fixed
              /\ now > Deadline /\ taken = NoneYet /\ card \in {"shown", "dismissed"}
              /\ taken' = Wait
              /\ fc' = [x \in Choices |-> IF x = Wait THEN fc[x] ELSE "void"]
              /\ card' = "expired"
              /\ nudgeScores' = (IF nudgeScores = 0 THEN 1 ELSE nudgeScores)
              /\ UNCHANGED now

SettleFc(c) == /\ fc[c] = "open" /\ taken = c
               /\ fc' = [fc EXCEPT ![c] = "settled"]
               /\ UNCHANGED <<now, taken, card, nudgeScores>>

Next == \/ Tick \/ Dismiss \/ SelfClose \/ AtDeadline
        \/ \E c \in Listed \cup {Other} : Act(c)
        \/ \E c \in Choices : SettleFc(c)
Spec == Init /\ [][Next]_vars
             /\ WF_vars(Tick) /\ WF_vars(AtDeadline) /\ \A c \in Choices : WF_vars(SettleFc(c))

AtMostOneSettles == Cardinality({c \in Choices : fc[c] = "settled"}) <= 1
NudgeScoredOnce == nudgeScores <= 1
Ends == <>[](\A c \in Choices : fc[c] \in {"settled", "void"})
NudgeGetsScored == <>(nudgeScores >= 1)
=============================================================================
