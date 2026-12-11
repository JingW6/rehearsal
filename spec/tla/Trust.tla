---------------------------- MODULE Trust ----------------------------
(* A prediction is shown only where skill has been demonstrated. Packs,     *)
(* prompts and models change version. Rule 8: a new combination starts      *)
(* unscored. The pack tiers in section 03 do not say what a tier is tied to.*)
EXTENDS Naturals
CONSTANTS MaxV, Need,
          PerFrame,     \* fix: a tier belongs to one frame signature, not to the pack
          PinAllow      \* fix: permission to run a code pack belongs to one commit
VARIABLES v, scored, shown, commit, allowedAt, running
vars == <<v, scored, shown, commit, allowedAt, running>>

Init == /\ v = 1 /\ scored = [u \in 1..MaxV |-> 0] /\ shown = FALSE
        /\ commit = 1 /\ allowedAt = 0 /\ running = FALSE

SettleOne == /\ scored[v] < Need
             /\ scored' = [scored EXCEPT ![v] = @ + 1]
             /\ UNCHANGED <<v, shown, commit, allowedAt, running>>

Earned == IF PerFrame THEN scored[v] >= Need ELSE \E u \in 1..MaxV : scored[u] >= Need

Show == /\ ~shown /\ Earned
        /\ shown' = TRUE
        /\ UNCHANGED <<v, scored, commit, allowedAt, running>>

Update == /\ v < MaxV
          /\ v' = v + 1
          /\ shown' = (IF PerFrame THEN FALSE ELSE shown)
          /\ UNCHANGED <<scored, commit, allowedAt, running>>

\* a code pack: "off until you allow it, pinned to a commit"
Allow == /\ allowedAt' = commit
         /\ UNCHANGED <<v, scored, shown, commit, running>>
CanRun == IF PinAllow THEN allowedAt = commit ELSE allowedAt # 0
StartCode == /\ ~running /\ CanRun
             /\ running' = TRUE
             /\ UNCHANGED <<v, scored, shown, commit, allowedAt>>
UpdateCode == /\ commit < MaxV          \* you pull a newer commit of the pack
              /\ commit' = commit + 1
              /\ running' = FALSE
              /\ UNCHANGED <<v, scored, shown, allowedAt>>

Next == SettleOne \/ Show \/ Update \/ Allow \/ StartCode \/ UpdateCode
Spec == Init /\ [][Next]_vars

ShownMeansScoredHere == shown => scored[v] >= Need
RunsOnlyAllowedCommit == running => allowedAt = commit
=============================================================================
