//! The per-person fidelity test (§15 "The test the app runs first"): on your data, does a
//! persona built from a person's own messages predict their replies better than their
//! past frequencies do?
//!
//! For each person with a card and 300 replies or more:
//!
//! 1. split their history by date, refusing to run if any card or its evidence was
//!    unavailable before the cut, or if the newest 20% was read within the month;
//! 2. fit the [timing layer](crate::timing) on the first 80%, and predict the last 20%:
//!    silence on every message, the delay bucket and the stance out of five on every
//!    reply, the stance from [`samples`](Run::samples) persona replies each;
//! 3. score each by Brier beside the three baselines on the same forecasts: the global
//!    base rate, the person's own past frequency, and their last outcome carried
//!    forward, each reading only outcomes known before the message was sent;
//! 4. run the variance check and the persona-swap check;
//! 5. judge the pass rule: stance accuracy beats the past-frequency baseline's
//!    commonest stance by five points or more, with an interval clear of zero; the
//!    spread of simulated replies is at least 70% of the real spread; and every other
//!    person's card predicts this person worse.
//!
//! A person with fewer than 300 replies is not tested, and nothing is asked about them.

use std::collections::BTreeMap;

use kernel::ledger::brier;
use kernel::nouns::{EntityId, SourceId, Time};
use scoring::ledger::{GLOBAL_BASE_RATE, LAST_OUTCOME, PAST_FREQUENCY};
use stats::resample::{Interval, PROMOTION_LEVEL, RESAMPLES, paired_gap};

use crate::Refused;
use crate::persona::{Ask, Card, Persona};
use crate::split::{Dated, Split};
use crate::timing::{Features, Timing};

/// A person with fewer replies is not tested.
pub const MIN_REPLIES: usize = 300;
/// The gain in stance accuracy over the past-frequency baseline a pass needs: five
/// points.
pub const MIN_GAIN: f64 = 0.05;
/// The level of the gain's interval, which must lie above zero: the level a paired gap
/// is held to for promotion (§08 "Promotion").
pub const GAIN_LEVEL: f64 = PROMOTION_LEVEL;
/// The share of the real spread the simulated spread must reach.
pub const MIN_SPREAD: f64 = 0.7;
/// Persona replies per message by default: as many as a rehearsal samples.
pub const SAMPLES: usize = 20;
/// The outcomes of the silence question.
pub const REPLY: &str = "reply";
pub const SILENCE: &str = "silence";
/// The stances, out of five.
pub const STANCES: [&str; 5] = ["1", "2", "3", "4", "5"];

/// One message you sent to a person, settled: silence, or a reply with its delay bucket
/// and stance.
#[derive(Clone, Debug, PartialEq)]
pub struct Case {
    /// The record of the message.
    pub id: String,
    pub person: EntityId,
    pub source: SourceId,
    /// When you sent it.
    pub at: Time,
    /// When what came of it was known: the reply, or the silence settling.
    pub known_at: Time,
    /// The hour, 0 to 23, and weekday, 0 (Monday) to 6, where the person is.
    pub hour: u8,
    pub weekday: u8,
    /// Messages the person had to deal with when it came.
    pub load: f64,
    /// What you sent, for the persona.
    pub text: String,
    pub outcome: Outcome,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Silence,
    Reply { delay: String, stance: u8 },
}

impl Case {
    pub fn replied(&self) -> bool {
        matches!(self.outcome, Outcome::Reply { .. })
    }

    fn silence(&self) -> &'static str {
        if self.replied() { REPLY } else { SILENCE }
    }

    fn delay(&self) -> Option<&str> {
        match &self.outcome {
            Outcome::Reply { delay, .. } => Some(delay),
            Outcome::Silence => None,
        }
    }

    fn stance(&self) -> Option<&str> {
        match self.outcome {
            Outcome::Reply { stance, .. } => {
                STANCES.get(usize::from(stance).wrapping_sub(1)).copied()
            }
            Outcome::Silence => None,
        }
    }
}

impl Dated for Case {
    fn key(&self) -> &str {
        &self.id
    }
    fn at(&self) -> Time {
        self.at
    }
    fn known_at(&self) -> Time {
        self.known_at
    }
}

/// One run of the test.
pub struct Run<'a> {
    /// Every settled message to every person, tested or not: the global base rate reads
    /// them all.
    pub cases: &'a [Case],
    /// The card of each person to test, one each.
    pub cards: &'a [Card],
    /// The delay question's outcomes.
    pub delay_buckets: &'a [String],
    pub persona: &'a dyn Persona,
    /// Persona reply `k` of a message is asked on `seed + k`; the gain's interval is
    /// resampled on `seed`.
    pub seed: u64,
    pub samples: usize,
    /// When the newest 20% was last read, if ever.
    pub last_checked: Option<Time>,
    pub now: Time,
}

/// The result for each person with a card, ordered by person.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    pub people: Vec<Fidelity>,
}

impl Report {
    pub fn get(&self, person: &EntityId) -> Option<&Fidelity> {
        self.people.iter().find(|f| f.person == *person)
    }
}

/// One person's result.
#[derive(Clone, Debug, PartialEq)]
pub struct Fidelity {
    pub person: EntityId,
    pub replies: usize,
    pub verdict: Verdict,
    /// The numbers behind the verdict; none for a person not tested.
    pub numbers: Option<Numbers>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Verdict {
    /// Behavioural predictions for this person may be shown.
    Passed,
    /// They may not, for these reasons, in the order of the rule.
    Failed(Vec<Shortfall>),
    /// Fewer than 300 replies: shown the same way as a fail.
    NotTested,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Shortfall {
    /// Stance accuracy beats the past-frequency baseline by less than five points.
    Gain,
    /// The gain's interval does not lie above zero.
    GainInterval,
    /// The simulated spread is under 70% of the real one.
    Spread,
    /// This person's card, swapped for the named person's, scores no worse.
    Swap(EntityId),
    /// There is no other card to swap in.
    NoCardToSwap,
}

/// The numbers behind one person's verdict.
#[derive(Clone, Debug, PartialEq)]
pub struct Numbers {
    /// Where their history was cut: the date of the first message predicted.
    pub check_from: Time,
    /// Messages predicted: the last 20%.
    pub cases: usize,
    pub silence: Scores,
    pub delay: Scores,
    pub stance: Scores,
    /// Share of replies whose stance the persona's commonest reply got right.
    pub accuracy: f64,
    /// The same for the past-frequency baseline's commonest stance.
    pub baseline_accuracy: f64,
    /// Accuracy less baseline accuracy, with its interval at [`GAIN_LEVEL`].
    pub gain: Interval,
    pub spread: Spread,
    /// Each other card's stance score on this person's replies, by whose card it is.
    pub swaps: Vec<Swap>,
    /// Persona calls that failed; their replies are missing from the samples.
    pub failed: usize,
}

/// One question's mean Brier score beside its three baselines', on the same forecasts.
#[derive(Clone, Debug, PartialEq)]
pub struct Scores {
    pub forecasts: usize,
    pub model: f64,
    pub baselines: BTreeMap<String, f64>,
    /// Lower than every one of the three.
    pub beats_baselines: bool,
}

/// The spread of stances: the real replies' and the simulated replies', as standard
/// deviations.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spread {
    pub real: f64,
    pub simulated: f64,
}

impl Spread {
    pub fn of(real: &[u8], simulated: &[u8]) -> Spread {
        Spread {
            real: deviation(real),
            simulated: deviation(simulated),
        }
    }

    pub fn ratio(&self) -> f64 {
        if self.real > 0.0 {
            self.simulated / self.real
        } else {
            1.0
        }
    }

    /// The variance check: the simulated spread is at least 70% of the real one.
    pub fn holds(&self) -> bool {
        self.simulated >= MIN_SPREAD * self.real
    }
}

fn deviation(xs: &[u8]) -> f64 {
    if xs.is_empty() {
        return 0.0;
    }
    let n = xs.len() as f64;
    let mean = xs.iter().map(|x| f64::from(*x)).sum::<f64>() / n;
    (xs.iter()
        .map(|x| (f64::from(*x) - mean).powi(2))
        .sum::<f64>()
        / n)
        .sqrt()
}

/// The persona-swap check for one other card: this person's stance score with their own
/// card, and with the other.
#[derive(Clone, Debug, PartialEq)]
pub struct Swap {
    pub card_of: EntityId,
    pub own: f64,
    pub swapped: f64,
}

impl Swap {
    /// The other card scores worse: a higher Brier score.
    pub fn worse(&self) -> bool {
        self.swapped > self.own
    }
}

/// The pass rule, for one person.
pub fn judge(gain: &Interval, spread: &Spread, swaps: &[Swap]) -> Verdict {
    let mut why = Vec::new();
    if gain.estimate < MIN_GAIN {
        why.push(Shortfall::Gain);
    }
    if gain.low <= 0.0 {
        why.push(Shortfall::GainInterval);
    }
    if !spread.holds() {
        why.push(Shortfall::Spread);
    }
    if swaps.is_empty() {
        why.push(Shortfall::NoCardToSwap);
    }
    why.extend(
        swaps
            .iter()
            .filter(|s| !s.worse())
            .map(|s| Shortfall::Swap(s.card_of.clone())),
    );
    if why.is_empty() {
        Verdict::Passed
    } else {
        Verdict::Failed(why)
    }
}

// ---------------------------------------------------------------------------
// The run

/// One tested person, cut and checked, before anything is asked.
struct Ready<'a> {
    card: &'a Card,
    replies: usize,
    split: Split<&'a Case>,
    last: Vec<&'a Case>,
}

/// Run the test for each person with a card. Every input is checked, and every tested
/// person's history cut, before the persona is asked anything.
pub fn run(run: &Run) -> Result<Report, Refused> {
    check_inputs(run)?;
    let mut cards: Vec<&Card> = run.cards.iter().collect();
    cards.sort_by(|a, b| a.person.cmp(&b.person));

    let mut ready: Vec<Result<Ready, usize>> = Vec::new();
    for card in &cards {
        let mine: Vec<&Case> = run
            .cases
            .iter()
            .filter(|c| c.person == card.person)
            .collect();
        let replies = mine.iter().filter(|c| c.replied()).count();
        if replies < MIN_REPLIES {
            ready.push(Err(replies));
            continue;
        }
        let split = Split::new(mine)?;
        let last = split.check(run.last_checked, run.now)?.to_vec();
        ready.push(Ok(Ready {
            card,
            replies,
            split,
            last,
        }));
    }

    // Every card participates in every test, including controls under 300 replies.
    // Checking them all at the earliest holdout covers every swap before any call.
    if let Some(first) = ready
        .iter()
        .filter_map(|r| r.as_ref().ok())
        .min_by_key(|r| r.split.check_from())
    {
        let cut = first.split.check_from();
        for card in &cards {
            first.split.admit(&card.drawn_from)?;
            if card.recorded_at >= cut {
                return Err(Refused::Unavailable {
                    item: format!("card for {}", card.person),
                    recorded_at: card.recorded_at,
                    cut,
                });
            }
        }
    }

    let mut people = Vec::new();
    for (card, r) in cards.iter().zip(ready) {
        people.push(match r {
            Err(replies) => Fidelity {
                person: card.person.clone(),
                replies,
                verdict: Verdict::NotTested,
                numbers: None,
            },
            Ok(r) => test(run, &cards, r)?,
        });
    }
    Ok(Report { people })
}

fn check_inputs(run: &Run) -> Result<(), Refused> {
    if run.samples == 0 {
        return Err(Refused::Invalid(
            "the persona is asked for one reply or more".into(),
        ));
    }
    for c in run.cases {
        if let Outcome::Reply { delay, stance } = &c.outcome {
            if !(1..=5).contains(stance) {
                return Err(Refused::Invalid(format!(
                    "the reply to {} has stance {stance}, not 1 to 5",
                    c.id
                )));
            }
            if !run.delay_buckets.contains(delay) {
                return Err(Refused::Invalid(format!(
                    "the reply to {} came in delay bucket {delay}, which the question does \
                     not name",
                    c.id
                )));
            }
        }
    }
    for (i, card) in run.cards.iter().enumerate() {
        if run.cards[..i].iter().any(|c| c.person == card.person) {
            return Err(Refused::Invalid(format!("{} has two cards", card.person)));
        }
    }
    Ok(())
}

/// The baselines' history of one question at one message: the outcomes of every
/// person's messages known before it was sent, this person's among them, and this
/// person's latest.
struct Past<'c> {
    all: Vec<&'c str>,
    own: Vec<&'c str>,
    last: Option<&'c str>,
}

fn past<'c>(cases: &'c [Case], at: &Case, word: impl Fn(&'c Case) -> Option<&'c str>) -> Past<'c> {
    let mut all = Vec::new();
    let mut own: Vec<(Time, &str, &str)> = Vec::new();
    for c in cases.iter().filter(|c| c.known_at < at.at) {
        let Some(w) = word(c) else { continue };
        all.push(w);
        if c.person == at.person {
            own.push((c.at, &c.id, w));
        }
    }
    own.sort();
    Past {
        all,
        last: own.last().map(|(_, _, w)| *w),
        own: own.into_iter().map(|(_, _, w)| w).collect(),
    }
}

/// Each outcome's share, counting each once more than it happened.
fn frequency(names: &[&str], seen: &[&str]) -> BTreeMap<String, f64> {
    let counts: Vec<f64> = names
        .iter()
        .map(|n| seen.iter().filter(|s| *s == n).count() as f64 + 1.0)
        .collect();
    let total: f64 = counts.iter().sum();
    names
        .iter()
        .zip(counts)
        .map(|(n, c)| (n.to_string(), c / total))
        .collect()
}

/// All on the last outcome, or even when there is none.
fn carried(names: &[&str], last: Option<&str>) -> BTreeMap<String, f64> {
    match last {
        Some(l) => names
            .iter()
            .map(|n| (n.to_string(), f64::from(u8::from(*n == l))))
            .collect(),
        None => frequency(names, &[]),
    }
}

/// The commonest outcome; the first named of those tied.
fn mode(p: &BTreeMap<String, f64>) -> Option<&str> {
    let top = p.values().copied().fold(f64::NEG_INFINITY, f64::max);
    p.iter().find(|(_, v)| **v == top).map(|(k, _)| k.as_str())
}

/// Brier scores of a model and the three baselines, summed per question.
#[derive(Default)]
struct Tally {
    n: usize,
    model: f64,
    baselines: BTreeMap<&'static str, f64>,
}

impl Tally {
    /// Score one forecast and the baselines from its past against what happened.
    fn add(&mut self, names: &[&str], model: &BTreeMap<String, f64>, past: &Past, found: &str) {
        self.n += 1;
        self.model += brier(model, found);
        for (name, p) in [
            (GLOBAL_BASE_RATE, frequency(names, &past.all)),
            (PAST_FREQUENCY, frequency(names, &past.own)),
            (LAST_OUTCOME, carried(names, past.last)),
        ] {
            *self.baselines.entry(name).or_default() += brier(&p, found);
        }
    }

    fn scores(&self) -> Scores {
        let n = self.n.max(1) as f64;
        let model = self.model / n;
        let baselines: BTreeMap<String, f64> = self
            .baselines
            .iter()
            .map(|(k, v)| (k.to_string(), v / n))
            .collect();
        Scores {
            forecasts: self.n,
            model,
            beats_baselines: self.n > 0 && baselines.values().all(|b| model < *b),
            baselines,
        }
    }
}

/// The timing layer's features of a message: its person's share of replies among their
/// messages whose outcome was known before it was sent.
fn features(cases: &[Case], c: &Case) -> Features {
    let p = past(cases, c, |x| Some(x.silence()));
    let replies = p.own.iter().filter(|w| **w == REPLY).count();
    Features {
        hour: c.hour,
        weekday: c.weekday,
        load: c.load,
        history: (replies as f64 + 1.0) / (p.own.len() as f64 + 2.0),
    }
}

/// Stance shares of some persona replies; even when there are none.
fn shares(stances: &[u8]) -> BTreeMap<String, f64> {
    if stances.is_empty() {
        return frequency(&STANCES, &[]);
    }
    let n = stances.len() as f64;
    STANCES
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let k = stances.iter().filter(|x| usize::from(**x) == i + 1).count();
            (s.to_string(), k as f64 / n)
        })
        .collect()
}

fn test<'a>(run: &Run<'a>, cards: &[&'a Card], r: Ready<'a>) -> Result<Fidelity, Refused> {
    let person = r.card.person.clone();
    let buckets: Vec<&str> = run.delay_buckets.iter().map(String::as_str).collect();

    // The timing layer, fitted on the first 80%.
    let fit: Vec<(Features, Option<&str>)> = r
        .split
        .fit()
        .into_iter()
        .map(|c| (features(run.cases, c), c.delay()))
        .collect();
    let timing = Timing::fit(&fit, run.delay_buckets);

    let mut silence = Tally::default();
    let mut delay = Tally::default();
    for c in &r.last {
        let f = features(run.cases, c);
        let p = timing.reply(&f);
        let model = BTreeMap::from([(REPLY.to_owned(), p), (SILENCE.to_owned(), 1.0 - p)]);
        let found = c.silence();
        silence.add(
            &[REPLY, SILENCE],
            &model,
            &past(run.cases, c, |x| Some(x.silence())),
            found,
        );
        if let Some(d) = c.delay() {
            delay.add(
                &buckets,
                &timing.delay(&f),
                &past(run.cases, c, Case::delay),
                d,
            );
        }
    }

    // Ask on every stimulus, with the same seeds for every card. Filtering the batch
    // to real replies would tell the predictor which messages got an answer.
    let others: Vec<&Card> = cards
        .iter()
        .copied()
        .filter(|c| c.person != person)
        .collect();
    let tried: Vec<&Card> = std::iter::once(r.card)
        .chain(others.iter().copied())
        .collect();
    let mut asks = Vec::new();
    for card in &tried {
        for case in &r.last {
            for k in 0..run.samples {
                asks.push(Ask {
                    card: &card.text,
                    label: &card.label,
                    source: &case.source,
                    id: &case.id,
                    text: &case.text,
                    seed: run.seed.wrapping_add(k as u64),
                });
            }
        }
    }
    let said = run.persona.stances(&asks).map_err(Refused::Persona)?;
    if said.len() != asks.len() {
        return Err(Refused::Persona(format!(
            "asked {} replies and got {}",
            asks.len(),
            said.len()
        )));
    }
    let failed = said.iter().filter(|s| s.is_none()).count();
    // Index by the original message position, even when scoring only replies.
    let per = r.last.len() * run.samples;
    let sampled = |k: usize, i: usize| -> Vec<u8> {
        let from = k * per + i * run.samples;
        said[from..from + run.samples]
            .iter()
            .flatten()
            .copied()
            .collect()
    };

    let mut stance = Tally::default();
    let (mut hits, mut base_hits) = (Vec::new(), Vec::new());
    let (mut real, mut simulated) = (Vec::new(), Vec::new());
    let mut swap_scores = vec![0.0; others.len()];
    for (i, c) in r.last.iter().enumerate() {
        let Some(found) = c.stance() else { continue };
        let own = sampled(0, i);
        let model = shares(&own);
        let p = past(run.cases, c, Case::stance);
        stance.add(&STANCES, &model, &p, found);
        for (j, score) in swap_scores.iter_mut().enumerate() {
            *score += brier(&shares(&sampled(j + 1, i)), found);
        }
        let commonest = frequency(&STANCES, &p.own);
        hits.push(f64::from(u8::from(
            !own.is_empty() && mode(&model) == Some(found),
        )));
        base_hits.push(f64::from(u8::from(mode(&commonest) == Some(found))));
        if let Outcome::Reply { stance, .. } = c.outcome {
            real.push(stance);
        }
        simulated.extend(own);
    }
    let stance = stance.scores();
    let mean = |xs: &[f64]| xs.iter().sum::<f64>() / xs.len().max(1) as f64;
    let gain = if hits.is_empty() {
        Interval {
            low: 0.0,
            estimate: 0.0,
            high: 0.0,
        }
    } else {
        paired_gap(&hits, &base_hits, GAIN_LEVEL, RESAMPLES, run.seed).map_err(Refused::Invalid)?
    };
    let swaps: Vec<Swap> = others
        .iter()
        .zip(swap_scores)
        .map(|(other, score)| Swap {
            card_of: other.person.clone(),
            own: stance.model,
            swapped: score / stance.forecasts.max(1) as f64,
        })
        .collect();
    let spread = Spread::of(&real, &simulated);
    let verdict = judge(&gain, &spread, &swaps);
    Ok(Fidelity {
        person,
        replies: r.replies,
        verdict,
        numbers: Some(Numbers {
            check_from: r.split.check_from(),
            cases: r.last.len(),
            silence: silence.scores(),
            delay: delay.scores(),
            stance,
            accuracy: mean(&hits),
            baseline_accuracy: mean(&base_hits),
            gain,
            spread,
            swaps,
            failed,
        }),
    })
}
