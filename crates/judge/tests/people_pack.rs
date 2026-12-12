//! The people pack (package 3.3; done when 1): it reaches tier 2 on its own fixtures, with
//! the judge's rubric point and the trigger and intake points checked beside the
//! kernel's. "Ask them" and "do nothing" are always among the choices (Build 8).
//!
//! The trigger and intake points have no library owner yet (the advisor and intake
//! packages read them later), so their tier 2 checks are written here, against the data
//! format this pack sets out.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use kernel::engine::{log_bytes, run_set};
use kernel::nouns::{Change, KindId, Span};
use kernel::questions::Predicate;
use kernel::schema::checks::{PointCheck, Tier, check_pack};
use kernel::schema::fixtures::{Fixtures, load_fixtures};
use kernel::schema::{Pack, load_pack};
use serde::Deserialize;

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/people")
}

fn yaml_files(sub: &str) -> Vec<(String, String)> {
    let mut files: Vec<_> = fs::read_dir(dir().join(sub))
        .map(|d| d.filter_map(|e| e.ok().map(|e| e.path())).collect())
        .unwrap_or_else(|_| Vec::new());
    files.sort();
    files
        .into_iter()
        .filter(|p| p.extension().is_some_and(|x| x == "yaml"))
        .map(|p| {
            let name = format!("{sub}/{}", p.file_name().unwrap().to_string_lossy());
            (name, fs::read_to_string(&p).unwrap())
        })
        .collect()
}

/// "Ask them": a choice that puts a direct question to them. "Do nothing": no change.
fn asks(pack: &Pack, choice: &str) -> bool {
    pack.full.choices.iter().any(|(id, c)| {
        id.as_str() == choice
            && matches!(&c.change, Change::Inject(i) if i.iter().any(|e| e.event.as_str() == "people/question"))
    })
}

fn waits(pack: &Pack, choice: &str) -> bool {
    pack.full
        .choices
        .iter()
        .any(|(id, c)| id.as_str() == choice && c.change == Change::Nothing)
}

fn listed(pack: &Pack, point: &str) -> BTreeSet<String> {
    pack.manifest
        .adds
        .as_ref()
        .and_then(|a| a.others.get(point))
        .map(|l| l.iter().cloned().collect())
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------
// Triggers

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Trigger {
    trigger: String,
    about: KindId,
    text: String,
    after: String,
    within: Span,
    fires_unless: Predicate,
    raises: String,
    opens: Opens,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Opens {
    questions: Vec<String>,
    choices: Vec<String>,
}

/// A trigger names the event that starts its clock, a window, the closed predicate that
/// keeps it from firing, and what it opens: questions and choices about the same kind,
/// "ask them" and "do nothing" among them. It raises a situation or a check-in.
fn trigger_point(pack: &Pack, _: &Fixtures) -> Vec<String> {
    let mut out = Vec::new();
    let mut names = BTreeSet::new();
    for (file, text) in yaml_files("triggers") {
        let t: Trigger = match serde_saphyr::from_str(&text) {
            Ok(t) => t,
            Err(e) => {
                out.push(format!("{file}: {e}"));
                continue;
            }
        };
        names.insert(t.trigger.clone());
        let at = format!("{file} ({})", t.trigger);
        if t.text.trim().is_empty() {
            out.push(format!("{at}: says nothing of what it watches"));
        }
        if !pack.full.kinds.contains_key(&t.about) {
            out.push(format!("{at}: {} is not a kind", t.about));
        }
        let events = pack
            .full
            .event_types
            .keys()
            .map(|e| e.as_str())
            .collect::<BTreeSet<_>>();
        if !events.contains(t.after.as_str()) {
            out.push(format!(
                "{at}: starts on {}, which no kind declares",
                t.after
            ));
        }
        for e in t.fires_unless.reads() {
            if !events.contains(e.as_str()) {
                out.push(format!("{at}: reads {e}, which no kind declares"));
            }
        }
        if t.within.0 <= 0 {
            out.push(format!("{at}: its window is empty"));
        }
        if !["situation", "check_in"].contains(&t.raises.as_str()) {
            out.push(format!(
                "{at}: raises {}, not a situation or a check-in",
                t.raises
            ));
        }
        for q in &t.opens.questions {
            match pack.full.questions.iter().find(|(id, _)| id.as_str() == q) {
                Some((_, qt)) if qt.about == t.about => {}
                _ => out.push(format!("{at}: opens {q}, not a question about {}", t.about)),
            }
        }
        for c in &t.opens.choices {
            match pack.full.choices.iter().find(|(id, _)| id.as_str() == c) {
                Some((_, ct)) if ct.for_kind == t.about => {}
                _ => out.push(format!("{at}: opens {c}, not a choice for {}", t.about)),
            }
        }
        if !t.opens.choices.iter().any(|c| asks(pack, c)) {
            out.push(format!("{at}: \"ask them\" is not among its choices"));
        }
        if !t.opens.choices.iter().any(|c| waits(pack, c)) {
            out.push(format!("{at}: \"do nothing\" is not among its choices"));
        }
    }
    if names != listed(pack, "triggers") {
        out.push(format!(
            "adds.triggers lists {:?}, and triggers/ holds {names:?}",
            listed(pack, "triggers")
        ));
    }
    out
}

// ---------------------------------------------------------------------------
// Intake

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Intake {
    intake: String,
    #[serde(rename = "for")]
    for_kind: KindId,
    about: String,
    questions: Vec<Ask>,
    counts: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ask {
    ask: String,
    answer: String,
}

/// Intake asks about one kind: your own account of one episode first, five questions at
/// most, and what the app counts from records for it.
fn intake_point(pack: &Pack, _: &Fixtures) -> Vec<String> {
    let mut out = Vec::new();
    let mut names = BTreeSet::new();
    let events = pack
        .full
        .event_types
        .keys()
        .map(|e| e.as_str())
        .collect::<BTreeSet<_>>();
    for (file, text) in yaml_files("intake") {
        let i: Intake = match serde_saphyr::from_str(&text) {
            Ok(i) => i,
            Err(e) => {
                out.push(format!("{file}: {e}"));
                continue;
            }
        };
        names.insert(i.intake.clone());
        let at = format!("{file} ({})", i.intake);
        if !pack.full.kinds.contains_key(&i.for_kind) || i.about.trim().is_empty() {
            out.push(format!("{at}: is not about a kind this pack knows"));
        }
        if i.questions.is_empty() || i.questions.len() > 5 {
            out.push(format!(
                "{at}: asks {} questions; one to five",
                i.questions.len()
            ));
        }
        if i.questions.first().is_none_or(|q| q.answer != "account") {
            out.push(format!(
                "{at}: does not start with your own account of one episode"
            ));
        }
        if i.questions.iter().any(|q| q.ask.trim().is_empty()) {
            out.push(format!("{at}: a question asks nothing"));
        }
        for e in &i.counts {
            if !events.contains(e.as_str()) {
                out.push(format!("{at}: counts {e}, which no kind declares"));
            }
        }
    }
    if names != listed(pack, "intake") {
        out.push(format!(
            "adds.intake lists {:?}, and intake/ holds {names:?}",
            listed(pack, "intake")
        ));
    }
    out
}

fn points() -> [PointCheck<'static>; 3] {
    [
        PointCheck {
            point: judge::point::POINT,
            check: &judge::point::check,
        },
        PointCheck {
            point: "trigger",
            check: &trigger_point,
        },
        PointCheck {
            point: "intake",
            check: &intake_point,
        },
    ]
}

fn expected_run() -> Vec<u8> {
    let pack = load_pack(&dir(), &[]).expect("the pack loads");
    let fixtures = load_fixtures(&pack).expect("its fixtures load");
    let run = fixtures.run.as_ref().expect("it has a seeded run");
    let history = fixtures.history(&run.frame);
    let runs = run_set(
        &fixtures.world,
        &forms::all(),
        &history,
        &run.frame,
        &run.choice,
        run.runs,
        1,
    )
    .expect("the run plays");
    log_bytes(&runs)
}

#[test]
fn the_people_pack_reaches_tier_2_on_its_own_fixtures() {
    let report = check_pack(&dir(), &[], &forms::all(), &points());
    assert_eq!(report.reasons, Vec::<String>::new());
    assert_eq!(report.tier, Tier::Runs);
}

/// Every kind that has choices has "ask them" and "do nothing" among them.
#[test]
fn ask_them_and_do_nothing_are_always_among_the_choices() {
    let pack = load_pack(&dir(), &[]).expect("the pack loads");
    let kinds: BTreeSet<&KindId> = pack.schema.choices.values().map(|c| &c.for_kind).collect();
    assert_eq!(kinds.len(), 3, "person, team and meeting each have choices");
    for kind in kinds {
        let of: Vec<&str> = pack
            .schema
            .choices
            .iter()
            .filter(|(_, c)| c.for_kind == *kind)
            .map(|(id, _)| id.as_str())
            .collect();
        assert!(
            of.iter().any(|c| asks(&pack, c)),
            "{kind} has no \"ask them\": {of:?}"
        );
        assert!(
            of.iter().any(|c| waits(&pack, c)),
            "{kind} has no \"do nothing\": {of:?}"
        );
    }
}

/// The run reaches the reply: a message sent now is answered in some runs and not in
/// others, by the assumed behaviour, the active one, at its stated chance of one half.
#[test]
fn the_seeded_run_sends_a_message_and_reaches_a_reply() {
    let log = String::from_utf8(expected_run()).unwrap();
    let sent = log.matches("\"type\": \"people/message\"").count();
    let replied = log.matches("\"type\": \"people/replied\"").count();
    assert_eq!(sent, 12, "{log}");
    assert!(
        (1..12).contains(&replied),
        "{replied} of 12 runs replied:\n{log}"
    );
}

/// The pack is data only: no code file anywhere in it.
#[test]
fn the_pack_holds_data_only() {
    fn walk(p: &Path, out: &mut Vec<PathBuf>) {
        for e in fs::read_dir(p).unwrap().flatten() {
            let path = e.path();
            if path.is_dir() {
                walk(&path, out);
            } else {
                out.push(path);
            }
        }
    }
    let mut files = Vec::new();
    walk(&dir(), &mut files);
    for f in files {
        let ext = f
            .extension()
            .map(|x| x.to_string_lossy().to_string())
            .unwrap_or_default();
        assert!(
            ["yaml", "md", "json"].contains(&ext.as_str()),
            "{} is not data",
            f.display()
        );
    }
}

#[test]
#[ignore = "writes fixtures/expected-run.json; run it only when the pack's run is meant to change"]
fn write_the_expected_run() {
    fs::write(dir().join("fixtures/expected-run.json"), expected_run()).unwrap();
}
