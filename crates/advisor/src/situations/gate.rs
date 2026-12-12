//! Ranking and the recommendation gate (Builds 7 to 10; design §02 "A pick only when it
//! is earned", §08 "Recommendations and delivery", §15 "Reading causes off history").
//!
//! The run set of package 4.1 ranks the choices on the situation's weights and says
//! what would flip the lead. From it, the gate decides what is shown:
//!
//! - **Held back**: no scored record under this set-up, or the weakest input is assumed
//!   and flipping it changes the lead.
//! - **No pick**: a scored record exists, and the choices' 80% intervals overlap, or the
//!   record is under 30 scored forecasts or does not beat its baselines, or doubling one
//!   weight changes the lead, or behavioural predictions about a person in it may not be
//!   shown (package 3.5).
//! - **Recommended**: 30 or more scored forecasts under this set-up that beat their
//!   baselines; the leading choice's interval clear of every other's, so its gap is clear
//!   of zero at 80%; and the lead survives doubling any one weight.
//!
//! A gap between two choices is labelled untested until choices of both types have a
//! settled record of their own: the gap is read off history that was not an experiment.

use std::collections::BTreeSet;

use kernel::nouns::ChoiceTemplateId;
use scoring::ledger::TrackRecord;
use serde::{Deserialize, Serialize};

use crate::runs::Shown;

/// Scored forecasts under the set-up that a pick needs.
pub const RECORD: usize = 30;

/// What is shown of the choices.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "shown", rename_all = "snake_case")]
pub enum Verdict {
    Recommended {
        choice: ChoiceTemplateId,
        why: String,
    },
    NoPick {
        why: String,
    },
    HeldBack {
        why: String,
    },
}

impl Verdict {
    pub fn name(&self) -> &'static str {
        match self {
            Verdict::Recommended { .. } => "recommended",
            Verdict::NoPick { .. } => "no_pick",
            Verdict::HeldBack { .. } => "held_back",
        }
    }

    pub fn why(&self) -> &str {
        match self {
            Verdict::Recommended { why, .. }
            | Verdict::NoPick { why }
            | Verdict::HeldBack { why } => why,
        }
    }

    pub fn pick(&self) -> Option<&ChoiceTemplateId> {
        match self {
            Verdict::Recommended { choice, .. } => Some(choice),
            _ => None,
        }
    }
}

/// The record under the lead question's set-up.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Record {
    pub setup: String,
    /// Live forecasts scored under it.
    pub scored: usize,
    /// Scored forecasts that carry all three baselines.
    pub compared: usize,
    pub beats_baselines: bool,
}

impl Record {
    pub fn of(setup: &str, t: Option<&TrackRecord>) -> Record {
        match t {
            Some(t) => Record {
                setup: setup.to_owned(),
                scored: t.scored,
                compared: t.compared,
                beats_baselines: t.beats_baselines,
            },
            None => Record {
                setup: setup.to_owned(),
                ..Record::default()
            },
        }
    }
}

/// Decide what is shown. `withheld` says why behavioural predictions about a person in
/// the situation may not be shown, if they may not.
pub fn verdict(shown: &Shown, record: &Record, withheld: Option<&str>) -> Verdict {
    if record.scored == 0 {
        return Verdict::HeldBack {
            why: "no scored record under this set-up yet".into(),
        };
    }
    let s = &shown.sensitivity;
    if let Some(w) = &s.weakest {
        for (end, flip) in [("low", &s.low), ("high", &s.high)] {
            if let Some(f) = flip
                && f.flips
            {
                return Verdict::HeldBack {
                    why: format!(
                        "the weakest input, {} of {}, is assumed, and at the {end} end of its \
                         range ({}) {} would lead instead",
                        w.param,
                        w.behaviour,
                        f.value,
                        f.leader.as_ref().map_or("no choice", |c| c.as_str())
                    ),
                };
            }
        }
    }
    if let Some(why) = withheld {
        return Verdict::NoPick {
            why: format!("behavioural predictions may not be shown: {why}"),
        };
    }
    let Some(leader) = &shown.leader else {
        return Verdict::NoPick {
            why: "no run has ended yet".into(),
        };
    };
    let Some(lead) = shown.choices.iter().find(|c| c.choice == *leader) else {
        return Verdict::NoPick {
            why: "the leading choice was not played".into(),
        };
    };
    let overlap = shown
        .choices
        .iter()
        .filter(|c| c.choice != *leader)
        .any(|c| c.lead.high >= lead.lead.low);
    if overlap {
        return Verdict::NoPick {
            why: "the choices' 80% intervals overlap".into(),
        };
    }
    if record.compared < RECORD || !record.beats_baselines {
        return Verdict::NoPick {
            why: if record.compared < RECORD {
                format!(
                    "{} scored forecasts under this set-up; a pick needs {RECORD} that beat \
                     their baselines",
                    record.compared
                )
            } else {
                format!(
                    "the {} scored forecasts under this set-up do not beat their baselines",
                    record.compared
                )
            },
        };
    }
    if !s.survives_weights {
        let flips = s
            .weights
            .iter()
            .find(|w| w.flips)
            .map_or_else(|| "one weight".to_owned(), |w| w.weight.clone());
        return Verdict::NoPick {
            why: format!("doubling the weight on {flips} changes the lead"),
        };
    }
    Verdict::Recommended {
        choice: leader.clone(),
        why: format!(
            "{} scored forecasts under this set-up beat their baselines, its interval is \
             clear of the others', and the lead survives doubling any one weight",
            record.compared
        ),
    }
}

/// What change would flip the lead, in one line.
pub fn sensitivity(shown: &Shown) -> String {
    let s = &shown.sensitivity;
    let mut lines = Vec::new();
    for w in s.weights.iter().filter(|w| w.flips) {
        lines.push(format!(
            "doubling the weight on {} puts {} in the lead",
            w.weight,
            w.leader.as_ref().map_or("no choice", |c| c.as_str())
        ));
    }
    if let Some(w) = &s.weakest {
        for f in [&s.low, &s.high].into_iter().flatten().filter(|f| f.flips) {
            lines.push(format!(
                "if {} of {} were {} instead of {}, {} would lead",
                w.param,
                w.behaviour,
                f.value,
                w.best,
                f.leader.as_ref().map_or("no choice", |c| c.as_str())
            ));
        }
    }
    if lines.is_empty() {
        return match &s.weakest {
            Some(w) => format!(
                "nothing tried changes the lead: no doubled weight, and neither end of the \
                 range of {} of {}",
                w.param, w.behaviour
            ),
            None => "nothing tried changes the lead: no doubled weight".into(),
        };
    }
    lines.join("; ")
}

/// The gap between the leading choice and another.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Gap {
    pub lead: ChoiceTemplateId,
    pub other: ChoiceTemplateId,
    /// The lead share's difference, as shown.
    pub gap: f64,
    pub untested: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

/// The gaps between the leading choice and each other, each labelled untested unless
/// choices of both types have a settled record of their own.
pub fn gaps(shown: &Shown, settled: &BTreeSet<ChoiceTemplateId>) -> Vec<Gap> {
    let Some(leader) = &shown.leader else {
        return Vec::new();
    };
    let Some(lead) = shown.choices.iter().find(|c| c.choice == *leader) else {
        return Vec::new();
    };
    shown
        .choices
        .iter()
        .filter(|c| c.choice != *leader)
        .map(|c| {
            let missing: Vec<&ChoiceTemplateId> = [leader, &c.choice]
                .into_iter()
                .filter(|t| !settled.contains(*t))
                .collect();
            Gap {
                lead: leader.clone(),
                other: c.choice.clone(),
                gap: lead.lead.share - c.lead.share,
                untested: !missing.is_empty(),
                why: (!missing.is_empty()).then(|| {
                    format!(
                        "untested: no settled record yet for choices of type {}; read the \
                         order, not the size",
                        missing
                            .iter()
                            .map(|t| t.as_str())
                            .collect::<Vec<_>>()
                            .join(" or ")
                    )
                }),
            }
        })
        .collect()
}
