------------------------------ MODULE Shadow ------------------------------
(* Shadow forecasts: the app predicts whether a modelled person will reply  *)
(* to something you sent, then scores the prediction from what happened.    *)
(* As written, the forecast is opened when the reply arrives ("at sync the  *)
(* app sees that she has answered; before the text reaches any model it     *)
(* predicts..."). A message that never gets a reply then never opens a      *)
(* forecast, so silence is never scored, and every forecast that does exist *)
(* was written after its answer existed.                                    *)
(* Fix: the forecast is opened by the stimulus (your sent message).         *)
EXTENDS Naturals
CONSTANTS Stimuli, Window, Tmax,
          OpenOn                  \* "reply" (as written) or "stimulus" (fix)
VARIABLES now, sentAt, replied, fc, late
vars == <<now, sentAt, replied, fc, late>>

Init == /\ now = 1
        /\ sentAt = [s \in Stimuli |-> 0]            \* 0 = not sent yet
        /\ replied = [s \in Stimuli |-> FALSE]
        /\ fc = [s \in Stimuli |-> "none"]           \* none | open | yes | no
        /\ late = [s \in Stimuli |-> FALSE]          \* opened after its answer existed

Tick == /\ now < Tmax
        /\ now' = now + 1
        /\ UNCHANGED <<sentAt, replied, fc, late>>

\* you send something; only early enough that its window closes inside the model
Send(s) == /\ sentAt[s] = 0 /\ now + Window < Tmax
           /\ sentAt' = [sentAt EXCEPT ![s] = now]
           /\ fc' = [fc EXCEPT ![s] = IF OpenOn = "stimulus" THEN "open" ELSE @]
           /\ UNCHANGED <<now, replied, late>>

\* the reply is read inside the window
Reply(s) == /\ sentAt[s] # 0 /\ ~replied[s] /\ now <= sentAt[s] + Window
            /\ replied' = [replied EXCEPT ![s] = TRUE]
            /\ fc' = [fc EXCEPT ![s] = "yes"]
            /\ late' = [late EXCEPT ![s] = (fc[s] = "none")]
            /\ UNCHANGED <<now, sentAt>>

\* the window closed with no reply (source coverage is Settle.tla's concern)
SettleNo(s) == /\ fc[s] = "open" /\ ~replied[s] /\ now > sentAt[s] + Window
               /\ fc' = [fc EXCEPT ![s] = "no"]
               /\ UNCHANGED <<now, sentAt, replied, late>>

Next == Tick \/ \E s \in Stimuli : Send(s) \/ Reply(s) \/ SettleNo(s)
Spec == Init /\ [][Next]_vars /\ WF_vars(Tick) /\ \A s \in Stimuli : WF_vars(SettleNo(s))

\* silence is on the record: a sent message whose window closed has a forecast
SilenceIsScored == \A s \in Stimuli :
    (sentAt[s] # 0 /\ ~replied[s] /\ now > sentAt[s] + Window) => fc[s] # "none"
\* guarantee 2: no forecast is written after its answer exists
ForecastFirst == \A s \in Stimuli : ~late[s]
\* every sent message ends with a scored forecast
AllScored == \A s \in Stimuli : (sentAt[s] # 0) ~> (fc[s] \in {"yes", "no"})
=============================================================================
