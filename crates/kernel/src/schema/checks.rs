//! The pack checks: one function that returns a tier and its reasons (§03, "What a pack
//! is"). Tier 1, the files are valid. Tier 2, the fixtures replay: the pack's seeded run
//! reproduces, and each extension point's check passes. The kernel checks its own points
//! here; a library crate passes in the check for a point it owns.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::fixtures::{Fixtures, load_fixtures};
use super::{Pack, load_pack};
use crate::api::Observer;
use crate::engine::{Forms, log_bytes, run_set};

/// How far a pack has earned trust. The last two are earned on your own ledger and are
/// never shipped; [`check_pack`] reports at most [`Tier::Runs`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    /// It does not load.
    Rejected,
    /// Tier 1: the files are valid.
    Loads,
    /// Tier 2: the fixtures replay.
    Runs,
    /// Tier 3: a question template beats its baselines here.
    Scored,
    /// Tier 4: its ranges hold.
    Calibrated,
}

/// A tier, and why it is not higher.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub tier: Tier,
    pub reasons: Vec<String>,
}

/// The tier 2 check of an extension point a library crate owns, such as a source or a
/// trigger. It returns its problems; none means it passes.
pub struct PointCheck<'a> {
    pub point: &'static str,
    pub check: &'a dyn Fn(&Pack, &Fixtures) -> Vec<String>,
}

/// Check a pack folder and report its tier. `forms` are the forms its behaviours may name;
/// `extra` are the library's checks for the points it owns.
pub fn check_pack(dir: &Path, uses: &[&Pack], forms: &Forms, extra: &[PointCheck]) -> Report {
    let pack = match load_pack(dir, uses) {
        Ok(pack) => pack,
        Err(e) => {
            return Report {
                tier: super::checks::Tier::Rejected,
                reasons: e.reasons,
            };
        }
    };
    let fixtures = match load_fixtures(&pack) {
        Ok(f) => f,
        Err(reasons) => {
            return Report {
                tier: Tier::Loads,
                reasons,
            };
        }
    };
    let mut reasons = kernel_points(&pack, &fixtures, forms);
    for point in extra {
        reasons.extend(
            (point.check)(&pack, &fixtures)
                .into_iter()
                .map(|r| format!("{}: {r}", point.point)),
        );
    }
    let tier = if reasons.is_empty() {
        Tier::Runs
    } else {
        Tier::Loads
    };
    Report { tier, reasons }
}

/// The tier 2 checks of the kernel's own points: behaviour, form, observer, and question
/// and choice templates.
fn kernel_points(pack: &Pack, fixtures: &Fixtures, forms: &Forms) -> Vec<String> {
    let mut r = Vec::new();

    // Behaviour: each one this pack adds builds from its form and runs as it declares.
    for def in pack.schema.behaviours.values() {
        if let Err(e) = forms.build(def, &def.params) {
            r.push(format!("behaviour {e}"));
        }
    }

    // Observer, and question templates: each settles on the fixtures to what is expected,
    // reading only the observed log.
    for q in pack.schema.questions.keys() {
        if !fixtures.settles.iter().any(|c| c.question == *q) {
            r.push(format!(
                "question {q} has no settle case in fixtures/settle.yaml"
            ));
        }
    }
    for (n, case) in fixtures.settles.iter().enumerate() {
        let at = format!(
            "settle case {} ({} of {})",
            n + 1,
            case.question,
            case.subject
        );
        let Some(template) = pack.full.questions.get(&case.question) else {
            r.push(format!("{at}: the question is not declared"));
            continue;
        };
        match fixtures.world.entities.get(&case.subject) {
            Some(e) if e.kind == template.about => {}
            _ => {
                r.push(format!(
                    "{at}: the subject is not a {} in the world",
                    template.about
                ));
                continue;
            }
        }
        let question = template.fill(case.subject.clone(), case.opened, Vec::new());
        let Some(observer) = question.predicate_observer() else {
            continue; // settled by a named observer, which its owner checks
        };
        let reading = observer.read(&fixtures.log(case.now, case.read_to));
        if !case.expect.matches(&reading) {
            r.push(format!(
                "{at}: expected {:?}, read {reading:?}",
                case.expect
            ));
        }
    }

    // Form: the pack's seeded run reproduces, the same on one thread and on several, and
    // what each behaviour emits stays inside what it declared (the engine refuses it
    // otherwise).
    let Some(run) = &fixtures.run else {
        r.push("fixtures/run.yaml is missing: tier 2 needs the pack's seeded run".into());
        return r;
    };
    let history = fixtures.history(&run.frame);
    let play = |threads| {
        run_set(
            &fixtures.world,
            forms,
            &history,
            &run.frame,
            &run.choice,
            run.runs,
            threads,
        )
    };
    match (play(1), play(4)) {
        (Ok(one), Ok(four)) => {
            let bytes = log_bytes(&one);
            if bytes != log_bytes(&four) {
                r.push("the seeded run differs between one thread and four".into());
            }
            match fs::read(pack.dir.join("fixtures").join(&run.expected)) {
                Ok(expected) if expected == bytes => {}
                Ok(_) => r.push(format!(
                    "the seeded run does not reproduce fixtures/{}",
                    run.expected
                )),
                Err(e) => r.push(format!("fixtures/{}: {e}", run.expected)),
            }
        }
        (Err(e), _) | (_, Err(e)) => r.push(format!("the seeded run does not play: {e}")),
    }
    r
}
