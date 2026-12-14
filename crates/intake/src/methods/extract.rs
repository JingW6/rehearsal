//! Local, extractive fallback for readers without an agent. Keep the excerpt and
//! its interpretation separate, even for numbered exercises spanning sentences.
use super::{Kind, classify, passages};
use serde::Deserialize;

pub const LIMIT: usize = 7;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Point {
    pub passage: String,
    pub kind: Kind,
    pub text: String,
}

fn point(passage: &str, body: &str) -> Point {
    let (kind, text) = classify(body);
    Point {
        passage: passage.into(),
        kind,
        text: text.into(),
    }
}

fn exercise(line: &str) -> Option<Point> {
    let (word, rest) = line.split_once(char::is_whitespace)?;
    if !matches!(
        word.to_ascii_lowercase().as_str(),
        "day" | "dia" | "step" | "passo"
    ) {
        return None;
    }
    let rest = rest.trim_start();
    let tail = rest.trim_start_matches(|c: char| c.is_ascii_digit());
    if tail.len() == rest.len() || tail.is_empty() {
        return None;
    }
    // "Day 1, the audit. Track ..." or "Step 2: Ask ...".
    let body = if tail.starts_with(',') {
        tail.split_once('.')?.1.trim()
    } else {
        tail.trim_start_matches(['.', ':', '-', '–', '—', ')', ' '])
    };
    (!body.is_empty() && line.chars().count() <= 700).then(|| point(line, body))
}

pub fn extract(text: &str) -> Vec<Point> {
    let exercises: Vec<_> = text
        .lines()
        .map(str::trim)
        .filter_map(exercise)
        .take(LIMIT)
        .collect();
    if exercises.len() >= 2 {
        return exercises;
    }
    let mut lines = passages(text).peekable();
    let first: Vec<_> = lines.by_ref().take(LIMIT).collect();
    if lines.peek().is_none() {
        return first.into_iter().map(|s| point(s, s)).collect();
    }
    // Prefer explicit labels, then useful questions/actions. Keep the original order in review.
    let mut best = Vec::new();
    for (index, s) in first.into_iter().chain(lines).enumerate() {
        if s.chars().take(701).count() > 700 || best.iter().any(|&(_, _, prev)| prev == s) {
            continue;
        }
        let (kind, body) = classify(s);
        let priority = if body != s {
            0
        } else if kind != Kind::Claim {
            1
        } else {
            2
        };
        best.push((priority, index, s));
        best.sort_unstable();
        best.truncate(LIMIT);
        if best.len() == LIMIT && best.last().unwrap().0 == 0 {
            break;
        }
    }
    best.sort_unstable_by_key(|&(_, index, _)| index);
    best.into_iter().map(|(_, _, s)| point(s, s)).collect()
}
