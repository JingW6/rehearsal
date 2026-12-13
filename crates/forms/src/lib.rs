//! The shipped forms (§03 "Form"; §05, crate `forms`). Each implements the kernel's
//! [`Behaviour`](kernel::api::Behaviour) and declares what it reads, what it can emit,
//! and which inputs a choice may set ([`Spec`]). A behaviour definition that does not
//! match its form's declaration does not build, so reading an attribute it did not list
//! in `reads` fails validation.
//!
//! - Rule: [`rule::ARITHMETIC`], [`rule::SCHEDULE`], [`rule::STOCK_FLOW`].
//! - Fitted: [`fitted::BASE_RATE`], [`fitted::TIMING`], [`fitted::REGRESSION`],
//!   [`fitted::AMOUNT`].
//! - Assumed: [`assumed::STATED_RANGE`].
//! - Voice: [`voice::VOICE`], which needs a model. It is not among [`shipped`] or
//!   [`all`]: a run set adds it with [`voice::forms`] and opens a channel to the model.
//!
//! A number a form reads may be written as a number, as the name of an attribute of the
//! behaviour's own kind, or as `trigger.<field>`, a field of the event it reacts to. An
//! attribute that is unknown at the time, or a field the trigger lacks, leaves the
//! behaviour silent: it emits nothing rather than guess. All randomness comes from the
//! run's seeded generator, so the same seed gives the same events.
//!
//! Money is written as decimal strings, such as `-1234.50`, never as floats: arithmetic
//! with a `currency` and the amount form read and write amounts exactly.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;

use kernel::engine::{FormMaker, Forms};
use kernel::nouns::Value;
use kernel::schema::BehaviourDef;

pub mod assumed;
mod decimal;
pub mod fitted;
pub mod rule;
mod spec;
pub mod voice;

pub use spec::{Declaration, Spec};

/// Every shipped form with the function that builds it.
pub fn shipped() -> [(&'static Spec, FormMaker); 8] {
    [
        (&rule::ARITHMETIC, rule::arithmetic),
        (&rule::SCHEDULE, rule::schedule),
        (&rule::STOCK_FLOW, rule::stock_flow),
        (&fitted::BASE_RATE, fitted::base_rate),
        (&fitted::TIMING, fitted::timing),
        (&fitted::REGRESSION, fitted::regression),
        (&fitted::AMOUNT, fitted::amount),
        (&assumed::STATED_RANGE, assumed::stated_range),
    ]
}

/// The shipped forms, by name, for the engine to build behaviours from.
pub fn all() -> Forms {
    let mut forms = Forms::new();
    for (spec, maker) in shipped() {
        forms.add(spec.form, maker);
    }
    forms
}

/// What the named form would do with a definition: what it reads, emits and lets a
/// choice set, or why the definition does not fit it.
pub fn declaration(
    def: &BehaviourDef,
    params: &BTreeMap<String, Value>,
) -> Result<Declaration, String> {
    let (spec, _) = shipped()
        .into_iter()
        .find(|(s, _)| s.form == def.form)
        .ok_or_else(|| format!("form `{}` is not shipped", def.form))?;
    spec.check(def, params)
}
