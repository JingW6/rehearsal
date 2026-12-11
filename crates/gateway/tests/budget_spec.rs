//! `[Budget]` on the real gateway: the two properties of `spec/tla/Budget.tla`, searched
//! by the harness of package 0.3 over a real data folder and a real gateway. Each test
//! fails with its first-wording switch on and passes with it off.
//!
//! The specification's workers are calls of the same prompt, on the same seed, taken a
//! step at a time: look in the cache and reserve the budget (under the first wording,
//! only check it), call the endpoint, then settle and store. The endpoint is a kernel
//! model port in this process that answers every call with a different text, so the
//! harness can tell whose response each call used.

mod support;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use gateway::{Endpoint, FirstWording, Gateway, Money, Port, Request, Steps};
use kernel::api::{Call, ModelError, ModelPort, Reply};
use spec::budget::{Config, Observation, Property, System, check};
use support::*;

/// What one call costs: 100 output tokens at $10 a million, the reservation and the
/// settled cost alike (the port reports no usage, so a call settles at what it reserved).
const PER_CALL: u64 = 1_000;

/// Answers every call with a new text: `r1`, `r2`, …
struct Counter(AtomicUsize);

impl ModelPort for Counter {
    fn call(&self, _: &Call) -> Result<Reply, ModelError> {
        let n = self.0.fetch_add(1, Ordering::SeqCst) + 1;
        Ok(Reply {
            text: said(&format!("r{n}")),
            finish_reason: "end_turn".into(),
        })
    }
}

struct Real {
    gateway: Gateway,
    workers: Vec<Steps>,
}

impl Real {
    fn new(config: &Config, flaws: &[FirstWording]) -> Real {
        let db = fresh("budget-spec");
        let mut settings = one_endpoint("http://in-process.invalid");
        let main = settings.endpoints.get_mut("main").unwrap();
        for model in main.models.values() {
            main.prices.insert(model.clone(), per_mtok(0.0, 10.0));
        }
        settings.budget = Money(PER_CALL * u64::from(config.budget)).dollars();
        let port: Arc<dyn Endpoint> = Arc::new(Port(Counter(AtomicUsize::new(0))));
        let gateway = Gateway::with_endpoints(
            db,
            settings,
            registry(),
            BTreeMap::from([("main".into(), port)]),
        )
        .unwrap()
        .first_worded(flaws);
        // Every worker asks for the same prompt on the same seed.
        let request =
            Request::new("persona", 7).with(gateway::Content::own("Ines asks about the quote."));
        let workers = (0..config.workers)
            .map(|_| gateway.steps::<Said>(&request).unwrap())
            .collect();
        Real { gateway, workers }
    }

    /// The worker whose own response is this text.
    fn whose(&self, text: Option<&str>) -> Option<usize> {
        let text = text?;
        self.workers.iter().position(|w| w.sent() == Some(text))
    }
}

impl System for Real {
    fn step(&mut self, w: usize) {
        self.gateway.advance(&mut self.workers[w]);
    }

    fn observe(&self) -> Observation {
        let key = self.workers[0].key().to_owned();
        let cached = self.gateway.cached(&key).unwrap();
        Observation {
            spent: (self.gateway.committed().0 / PER_CALL) as u32,
            cached: self.whose(cached.as_deref()),
            used: self.workers.iter().map(|w| self.whose(w.used())).collect(),
        }
    }
}

macro_rules! first_wording {
    ($name:ident, $config:ident, $flaw:ident, $property:ident) => {
        #[test]
        fn $name() {
            let config = Config::$config();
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
    checking_then_spending_overspends,
    written_overspend,
    CheckThenSpend,
    WithinBudget
);
first_wording!(
    the_last_response_replaces_what_a_run_used,
    written_replay,
    LastResponseWins,
    ReplayFaithful
);

#[test]
fn every_property_holds_on_the_corrected_rules() {
    if let Err(found) = check(&Config::fixed(), Property::ALL, |c| Real::new(c, &[])) {
        panic!("the corrected rules must hold on the gateway:\n{found}");
    }
}
