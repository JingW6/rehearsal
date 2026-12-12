# evals

The date-split and fidelity harness. It builds its splits from your own ledger and holds code, never data (design §06, §15).

Build every persona snapshot before the earliest holdout among the people being tested. This includes cards used only as swap controls. `Card::from_persona` keeps the snapshot’s frame and the source and first-import times for each record. The harness refuses the whole run if any of those times equals or exceeds the cutoff.

The predictor receives the card text and label, the outgoing message with its source and ID, and a seed. It sees every held-out message. Only the evaluator knows which messages received replies and scores stance and delay on those replies.
