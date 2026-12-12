# work: how a project and its date are modelled

**Purpose.** Forecast whether a project lands by its date, and by how many days it slips
when it does not, from what your finished projects did. A project is rules for dates
plus a fitted model of slip (design §03). Nothing here is a reading of the people on it.

**Entities.** A project (`work/project`), keyed by its tracker id and its name. Its owner
(`work/owned_by`), the team that does the work (`work/staffed_by`) and the meeting that
reviews its date (`work/reviewed_at`) are the people pack's person, team and meeting:
this pack uses that pack and defines none of them again. The project hears what its team
and its review meeting decide. A project may depend on another (`work/depends_on`) and
hears when that one's date is moved.

**State.** One stated attribute: `planned_days`, the working days its plan gives it from
its start to its date. Everything else is counted from records: when it started, when
its date passed without it, when its date was moved, when it landed.

**Processes.** Three behaviours, one per event they govern, each from the library:

- `work/date_by_plan-v1` (rule, schedule form): its date arrives `planned_days` working
  days after it starts, Monday to Friday in UTC, the time of day kept.
- `work/misses-v1` (fitted, base-rate form): when its date arrives, it has not landed
  with the share of finished projects that missed theirs. Fitted on the fixtures' ten
  finished projects, six of them late: 0.6. Learn's weekly refit of base rates puts the
  share of your own finished projects here.
- `work/slip-v1` (fitted, timing form): once its date has passed without it, it lands
  after a delay drawn from how late finished projects landed: the timing fit on the six
  late projects of the fixtures, in days, over the 90-day window of the days-of-slip
  question. There is no refit of the timing form on your own projects yet.

A project that lands by its date is not given a landing time in a run: a run only shows
whether its date passes without it, and if so, when it lands after.

**Questions.**

- `work/lands_by-v1`: does it land by its date? Opened when it starts. "No" when a record
  shows its date passed without it, "yes" when it lands first. With neither by a year
  on, and every source read that far, it reads "yes". So the tracker's overdue view must
  be among what you import, or a late landing reads as on time. Void if it is dropped.
- `work/slip_days-v1`: how many days after its date does it land? Opened when its date
  passes without it, read in days from the date to the landing. Void if it is dropped, or
  if it has not landed in 90 days.

**Choices.** Start it on its plan (opens "lands by"). Keep its scope and let the date pass
(opens "days of slip"). Ask its owner where it stands. Do nothing for now. A run plays only
what a choice injects: one that injects nothing leaves the project where it is.

**Triggers.** `work/date_at_risk-v1`: the tracker moved a project's date later and a day
on it has not landed. It raises a situation that opens "days of slip", with keeping the
scope, asking its owner and doing nothing among the choices. "Days of slip" is a number:
the situation shows its spread for each choice, and commits no forecast.

**Sources.** One tracker export, with the columns Key, Summary, Status, Started, Due and
Resolved, read through three column mappings, one per view of it: work in progress
(`work/tracker_started`, a start on its Started date), overdue work
(`work/tracker_overdue`, a missed date on its Due date) and finished work
(`work/tracker_done`, a landing at its Resolved time). The Key column holds the project's
id in the app. A started row opens "lands by", an overdue row settles it "no" and opens
"days of slip", and a finished row settles both.

**Reference data.** `reference/on_time.yaml`: about 30% of 37 psychology honours students
finished their theses by the time they predicted (Buehler, Griffin and Ross 1994, study
1). It is the starting chance of "yes" for "lands by", grounded as assumed and pinned, and
replaced when your own settled projects beat it in a backtest.

**Intake.** One recent project first, in your words: when it was due and when it landed.
Then who owns it and which team does the work, how many working days its plan gave it,
and which meeting reviews its date. Answers make drafts only.

**Fixtures.** An invented storage team, its weekly review, two people, and thirteen
projects from August 2025 to March 2026: ten finished (four by their date, six after it),
one dropped, one in progress, and Atlas, planned and not started. The seeded run starts
Atlas twelve times. Every name, key and date is made up.

**Left out.** Scope, budget, effort and story points; who works on what; why a project
slips; how a slip in one project moves another (a dependent hears of it, and nothing
follows); a project that lands early, which the runs do not date; a choice that changes
a project's chance of missing its date, since both fitted behaviours have nothing a
choice may set; and asking its owner reaching the owner in a run.
