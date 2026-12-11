//! The work-data rule (Build 7): a prompt takes the strictest rule of anything in it, and
//! text derived from work data inherits it.
//!
//! A record's rule comes from its source's settings, and a source the settings do not
//! name is treated as work data. A reply carries the label of the prompt that produced
//! it, and [`Content::derived`] carries that label into the next prompt.

use std::collections::BTreeSet;

use kernel::nouns::SourceId;
use serde::{Deserialize, Serialize};

use crate::settings::Settings;

/// Where text may be sent. Later rules are stricter.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Rule {
    /// Any endpoint in settings.
    #[default]
    Personal,
    /// Only an endpoint approved for work data.
    Work,
}

impl Rule {
    pub fn name(self) -> &'static str {
        match self {
            Rule::Personal => "personal",
            Rule::Work => "work",
        }
    }
}

/// The rule of a text, and the sources it came from. Stored beside text derived from a
/// reply, so the rule follows it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Label {
    rule: Rule,
    sources: BTreeSet<SourceId>,
}

impl Label {
    pub fn rule(&self) -> Rule {
        self.rule
    }

    pub fn sources(&self) -> &BTreeSet<SourceId> {
        &self.sources
    }

    /// The strictest rule of the two, and the sources of both.
    pub(crate) fn join(mut self, other: &Label) -> Label {
        self.rule = self.rule.max(other.rule);
        self.sources.extend(other.sources.iter().cloned());
        self
    }
}

/// Where a piece of content came from.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum From {
    /// You wrote it.
    You,
    /// A record from a source.
    Record { source: SourceId, record: String },
    /// A model wrote it from content with this label.
    Derived(Label),
}

/// One piece of text a prompt carries. It goes in the untrusted-content block, never in
/// the instructions.
#[derive(Clone, Debug, PartialEq)]
pub struct Content {
    pub(crate) from: From,
    pub(crate) text: String,
}

impl Content {
    /// Your own words: a situation you describe, an answer you gave.
    pub fn own(text: impl Into<String>) -> Content {
        Content {
            from: From::You,
            text: text.into(),
        }
    }

    /// The text of a record from a source. Its rule comes from the source's settings.
    pub fn record(source: SourceId, record: impl Into<String>, text: impl Into<String>) -> Content {
        Content {
            from: From::Record {
                source,
                record: record.into(),
            },
            text: text.into(),
        }
    }

    /// Text a model wrote, carrying the label of the reply it came from.
    pub fn derived(text: impl Into<String>, label: &Label) -> Content {
        Content {
            from: From::Derived(label.clone()),
            text: text.into(),
        }
    }

    pub(crate) fn label(&self, settings: &Settings) -> Label {
        match &self.from {
            From::You => Label::default(),
            From::Derived(label) => label.clone(),
            From::Record { source, .. } => Label {
                rule: rule_of(settings, source),
                sources: BTreeSet::from([source.clone()]),
            },
        }
    }
}

/// A source's rule: work unless its settings say it is not.
pub(crate) fn rule_of(settings: &Settings, source: &SourceId) -> Rule {
    match settings.sources.get(source) {
        Some(s) if !s.work => Rule::Personal,
        _ => Rule::Work,
    }
}
