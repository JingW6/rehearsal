---
name: context
description: What the local Rehearsal app holds on one person, project or
  situation, with the card, beliefs and their evidence, open
  items and the track record. Use only when the user asks.
disable-model-invocation: true
allowed-tools:
  - mcp__plugin_rehearsal_rehearsal__get_context
---
1. Call `get_context` with `entity` set to the person, project or situation
   the user named. This only reads: never sync first.
2. Print what it returned. If it returned only a link, the entity is limited
   to a local model: print the link and nothing else.

Erasing, packs, code permission and settings are typed by the user in a
terminal. Never run them, and never suggest a command that does.
