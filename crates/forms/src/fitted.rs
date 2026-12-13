//! Fitted forms: base rate, timing, regression, amount. Their numbers come from fits on
//! your own history (`stats`), so a choice may set none of them: a choice changes what
//! happens, not what the record says. Each draws one number per reaction, whatever it
//! decides.

use std::collections::BTreeMap;

use kernel::api::Behaviour;
use kernel::engine::{Declared, Rng, View};
use kernel::nouns::{Event, EventType, Value};
use kernel::schema::{BehaviourDef, Grounding};
use stats::logistic::{Logistic, sigmoid};
use stats::survival::{Timing, delay_at};

use crate::decimal::Dec;
use crate::spec::{
    Args, Built, Currency, Governs, Kind, Operand, Param, React, Spec, UNITS, after, emit,
    governed_event,
};

/// An optional fixed delay after the trigger, in the form's unit.
struct Delay {
    after: Option<Operand>,
    unit_seconds: f64,
}

impl Delay {
    fn from(a: &Args) -> Delay {
        Delay {
            after: a.operand("after"),
            unit_seconds: a.unit_seconds(),
        }
    }

    /// When the event happens, or `None` if the delay is unknown or negative.
    fn at(&self, view: &View, trigger: &Event) -> Option<kernel::nouns::Time> {
        let d = self
            .after
            .as_ref()
            .map_or(Some(0.0), |o| o.get(view, trigger))?;
        (d >= 0.0).then(|| after(trigger.at, d, self.unit_seconds))
    }
}

/// A probability given as a number is between 0 and 1. One read from an attribute or a
/// field is held to that when it is read: below 0 never happens, above 1 always does.
fn probability(params: &BTreeMap<String, Value>, name: &str) -> Result<(), String> {
    match params.get(name).and_then(Value::as_number) {
        Some(p) if !(0.0..=1.0).contains(&p) => {
            Err(format!("`{name}` is a probability, between 0 and 1"))
        }
        _ => Ok(()),
    }
}

// ---------------------------------------------------------------------------
// Base rate

/// Base rate: the event it governs follows its trigger with probability `rate`, after an
/// optional fixed delay. The reference class's own frequency.
pub static BASE_RATE: Spec = Spec {
    form: "base_rate",
    version: "1",
    grounding: Grounding::Fitted,
    governs: Governs::Event,
    params: &[
        Param::new("rate", Kind::Operand).required(),
        Param::new("after", Kind::Time),
        Param::new("unit", Kind::Word(UNITS)),
    ],
    per_attribute: None,
    reads_governed: false,
};

struct BaseRate {
    event: EventType,
    rate: Operand,
    delay: Delay,
}

pub(crate) fn base_rate(
    def: &BehaviourDef,
    params: &BTreeMap<String, Value>,
) -> Result<Box<dyn Behaviour>, String> {
    BASE_RATE.check(def, params)?;
    probability(params, "rate")?;
    let a = Args(params);
    Ok(Box::new(Built {
        declared: Declared::from_def(def),
        form: BaseRate {
            event: governed_event(def),
            rate: a.operand("rate").expect("checked"),
            delay: Delay::from(&a),
        },
    }))
}

impl React for BaseRate {
    fn react(&self, view: &View, trigger: &Event, rng: &mut Rng) -> Vec<Event> {
        let u = rng.unit();
        match (self.rate.get(view, trigger), self.delay.at(view, trigger)) {
            (Some(rate), Some(at)) if u < rate => {
                vec![emit(&self.event, at, view, BTreeMap::new())]
            }
            _ => Vec::new(),
        }
    }
}

// ---------------------------------------------------------------------------
// Timing

/// The parameters holding a timing fit's delays, one per share in
/// [`stats::survival::KNOT_LEVELS`].
pub const KNOTS: [&str; 7] = ["q0", "q10", "q25", "q50", "q75", "q90", "q100"];

/// Timing: the event it governs follows its trigger with probability `reply` inside the
/// window, after a delay drawn from the timing fit's knots (`q0` to `q100`, in `unit`),
/// read linearly between them. Whether and when a person replies.
pub static TIMING: Spec = Spec {
    form: "timing",
    version: "1",
    grounding: Grounding::Fitted,
    governs: Governs::Event,
    params: &[
        Param::new("reply", Kind::Operand).required(),
        Param::new("q0", Kind::Time).required(),
        Param::new("q10", Kind::Time).required(),
        Param::new("q25", Kind::Time).required(),
        Param::new("q50", Kind::Time).required(),
        Param::new("q75", Kind::Time).required(),
        Param::new("q90", Kind::Time).required(),
        Param::new("q100", Kind::Time).required(),
        Param::new("unit", Kind::Word(UNITS)).required(),
    ],
    per_attribute: None,
    reads_governed: false,
};

/// The parameters of a timing behaviour from a timing fit, with its delays in `unit`.
pub fn timing_params(fit: &Timing, unit: &str) -> BTreeMap<String, Value> {
    let mut p: BTreeMap<String, Value> = KNOTS
        .iter()
        .zip(fit.knots)
        .map(|(k, v)| ((*k).to_owned(), Value::Number(v)))
        .collect();
    p.insert("reply".into(), Value::Number(fit.reply));
    p.insert("unit".into(), Value::Text(unit.into()));
    p
}

struct TimingForm {
    event: EventType,
    reply: Operand,
    knots: [Operand; 7],
    unit_seconds: f64,
}

pub(crate) fn timing(
    def: &BehaviourDef,
    params: &BTreeMap<String, Value>,
) -> Result<Box<dyn Behaviour>, String> {
    TIMING.check(def, params)?;
    probability(params, "reply")?;
    let numbers: Vec<f64> = KNOTS
        .iter()
        .filter_map(|k| params[*k].as_number())
        .collect();
    if numbers.len() == KNOTS.len() && numbers.windows(2).any(|w| w[0] > w[1]) {
        return Err(format!("the delays {} never fall", KNOTS.join(", ")));
    }
    let a = Args(params);
    Ok(Box::new(Built {
        declared: Declared::from_def(def),
        form: TimingForm {
            event: governed_event(def),
            reply: a.operand("reply").expect("checked"),
            knots: KNOTS.map(|k| a.operand(k).expect("checked")),
            unit_seconds: a.unit_seconds(),
        },
    }))
}

impl React for TimingForm {
    fn react(&self, view: &View, trigger: &Event, rng: &mut Rng) -> Vec<Event> {
        let u = rng.unit();
        let Some(reply) = self.reply.get(view, trigger).filter(|r| u < *r) else {
            return Vec::new();
        };
        let mut knots = [0.0; 7];
        for (k, knot) in self.knots.iter().enumerate() {
            match knot.get(view, trigger) {
                Some(v) if v >= 0.0 && (k == 0 || v >= knots[k - 1]) => knots[k] = v,
                _ => return Vec::new(),
            }
        }
        let wait = delay_at(&knots, u / reply);
        vec![emit(
            &self.event,
            after(trigger.at, wait, self.unit_seconds),
            view,
            BTreeMap::new(),
        )]
    }
}

// ---------------------------------------------------------------------------
// Regression

/// The prefix of a regression's coefficients: `coef.<attribute>`.
pub const COEF: &str = "coef.";

/// Regression: the event it governs follows its trigger with probability
/// `sigmoid(intercept + sum of coef.<attribute> × attribute)`, after an optional fixed
/// delay. Each attribute with a coefficient is read, so each is in `reads`. An unknown
/// attribute leaves it silent.
pub static REGRESSION: Spec = Spec {
    form: "regression",
    version: "1",
    grounding: Grounding::Fitted,
    governs: Governs::Event,
    params: &[
        Param::new("intercept", Kind::Operand).required(),
        Param::new("after", Kind::Time),
        Param::new("unit", Kind::Word(UNITS)),
    ],
    per_attribute: Some(COEF),
    reads_governed: false,
};

/// The parameters of a regression behaviour from a logistic fit on these attributes, in
/// the order they were fitted.
pub fn regression_params(fit: &Logistic, attributes: &[&str]) -> BTreeMap<String, Value> {
    let mut p: BTreeMap<String, Value> = attributes
        .iter()
        .zip(&fit.coefs)
        .map(|(a, c)| (format!("{COEF}{a}"), Value::Number(*c)))
        .collect();
    p.insert("intercept".into(), Value::Number(fit.intercept));
    p
}

struct Regression {
    event: EventType,
    intercept: Operand,
    coefs: Vec<(String, f64)>,
    delay: Delay,
}

pub(crate) fn regression(
    def: &BehaviourDef,
    params: &BTreeMap<String, Value>,
) -> Result<Box<dyn Behaviour>, String> {
    REGRESSION.check(def, params)?;
    let a = Args(params);
    Ok(Box::new(Built {
        declared: Declared::from_def(def),
        form: Regression {
            event: governed_event(def),
            intercept: a.operand("intercept").expect("checked"),
            coefs: params
                .iter()
                .filter_map(|(k, v)| Some((k.strip_prefix(COEF)?.to_owned(), v.as_number()?)))
                .collect(),
            delay: Delay::from(&a),
        },
    }))
}

impl React for Regression {
    fn react(&self, view: &View, trigger: &Event, rng: &mut Rng) -> Vec<Event> {
        let u = rng.unit();
        let z = || -> Option<f64> {
            let mut z = self.intercept.get(view, trigger)?;
            for (attr, coef) in &self.coefs {
                z += coef * view.number(attr)?;
            }
            Some(z)
        };
        match (z(), self.delay.at(view, trigger)) {
            (Some(z), Some(at)) if u < sigmoid(z) => {
                vec![emit(&self.event, at, view, BTreeMap::new())]
            }
            _ => Vec::new(),
        }
    }
}

// ---------------------------------------------------------------------------
// Amount

/// Amount: the event it governs follows its trigger, after an optional fixed delay,
/// carrying an amount of money drawn from a fit's knots: `q0` to `q100` are the amounts
/// below which each share in [`stats::survival::KNOT_LEVELS`] of the amounts seen fell,
/// read linearly between them. The draw is rounded once, to `places` decimal places (2
/// unless given), and written as a decimal string in `amount`, with the currency's code in
/// `currency`. A `shift`, if given, is added exactly after rounding; one that is unknown
/// adds nothing, as a bound that is unknown does not bind. A month's net cash flow; how
/// much a price moves at renewal.
pub static AMOUNT: Spec = Spec {
    form: "amount",
    version: "1",
    grounding: Grounding::Fitted,
    governs: Governs::Event,
    params: &[
        Param::new("q0", Kind::Operand).required(),
        Param::new("q10", Kind::Operand).required(),
        Param::new("q25", Kind::Operand).required(),
        Param::new("q50", Kind::Operand).required(),
        Param::new("q75", Kind::Operand).required(),
        Param::new("q90", Kind::Operand).required(),
        Param::new("q100", Kind::Operand).required(),
        Param::new("places", Kind::Operand),
        Param::new("currency", Kind::Currency).required(),
        Param::new("shift", Kind::Operand),
        Param::new("after", Kind::Time),
        Param::new("unit", Kind::Word(UNITS)),
    ],
    per_attribute: None,
    reads_governed: false,
};

/// The most decimal places an amount is drawn to.
const MOST_PLACES: f64 = 6.0;

struct AmountForm {
    event: EventType,
    knots: [Operand; 7],
    places: usize,
    currency: Currency,
    shift: Option<Operand>,
    delay: Delay,
}

pub(crate) fn amount(
    def: &BehaviourDef,
    params: &BTreeMap<String, Value>,
) -> Result<Box<dyn Behaviour>, String> {
    AMOUNT.check(def, params)?;
    let numbers: Vec<f64> = KNOTS
        .iter()
        .filter_map(|k| Operand::parse(k, &params[*k]).ok()?.constant())
        .collect();
    if numbers.len() == KNOTS.len() && numbers.windows(2).any(|w| w[0] > w[1]) {
        return Err(format!("the amounts {} never fall", KNOTS.join(", ")));
    }
    let places = match params.get("places") {
        None => 2.0,
        Some(Value::Number(p)) if p.fract() == 0.0 && (0.0..=MOST_PLACES).contains(p) => *p,
        Some(_) => {
            return Err(format!(
                "`places` is a whole number of decimal places, from 0 to {MOST_PLACES}"
            ));
        }
    };
    let a = Args(params);
    Ok(Box::new(Built {
        declared: Declared::from_def(def),
        form: AmountForm {
            event: governed_event(def),
            knots: KNOTS.map(|k| a.operand(k).expect("checked")),
            places: places as usize,
            currency: a.currency("currency").expect("checked"),
            shift: a.operand("shift"),
            delay: Delay::from(&a),
        },
    }))
}

impl React for AmountForm {
    fn react(&self, view: &View, trigger: &Event, rng: &mut Rng) -> Vec<Event> {
        let u = rng.unit();
        let mut knots = [0.0; 7];
        for (k, knot) in self.knots.iter().enumerate() {
            match knot.get(view, trigger) {
                Some(v) if k == 0 || v >= knots[k - 1] => knots[k] = v,
                _ => return Vec::new(),
            }
        }
        let (Some(code), Some(at)) = (
            self.currency.get(view, trigger),
            self.delay.at(view, trigger),
        ) else {
            return Vec::new();
        };
        // Rounded once, as written; a draw that rounds to zero is written with no sign.
        let drawn = format!("{:.*}", self.places, delay_at(&knots, u));
        let Some(mut amount) = Dec::parse(&drawn) else {
            return Vec::new();
        };
        if let Some(shift) = self.shift.as_ref().and_then(|s| s.amount(view, trigger)) {
            amount = amount.add(&shift);
        }
        let fields = BTreeMap::from([
            ("amount".to_owned(), Value::Text(amount.to_string())),
            ("currency".to_owned(), Value::Text(code)),
        ]);
        vec![emit(&self.event, at, view, fields)]
    }
}
