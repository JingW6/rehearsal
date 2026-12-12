//! Issue #57: the set-up key of a question settled by a named observer follows the events
//! that observer reads, so a change to a behaviour whose output it reads starts a new
//! track record, and a change elsewhere does not.
//!
//! The pack here is invented and written to a scratch folder per test. Its one question
//! is settled by a named observer, with no predicate and no void condition. Its observer,
//! `lib/reply`, stands for one a library supplies; the test declares what it reads.
//!
//! - `fy/reply-v1` answers a message, or a reminder, with a message: the observer reads
//!   its output.
//! - `fy/remind-v1` turns a message into a reminder: a transitive input of the reply.
//! - `fy/sigh-v1` turns a message into a sigh, which nothing the observer reads follows
//!   from: an unrelated branch.

mod support;

use std::fs;
use std::path::{Path, PathBuf};

use kernel::engine::Frame;
use kernel::ledger::{ObserverKey, SetupKey};
use kernel::nouns::{EventType, QuestionTemplateId};
use kernel::schema::fixtures::load_fixtures;
use kernel::schema::{Pack, Schema, load_pack};

const MANIFEST: &str =
    "pack: fy\nversion: 0.1.0\nkernel: \">=0.1 <0.2\"\npurpose: test the set-up key\n";

const PERSON: &str = "\
kind: fy/person
version: 1
about: someone you write to
keys: [email]
events:
  fy/reminded:
    version: 1
    about: a nudge to answer a message
  fy/sighed:
    version: 1
    about: a sigh at a message, which leads nowhere
";

const REPLY: &str = "\
behaviour: fy/reply-v1
kind: fy/person
about: answers a message, or a reminder of one, with a message
governs: {event: message}
form: base_rate
form_version: \"1\"
grounding: fitted
backtest: fixtures only
on: [message, fy/reminded]
emits: [message]
params: {rate: 0.6, after: 1, unit: hours}
";

const REMIND: &str = "\
behaviour: fy/remind-v1
kind: fy/person
about: is reminded of a message an hour later
governs: {event: fy/reminded}
form: base_rate
form_version: \"1\"
grounding: assumed
assumed: {param: rate, low: 0.1, best: 0.3, high: 0.5, sure: 0.5}
on: [message]
emits: [fy/reminded]
params: {rate: 0.3, after: 1, unit: hours}
";

const SIGH: &str = "\
behaviour: fy/sigh-v1
kind: fy/person
about: sighs at a message
governs: {event: fy/sighed}
form: base_rate
form_version: \"1\"
grounding: assumed
assumed: {param: rate, low: 0.1, best: 0.5, high: 0.9, sure: 0.5}
on: [message]
emits: [fy/sighed]
params: {rate: 0.5, after: 1, unit: hours}
";

/// Settled by a named observer: no predicate, no void condition.
const REPLIES: &str = "\
question: fy/replies-v1
about: fy/person
text: does a reply come within a day?
answer: {outcomes: [\"yes\", \"no\"]}
horizon: 1d
observer: lib/reply
controlled_by: others
";

const QUESTION: &str = "fy/replies-v1";

/// The observer as its supplier declares it: it reads messages.
fn lib_reply(version: &str) -> ObserverKey {
    ObserverKey {
        observer: "lib/reply".into(),
        version: version.into(),
        reads: vec![EventType::new("message")],
    }
}

/// Write the pack into a fresh scratch folder, with `edits` applied as (file, from, to).
fn pack(name: &str, edits: &[(&str, &str, &str)]) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("setup-key")
        .join(name);
    let _ = fs::remove_dir_all(&dir);
    for (path, text) in [
        ("pack.yaml", MANIFEST),
        ("kinds/person.yaml", PERSON),
        ("behaviours/reply.yaml", REPLY),
        ("behaviours/remind.yaml", REMIND),
        ("behaviours/sigh.yaml", SIGH),
        ("questions/replies.yaml", REPLIES),
    ] {
        let mut text = text.to_owned();
        for (file, from, to) in edits {
            if *file == path {
                assert!(text.contains(from), "{file} does not hold {from:?}");
                text = text.replacen(from, to, 1);
            }
        }
        let path = dir.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    dir
}

fn loads(name: &str, edits: &[(&str, &str, &str)]) -> Pack {
    let dir = pack(name, edits);
    load_pack(&dir, &[]).unwrap_or_else(|e| panic!("{} does not load: {e}", dir.display()))
}

fn key(schema: &Schema, declared: &[ObserverKey]) -> SetupKey {
    SetupKey::for_template(
        schema,
        &QuestionTemplateId::new(QUESTION),
        declared,
        None,
        None,
    )
    .unwrap_or_else(|why| panic!("no set-up key: {why}"))
}

fn digest(pack: &Pack) -> String {
    key(&pack.full, &[lib_reply("1")]).digest()
}

/// The form version of one behaviour file, raised to 2.
fn form_v2(file: &'static str) -> [(&'static str, &'static str, &'static str); 1] {
    [(file, "form_version: \"1\"", "form_version: \"2\"")]
}

#[test]
fn the_key_names_the_observer_and_every_behaviour_whose_output_it_reads() {
    let pack = loads("names", &[]);
    let k = key(&pack.full, &[lib_reply("1")]);
    assert_eq!(k.observer, Some(lib_reply("1")));
    let named: Vec<&str> = k.behaviours.iter().map(|b| b.behaviour.as_str()).collect();
    assert_eq!(
        named,
        ["fy/remind-v1", "fy/reply-v1"],
        "the reply, and the reminder it reacts to; not the sigh"
    );
}

#[test]
fn a_new_form_version_where_the_observer_reads_changes_the_key_and_one_elsewhere_does_not() {
    let base = digest(&loads("base", &[]));
    let reply = digest(&loads("reply-v2", &form_v2("behaviours/reply.yaml")));
    let remind = digest(&loads("remind-v2", &form_v2("behaviours/remind.yaml")));
    let sigh = digest(&loads("sigh-v2", &form_v2("behaviours/sigh.yaml")));
    assert_ne!(reply, base, "the observer reads the reply's output");
    assert_ne!(remind, base, "the reply reacts to the reminder's output");
    assert_eq!(sigh, base, "nothing the observer reads follows from a sigh");
}

#[test]
fn a_new_version_of_the_observer_changes_the_key() {
    let pack = loads("observer-v2", &[]);
    assert_ne!(
        key(&pack.full, &[lib_reply("1")]).digest(),
        key(&pack.full, &[lib_reply("2")]).digest()
    );
}

#[test]
fn the_order_things_are_registered_in_does_not_change_the_key() {
    let pack = loads("order", &[]);
    let base = digest(&pack);

    // The behaviours registered in the opposite order: each half of the pack merged into
    // an empty schema, one way round and the other.
    let mut first = Schema::default();
    let mut second = Schema::default();
    for (i, (id, b)) in pack.full.behaviours.iter().enumerate() {
        let half = if i % 2 == 0 { &mut first } else { &mut second };
        half.behaviours.insert(id.clone(), b.clone());
    }
    let rest = Schema {
        behaviours: Default::default(),
        ..pack.full.clone()
    };
    let mut one_way = rest.clone();
    assert!(one_way.merge(&first).is_empty() && one_way.merge(&second).is_empty());
    let mut other_way = rest.clone();
    assert!(other_way.merge(&second).is_empty() && other_way.merge(&first).is_empty());
    assert_eq!(key(&one_way, &[lib_reply("1")]).digest(), base);
    assert_eq!(key(&other_way, &[lib_reply("1")]).digest(), base);

    // The observers declared in either order, and what one reads listed in either order.
    let other = ObserverKey {
        observer: "lib/other".into(),
        version: "1".into(),
        reads: vec![EventType::new("fy/sighed")],
    };
    assert_eq!(
        key(&pack.full, &[other.clone(), lib_reply("1")]).digest(),
        key(&pack.full, &[lib_reply("1"), other]).digest()
    );
    let reads = |events: &[&str]| ObserverKey {
        reads: events.iter().map(|e| EventType::new(*e)).collect(),
        ..lib_reply("1")
    };
    assert_eq!(
        key(&pack.full, &[reads(&["message", "fy/reminded"])]).digest(),
        key(&pack.full, &[reads(&["fy/reminded", "message", "message"])]).digest()
    );

    // A key made by hand in another order files under the same digest.
    let mut shuffled = key(&pack.full, &[reads(&["message", "fy/reminded"])]);
    shuffled.behaviours.reverse();
    if let Some(o) = shuffled.observer.as_mut() {
        o.reads.reverse();
    }
    assert_eq!(
        shuffled.digest(),
        key(&pack.full, &[reads(&["message", "fy/reminded"])]).digest()
    );
}

#[test]
fn a_question_whose_observer_declares_nothing_it_reads_has_no_key() {
    let pack = loads("undeclared", &[]);
    let why = SetupKey::for_template(
        &pack.full,
        &QuestionTemplateId::new(QUESTION),
        &[],
        None,
        None,
    )
    .expect_err("a key that cannot follow the observer's inputs is not made");
    assert!(why.contains("lib/reply"), "{why}");
}

// ---------------------------------------------------------------------------
// Keys stored before this change

/// A reply forecast's frame as the ledger stored it before observers were keyed: no
/// observer, and no behaviours. Its digest, as the old code computed it, is pinned.
const STORED_REPLY: &str = r#"{"as_of":"2026-03-02T13:54:00Z","recorded_at":"2026-03-02T13:54:00Z","horizon":"2026-03-03T13:54:00Z","seed":7,"setup":{"template":"fx/replies-v1","behaviours":[],"model":null,"prompts":null}}"#;
const STORED_REPLY_DIGEST: &str =
    "76d2ad17c10769105578273e3e560ae33ca4ac963413ca20baf38e96d71f2fbd";

/// A predicate question's frame as stored before, with a behaviour, a model and a
/// prompt set.
const STORED_TOY: &str = r#"{"as_of":"2026-03-02T13:00:00Z","recorded_at":"2026-03-02T13:00:00Z","horizon":"2026-03-02T19:00:00Z","seed":7,"setup":{"template":"_toy/filled_by-v1","behaviours":[{"behaviour":"_toy/pump_fill-v1","class":"fitted","form":"toy_fill","form_version":"1"}],"model":"m1","prompts":"p1"}}"#;
const STORED_TOY_DIGEST: &str = "57ce6b1b27066f53ba1bee032c02a345413df8c7d7ed224bd0d34dc83cabcaaa";

#[test]
fn a_key_stored_before_observers_were_keyed_reads_back_under_the_digest_it_was_filed_under() {
    for (stored, filed) in [
        (STORED_REPLY, STORED_REPLY_DIGEST),
        (STORED_TOY, STORED_TOY_DIGEST),
    ] {
        let frame: Frame = serde_json::from_str(stored).expect("an old frame reads");
        assert_eq!(frame.setup.observer, None);
        assert_eq!(frame.setup.digest(), filed);
        assert_eq!(
            serde_json::to_string(&frame).unwrap(),
            stored,
            "written back the same"
        );
    }
}

// ---------------------------------------------------------------------------
// A pack's seeded run

#[test]
fn a_seeded_run_may_still_ask_a_question_its_pack_settles_by_a_named_observer() {
    let dir = support::toy_copy("observer-run");
    fs::write(
        dir.join("questions/ran.yaml"),
        "question: _toy/ran-v1\nabout: _toy/pump\ntext: does the pump run?\n\
         answer: {outcomes: [\"yes\", \"no\"]}\nhorizon: 6h\nobserver: lib/ran\n\
         controlled_by: others\n",
    )
    .unwrap();
    support::edit(
        &dir,
        "pack.yaml",
        "questions: [_toy/filled_by-v1, _toy/level_at-v1]",
        "questions: [_toy/filled_by-v1, _toy/level_at-v1, _toy/ran-v1]",
    );
    support::edit(
        &dir,
        "fixtures/run.yaml",
        "question: _toy/level_at-v1",
        "question: _toy/ran-v1",
    );
    let pack = load_pack(&dir, &[]).unwrap_or_else(|e| panic!("the pack does not load: {e}"));
    let fixtures = load_fixtures(&pack).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let run = fixtures.run.expect("the seeded run loads");
    let observer = run
        .frame
        .setup
        .observer
        .expect("its key names the observer");
    assert_eq!(observer.observer, "lib/ran");
}
