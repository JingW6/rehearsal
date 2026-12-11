---------------------------- MODULE Nudge ----------------------------
(* Situations with a deadline, a daily limit on what is surfaced, one       *)
(* check-in meant for the day before the deadline, a server that can be     *)
(* down, and a trigger that fires on every sync while its condition holds.  *)
EXTENDS Naturals, FiniteSets
CONSTANTS Items, Limit, DueDay, Days,
          Fixed
VARIABLES day, up, shown, surfaced, expired, reported, ckDelivered, ckDay, openSits
vars == <<day, up, shown, surfaced, expired, reported, ckDelivered, ckDay, openSits>>

Init == /\ day = 1 /\ up \in BOOLEAN /\ shown = 0
        /\ surfaced = {} /\ expired = {} /\ reported = {}
        /\ ckDelivered = FALSE /\ ckDay = 0
        /\ openSits = 0

Surface(i) == /\ up /\ i \notin surfaced /\ day <= DueDay
              /\ \/ shown < Limit
                 \/ (Fixed /\ day >= DueDay - 1)     \* due within a day: outside the limit
              /\ surfaced' = surfaced \cup {i}
              /\ shown' = shown + 1
              /\ UNCHANGED <<day, up, expired, reported, ckDelivered, ckDay, openSits>>

NextDay == /\ day < Days
           /\ (Fixed /\ up /\ day = DueDay) => Items \subseteq surfaced
           /\ day' = day + 1
           /\ shown' = 0
           /\ expired' = (IF day' > DueDay THEN Items \ surfaced ELSE expired)
           /\ reported' = (IF Fixed /\ up THEN reported \cup expired' ELSE reported)
           /\ UNCHANGED <<up, surfaced, ckDelivered, ckDay, openSits>>

Stop == /\ up /\ up' = FALSE
        /\ UNCHANGED <<day, shown, surfaced, expired, reported, ckDelivered, ckDay, openSits>>

\* start-up catches up on what was missed while the server was down
Start == /\ ~up /\ up' = TRUE
         /\ reported' = (IF Fixed THEN reported \cup expired ELSE reported)
         /\ IF ~ckDelivered /\ day >= DueDay - 1 /\ ~(Fixed /\ day >= DueDay)
              THEN ckDelivered' = TRUE /\ ckDay' = day
              ELSE UNCHANGED <<ckDelivered, ckDay>>
         /\ UNCHANGED <<day, shown, surfaced, expired, openSits>>

DeliverCk == /\ up /\ ~ckDelivered /\ day = DueDay - 1
             /\ ckDelivered' = TRUE /\ ckDay' = day
             /\ UNCHANGED <<day, up, shown, surfaced, expired, reported, openSits>>

\* the trigger's condition still holds at the next sync
Fire == /\ up /\ openSits < 2
        /\ openSits' = (IF Fixed THEN 1 ELSE openSits + 1)
        /\ UNCHANGED <<day, up, shown, surfaced, expired, reported, ckDelivered, ckDay>>

Next == \/ \E i \in Items : Surface(i)
        \/ NextDay \/ Stop \/ Start \/ DeliverCk \/ Fire
Spec == Init /\ [][Next]_vars

NoSilentExpiry == up => expired \subseteq reported     \* a missed deadline is always told
CheckInBeforeDate == ckDelivered => ckDay < DueDay      \* never "before" after the date
OneSituation == openSits <= 1                           \* one open situation per subject
=============================================================================
