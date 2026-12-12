//! The ladder (Builds 2, 3, 4, 10; design §04 "From assumed to scored", §08 "Behaviour
//! class", "Promotion", "Window"): assumed, then fitted, then voice. Several behaviours
//! may be scored for one variable; for each entity exactly one is active, the one its
//! class names.
//!
//! - Promotion: the next class up enters when, for one question template about the
//!   entity, 30 scored forecasts under both classes are in the [window](crate::window)
//!   (3 for a question that settles less than once a month, and the promotion is shown as
//!   thin), and the paired gap in Brier score, the class below less the class above,
//!   resampled at 90%, lies above zero.
//! - Demotion is immediate, with no count to reach: a fitted behaviour whose rolling score
//!   falls below the entity's own past frequency drops to assumed; a voice whose rolling
//!   score falls below the class beneath it drops to that class.
//! - A promotion after a demotion waits 4 weeks: `[Revise]`'s `NoFlap`.
//! - An assumption is never silently replaced: when fitted replaces assumed, the stated
//!   figure is kept, and shown beside the fitted one for a month.
//! - A rule is not on the ladder: a variable a rule computes is never promoted or demoted
//!   ([`crate::rule`]).
//!
//! Each move is a row in `learn_classes`, with the template, the count, the gap and why.

use std::collections::{BTreeMap, BTreeSet};

use kernel::nouns::{BehaviourId, EntityId, KindId, QuestionTemplateId, Time};
use kernel::schema::{AssumedRange, Grounding, Schema, Target};
use scoring::ledger::{Ledger, PAST_FREQUENCY};
use serde::{Deserialize, Serialize};
use stats::resample::{Interval, paired_gap};
use store::rusqlite::params;

use crate::util::{found, from_json, mean, seed_of, to_json};
use crate::window::window;
use crate::{Learn, LearnError, Result};

/// A rung of the ladder.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Class {
    Assumed = 1,
    Fitted = 2,
    Voice = 3,
}

impl Class {
    pub fn of(g: Grounding) -> Option<Class> {
        match g {
            Grounding::Assumed => Some(Class::Assumed),
            Grounding::Fitted => Some(Class::Fitted),
            Grounding::Voice => Some(Class::Voice),
            Grounding::Rule | Grounding::Observed => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Class::Assumed => "assumed",
            Class::Fitted => "fitted",
            Class::Voice => "voice",
        }
    }

    fn parse(text: &str) -> Result<Class> {
        match text {
            "assumed" => Ok(Class::Assumed),
            "fitted" => Ok(Class::Fitted),
            "voice" => Ok(Class::Voice),
            other => Err(LearnError::Store(format!("class {other}"))),
        }
    }
}

/// The behaviours that can answer for one variable of a kind: one per class, and the
/// rule, if a rule computes it.
#[derive(Clone, Debug, PartialEq)]
pub struct Rungs {
    pub kind: KindId,
    pub target: Target,
    pub steps: BTreeMap<Class, BehaviourId>,
    pub rule: Option<BehaviourId>,
}

impl Rungs {
    /// The candidates for `target` of `kind` in the schema. Where a class has two, the
    /// first by name stands for it.
    pub fn of(schema: &Schema, kind: &KindId, target: &Target) -> Rungs {
        let mut steps = BTreeMap::new();
        let mut rule = None;
        for b in schema.behaviours.values() {
            if b.kind != *kind || b.governs != *target {
                continue;
            }
            match Class::of(b.grounding) {
                Some(c) => {
                    steps.entry(c).or_insert_with(|| b.behaviour.clone());
                }
                None if b.grounding == Grounding::Rule => {
                    rule.get_or_insert_with(|| b.behaviour.clone());
                }
                None => {}
            }
        }
        Rungs {
            kind: kind.clone(),
            target: target.clone(),
            steps,
            rule,
        }
    }

    fn lowest(&self) -> Option<Class> {
        self.steps.keys().next().copied()
    }

    fn above(&self, c: Class) -> Option<Class> {
        self.steps.keys().copied().find(|k| *k > c)
    }

    fn below(&self, c: Class) -> Option<Class> {
        self.steps.keys().copied().rev().find(|k| *k < c)
    }
}

/// Where an entity stands on the ladder for one variable.
#[derive(Clone, Debug, PartialEq)]
pub struct Standing {
    pub entity: EntityId,
    pub target: Target,
    pub class: Class,
    pub behaviour: BehaviourId,
    /// When the last move put it there; `None` while it has never moved.
    pub since: Option<Time>,
    pub last_demoted: Option<Time>,
    /// The last promotion counted 3 forecasts, not 30.
    pub thin: bool,
}

/// What one evaluation did.
#[derive(Clone, Debug, PartialEq)]
pub enum Move {
    Promoted {
        from: Class,
        to: Class,
        template: QuestionTemplateId,
        scored: usize,
        thin: bool,
        gap: Interval,
    },
    Demoted {
        from: Class,
        to: Class,
        template: QuestionTemplateId,
        scored: usize,
        /// The rolling score of the class demoted, and of what is beneath it.
        score: f64,
        beneath: f64,
    },
    Held {
        why: String,
    },
}

/// The figure you stated, kept beside the fitted one for a month after a promotion.
#[derive(Clone, Debug, PartialEq)]
pub struct Beside {
    pub stated: AssumedRange,
    pub assumed: BehaviourId,
    pub fitted: BehaviourId,
    pub since: Time,
    pub until: Time,
}

/// One scored forecast under one behaviour: its score, its past-frequency baseline, and
/// when it was scored.
#[derive(Clone, Copy, Debug)]
struct Point {
    score: f64,
    past: Option<f64>,
    at: Time,
}

type Points = BTreeMap<(QuestionTemplateId, Time), Point>;

fn target_key(t: &Target) -> String {
    to_json(t)
}

impl Learn<'_> {
    /// Scored forecasts about `entity` under `behaviour` by `now`, one per question.
    fn points(ledger: &Ledger, entity: &EntityId, behaviour: &BehaviourId, now: Time) -> Points {
        let mut out = Points::new();
        for f in found(ledger, now) {
            let q = &f.forecast.question;
            if q.subject != *entity
                || !f
                    .forecast
                    .frame
                    .setup
                    .behaviours
                    .iter()
                    .any(|b| b.behaviour == *behaviour)
            {
                continue;
            }
            let Some(s) = f.score else { continue };
            let Some(score) = s.value.as_number() else {
                continue;
            };
            out.entry((q.template.clone(), q.opened)).or_insert(Point {
                score,
                past: s.baselines.get(PAST_FREQUENCY).and_then(|p| p.as_number()),
                at: s.recorded_at,
            });
        }
        out
    }

    /// Where an entity stands for a variable at `at`, from its moves; the lowest class of
    /// the rungs while it has never moved.
    pub fn standing(
        &self,
        schema: &Schema,
        entity: &EntityId,
        kind: &KindId,
        target: &Target,
        at: Time,
    ) -> Result<Option<Standing>> {
        let rungs = Rungs::of(schema, kind, target);
        self.standing_on(&rungs, entity, at)
    }

    fn standing_on(&self, rungs: &Rungs, entity: &EntityId, at: Time) -> Result<Option<Standing>> {
        let rows: Vec<(String, String, String, bool, i64)> = self.db.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT class, behaviour, move, thin, at FROM learn_classes
                 WHERE entity = ?1 AND target = ?2 AND at <= ?3 ORDER BY n",
            )?;
            q.query_map(
                params![entity.as_str(), target_key(&rungs.target), at.0],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )?
            .collect()
        })?;
        let last_demoted = rows
            .iter()
            .filter(|r| r.2 == "demote")
            .map(|r| Time(r.4))
            .next_back();
        if let Some((class, behaviour, _, thin, at)) = rows.last() {
            let class = Class::parse(class)?;
            if rungs
                .steps
                .get(&class)
                .is_some_and(|b| b.as_str() == behaviour)
            {
                return Ok(Some(Standing {
                    entity: entity.clone(),
                    target: rungs.target.clone(),
                    class,
                    behaviour: BehaviourId::new(behaviour),
                    since: Some(Time(*at)),
                    last_demoted,
                    thin: *thin,
                }));
            }
        }
        // Never moved, or the class it was on is no longer in the schema.
        Ok(rungs.lowest().map(|class| Standing {
            entity: entity.clone(),
            target: rungs.target.clone(),
            class,
            behaviour: rungs.steps[&class].clone(),
            since: None,
            last_demoted,
            thin: false,
        }))
    }

    /// The one behaviour active for an entity's variable: the rule, if a rule computes
    /// it, otherwise the one its class names.
    pub fn active(
        &self,
        schema: &Schema,
        entity: &EntityId,
        kind: &KindId,
        target: &Target,
        at: Time,
    ) -> Result<Option<BehaviourId>> {
        let rungs = Rungs::of(schema, kind, target);
        if let Some(rule) = rungs.rule {
            return Ok(Some(rule));
        }
        Ok(self.standing_on(&rungs, entity, at)?.map(|s| s.behaviour))
    }

    /// Evaluate the ladder for every entity and variable the ledger has scored forecasts
    /// for under a behaviour of the schema.
    pub fn evaluate_all(
        &self,
        schema: &Schema,
        ledger: &Ledger,
        now: Time,
    ) -> Result<Vec<(EntityId, Target, Move)>> {
        let mut seen: BTreeSet<(EntityId, KindId, Target)> = BTreeSet::new();
        for f in ledger.forecasts() {
            for b in &f.frame.setup.behaviours {
                if let Some(def) = schema.behaviours.get(&b.behaviour) {
                    seen.insert((
                        f.question.subject.clone(),
                        def.kind.clone(),
                        def.governs.clone(),
                    ));
                }
            }
        }
        let mut moves = Vec::new();
        for (entity, kind, target) in seen {
            let m = self.evaluate(schema, ledger, &entity, &kind, &target, now)?;
            moves.push((entity, target, m));
        }
        Ok(moves)
    }

    /// Evaluate one entity's variable: demote at once if its class has fallen, otherwise
    /// promote if the class above has earned it and the dwell is over.
    pub fn evaluate(
        &self,
        schema: &Schema,
        ledger: &Ledger,
        entity: &EntityId,
        kind: &KindId,
        target: &Target,
        now: Time,
    ) -> Result<Move> {
        let rungs = Rungs::of(schema, kind, target);
        if rungs.rule.is_some() {
            return Ok(Move::Held {
                why: "a rule computes it: rules are not promoted or demoted".into(),
            });
        }
        let Some(standing) = self.standing_on(&rungs, entity, now)? else {
            return Ok(Move::Held {
                why: "no assumed, fitted or voice behaviour governs it".into(),
            });
        };
        let points: BTreeMap<Class, Points> = rungs
            .steps
            .iter()
            .map(|(c, b)| (*c, Self::points(ledger, entity, b, now)))
            .collect();
        let class = standing.class;

        if let Some(m) = self.demotion(&rungs, class, &points, now) {
            self.record(schema, &rungs, entity, &m, now)?;
            return Ok(m);
        }
        let Some(up) = rungs.above(class) else {
            return Ok(Move::Held {
                why: format!("{} is the top of the ladder", class.name()),
            });
        };
        if let Some(demoted) = standing.last_demoted
            && now.0 - demoted.0 < self.rules.dwell.0
            && !self.wording.no_dwell
        {
            return Ok(Move::Held {
                why: format!(
                    "demoted at {demoted}: a promotion waits {} days after a demotion",
                    self.rules.dwell.0 / 86_400
                ),
            });
        }
        let m = self.promotion(entity, &rungs.target, class, up, &points, now)?;
        if matches!(m, Move::Promoted { .. }) {
            self.record(schema, &rungs, entity, &m, now)?;
        }
        Ok(m)
    }

    /// The demotion due now, if the current class has fallen below what is beneath it.
    fn demotion(
        &self,
        rungs: &Rungs,
        class: Class,
        points: &BTreeMap<Class, Points>,
        now: Time,
    ) -> Option<Move> {
        let to = rungs.below(class)?;
        let mine = &points[&class];
        let templates: BTreeSet<&QuestionTemplateId> = mine.keys().map(|(t, _)| t).collect();
        for template in templates {
            // The fitted class is held to the entity's own past frequency; a voice to the
            // class beneath it, on the same questions.
            let pairs: Vec<(f64, f64, Time)> = mine
                .iter()
                .filter(|((t, _), _)| t == template)
                .filter_map(|(k, p)| {
                    let beneath = if class == Class::Fitted {
                        p.past?
                    } else {
                        points[&to].get(k)?.score
                    };
                    Some((p.score, beneath, p.at))
                })
                .collect();
            let pairs = window(pairs, |p| p.2, now, &self.rules);
            if pairs.is_empty() {
                continue;
            }
            let score = mean(&pairs.iter().map(|p| p.0).collect::<Vec<_>>());
            let beneath = mean(&pairs.iter().map(|p| p.1).collect::<Vec<_>>());
            if score > beneath + 1e-12 {
                return Some(Move::Demoted {
                    from: class,
                    to,
                    template: template.clone(),
                    scored: pairs.len(),
                    score,
                    beneath,
                });
            }
        }
        None
    }

    /// Whether `up` has earned a promotion over `class`.
    fn promotion(
        &self,
        entity: &EntityId,
        target: &Target,
        class: Class,
        up: Class,
        points: &BTreeMap<Class, Points>,
        now: Time,
    ) -> Result<Move> {
        let (lo, hi) = (&points[&class], &points[&up]);
        let templates: BTreeSet<&QuestionTemplateId> = lo
            .keys()
            .filter(|k| hi.contains_key(*k))
            .map(|(t, _)| t)
            .collect();
        let mut why = format!(
            "{} has no forecast scored beside {} yet",
            up.name(),
            class.name()
        );
        for template in templates {
            let pairs: Vec<(f64, f64, Time)> = lo
                .iter()
                .filter(|((t, _), _)| t == template)
                .filter_map(|(k, a)| hi.get(k).map(|b| (a.score, b.score, a.at.max(b.at))))
                .collect();
            let pairs = window(pairs, |p| p.2, now, &self.rules);
            let thin = self.thin(points, template, now);
            let need = if thin {
                self.rules.promote_thin
            } else {
                self.rules.promote_after
            };
            if pairs.len() < need {
                why = format!(
                    "{} scored forecasts of {template} in the window; a promotion needs {need}",
                    pairs.len()
                );
                continue;
            }
            let below: Vec<f64> = pairs.iter().map(|p| p.0).collect();
            let above: Vec<f64> = pairs.iter().map(|p| p.1).collect();
            let seed = seed_of(&(entity.as_str(), target, template.as_str(), now.0));
            let gap = paired_gap(
                &below,
                &above,
                self.rules.promotion_level,
                self.rules.resamples,
                seed,
            )
            .map_err(LearnError::Invalid)?;
            if gap.low > 0.0 {
                return Ok(Move::Promoted {
                    from: class,
                    to: up,
                    template: template.clone(),
                    scored: pairs.len(),
                    thin,
                    gap,
                });
            }
            why = format!(
                "the paired gap on {template} is {:.3} to {:.3}: not clear of zero",
                gap.low, gap.high
            );
        }
        Ok(Move::Held { why })
    }

    /// A question that settles less than once a month: its questions about the entity,
    /// scored by `now`, are on average more than 30 days apart. Two are needed to say.
    fn thin(
        &self,
        points: &BTreeMap<Class, Points>,
        template: &QuestionTemplateId,
        now: Time,
    ) -> bool {
        let mut questions: BTreeMap<Time, Time> = BTreeMap::new();
        for p in points.values() {
            for ((t, opened), point) in p {
                if t == template && point.at <= now {
                    let at = questions.entry(*opened).or_insert(point.at);
                    *at = (*at).min(point.at);
                }
            }
        }
        let (Some(first), Some(last)) = (questions.values().min(), questions.values().max()) else {
            return false;
        };
        let gaps = questions.len().saturating_sub(1);
        gaps > 0 && (last.0 - first.0) as f64 / gaps as f64 > 30.0 * 86_400.0
    }

    fn record(
        &self,
        schema: &Schema,
        rungs: &Rungs,
        entity: &EntityId,
        m: &Move,
        now: Time,
    ) -> Result<()> {
        let (to, kind, template, thin, scored, low, gap, high, why) = match m {
            Move::Promoted {
                from,
                to,
                template,
                scored,
                thin,
                gap,
            } => (
                *to,
                "promote",
                template,
                *thin,
                *scored,
                Some(gap.low),
                gap.estimate,
                Some(gap.high),
                format!(
                    "{} beat {} on {scored} scored forecasts{}",
                    to.name(),
                    from.name(),
                    if *thin { " (thin)" } else { "" }
                ),
            ),
            Move::Demoted {
                from,
                to,
                template,
                scored,
                score,
                beneath,
            } => (
                *to,
                "demote",
                template,
                false,
                *scored,
                None,
                score - beneath,
                None,
                format!(
                    "{}'s rolling score {score:.3} fell below {beneath:.3} beneath it",
                    from.name()
                ),
            ),
            Move::Held { .. } => return Ok(()),
        };
        // When fitted replaces assumed, the figure you stated is kept with the move.
        let stated = match (m, rungs.steps.get(&Class::Assumed)) {
            (
                Move::Promoted {
                    from: Class::Assumed,
                    ..
                },
                Some(assumed),
            ) => self
                .assumed(schema, assumed, entity, now)?
                .map(|a| to_json(&(assumed.as_str(), a.range))),
            _ => None,
        };
        let behaviour = rungs.steps[&to].clone();
        self.db.write_sql(|tx| {
            let last: Option<u32> = tx.query_row(
                "SELECT max(n) FROM learn_classes WHERE entity = ?1 AND target = ?2",
                params![entity.as_str(), target_key(&rungs.target)],
                |r| r.get(0),
            )?;
            tx.execute(
                "INSERT INTO learn_classes
                 (entity, target, n, class, behaviour, move, template, thin, scored, low, gap,
                  high, stated, why, at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
                params![
                    entity.as_str(),
                    target_key(&rungs.target),
                    last.unwrap_or(0) + 1,
                    to.name(),
                    behaviour.as_str(),
                    kind,
                    template.as_str(),
                    thin,
                    scored as i64,
                    low,
                    gap,
                    high,
                    stated,
                    why,
                    now.0
                ],
            )
        })?;
        Ok(())
    }

    /// The figure you stated, beside the fitted one, for a month after fitted replaced
    /// assumed, while fitted is still the class.
    pub fn beside(
        &self,
        schema: &Schema,
        entity: &EntityId,
        kind: &KindId,
        target: &Target,
        at: Time,
    ) -> Result<Option<Beside>> {
        let rungs = Rungs::of(schema, kind, target);
        let Some(standing) = self.standing_on(&rungs, entity, at)? else {
            return Ok(None);
        };
        if standing.class != Class::Fitted {
            return Ok(None);
        }
        let row: Option<(String, i64)> = self
            .db
            .read_sql(|c| {
                let mut q = c.prepare(
                    "SELECT stated, at FROM learn_classes
                     WHERE entity = ?1 AND target = ?2 AND at <= ?3 AND move = 'promote'
                       AND stated IS NOT NULL
                     ORDER BY n DESC LIMIT 1",
                )?;
                q.query_map(params![entity.as_str(), target_key(target), at.0], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })?
                .collect::<std::result::Result<Vec<_>, _>>()
            })?
            .into_iter()
            .next();
        let Some((stated, since)) = row else {
            return Ok(None);
        };
        let until = Time(since + self.rules.beside.0);
        if at >= until {
            return Ok(None);
        }
        let (assumed, stated): (String, AssumedRange) = from_json(&stated, "a stated figure")?;
        Ok(Some(Beside {
            stated,
            assumed: BehaviourId::new(assumed),
            fitted: standing.behaviour,
            since: Time(since),
            until,
        }))
    }

    /// Every move of an entity's variable, oldest first: the class it moved to, the move,
    /// why, and when.
    pub fn moves(
        &self,
        entity: &EntityId,
        target: &Target,
    ) -> Result<Vec<(Class, String, String, Time)>> {
        let rows: Vec<(String, String, String, i64)> = self.db.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT class, move, why, at FROM learn_classes
                 WHERE entity = ?1 AND target = ?2 ORDER BY n",
            )?;
            q.query_map(params![entity.as_str(), target_key(target)], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?
            .collect()
        })?;
        rows.into_iter()
            .map(|(c, m, why, at)| Ok((Class::parse(&c)?, m, why, Time(at))))
            .collect()
    }
}
