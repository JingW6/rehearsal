//! What the gateway reads from `settings.toml` (Builds 11, 12): the endpoints, which model
//! each tier maps to on each, what each model costs, the endpoint for each source, the
//! budget and how often a bulk call is checked. Package 1.4 reads the file; these are the
//! gateway's keys in it.

use std::collections::BTreeMap;
use std::fmt;

use kernel::nouns::SourceId;
use serde::{Deserialize, Serialize};

/// The gateway's settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// Every endpoint, by name.
    pub endpoints: BTreeMap<String, EndpointSettings>,
    /// The endpoint and the rule of each source. A source not named here is treated as
    /// work data.
    #[serde(default)]
    pub sources: BTreeMap<SourceId, SourceSettings>,
    /// The endpoint for personal data, when its source names none.
    pub personal: String,
    /// The endpoint for work data, when its source names none. Unset: the first endpoint
    /// approved for work, by name.
    #[serde(default)]
    pub work: Option<String>,
    /// The most the model calls may cost, in dollars, over the life of the data folder.
    pub budget: f64,
    /// Check one bulk call in this many against the strong tier. Unset: no checks.
    #[serde(default)]
    pub check_every: Option<u64>,
}

/// How an endpoint is spoken to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Dialect {
    /// A model server on your machine or network that speaks chat completions
    /// (`/v1/chat/completions`), as llama.cpp, Ollama, LM Studio and vLLM do.
    Local,
    /// Anthropic's Messages API (`/v1/messages`), with its batch API.
    Hosted,
}

/// How strong a model a prompt needs. Settings map each tier to a model on each endpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    /// For bulk runs: persona replies in a run set, extraction.
    Small,
    Mid,
    /// What a small model is checked against, and work that needs judgement.
    Strong,
}

impl Tier {
    pub fn name(self) -> &'static str {
        match self {
            Tier::Small => "small",
            Tier::Mid => "mid",
            Tier::Strong => "strong",
        }
    }
}

/// A model's price, in dollars per million tokens.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Price {
    pub input: f64,
    pub output: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EndpointSettings {
    pub dialect: Dialect,
    /// The base address, such as `https://api.anthropic.com` or `http://127.0.0.1:8080`.
    pub url: String,
    /// The environment variable that holds the key. The key itself is never written in
    /// settings.
    #[serde(default)]
    pub key_env: Option<String>,
    /// Work data may go here: a model on your machine, or an endpoint your employer has
    /// approved. A loopback address is not enough on its own, since it can be a proxy to
    /// an outside service, so this is always said in settings.
    #[serde(default)]
    pub approved_for_work: bool,
    /// The model for each tier on this endpoint.
    pub models: BTreeMap<Tier, String>,
    /// What each model costs. A call to a model with no price is refused; a local model
    /// is priced at zero.
    #[serde(default)]
    pub prices: BTreeMap<String, Price>,
    /// Set when the endpoint's batch API is used for backtests: the share of the usual
    /// price a batch call costs, in percent.
    #[serde(default)]
    pub batch_percent: Option<u32>,
    /// How often a batch is polled until it ends, in milliseconds.
    #[serde(default = "default_poll")]
    pub batch_poll_ms: u64,
    /// How long one call may take, in seconds.
    #[serde(default = "default_timeout")]
    pub timeout_secs: u64,
}

fn default_poll() -> u64 {
    30_000
}

fn default_timeout() -> u64 {
    600
}

/// The rule of one source and where its text goes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceSettings {
    /// Work mail, chat or documents: sent only to an endpoint approved for work.
    #[serde(default)]
    pub work: bool,
    /// The endpoint for this source's text. Unset: the default for its rule.
    #[serde(default)]
    pub endpoint: Option<String>,
}

impl Settings {
    /// What is wrong with these settings, if anything.
    pub(crate) fn problems(&self) -> Vec<String> {
        let mut found = Vec::new();
        let approved = |name: &str| self.endpoints.get(name).map(|e| e.approved_for_work);
        if approved(&self.personal).is_none() {
            found.push(format!("`personal` names no endpoint: {}", self.personal));
        }
        if let Some(work) = &self.work {
            match approved(work) {
                None => found.push(format!("`work` names no endpoint: {work}")),
                Some(false) => found.push(format!(
                    "`work` names {work}, which is not approved for work data"
                )),
                Some(true) => {}
            }
        }
        for (source, s) in &self.sources {
            let Some(name) = &s.endpoint else { continue };
            match approved(name) {
                None => found.push(format!("source {source} names no endpoint: {name}")),
                Some(false) if s.work => found.push(format!(
                    "work source {source} names {name}, which is not approved for work data"
                )),
                _ => {}
            }
        }
        if !(self.budget.is_finite() && self.budget >= 0.0) {
            found.push("`budget` is a number of dollars, zero or more".into());
        }
        if self.check_every == Some(0) {
            found.push("`check_every` is one or more".into());
        }
        for (name, e) in &self.endpoints {
            for (model, p) in &e.prices {
                if !(p.input.is_finite()
                    && p.output.is_finite()
                    && p.input >= 0.0
                    && p.output >= 0.0)
                {
                    found.push(format!(
                        "endpoint {name}: the price of {model} is not a price"
                    ));
                }
            }
            if let Some(percent) = e.batch_percent
                && !(1..=100).contains(&percent)
            {
                found.push(format!("endpoint {name}: `batch_percent` is from 1 to 100"));
            }
        }
        found
    }
}

/// An amount of money, in millionths of a dollar. Integers, so a sum never drifts.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct Money(pub u64);

impl Money {
    pub const ZERO: Money = Money(0);

    pub fn from_dollars(dollars: f64) -> Money {
        Money((dollars * 1e6).round().max(0.0) as u64)
    }

    pub fn dollars(self) -> f64 {
        self.0 as f64 / 1e6
    }

    /// What `tokens` cost at `per_mtok` dollars a million, at `percent` of the price,
    /// rounded up to the next millionth of a dollar.
    pub(crate) fn of(tokens: u64, per_mtok: f64, percent: u32) -> Money {
        // Dollars per million tokens is millionths of a dollar per token.
        Money((tokens as f64 * per_mtok * f64::from(percent) / 100.0).ceil() as u64)
    }

    pub(crate) fn plus(self, other: Money) -> Money {
        Money(self.0.saturating_add(other.0))
    }

    pub(crate) fn minus(self, other: Money) -> Money {
        Money(self.0.saturating_sub(other.0))
    }
}

impl fmt::Display for Money {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "${}.{:06}", self.0 / 1_000_000, self.0 % 1_000_000)
    }
}
