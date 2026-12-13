---
name: ledger
description: How good the local Rehearsal app is. Its forecasts against
  the baselines, and the ones still open. Use only when the
  user asks.
disable-model-invocation: true
allowed-tools:
  - mcp__plugin_rehearsal_rehearsal__list_forecasts
  - mcp__plugin_rehearsal_rehearsal__score_summary
---
1. Call `score_summary`, then `list_forecasts`. If the user named a person,
   keep only that person's forecasts. This only reads: never sync first.
2. Print what they returned: the scores against the baselines, the
   calibration, and the forecasts still open. Do not add advice.

Erasing, packs, code permission and settings are typed by the user in a
terminal. Never run them, and never suggest a command that does.
