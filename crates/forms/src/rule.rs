//! Rule forms: arithmetic, schedule, stock and flow. Code that is exact given its inputs;
//! they draw nothing from the generator.

use std::collections::BTreeMap;

use kernel::api::Behaviour;
use kernel::engine::{Declared, Rng, View};
use kernel::nouns::{Event, EventType, Time, Value};
use kernel::schema::{BehaviourDef, Grounding, Target};

use crate::decimal::Dec;
use crate::spec::{
    Args, Built, Currency, Governs, Kind, Operand, Param, React, Spec, UNITS, after, emit,
    governed_event,
};

// ---------------------------------------------------------------------------
// Arithmetic

/// Arithmetic: on its trigger, the variable it governs is combined with an amount, kept
/// between an optional floor and cap, and emitted as `field` on an `emit` event, after
/// an optional fixed delay in `unit`. A bound that is unknown does not bind. A level plus
/// what was added, up to a capacity; a balance less a payment.
///
/// With a `currency` it works on money: each amount is read exactly from its decimal
/// string, the result is written as one, and the event carries the currency's code as
/// its `currency` field. Nothing passes through a float.
pub static ARITHMETIC: Spec = Spec {
    form: "arithmetic",
    version: "1",
    grounding: Grounding::Rule,
    governs: Governs::Variable,
    params: &[
        Param::new("op", Kind::Word(&["add", "subtract", "multiply"])).required(),
        Param::new("amount", Kind::Operand).required().settable(),
        Param::new("floor", Kind::Operand),
        Param::new("cap", Kind::Operand),
        Param::new("emit", Kind::Event).required(),
        Param::new("field", Kind::Field).required(),
        Param::new("currency", Kind::Currency),
        Param::new("after", Kind::Time),
        Param::new("unit", Kind::Word(UNITS)),
    ],
    per_attribute: None,
    reads_governed: true,
};

struct Arithmetic {
    variable: String,
    op: String,
    amount: Operand,
    floor: Option<Operand>,
    cap: Option<Operand>,
    emit: EventType,
    field: String,
    currency: Option<Currency>,
    after: Option<Operand>,
    unit_seconds: f64,
}

pub(crate) fn arithmetic(
    def: &BehaviourDef,
    params: &BTreeMap<String, Value>,
) -> Result<Box<dyn Behaviour>, String> {
    ARITHMETIC.check(def, params)?;
    let a = Args(params);
    let Target::Variable(variable) = &def.governs else {
        unreachable!("checked")
    };
    Ok(Box::new(Built {
        declared: Declared::from_def(def),
        form: Arithmetic {
            variable: variable.clone(),
            op: a.text("op").expect("checked"),
            amount: a.operand("amount").expect("checked"),
            floor: a.operand("floor"),
            cap: a.operand("cap"),
            emit: EventType::new(a.text("emit").expect("checked")),
            field: a.text("field").expect("checked"),
            currency: a.currency("currency"),
            after: a.operand("after"),
            unit_seconds: a.unit_seconds(),
        },
    }))
}

impl Arithmetic {
    /// The same sum on money: exact, in the currency, or nothing if any amount or the
    /// currency is unknown.
    fn money(
        &self,
        currency: &Currency,
        view: &View,
        trigger: &Event,
    ) -> Option<Vec<(String, Value)>> {
        let code = currency.get(view, trigger)?;
        let base = Operand::Attribute(self.variable.clone()).amount(view, trigger)?;
        let amount = self.amount.amount(view, trigger)?;
        let mut result = match self.op.as_str() {
            "add" => base.add(&amount),
            "subtract" => base.sub(&amount),
            _ => base.mul(&amount),
        };
        let bound = |b: &Option<Operand>| -> Option<Dec> { b.as_ref()?.amount(view, trigger) };
        if let Some(cap) = bound(&self.cap).filter(|c| result > *c) {
            result = cap;
        }
        if let Some(floor) = bound(&self.floor).filter(|f| result < *f) {
            result = floor;
        }
        Some(vec![
            (self.field.clone(), Value::Text(result.to_string())),
            ("currency".to_owned(), Value::Text(code)),
        ])
    }
}

impl React for Arithmetic {
    fn react(&self, view: &View, trigger: &Event, _rng: &mut Rng) -> Vec<Event> {
        let wait = self
            .after
            .as_ref()
            .map_or(Some(0.0), |o| o.get(view, trigger))
            .filter(|w| *w >= 0.0);
        let Some(wait) = wait else {
            return Vec::new();
        };
        let at = after(trigger.at, wait, self.unit_seconds);
        if let Some(currency) = &self.currency {
            return match self.money(currency, view, trigger) {
                Some(fields) => vec![emit(&self.emit, at, view, fields.into_iter().collect())],
                None => Vec::new(),
            };
        }
        let (Some(base), Some(amount)) =
            (view.number(&self.variable), self.amount.get(view, trigger))
        else {
            return Vec::new();
        };
        let mut result = match self.op.as_str() {
            "add" => base + amount,
            "subtract" => base - amount,
            _ => base * amount,
        };
        if let Some(cap) = self.cap.as_ref().and_then(|c| c.get(view, trigger)) {
            result = result.min(cap);
        }
        if let Some(floor) = self.floor.as_ref().and_then(|f| f.get(view, trigger)) {
            result = result.max(floor);
        }
        let fields = BTreeMap::from([(self.field.clone(), Value::Number(result))]);
        vec![emit(&self.emit, at, view, fields)]
    }
}

// ---------------------------------------------------------------------------
// Schedule

/// Schedule: the event it governs happens a set time after its trigger. With
/// `working: true` the time is a whole number of working days, Monday to Friday, in UTC.
/// An invoice due 30 days after it is sent; a notice period.
pub static SCHEDULE: Spec = Spec {
    form: "schedule",
    version: "1",
    grounding: Grounding::Rule,
    governs: Governs::Event,
    params: &[
        Param::new("after", Kind::Time).required().settable(),
        Param::new("unit", Kind::Word(UNITS)).required(),
        Param::new("working", Kind::Flag),
    ],
    per_attribute: None,
    reads_governed: false,
};

struct Schedule {
    event: EventType,
    after: Operand,
    unit_seconds: f64,
    working: bool,
}

pub(crate) fn schedule(
    def: &BehaviourDef,
    params: &BTreeMap<String, Value>,
) -> Result<Box<dyn Behaviour>, String> {
    SCHEDULE.check(def, params)?;
    let a = Args(params);
    let working = a.flag("working");
    if working && a.text("unit").as_deref() != Some("days") {
        return Err("working time is counted in days".into());
    }
    Ok(Box::new(Built {
        declared: Declared::from_def(def),
        form: Schedule {
            event: governed_event(def),
            after: a.operand("after").expect("checked"),
            unit_seconds: a.unit_seconds(),
            working,
        },
    }))
}

impl React for Schedule {
    fn react(&self, view: &View, trigger: &Event, _rng: &mut Rng) -> Vec<Event> {
        let Some(amount) = self.after.get(view, trigger).filter(|a| *a >= 0.0) else {
            return Vec::new();
        };
        let at = if self.working {
            working_days_after(trigger.at, amount.round() as i64)
        } else {
            after(trigger.at, amount, self.unit_seconds)
        };
        vec![emit(&self.event, at, view, BTreeMap::new())]
    }
}

/// `days` working days after `at`, keeping the time of day. Saturday and Sunday, in UTC,
/// are not working days.
pub fn working_days_after(at: Time, days: i64) -> Time {
    let weekend = |t: Time| matches!(t.0.div_euclid(86_400).rem_euclid(7), 2 | 3); // 1970-01-01 was a Thursday
    let mut t = at;
    let mut left = days;
    while left > 0 {
        t = Time(t.0 + 86_400);
        if !weekend(t) {
            left -= 1;
        }
    }
    t
}

// ---------------------------------------------------------------------------
// Stock and flow

/// Stock and flow: from a stock and its inflow and outflow per `unit` of time, the event
/// it governs happens when the stock reaches the threshold (0 unless given). If the
/// stock is at the threshold, now; if the flows carry it away, or there is no net flow,
/// never. With `within`, a crossing later than that many units is left out: the flows
/// hold only that long, as a month's cash flow holds until the next statement. Stock
/// running out; cash reaching a floor.
pub static STOCK_FLOW: Spec = Spec {
    form: "stock_flow",
    version: "1",
    grounding: Grounding::Rule,
    governs: Governs::Event,
    params: &[
        Param::new("stock", Kind::Operand).required(),
        Param::new("inflow", Kind::Operand).settable(),
        Param::new("outflow", Kind::Operand).settable(),
        Param::new("threshold", Kind::Operand),
        Param::new("within", Kind::Time),
        Param::new("unit", Kind::Word(UNITS)).required(),
    ],
    per_attribute: None,
    reads_governed: false,
};

struct StockFlow {
    event: EventType,
    stock: Operand,
    inflow: Option<Operand>,
    outflow: Option<Operand>,
    threshold: Option<Operand>,
    within: Option<Operand>,
    unit_seconds: f64,
}

pub(crate) fn stock_flow(
    def: &BehaviourDef,
    params: &BTreeMap<String, Value>,
) -> Result<Box<dyn Behaviour>, String> {
    STOCK_FLOW.check(def, params)?;
    let a = Args(params);
    Ok(Box::new(Built {
        declared: Declared::from_def(def),
        form: StockFlow {
            event: governed_event(def),
            stock: a.operand("stock").expect("checked"),
            inflow: a.operand("inflow"),
            outflow: a.operand("outflow"),
            threshold: a.operand("threshold"),
            within: a.operand("within"),
            unit_seconds: a.unit_seconds(),
        },
    }))
}

impl React for StockFlow {
    fn react(&self, view: &View, trigger: &Event, _rng: &mut Rng) -> Vec<Event> {
        let get = |o: &Option<Operand>| o.as_ref().map_or(Some(0.0), |o| o.get(view, trigger));
        let (Some(stock), Some(inflow), Some(outflow), Some(threshold)) = (
            self.stock.get(view, trigger),
            get(&self.inflow),
            get(&self.outflow),
            get(&self.threshold),
        ) else {
            return Vec::new();
        };
        let (gap, net) = (threshold - stock, inflow - outflow);
        let wait = if gap == 0.0 {
            0.0
        } else if net != 0.0 && gap.signum() == net.signum() {
            gap / net
        } else {
            return Vec::new();
        };
        match self.within.as_ref().map(|w| w.get(view, trigger)) {
            Some(Some(w)) if wait <= w => {}
            Some(_) => return Vec::new(),
            None => {}
        }
        vec![emit(
            &self.event,
            after(trigger.at, wait, self.unit_seconds),
            view,
            BTreeMap::new(),
        )]
    }
}
