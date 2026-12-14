//! The model gateway (design §05, package 1.3): every model call goes through here, so
//! cost, replay and the work-data rule are enforced in one place.
//!
//! A call names a registered prompt, the content it carries and a seed. The gateway:
//!
//! 1. refuses a call that names tools; a persona or extraction call never carries any
//!    (Build 9);
//! 2. takes the strictest rule of the content, routes the prompt to the endpoint its
//!    sources name or the default for its rule, and refuses work data for an endpoint
//!    not approved for it (Builds 7, 12; [`rules`](Rule));
//! 3. writes the prompt at its pinned version with the content marked as untrusted, apart
//!    from the instructions, and the model its tier maps to on that endpoint (Builds 2,
//!    10, 11; [`Registry`]);
//! 4. answers from the cache when a response is stored under the key of model, prompt
//!    version, input and seed (Build 4);
//! 5. otherwise reserves the most the call can cost, calls the endpoint over HTTP, and
//!    settles the budget at what the reply used (Builds 1, 5; [`HttpEndpoint`]);
//! 6. counts a reply as failed unless it finished and is JSON that meets the output
//!    type's schema; it never repairs one, and stores only a good reply, under the first
//!    stored response if another came first (Builds 3, 4);
//! 7. tries a failed call once more on the same seed, then reports it failed (Build 8);
//! 8. logs every attempt, hit, replay and refusal, without its text (Build 6).
//!
//! [`Gateway::replay`] reads the cache only and never reaches an endpoint.
//! [`Gateway::batch`] sends backtest calls as one batch where the endpoint offers one.
//! A bulk call on the small tier is checked against the strong tier on a sample.
//!
//! The gateway is library code. It keeps its tables in the data folder's database
//! through the store, and reaches an endpoint through the kernel's model port
//! ([`Port`] for any port, [`HttpEndpoint`] for HTTP).

#![forbid(unsafe_code)]

mod budget;
mod endpoint;
mod prompts;
mod rules;
mod settings;
mod tables;

pub use endpoint::{ANTHROPIC_VERSION, Answered, Endpoint, HttpEndpoint, NoReply, Port, Usage};
pub use prompts::{Kind, Prompt, Registry, RegistryError};
pub use rules::{Content, Label, Rule};
pub use settings::{Dialect, EndpointSettings, Money, Price, Settings, SourceSettings, Tier};
pub use tables::{CheckRow, LogRow};

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use kernel::api::{Call, Reply, StoreError};
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde_json::Value;
use store::Db;

use budget::Budget;
use tables::Entry;

/// The finish reasons that mean a reply is whole, in the hosted and the local dialect.
/// Any other (cut off at the token limit, refused, a tool call) is a failed call.
const COMPLETE: &[&str] = &["end_turn", "stop"];

/// Input tokens a prompt may use beyond one per byte of its text: the framing of its
/// messages. One token covers at least one byte, so this bounds what a prompt can cost.
const FRAMING: u64 = 64;

// ---------------------------------------------------------------------------
// Requests and answers

/// One model call, as a caller asks for it.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    /// The registered prompt, by name. Its pinned version is used.
    pub prompt: String,
    pub content: Vec<Content>,
    /// The run's seed. Variety comes from the seed, never from temperature.
    pub seed: u64,
    /// Tools the caller asks the model to have. Every call that names one is refused.
    pub tools: Vec<String>,
    /// An endpoint by name, in place of the one the content's sources choose.
    pub endpoint: Option<String>,
}

impl Request {
    pub fn new(prompt: impl Into<String>, seed: u64) -> Request {
        Request {
            prompt: prompt.into(),
            content: Vec::new(),
            seed,
            tools: Vec::new(),
            endpoint: None,
        }
    }

    pub fn with(mut self, content: Content) -> Request {
        self.content.push(content);
        self
    }

    pub fn tool(mut self, name: impl Into<String>) -> Request {
        self.tools.push(name.into());
        self
    }

    pub fn on(mut self, endpoint: impl Into<String>) -> Request {
        self.endpoint = Some(endpoint.into());
        self
    }
}

/// Why one attempt of a call failed. None of these hold prompt or reply text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// No reply came.
    Transport(String),
    /// The reply did not finish: its finish reason.
    Unfinished(String),
    /// The reply is not one JSON value.
    NotJson(String),
    /// The reply does not meet the output schema: where, and which rule.
    Schema(Vec<String>),
    /// The reply meets the schema and still does not fit the output type.
    Shape(String),
    /// A replay found no stored response: the call failed, or never ran.
    NotCached,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Failure::Transport(why) => write!(f, "no reply: {why}"),
            Failure::Unfinished(reason) => write!(f, "the reply did not finish: {reason}"),
            Failure::NotJson(why) => write!(f, "the reply is not JSON: {why}"),
            Failure::Schema(errors) => {
                write!(
                    f,
                    "the reply does not meet its schema: {}",
                    errors.join("; ")
                )
            }
            // The type's own message can quote the reply, so it is not written out.
            Failure::Shape(_) => f.write_str("the reply does not fit the output type"),
            Failure::NotCached => f.write_str("no response is stored for this call"),
        }
    }
}

/// What a call came to.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome<T> {
    Value(T),
    /// Every attempt failed: why, in order. A run counts it in a visible "failed" share.
    Failed(Vec<Failure>),
}

/// A call's outcome, and where it went.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer<T> {
    pub outcome: Outcome<T>,
    /// The prompt's rule and sources. Text derived from the reply carries it on
    /// ([`Content::derived`]).
    pub label: Label,
    /// The cache key: model, prompt version, input and seed.
    pub key: String,
    pub endpoint: String,
    pub model: String,
    /// Read from the cache, with no call.
    pub cached: bool,
}

/// Why a call was not made. Nothing was sent.
#[derive(Clone, Debug, PartialEq)]
pub enum Refusal {
    /// No version of this prompt is pinned.
    Prompt(String),
    /// The call names tools.
    Tools {
        prompt: String,
        kind: Kind,
        tools: Vec<String>,
    },
    /// There is no endpoint to send it to.
    NoEndpoint(String),
    /// The prompt holds work data and the endpoint is not approved for it.
    NotApproved {
        endpoint: String,
        rule: Rule,
    },
    /// The endpoint maps no model to the prompt's tier.
    NoModel {
        endpoint: String,
        tier: Tier,
    },
    /// The model has no price, so its cost cannot be reserved.
    NoPrice {
        endpoint: String,
        model: String,
    },
    /// What the call may cost is more than is left. A job pauses as "needs budget".
    NeedsBudget {
        needed: Money,
        left: Money,
    },
    /// The output type's schema does not compile.
    Schema(String),
    Store(StoreError),
}

impl Refusal {
    fn short(&self) -> &'static str {
        match self {
            Refusal::Prompt(_) => "prompt",
            Refusal::Tools { .. } => "tools",
            Refusal::NoEndpoint(_) => "no endpoint",
            Refusal::NotApproved { .. } => "not approved",
            Refusal::NoModel { .. } => "no model",
            Refusal::NoPrice { .. } => "no price",
            Refusal::NeedsBudget { .. } => "budget",
            Refusal::Schema(_) => "schema",
            Refusal::Store(_) => "store",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::Prompt(why) => f.write_str(why),
            Refusal::Tools {
                prompt,
                kind,
                tools,
            } => {
                let rule = match kind {
                    Kind::Persona | Kind::Extraction => {
                        "a persona or extraction call carries no tools"
                    }
                    _ => "the model port carries no tools",
                };
                write!(f, "{prompt} names tools ({}): {rule}", tools.join(", "))
            }
            Refusal::NoEndpoint(why) => f.write_str(why),
            Refusal::NotApproved { endpoint, rule } => write!(
                f,
                "the prompt holds {} data, and {endpoint} is not approved for it",
                rule.name()
            ),
            Refusal::NoModel { endpoint, tier } => {
                write!(f, "{endpoint} maps no model to the {} tier", tier.name())
            }
            Refusal::NoPrice { endpoint, model } => write!(
                f,
                "{model} on {endpoint} has no price in settings, so its cost cannot be reserved"
            ),
            Refusal::NeedsBudget { needed, left } => write!(
                f,
                "needs budget: the call may cost {needed} and {left} is left; raise the budget \
                 in settings.toml"
            ),
            Refusal::Schema(why) => write!(f, "the output schema does not compile: {why}"),
            Refusal::Store(e) => write!(f, "store: {e}"),
        }
    }
}

impl std::error::Error for Refusal {}

/// Why the gateway did not open.
#[derive(Clone, Debug, PartialEq)]
pub enum GatewayError {
    Settings(Vec<String>),
    Endpoint { name: String, why: String },
    Store(StoreError),
}

impl fmt::Display for GatewayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GatewayError::Settings(found) => write!(f, "settings: {}", found.join("; ")),
            GatewayError::Endpoint { name, why } => write!(f, "endpoint {name}: {why}"),
            GatewayError::Store(e) => write!(f, "store: {e}"),
        }
    }
}

impl std::error::Error for GatewayError {}

impl From<StoreError> for GatewayError {
    fn from(e: StoreError) -> Self {
        GatewayError::Store(e)
    }
}

// ---------------------------------------------------------------------------
// The gateway

/// The one door to a model, for one data folder.
pub struct Gateway {
    db: Arc<Db>,
    settings: Settings,
    registry: Registry,
    endpoints: BTreeMap<String, Arc<dyn Endpoint>>,
    budget: Budget,
    #[cfg(feature = "first-wording")]
    wording: Wording,
}

/// A call made ready: everything but the sending.
struct Plan {
    prompt: Prompt,
    /// The tier the model was chosen for: the prompt's, or the strong tier for a check.
    tier: Tier,
    label: Label,
    endpoint: String,
    model: String,
    price: Price,
    batch_percent: u32,
    call: Call,
    key: String,
    validator: Arc<jsonschema::Validator>,
    fits: fn(&str) -> Result<(), String>,
}

/// What the cache and the budget said before a call.
enum Begun {
    Hit(String),
    Held(Hold),
}

/// A call cleared to go: what was set aside for it, the most it may cost, and at what
/// share of the price.
#[derive(Clone, Copy)]
struct Hold {
    reserved: Money,
    most: Money,
    percent: u32,
    batch: bool,
}

/// A call once it has run: the text it used, or why every attempt failed.
struct Done {
    text: Option<String>,
    failures: Vec<Failure>,
    cached: bool,
}

impl Gateway {
    /// Open the gateway on a data folder, with an HTTP endpoint for each endpoint in
    /// settings.
    pub fn open(
        db: Arc<Db>,
        settings: Settings,
        registry: Registry,
    ) -> Result<Gateway, GatewayError> {
        let mut endpoints: BTreeMap<String, Arc<dyn Endpoint>> = BTreeMap::new();
        for (name, e) in &settings.endpoints {
            let http = HttpEndpoint::new(e).map_err(|why| GatewayError::Endpoint {
                name: name.clone(),
                why,
            })?;
            endpoints.insert(name.clone(), Arc::new(http));
        }
        Gateway::with_endpoints(db, settings, registry, endpoints)
    }

    /// Open the gateway with the endpoints given, one for each endpoint in settings.
    pub fn with_endpoints(
        db: Arc<Db>,
        settings: Settings,
        registry: Registry,
        endpoints: BTreeMap<String, Arc<dyn Endpoint>>,
    ) -> Result<Gateway, GatewayError> {
        let problems = settings.problems();
        if !problems.is_empty() {
            return Err(GatewayError::Settings(problems));
        }
        if let Some(name) = settings
            .endpoints
            .keys()
            .find(|n| !endpoints.contains_key(*n))
        {
            return Err(GatewayError::Endpoint {
                name: name.clone(),
                why: "no endpoint was given for it".into(),
            });
        }
        tables::create(&db)?;
        let spent = tables::spent(&db)?;
        Ok(Gateway {
            budget: Budget::new(Money::from_dollars(settings.budget), spent),
            db,
            settings,
            registry,
            endpoints,
            #[cfg(feature = "first-wording")]
            wording: Wording::default(),
        })
    }

    pub fn registry(&self) -> &Registry {
        &self.registry
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// One call, typed: the reply must be JSON that meets `T`'s schema.
    pub fn call<T: JsonSchema + DeserializeOwned>(
        &self,
        request: &Request,
    ) -> Result<Answer<T>, Refusal> {
        self.calls(std::slice::from_ref(request), false)
            .pop()
            .expect("one answer for one request")
    }

    /// Several calls, for a backtest: sent as one batch where the endpoint offers one,
    /// at its batch price. A retry goes on its own. Answers come in the requests' order.
    pub fn batch<T: JsonSchema + DeserializeOwned>(
        &self,
        requests: &[Request],
    ) -> Vec<Result<Answer<T>, Refusal>> {
        self.calls(requests, true)
    }

    /// A call as a finished run made it, read from the cache. Never reaches an endpoint
    /// and spends nothing. A call with no stored response failed when the run made it.
    pub fn replay<T: JsonSchema + DeserializeOwned>(
        &self,
        request: &Request,
    ) -> Result<Answer<T>, Refusal> {
        let plan = self.plan::<T>(request, &schema_of::<T>(), None)?;
        let found = tables::cached(&self.db, &plan.key).map_err(Refusal::Store)?;
        let outcome = if found.is_some() {
            "replayed"
        } else {
            "replay missed"
        };
        self.write(&self.row(&plan, 1, false, outcome))?;
        let done = match found {
            Some(text) => Done {
                text: Some(text),
                failures: Vec::new(),
                cached: true,
            },
            None => Done {
                text: None,
                failures: vec![Failure::NotCached],
                cached: false,
            },
        };
        Ok(answer(&plan, done))
    }

    /// Read an already authorized response without sending a request or
    /// appending a replay entry on every screen refresh.
    pub fn lookup<T: JsonSchema + DeserializeOwned>(
        &self,
        request: &Request,
    ) -> Result<Option<T>, Refusal> {
        let plan = self.plan::<T>(request, &schema_of::<T>(), None)?;
        Ok(self
            .cached(&plan.key)
            .map_err(Refusal::Store)?
            .and_then(|text| serde_json::from_str(&text).ok()))
    }

    /// The response stored under a key, if any.
    pub fn cached(&self, key: &str) -> Result<Option<String>, StoreError> {
        tables::cached(&self.db, key)
    }

    /// The call log, oldest first.
    pub fn log(&self) -> Result<Vec<LogRow>, StoreError> {
        tables::read_log(&self.db)
    }

    /// The checks of bulk calls against the strong tier, oldest first.
    pub fn checks(&self) -> Result<Vec<CheckRow>, StoreError> {
        tables::read_checks(&self.db)
    }

    /// Spent, and set aside for calls in flight.
    pub fn committed(&self) -> Money {
        self.budget.committed()
    }

    /// What is left of the budget.
    pub fn left(&self) -> Money {
        self.budget.left()
    }

    fn calls<T: JsonSchema + DeserializeOwned>(
        &self,
        requests: &[Request],
        batch: bool,
    ) -> Vec<Result<Answer<T>, Refusal>> {
        let schema = schema_of::<T>();
        let planned: Vec<Result<Plan, Refusal>> = requests
            .iter()
            .map(|r| self.plan::<T>(r, &schema, None))
            .collect();
        let mut answers: Vec<Option<Result<Answer<T>, Refusal>>> = Vec::new();
        let mut plans = Vec::new();
        let mut asked = Vec::new();
        for (request, p) in requests.iter().zip(planned) {
            match p {
                Ok(plan) => {
                    answers.push(None);
                    plans.push(plan);
                    asked.push(request);
                }
                Err(refusal) => answers.push(Some(Err(refusal))),
            }
        }
        let done = self.run(&plans, batch);
        self.check_sample::<T>(&asked, &plans, &done, &schema, batch);
        let mut done = plans.iter().zip(done);
        answers
            .into_iter()
            .map(|a| {
                a.unwrap_or_else(|| {
                    let (plan, d) = done.next().expect("an outcome for each plan");
                    d.map(|d| answer(plan, d))
                })
            })
            .collect()
    }

    /// Make a call ready, or refuse it. A refusal after the prompt is found is logged.
    fn plan<T: DeserializeOwned>(
        &self,
        request: &Request,
        schema: &Value,
        tier: Option<Tier>,
    ) -> Result<Plan, Refusal> {
        let prompt = self
            .registry
            .pinned(&request.prompt)
            .ok_or_else(|| {
                Refusal::Prompt(format!(
                    "no version of the prompt `{}` is pinned",
                    request.prompt
                ))
            })?
            .clone();
        let label = request
            .content
            .iter()
            .fold(Label::default(), |l, c| l.join(&c.label(&self.settings)));
        let tier = tier.unwrap_or(prompt.tier);
        let refuse = |refusal: Refusal, endpoint: Option<&str>| {
            self.refused(&prompt, tier, &label, request.seed, endpoint, refusal)
        };
        if !request.tools.is_empty() {
            return Err(refuse(
                Refusal::Tools {
                    prompt: prompt.id(),
                    kind: prompt.kind,
                    tools: request.tools.clone(),
                },
                None,
            ));
        }
        let endpoint = self
            .route(&label, request.endpoint.as_deref())
            .map_err(|r| refuse(r, None))?;
        let on = &self.settings.endpoints[&endpoint];
        let Some(model) = on.models.get(&tier) else {
            return Err(refuse(
                Refusal::NoModel {
                    endpoint: endpoint.clone(),
                    tier,
                },
                Some(&endpoint),
            ));
        };
        let Some(price) = on.prices.get(model) else {
            return Err(refuse(
                Refusal::NoPrice {
                    endpoint: endpoint.clone(),
                    model: model.clone(),
                },
                Some(&endpoint),
            ));
        };
        let validator = jsonschema::validator_for(schema)
            .map_err(|e| refuse(Refusal::Schema(e.to_string()), Some(&endpoint)))?;
        let schema = schema.to_string();
        let call = Call {
            model: model.clone(),
            prompt_set: prompt.id(),
            prompt: prompts::render(&prompt, &schema, &request.content),
            seed: request.seed,
            schema: Some(schema),
        };
        Ok(Plan {
            key: kernel::ledger::digest(&call),
            model: model.clone(),
            price: *price,
            batch_percent: on.batch_percent.unwrap_or(100),
            tier,
            endpoint,
            label,
            prompt,
            call,
            validator: Arc::new(validator),
            fits: fits::<T>,
        })
    }

    /// Where a prompt with this label goes: the endpoint asked for; else the one its
    /// strictest sources name; else the default for its rule. Work data goes only to an
    /// endpoint approved for it.
    fn route(&self, label: &Label, asked: Option<&str>) -> Result<String, Refusal> {
        let chosen = match asked {
            Some(name) => name.to_owned(),
            None => {
                let named: std::collections::BTreeSet<&String> = label
                    .sources()
                    .iter()
                    .filter(|s| rules::rule_of(&self.settings, s) == label.rule())
                    .filter_map(|s| self.settings.sources.get(s)?.endpoint.as_ref())
                    .collect();
                match (named.len(), label.rule()) {
                    (1, _) => (*named.first().unwrap()).clone(),
                    (_, Rule::Personal) => self.settings.personal.clone(),
                    (_, Rule::Work) => self
                        .settings
                        .work
                        .clone()
                        .or_else(|| {
                            self.settings
                                .endpoints
                                .iter()
                                .find(|(_, e)| e.approved_for_work)
                                .map(|(n, _)| n.clone())
                        })
                        .ok_or_else(|| {
                            Refusal::NoEndpoint(
                                "no endpoint is approved for work data; approve a local or \
                                 employer-approved one in settings"
                                    .into(),
                            )
                        })?,
                }
            }
        };
        let Some(endpoint) = self.settings.endpoints.get(&chosen) else {
            return Err(Refusal::NoEndpoint(format!(
                "there is no endpoint {chosen}"
            )));
        };
        if label.rule() == Rule::Work && !endpoint.approved_for_work {
            return Err(Refusal::NotApproved {
                endpoint: chosen,
                rule: Rule::Work,
            });
        }
        Ok(chosen)
    }

    /// Run calls to the end: each is answered from the cache, or reserved, sent, checked,
    /// settled and stored, and a failed one is tried once more on the same seed.
    fn run(&self, plans: &[Plan], batch: bool) -> Vec<Result<Done, Refusal>> {
        let mut results: Vec<Option<Result<Done, Refusal>>> = plans.iter().map(|_| None).collect();
        let mut failures: Vec<Vec<Failure>> = plans.iter().map(|_| Vec::new()).collect();
        for attempt in 1..=2 {
            let mut held: BTreeMap<&str, Vec<(usize, Hold)>> = BTreeMap::new();
            for (i, plan) in plans.iter().enumerate() {
                if results[i].is_some() {
                    continue;
                }
                let batched =
                    batch && attempt == 1 && self.endpoints[&plan.endpoint].offers_batch();
                match self.begin(plan, attempt, batched) {
                    Ok(Begun::Hit(text)) => {
                        results[i] = Some(Ok(Done {
                            text: Some(text),
                            failures: std::mem::take(&mut failures[i]),
                            cached: true,
                        }))
                    }
                    Ok(Begun::Held(hold)) => {
                        held.entry(&plan.endpoint).or_default().push((i, hold))
                    }
                    Err(refusal) => results[i] = Some(Err(refusal)),
                }
            }
            for (name, group) in held {
                let endpoint = &self.endpoints[name];
                let sent = if group[0].1.batch {
                    let calls: Vec<(Call, u32)> = group
                        .iter()
                        .map(|(i, _)| (plans[*i].call.clone(), plans[*i].prompt.max_tokens))
                        .collect();
                    match endpoint.send_batch(&calls) {
                        Ok(sent) if sent.len() == calls.len() => sent,
                        Ok(_) => vec![
                            Err(NoReply {
                                error: "the batch answered another number of calls".into(),
                                charged: true,
                            });
                            calls.len()
                        ],
                        Err(e) => vec![Err(e); calls.len()],
                    }
                } else {
                    group
                        .iter()
                        .map(|(i, _)| endpoint.send(&plans[*i].call, plans[*i].prompt.max_tokens))
                        .collect()
                };
                for ((i, hold), sent) in group.into_iter().zip(sent) {
                    match self.finish(&plans[i], hold, sent, attempt) {
                        Ok(Ok(text)) => {
                            results[i] = Some(Ok(Done {
                                text: Some(text),
                                failures: std::mem::take(&mut failures[i]),
                                cached: false,
                            }))
                        }
                        Ok(Err(failure)) => {
                            failures[i].push(failure);
                            if attempt == 2 {
                                results[i] = Some(Ok(Done {
                                    text: None,
                                    failures: std::mem::take(&mut failures[i]),
                                    cached: false,
                                }));
                            }
                        }
                        Err(refusal) => results[i] = Some(Err(refusal)),
                    }
                }
            }
        }
        results
            .into_iter()
            .map(|r| r.expect("every call ends in two attempts"))
            .collect()
    }

    /// Before a call: the stored response if there is one; otherwise reserve the most the
    /// call can cost, in the same step as the check.
    fn begin(&self, plan: &Plan, attempt: u32, batch: bool) -> Result<Begun, Refusal> {
        if let Some(text) = tables::cached(&self.db, &plan.key).map_err(Refusal::Store)? {
            self.write(&self.row(plan, attempt, false, "hit"))?;
            return Ok(Begun::Hit(text));
        }
        let percent = if batch { plan.batch_percent } else { 100 };
        let input = plan.call.prompt.len() as u64 + FRAMING;
        let most = Money::of(input, plan.price.input, percent).plus(Money::of(
            u64::from(plan.prompt.max_tokens),
            plan.price.output,
            percent,
        ));
        let held = if self.check_then_spend() {
            self.budget.check(most).map(|()| Money::ZERO)
        } else {
            self.budget.reserve(most).map(|()| most)
        };
        match held {
            Ok(reserved) => Ok(Begun::Held(Hold {
                reserved,
                most,
                percent,
                batch,
            })),
            Err(short) => {
                let refusal = Refusal::NeedsBudget {
                    needed: short.needed,
                    left: short.left,
                };
                let mut row = self.row(plan, attempt, batch, "refused: budget");
                row.detail = Some(refusal.to_string());
                self.write(&row)?;
                Err(refusal)
            }
        }
    }

    /// After a call: settle the budget at what the reply used, check the reply, store a
    /// good one unless one is stored already, and log the attempt. Returns the text the
    /// call uses, or why this attempt failed.
    fn finish(
        &self,
        plan: &Plan,
        hold: Hold,
        sent: Result<Answered, NoReply>,
        attempt: u32,
    ) -> Result<Result<String, Failure>, Refusal> {
        let usage = sent.as_ref().ok().and_then(|a| a.usage);
        let cost = match (&sent, usage) {
            (_, Some(u)) => Money::of(u.input_tokens, plan.price.input, hold.percent)
                .plus(Money::of(u.output_tokens, plan.price.output, hold.percent)),
            // A reply with no usage, or one that may have been charged: what was set aside.
            (Ok(_), None) => hold.most,
            (Err(e), None) if e.charged => hold.most,
            (Err(_), None) => Money::ZERO,
        };
        self.budget.settle(hold.reserved, cost);
        let mut row = self.row(plan, attempt, hold.batch, "");
        row.reserved = hold.most;
        row.cost = cost;
        row.input_tokens = usage.map(|u| u.input_tokens);
        row.output_tokens = usage.map(|u| u.output_tokens);
        let checked = match sent {
            Err(e) => Err(Failure::Transport(e.error)),
            Ok(a) => check(&a.reply, &plan.validator, plan.fits).map(|()| a.reply),
        };
        let out = match checked {
            Ok(reply) => {
                let entry = Entry {
                    key: &plan.key,
                    prompt: &plan.call.prompt_set,
                    model: &plan.model,
                    seed: plan.call.seed,
                    text: &reply.text,
                    finish_reason: &reply.finish_reason,
                    at: now(),
                };
                let (kept, added) =
                    tables::store(&self.db, &entry, self.last_wins()).map_err(Refusal::Store)?;
                row.outcome = if added { "stored" } else { "used stored" }.into();
                Ok(kept)
            }
            Err(failure) => {
                row.outcome = "failed".into();
                row.detail = Some(failure.to_string());
                Err(failure)
            }
        };
        self.write(&row)?;
        Ok(out)
    }

    /// Check a sample of the small tier's new answers against the strong tier, and keep
    /// whether the two agreed. The answers themselves are the small tier's.
    fn check_sample<T: DeserializeOwned>(
        &self,
        asked: &[&Request],
        plans: &[Plan],
        done: &[Result<Done, Refusal>],
        schema: &Value,
        batch: bool,
    ) {
        let Some(every) = self.settings.check_every else {
            return;
        };
        let mut small = Vec::new();
        let mut strong = Vec::new();
        for ((request, plan), d) in asked.iter().zip(plans).zip(done) {
            let Ok(Done {
                text: Some(text),
                cached: false,
                ..
            }) = d
            else {
                continue;
            };
            if plan.prompt.tier != Tier::Small || !sampled(&plan.key, every) {
                continue;
            }
            if let Ok(s) = self.plan::<T>(request, schema, Some(Tier::Strong)) {
                small.push((plan.key.clone(), text.clone()));
                strong.push(s);
            }
        }
        if strong.is_empty() {
            return;
        }
        let checked = self.run(&strong, batch);
        for (((key, text), plan), d) in small.iter().zip(&strong).zip(checked) {
            let agree = match d {
                Ok(Done {
                    text: Some(other), ..
                }) => Some(same_value(text, &other)),
                _ => None,
            };
            // The answer stands whatever befalls its check.
            let _ = tables::add_check(&self.db, now(), key, &plan.key, agree);
        }
    }

    fn row(&self, plan: &Plan, attempt: u32, batch: bool, outcome: &str) -> LogRow {
        LogRow {
            seq: 0,
            at: now(),
            key: plan.key.clone(),
            prompt: plan.prompt.id(),
            kind: plan.prompt.kind.name().into(),
            tier: plan.tier.name().into(),
            endpoint: Some(plan.endpoint.clone()),
            model: Some(plan.model.clone()),
            seed: plan.call.seed,
            rule: plan.label.rule().name().into(),
            attempt,
            batch,
            outcome: outcome.into(),
            detail: None,
            reserved: Money::ZERO,
            cost: Money::ZERO,
            input_tokens: None,
            output_tokens: None,
        }
    }

    /// Log a refusal made while planning, and return it.
    fn refused(
        &self,
        prompt: &Prompt,
        tier: Tier,
        label: &Label,
        seed: u64,
        endpoint: Option<&str>,
        refusal: Refusal,
    ) -> Refusal {
        let row = LogRow {
            seq: 0,
            at: now(),
            key: String::new(),
            prompt: prompt.id(),
            kind: prompt.kind.name().into(),
            tier: tier.name().into(),
            endpoint: endpoint.map(str::to_owned),
            model: None,
            seed,
            rule: label.rule().name().into(),
            attempt: 1,
            batch: false,
            outcome: format!("refused: {}", refusal.short()),
            detail: Some(refusal.to_string()),
            reserved: Money::ZERO,
            cost: Money::ZERO,
            input_tokens: None,
            output_tokens: None,
        };
        match tables::log(&self.db, &row) {
            Ok(()) => refusal,
            Err(e) => Refusal::Store(e),
        }
    }

    fn write(&self, row: &LogRow) -> Result<(), Refusal> {
        tables::log(&self.db, row).map_err(Refusal::Store)
    }

    fn check_then_spend(&self) -> bool {
        #[cfg(feature = "first-wording")]
        return self.wording.check_then_spend;
        #[cfg(not(feature = "first-wording"))]
        false
    }

    fn last_wins(&self) -> bool {
        #[cfg(feature = "first-wording")]
        return self.wording.last_wins;
        #[cfg(not(feature = "first-wording"))]
        false
    }
}

fn answer<T: DeserializeOwned>(plan: &Plan, done: Done) -> Answer<T> {
    let outcome = match done.text {
        Some(text) => match serde_json::from_str::<T>(&text) {
            Ok(value) => Outcome::Value(value),
            Err(e) => Outcome::Failed(vec![Failure::Shape(e.to_string())]),
        },
        None => Outcome::Failed(done.failures),
    };
    Answer {
        outcome,
        label: plan.label.clone(),
        key: plan.key.clone(),
        endpoint: plan.endpoint.clone(),
        model: plan.model.clone(),
        cached: done.cached,
    }
}

/// A reply is good when it finished, is one JSON value, meets the schema and fits the
/// type. Nothing is trimmed, unfenced or otherwise repaired.
fn check(
    reply: &Reply,
    validator: &jsonschema::Validator,
    fits: fn(&str) -> Result<(), String>,
) -> Result<(), Failure> {
    if !COMPLETE.contains(&reply.finish_reason.as_str()) {
        return Err(Failure::Unfinished(reply.finish_reason.clone()));
    }
    let value: Value =
        serde_json::from_str(&reply.text).map_err(|e| Failure::NotJson(e.to_string()))?;
    let errors: Vec<String> = validator
        .iter_errors(&value)
        .map(|e| format!("{} fails {}", e.instance_path(), e.schema_path()))
        .collect();
    if !errors.is_empty() {
        return Err(Failure::Schema(errors));
    }
    fits(&reply.text).map_err(Failure::Shape)
}

fn fits<T: DeserializeOwned>(text: &str) -> Result<(), String> {
    serde_json::from_str::<T>(text)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

fn schema_of<T: JsonSchema>() -> Value {
    serde_json::to_value(schemars::schema_for!(T)).expect("a schema serializes")
}

/// One call in `every`, chosen by its key, so a replay or a second run checks the same
/// calls.
fn sampled(key: &str, every: u64) -> bool {
    u64::from_str_radix(&key[..16], 16).is_ok_and(|n| n % every == 0)
}

fn same_value(a: &str, b: &str) -> bool {
    match (
        serde_json::from_str::<Value>(a),
        serde_json::from_str::<Value>(b),
    ) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------
// The first wording, for the property tests of [Budget]

/// A rule as first worded (design §08, `Budget.tla`), one switch per flaw. For the
/// property tests only.
#[cfg(feature = "first-wording")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FirstWording {
    /// Check the budget, call, and count the cost when the reply comes.
    CheckThenSpend,
    /// Each good reply replaces the one stored under its key.
    LastResponseWins,
}

#[cfg(feature = "first-wording")]
#[derive(Clone, Copy, Debug, Default)]
struct Wording {
    check_then_spend: bool,
    last_wins: bool,
}

/// One call taken a step at a time, so the property tests can interleave calls: look in
/// the cache and reserve (or, first worded, only check), call, then settle and store.
#[cfg(feature = "first-wording")]
pub struct Steps {
    plan: Plan,
    stage: Stage,
    sent: Option<String>,
    used: Option<String>,
}

#[cfg(feature = "first-wording")]
enum Stage {
    Start,
    Held(Hold),
    Called(Hold, Result<Answered, NoReply>),
    Done,
}

#[cfg(feature = "first-wording")]
impl Steps {
    pub fn key(&self) -> &str {
        &self.plan.key
    }

    /// The text of this call's own response, once it has come.
    pub fn sent(&self) -> Option<&str> {
        self.sent.as_deref()
    }

    /// The text this call used, once it is done.
    pub fn used(&self) -> Option<&str> {
        self.used.as_deref()
    }
}

#[cfg(feature = "first-wording")]
impl Gateway {
    /// This gateway, following the rules as first worded where switched on.
    pub fn first_worded(mut self, flaws: &[FirstWording]) -> Gateway {
        self.wording = Wording {
            check_then_spend: flaws.contains(&FirstWording::CheckThenSpend),
            last_wins: flaws.contains(&FirstWording::LastResponseWins),
        };
        self
    }

    /// A call, ready to be taken a step at a time with [`Gateway::advance`].
    pub fn steps<T: JsonSchema + DeserializeOwned>(
        &self,
        request: &Request,
    ) -> Result<Steps, Refusal> {
        Ok(Steps {
            plan: self.plan::<T>(request, &schema_of::<T>(), None)?,
            stage: Stage::Start,
            sent: None,
            used: None,
        })
    }

    /// Take a call's next step, through the same code [`Gateway::call`] runs.
    pub fn advance(&self, steps: &mut Steps) {
        steps.stage = match std::mem::replace(&mut steps.stage, Stage::Done) {
            Stage::Start => match self.begin(&steps.plan, 1, false) {
                Ok(Begun::Hit(text)) => {
                    steps.used = Some(text);
                    Stage::Done
                }
                Ok(Begun::Held(hold)) => Stage::Held(hold),
                Err(_) => Stage::Done,
            },
            Stage::Held(hold) => {
                let sent = self.endpoints[&steps.plan.endpoint]
                    .send(&steps.plan.call, steps.plan.prompt.max_tokens);
                steps.sent = sent.as_ref().ok().map(|a| a.reply.text.clone());
                Stage::Called(hold, sent)
            }
            Stage::Called(hold, sent) => {
                if let Ok(Ok(text)) = self.finish(&steps.plan, hold, sent, 1) {
                    steps.used = Some(text);
                }
                Stage::Done
            }
            Stage::Done => Stage::Done,
        };
    }
}
