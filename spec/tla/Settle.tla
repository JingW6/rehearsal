---------------------------- MODULE Settle ----------------------------
(* One forecast: "a reply arrives by time D". Silence is an outcome, so the *)
(* forecast is scored when the window closes. A reply may exist in a source *)
(* that has not been synced yet.                                            *)
EXTENDS Naturals, FiniteSets
CONSTANTS Sources, D, Tmax, Grace,
          UseWatermark,   \* fix: silence needs every known source synced past D
          UseCorrection,  \* fix: a later record that contradicts a resolution appends a correction
          LateSources,    \* sources connected only after the window closed
          NoReply
VARIABLES now, wm, reply, got, res
vars == <<now, wm, reply, got, res>>
Replies == [src : Sources, at : 1..Tmax]

Init == /\ now = 0
        /\ wm = [s \in Sources |-> 0]        \* how far each source has been read
        /\ reply \in Replies \cup {NoReply}  \* the world: whether, where and when
        /\ got = FALSE
        /\ res = "open"

Known == Sources \ LateSources
Truth == reply # NoReply /\ reply.at <= D
InWindow == got /\ reply.at <= D

Tick == /\ now < Tmax + Grace + 1
        /\ now' = now + 1
        /\ UNCHANGED <<wm, reply, got, res>>

Hits(s, t) == reply # NoReply /\ reply.src = s /\ reply.at <= t

SyncTo(s, t) == /\ t > wm[s] /\ t <= now
                /\ wm' = [wm EXCEPT ![s] = t]
                /\ got' = (got \/ Hits(s, t))
                /\ res' = IF UseCorrection /\ res = "silence" /\ Hits(s, t) /\ reply.at <= D
                            THEN "yes" ELSE res      \* the old row stays; a correction row supersedes it
                /\ UNCHANGED <<now, reply>>

SettleYes == /\ res = "open" /\ InWindow
             /\ res' = "yes"
             /\ UNCHANGED <<now, wm, reply, got>>

SettleSilence == /\ res = "open" /\ now > D /\ ~InWindow
                 /\ (UseWatermark => \A s \in Known : wm[s] >= D)
                 /\ res' = "silence"
                 /\ UNCHANGED <<now, wm, reply, got>>

Void == /\ UseWatermark
        /\ res = "open" /\ now > D + Grace
        /\ \E s \in Known : wm[s] < D
        /\ res' = "void"
        /\ UNCHANGED <<now, wm, reply, got>>

Next == \/ Tick \/ SettleYes \/ SettleSilence \/ Void
        \/ \E s \in Sources : \E t \in 1..(Tmax + Grace + 1) : SyncTo(s, t)
Spec == Init /\ [][Next]_vars
             /\ WF_vars(Tick) /\ WF_vars(SettleYes) /\ WF_vars(SettleSilence) /\ WF_vars(Void)

Truthful == (res = "silence" => ~Truth) /\ (res = "yes" => Truth)
\* with sources that turn up later, the most that can be promised:
TruthfulOnceRead == /\ (res = "yes" => Truth)
                    /\ ((res = "silence" /\ \A s \in Sources : wm[s] >= D) => ~Truth)
Closes == <>(res # "open")
=============================================================================
