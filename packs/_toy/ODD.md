# _toy: an invented world for the kernel's own tests

**Purpose.** Give the kernel a world with no people, messages or money, so its tests
cannot lean on any field. It is not a model of anything real.

**Entities.** Tanks (`_toy/tank`) hold water up to a stated capacity. A pump
(`_toy/pump`) runs when asked and pushes water out. A tank is fed by at most one pump
(`_toy/fed_by`), and hears when that pump runs.

**Processes.** Asked to run, the pump starts with probability `p_start`, after a delay
drawn between `min_hours` and `max_hours`, and pushes `rate` litres an hour of that delay
(`_toy/pump_fill-v1`, assumed). A fed tank's level rises by what the pump pushed, up to
its capacity (`_toy/tank_level-v1`, a rule).

**Questions.** Does the pump run within six hours of being asked (named outcomes)? How
many litres are in a tank twelve hours on (a number)?

**Left out.** Evaporation, leaks, a second pump, and anything a person does.
