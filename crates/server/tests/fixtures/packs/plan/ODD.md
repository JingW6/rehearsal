# plan: the ODD description

Invented for the production loop's tests (issue 63). Not a field pack.

- **Purpose.** Check that a dated event a pack declares opens its question in the
  production loop, and that the simulation routes events only along stored relations.
- **Entities.** `plan/project`, keyed by tracker id. `plan/person`, keyed by email.
- **Relations.** A person owns a project and hears when a milestone is set on it. A
  project is owned by a person and hears when they commit. A project depends on another
  and hears when that one slips. A note about a project travels nowhere.
- **Scheduling.** On a milestone, the owner commits a day later with chance 0.8; on a
  commitment, the project lands three days later with chance 0.7.
- **Initialisation.** The fixtures' world: Atlas, owned by Maya; Beacon, which depends
  on Atlas.
- **Inputs.** Three invented tracker exports: milestones, slips and notes.
- **Submodels.** Two base-rate behaviours. The figures are fixed, not fitted.
