//! `[Trust]` on the real host: the two properties of `spec/tla/Trust.tla`, searched by the
//! harness of package 0.3 over a real data folder. Each test fails with its first-wording
//! switch on and passes with it off.
//!
//! The specification's set-up versions are versions of a code observer: an update
//! installs the pack with a new component, so the set-up key changes. Its commits are
//! commits of the pack that leave the code alone (a new ODD.md): the pack is re-pinned to
//! a new content hash. Settling one forecast in the model is settling enough real ones
//! that the model's `need` is the real badge's 30. A badge is shown when a screen asked
//! for it and the real rule gives the current set-up one; code runs when it was started
//! and may still run.

mod support;

use kernel::ledger::SetupKey;
use kernel::nouns::Time;
use spec::trust::{Config, Observation, Property, System, check};
use support::ledger::{badged, schema, score, setup};
use support::{Body, Code, Data, component, fresh, install, pack_files};
use wasm_host::{
    FirstWording, Host, Kind, Running, Wording, allow, observer_key_with, start_as_first_worded,
};

const PACK: &str = "tp";
const TEMPLATE: &str = "tp/ready-v1";
const NOW: Time = Time(1_765_000_000);

fn tally(version: u32) -> Code {
    Code {
        name: "tally",
        kind: Kind::Observer,
        bytes: component(
            Kind::Observer,
            &[],
            Body::Reply(format!(
                "{{\"value\":{{\"value\":\"v{version}\",\"cites\":[]}}}}"
            )),
        ),
    }
}

/// The template's set-up as the host keys its code observer now.
fn key(db: &store::Db, wording: Wording) -> SetupKey {
    let code = support::installed(db)
        .into_iter()
        .find(|p| p.manifest.pack == PACK)
        .and_then(|p| p.manifest.code);
    let all = schema(db).event_types.into_keys();
    setup(
        db,
        TEMPLATE,
        observer_key_with(code.as_deref(), PACK, "tp/tally", all, wording),
    )
}

struct Real {
    d: Data,
    flaws: Vec<FirstWording>,
    /// Real forecasts per settled one in the model.
    per: i64,
    scored: i64,
    version: u32,
    commit: u32,
    hash: String,
    asked: bool,
    running: Option<Running>,
    /// The template's set-up now, and whether the real rule gives it a badge: read again
    /// after every step that can change either.
    setup: kernel::ledger::SetupKey,
    badged: bool,
}

impl Real {
    fn new(config: &Config, flaws: &[FirstWording]) -> Real {
        let d = fresh();
        let hash = install(&d.db, &pack_files(PACK, &[tally(1)], "commit 1"));
        let setup = key(&d.db, Wording::first_worded(flaws));
        let mut real = Real {
            d,
            flaws: flaws.to_vec(),
            per: (scoring::select::SCORED_AFTER as u64).div_ceil(u64::from(config.need)) as i64,
            scored: 0,
            version: 1,
            commit: 1,
            hash,
            asked: false,
            running: None,
            setup,
            badged: false,
        };
        real.refresh();
        real
    }

    fn wording(&self) -> Wording {
        Wording::first_worded(&self.flaws)
    }

    fn refresh(&mut self) {
        self.setup = key(&self.d.db, self.wording());
        self.badged = badged(&self.d.db, &self.setup);
    }

    fn reinstall(&mut self) {
        let note = format!("commit {}", self.commit);
        self.hash = install(&self.d.db, &pack_files(PACK, &[tally(self.version)], &note));
        self.refresh();
    }
}

impl System for Real {
    fn settle_one(&mut self) {
        score(&self.d.db, TEMPLATE, &self.setup, self.scored, self.per);
        self.scored += self.per;
        self.refresh();
    }

    fn show(&mut self) {
        self.asked = true;
    }

    fn update(&mut self) {
        self.version += 1;
        self.reinstall();
    }

    fn allow(&mut self) {
        allow(&self.d.db, PACK, &self.hash, NOW).unwrap();
    }

    fn start_code(&mut self) {
        if !self.observe().running {
            self.running =
                start_as_first_worded(&self.d.db, PACK, Host::default(), &self.flaws).ok();
        }
    }

    fn update_code(&mut self) {
        self.commit += 1;
        self.reinstall();
    }

    fn observe(&self) -> Observation {
        Observation {
            shown: self.asked && self.badged,
            running: self.running.as_ref().is_some_and(|r| r.alive(&self.d.db)),
        }
    }
}

macro_rules! first_wording {
    ($name:ident, $flaw:ident, $property:ident) => {
        #[test]
        fn $name() {
            let config = Config::written();
            let property = [Property::$property];
            let found = check(&config, &property, |c| Real::new(c, &[FirstWording::$flaw]))
                .expect_err(concat!(
                    "with ",
                    stringify!($flaw),
                    " on, the search must break ",
                    stringify!($property)
                ));
            assert_eq!(found.property, stringify!($property), "{found}");
            println!("{found}");

            if let Err(found) = check(&config, &property, |c| Real::new(c, &[])) {
                panic!(
                    "with the switch off, {} must hold:\n{found}",
                    stringify!($property)
                );
            }
        }
    };
}

first_wording!(
    a_badge_earned_by_one_component_is_shown_on_the_next,
    BadgeFollowsPack,
    ShownMeansScoredHere
);
first_wording!(
    permission_given_to_one_commit_runs_another,
    AllowFollowsPack,
    RunsOnlyAllowedCommit
);

#[test]
fn every_property_holds_on_the_corrected_rules() {
    if let Err(found) = check(&Config::fixed(), Property::ALL, |c| Real::new(c, &[])) {
        panic!("the corrected rules must hold on the host:\n{found}");
    }
}
