//! Tie strength for one pair of people (Build 6; design §04 "Relation": "between people,
//! tie strength comes from recency, age of the relationship, words exchanged and mutual
//! contacts, not message count").
//!
//! Two people have exchanged words in an episode when both took part in it: each is
//! among the people it is about, or wrote a line of it. You are `me`, and you take part in
//! every episode, since each came from your own sources. Only lines dated before the
//! as-of time, in episodes stored by then, count, and only their words.
//!
//! The number of messages is never an input: the same words in one message or in ten
//! give the same tie.

use std::collections::{BTreeMap, BTreeSet};

use kernel::nouns::Time;
use store::rusqlite::params;

use crate::text::words;
use crate::{Memory, MemoryError, Result};

/// How the four signals weigh, and how fast each saturates. Defaults proposed here, and a
/// setting: nothing in the design fixes them.
#[derive(Clone, Debug, PartialEq)]
pub struct TieWeights {
    pub recency: f64,
    pub age: f64,
    pub words: f64,
    pub mutual: f64,
    /// The days over which recency falls to a third.
    pub recency_days: f64,
    /// The days of shared history at which age is two thirds of its weight.
    pub age_days: f64,
    /// The words exchanged at which words are two thirds of their weight.
    pub words_scale: f64,
    /// The mutual contacts at which they are two thirds of their weight.
    pub mutual_scale: f64,
}

impl Default for TieWeights {
    fn default() -> Self {
        TieWeights {
            recency: 0.35,
            age: 0.15,
            words: 0.35,
            mutual: 0.15,
            recency_days: 30.0,
            age_days: 180.0,
            words_scale: 2000.0,
            mutual_scale: 3.0,
        }
    }
}

/// The tie between two people as of a time.
#[derive(Clone, Debug, PartialEq)]
pub struct Tie {
    pub a: String,
    pub b: String,
    pub as_of: Time,
    /// From 0 (no tie) to 1.
    pub strength: f64,
    /// Days since they last exchanged words; none if they never have.
    pub days_since: Option<f64>,
    /// Days from the first exchange to the as-of time.
    pub age_days: f64,
    /// Words they wrote in exchanges with each other.
    pub words: usize,
    /// People both have exchanged words with, you aside.
    pub mutual: usize,
}

/// An episode and one person it is about.
type About = (String, String);

/// One line of a stored episode, as tie strength reads it.
struct Said {
    episode: String,
    author: String,
    at: Time,
    words: usize,
}

const DAY: f64 = 86_400.0;

/// You, in an episode's lines.
const ME: &str = "me";

impl Memory<'_> {
    /// Tie strength between two people (entity ids, or `me`) as of a time, with the
    /// default weights.
    pub fn tie(&self, a: &str, b: &str, as_of: Time) -> Result<Tie> {
        self.tie_with(a, b, as_of, &TieWeights::default())
    }

    pub fn tie_with(&self, a: &str, b: &str, as_of: Time, w: &TieWeights) -> Result<Tie> {
        if a == b || a.is_empty() || b.is_empty() {
            return Err(MemoryError::Invalid(
                "a tie is between two different people".into(),
            ));
        }
        let (people, said) = self.exchanges(as_of)?;
        let mut party: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for (episode, who) in &people {
            party.entry(episode).or_default().insert(who);
        }
        for s in &said {
            party.entry(&s.episode).or_default().insert(&s.author);
        }
        for p in party.values_mut() {
            p.insert(ME);
        }
        let joined: BTreeSet<&str> = party
            .iter()
            .filter(|(_, p)| p.contains(a) && p.contains(b))
            .map(|(e, _)| *e)
            .collect();
        let contacts = |who: &str| -> BTreeSet<&str> {
            party
                .values()
                .filter(|p| p.contains(who))
                .flat_map(|p| p.iter().copied())
                .filter(|c| *c != a && *c != b && *c != ME)
                .collect()
        };
        let mutual = contacts(a).intersection(&contacts(b)).count();

        let theirs: Vec<&Said> = said
            .iter()
            .filter(|s| joined.contains(s.episode.as_str()) && (s.author == a || s.author == b))
            .collect();
        let words: usize = theirs.iter().map(|s| s.words).sum();
        let first = theirs.iter().map(|s| s.at).min();
        let last = theirs.iter().map(|s| s.at).max();
        let days = |t: Time| (as_of.0 - t.0) as f64 / DAY;
        let days_since = last.map(days);
        let age_days = first.map_or(0.0, days);

        let grow = |x: f64, scale: f64| 1.0 - (-x / scale).exp();
        let strength = match days_since {
            None => 0.0,
            Some(since) => {
                w.recency * (-since / w.recency_days).exp()
                    + w.age * grow(age_days, w.age_days)
                    + w.words * grow(words as f64, w.words_scale)
                    + w.mutual * grow(mutual as f64, w.mutual_scale)
            }
        };
        Ok(Tie {
            a: a.to_owned(),
            b: b.to_owned(),
            as_of,
            strength: strength.clamp(0.0, 1.0),
            days_since,
            age_days,
            words,
            mutual,
        })
    }

    /// Who each stored episode is about, as (episode, person), and its lines dated before
    /// `as_of`, in episodes stored by then.
    fn exchanges(&self, as_of: Time) -> Result<(Vec<About>, Vec<Said>)> {
        Ok(self.db.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT p.episode, p.entity FROM memory_people p
                 JOIN memory_episodes e ON e.id = p.episode WHERE e.recorded_at <= ?1",
            )?;
            let people = q
                .query_map(params![as_of.0], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<Result<Vec<_>, _>>()?;
            let mut q = c.prepare(
                "SELECT l.episode, l.author, l.at, l.text FROM memory_lines l
                 JOIN memory_episodes e ON e.id = l.episode
                 WHERE e.recorded_at <= ?1 AND l.at < ?1",
            )?;
            let said = q
                .query_map(params![as_of.0], |r| {
                    Ok(Said {
                        episode: r.get(0)?,
                        author: r.get(1)?,
                        at: Time(r.get(2)?),
                        words: words(&r.get::<_, String>(3)?).len(),
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?;
            Ok((people, said))
        })?)
    }
}
