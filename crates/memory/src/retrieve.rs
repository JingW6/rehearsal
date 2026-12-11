//! Retrieval (Builds 8, 10, 11; design §07 "Retrieval"): nothing recorded after the as-of
//! time is read, so a backtest sees what the app knew then. The whole card and the active
//! beliefs are loaded while they fit the prompt budget. Beyond that, full-text and vector
//! search are fused by rank, and each hit is scored by relevance, importance and
//! activation, weighted by the trust of its source. Activation rises with recent and
//! frequent use and decays with time. Candidates are never put in a voice prompt.

use std::collections::{BTreeMap, BTreeSet};

use kernel::nouns::{BeliefState, EntityId, SourceId, Time};
use store::rusqlite::params;

use crate::belief::BeliefView;
use crate::card::{Card, render};
use crate::episode::{Line, item};
use crate::text::{list, tokens, words};
use crate::{Memory, Result, embed};

/// Reciprocal rank fusion: a hit at rank r in a list adds 1 / (K + r).
const K: f64 = 60.0;
/// Below this cosine a text shares nothing with the query.
const FLOOR: f32 = 0.15;
const RELEVANCE: f64 = 0.6;
const IMPORTANCE: f64 = 0.2;
const ACTIVATION: f64 = 0.2;

/// Who the prompt is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    /// A voice prompt: active beliefs only.
    Voice,
    /// Anything else: candidates too, labelled as such.
    Other,
}

/// What to retrieve.
#[derive(Clone, Debug, PartialEq)]
pub struct Query {
    pub about: EntityId,
    pub text: String,
    /// Nothing recorded after this is read.
    pub as_of: Time,
    /// The prompt budget, in tokens.
    pub budget: usize,
    pub purpose: Purpose,
    /// Trust per source, from 0 to 1; a source not named is trusted fully.
    pub trust: BTreeMap<SourceId, f64>,
    /// Record each item returned as a use at the as-of time, for activation.
    pub record_use: bool,
}

/// One retrieved item.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Belief(Box<BeliefView>),
    Episode {
        id: String,
        recorded_at: Time,
        lines: Vec<Line>,
        importance: f64,
        score: f64,
        /// Its rank in the full-text search and in the vector search, where it was found.
        full_text: Option<usize>,
        vector: Option<usize>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Retrieved {
    /// The whole card and every active belief fit the budget.
    pub whole: bool,
    pub card: Option<Card>,
    pub items: Vec<Item>,
    pub tokens: usize,
}

/// A hit before it is taken.
struct Hit {
    key: String,
    score: f64,
    cost: usize,
    item: Item,
}

/// A full-text query that matches any of the words, each taken literally.
fn fts_query(text: &str) -> Option<String> {
    let words = words(text);
    (!words.is_empty()).then(|| {
        words
            .iter()
            .map(|w| format!("\"{w}\""))
            .collect::<Vec<_>>()
            .join(" OR ")
    })
}

impl Memory<'_> {
    pub fn retrieve(&self, q: &Query) -> Result<Retrieved> {
        let eligible = |v: &BeliefView| match q.purpose {
            Purpose::Voice => v.belief.state == BeliefState::Active,
            Purpose::Other => v.belief.state != BeliefState::Closed,
        };
        let views: Vec<BeliefView> = self
            .beliefs(&q.about, q.as_of)?
            .into_iter()
            .filter(eligible)
            .collect();
        let card = self.card(&q.about, q.as_of)?.map(|mut c| {
            if q.purpose == Purpose::Voice {
                c.rows.retain(|r| r.state == BeliefState::Active);
            }
            c
        });
        let active: Vec<&BeliefView> = views
            .iter()
            .filter(|v| v.belief.state == BeliefState::Active)
            .collect();
        let card_cost = card.as_ref().map_or(0, |c| tokens(&render(c)));
        let active_cost: usize = active.iter().map(|v| tokens(&v.claim.text())).sum();
        let whole = card_cost + active_cost <= q.budget;

        let mut items = Vec::new();
        let mut taken: BTreeSet<String> = BTreeSet::new();
        let mut used = 0;
        let card = if whole {
            used = card_cost + active_cost;
            for v in active {
                taken.insert(v.belief.id.0.clone());
                items.push(Item::Belief(Box::new(v.clone())));
            }
            card
        } else {
            None
        };
        for hit in self.search(q, &views, &taken)? {
            if used + hit.cost <= q.budget {
                used += hit.cost;
                taken.insert(hit.key);
                items.push(hit.item);
            }
        }
        if q.record_use && !taken.is_empty() {
            let w = self.lock();
            let _g = w.hold();
            self.db.write_sql(|tx| {
                for key in &taken {
                    tx.execute(
                        "INSERT INTO memory_uses (item, at) VALUES (?1, ?2)",
                        params![key, q.as_of.0],
                    )?;
                }
                Ok(())
            })?;
        }
        Ok(Retrieved {
            whole,
            card,
            items,
            tokens: used,
        })
    }

    /// Hits among the person's episodes and the eligible beliefs not taken, best first.
    fn search(
        &self,
        q: &Query,
        views: &[BeliefView],
        taken: &BTreeSet<String>,
    ) -> Result<Vec<Hit>> {
        let episodes: Vec<(String, f64)> = self.db.read_sql(|c| {
            let mut s = c.prepare(
                "SELECT e.id, e.importance FROM memory_episodes e
                 JOIN memory_people p ON p.episode = e.id
                 WHERE p.entity = ?1 AND e.recorded_at <= ?2 ORDER BY e.id",
            )?;
            s.query_map(params![q.about.as_str(), q.as_of.0], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?
            .collect()
        })?;
        let mut pool: BTreeMap<String, f64> = episodes
            .iter()
            .map(|(id, importance)| (item(id), *importance))
            .collect();
        let beliefs: BTreeMap<String, &BeliefView> = views
            .iter()
            .filter(|v| !taken.contains(v.belief.id.as_str()))
            .map(|v| (v.belief.id.0.clone(), v))
            .collect();
        for (key, v) in &beliefs {
            pool.insert(key.clone(), v.belief.confidence);
        }
        if pool.is_empty() {
            return Ok(Vec::new());
        }
        let keys = list(&pool.keys().collect::<Vec<_>>());

        // Full text, best first.
        let mut full_text: BTreeMap<String, usize> = BTreeMap::new();
        if let Some(fts) = fts_query(&q.text) {
            let found: Vec<String> = self.db.read_sql(|c| {
                let mut s = c.prepare(
                    "SELECT item FROM memory_search WHERE memory_search MATCH ?1
                     AND item IN (SELECT value FROM json_each(?2)) ORDER BY rank, item",
                )?;
                s.query_map(params![fts, keys], |r| r.get(0))?.collect()
            })?;
            for (i, key) in found.into_iter().enumerate() {
                full_text.entry(key).or_insert(i + 1);
            }
        }
        // Vectors, nearest first.
        let query = embed::embed(&q.text);
        let stored: Vec<(String, Vec<u8>)> = self.db.read_sql(|c| {
            let mut s = c.prepare(
                "SELECT item, embedding FROM memory_vectors
                 WHERE model = ?1 AND item IN (SELECT value FROM json_each(?2))",
            )?;
            s.query_map(params![embed::MODEL, keys], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect()
        })?;
        let mut near: Vec<(f32, String)> = stored
            .into_iter()
            .map(|(key, bytes)| (embed::cosine(&query, &embed::from_bytes(&bytes)), key))
            .filter(|(cos, _)| *cos >= FLOOR)
            .collect();
        near.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        let vector: BTreeMap<String, usize> = near
            .into_iter()
            .enumerate()
            .map(|(i, (_, key))| (key, i + 1))
            .collect();

        let found: BTreeSet<&String> = full_text.keys().chain(vector.keys()).collect();
        let uses = self.uses(
            &found.iter().map(|k| k.as_str()).collect::<Vec<_>>(),
            q.as_of,
        )?;
        let mut hits = Vec::new();
        for key in found {
            let (ft, vr) = (full_text.get(key).copied(), vector.get(key).copied());
            let fused: f64 = [ft, vr]
                .iter()
                .flatten()
                .map(|r| 1.0 / (K + *r as f64))
                .sum();
            let relevance = fused / (2.0 / (K + 1.0));
            let activation = self.activation_of(
                uses.get(key.as_str()).map_or(&[][..], Vec::as_slice),
                q.as_of,
            );
            let importance = pool[key];
            let base = RELEVANCE * relevance + IMPORTANCE * importance + ACTIVATION * activation;
            if let Some(v) = beliefs.get(key) {
                hits.push(Hit {
                    key: key.clone(),
                    score: base,
                    cost: tokens(&v.claim.text()),
                    item: Item::Belief(Box::new((*v).clone())),
                });
                continue;
            }
            let id = key.trim_start_matches("episode/");
            let Some((episode, recorded_at)) = self.episode(id)? else {
                continue;
            };
            let trust = episode
                .lines
                .iter()
                .map(|l| {
                    q.trust
                        .get(&l.source)
                        .copied()
                        .unwrap_or(1.0)
                        .clamp(0.0, 1.0)
                })
                .fold(1.0, f64::min);
            let score = base * trust;
            hits.push(Hit {
                key: key.clone(),
                score,
                cost: tokens(&episode.text()),
                item: Item::Episode {
                    id: episode.id.clone(),
                    recorded_at,
                    importance: episode.importance,
                    lines: episode.lines,
                    score,
                    full_text: ft,
                    vector: vr,
                },
            });
        }
        hits.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.key.cmp(&b.key)));
        Ok(hits)
    }

    /// The uses of items recorded by `as_of`.
    fn uses(&self, keys: &[&str], as_of: Time) -> Result<BTreeMap<String, Vec<Time>>> {
        let rows: Vec<(String, i64)> = self.db.read_sql(|c| {
            let mut s = c.prepare(
                "SELECT item, at FROM memory_uses
                 WHERE item IN (SELECT value FROM json_each(?1)) AND at <= ?2",
            )?;
            s.query_map(params![list(keys), as_of.0], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect()
        })?;
        let mut uses: BTreeMap<String, Vec<Time>> = BTreeMap::new();
        for (key, at) in rows {
            uses.entry(key).or_default().push(Time(at));
        }
        Ok(uses)
    }

    /// Activation from uses: B = ln Σ t^−d over the hours since each use (at least one),
    /// squashed to 0..1 as e^B / (1 + e^B). Never used is 0.
    fn activation_of(&self, uses: &[Time], at: Time) -> f64 {
        let sum: f64 = uses
            .iter()
            .filter(|u| **u <= at)
            .map(|u| {
                let hours = (at.0 - u.0) as f64 / 3_600.0;
                hours.max(1.0).powf(-self.rules.decay)
            })
            .sum();
        sum / (1.0 + sum)
    }

    /// An item's activation at a time, from its uses recorded by then: `episode/<id>` or
    /// a belief id.
    pub fn activation(&self, item: &str, at: Time) -> Result<f64> {
        let uses = self.uses(&[item], at)?;
        Ok(self.activation_of(uses.get(item).map_or(&[][..], Vec::as_slice), at))
    }
}
