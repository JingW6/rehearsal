//! Calibration maps, from a raw probability to a calibrated one (§07 "Calibration",
//! §08 "Calibration"): a sigmoid (Platt) map, an isotonic map, and the calibration error
//! that widens an interval.

use crate::logistic::{logit, sigmoid};

/// Shares of runs can be exactly 0 or 1. A Platt map reads them as this far inside.
pub const CLIP: f64 = 1e-3;

fn clipped_logit(p: f64) -> f64 {
    logit(p.clamp(CLIP, 1.0 - CLIP))
}

/// A sigmoid map on the logit of the raw probability:
/// `calibrated = sigmoid(a * logit(p) + b)`. `a = 1, b = 0` changes nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Platt {
    pub a: f64,
    pub b: f64,
}

impl Platt {
    /// Fit by maximum likelihood on Platt's smoothed targets: a yes counts as
    /// `(yes + 1) / (yes + 2)` and a no as `1 / (no + 2)`, so the map never reaches 0 or 1
    /// (Platt 1999).
    pub fn fit(p: &[f64], y: &[bool]) -> Result<Platt, String> {
        check(p, y)?;
        let yes = y.iter().filter(|h| **h).count() as f64;
        let no = y.len() as f64 - yes;
        let f: Vec<f64> = p.iter().map(|v| clipped_logit(*v)).collect();
        let t: Vec<f64> = y
            .iter()
            .map(|h| {
                if *h {
                    (yes + 1.0) / (yes + 2.0)
                } else {
                    1.0 / (no + 2.0)
                }
            })
            .collect();
        let loss = |a: f64, b: f64| -> f64 {
            f.iter()
                .zip(&t)
                .map(|(f, t)| {
                    let z = a * f + b;
                    z.max(0.0) + (-z.abs()).exp().ln_1p() - t * z
                })
                .sum()
        };
        // Newton's method with a halving line search; the loss is convex.
        let (mut a, mut b) = (0.0, 0.0);
        for _ in 0..200 {
            let (mut ga, mut gb, mut haa, mut hab, mut hbb) = (0.0, 0.0, 0.0, 0.0, 0.0);
            for (f, t) in f.iter().zip(&t) {
                let s = sigmoid(a * f + b);
                let w = s * (1.0 - s);
                ga += (s - t) * f;
                gb += s - t;
                haa += w * f * f;
                hab += w * f;
                hbb += w;
            }
            let det = haa * hbb - hab * hab;
            if det <= 0.0 {
                return Err("the raw probabilities do not vary, so no map can be fitted".into());
            }
            let (da, db) = ((hbb * ga - hab * gb) / det, (haa * gb - hab * ga) / det);
            let before = loss(a, b);
            let mut step = 1.0;
            while step > 1e-10 && loss(a - step * da, b - step * db) > before {
                step /= 2.0;
            }
            a -= step * da;
            b -= step * db;
            if (step * da).abs() < 1e-14 && (step * db).abs() < 1e-14 {
                break;
            }
        }
        Ok(Platt { a, b })
    }

    pub fn map(&self, p: f64) -> f64 {
        sigmoid(self.a * clipped_logit(p) + self.b)
    }
}

/// An isotonic map: the non-decreasing step fit by pooling adjacent violators, read
/// linearly between the raw probabilities seen and held flat outside them.
#[derive(Clone, Debug, PartialEq)]
pub struct Isotonic {
    xs: Vec<f64>,
    ys: Vec<f64>,
}

impl Isotonic {
    pub fn fit(p: &[f64], y: &[bool]) -> Result<Isotonic, String> {
        check(p, y)?;
        let mut pairs: Vec<(f64, f64)> = p
            .iter()
            .zip(y)
            .map(|(p, y)| (*p, f64::from(u8::from(*y))))
            .collect();
        pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
        // Equal raw values first become one point, weighted by how many there were.
        let mut points: Vec<(f64, f64, f64)> = Vec::new(); // (x, sum of y, weight)
        for (x, y) in pairs {
            match points.last_mut() {
                Some(last) if last.0 == x => {
                    last.1 += y;
                    last.2 += 1.0;
                }
                _ => points.push((x, y, 1.0)),
            }
        }
        // Pool adjacent violators: blocks of (sum of y, weight, points in block).
        let mut blocks: Vec<(f64, f64, usize)> = Vec::new();
        for &(_, sum, weight) in &points {
            blocks.push((sum, weight, 1));
            while blocks.len() > 1 {
                let (s1, w1, n1) = blocks[blocks.len() - 1];
                let (s0, w0, n0) = blocks[blocks.len() - 2];
                if s0 / w0 <= s1 / w1 {
                    break;
                }
                blocks.pop();
                *blocks.last_mut().expect("two blocks") = (s0 + s1, w0 + w1, n0 + n1);
            }
        }
        let ys = blocks
            .iter()
            .flat_map(|(s, w, n)| std::iter::repeat_n((s / w).clamp(0.0, 1.0), *n))
            .collect();
        Ok(Isotonic {
            xs: points.iter().map(|p| p.0).collect(),
            ys,
        })
    }

    pub fn map(&self, p: f64) -> f64 {
        let (xs, ys) = (&self.xs, &self.ys);
        let last = xs.len() - 1;
        if p <= xs[0] {
            return ys[0];
        }
        if p >= xs[last] {
            return ys[last];
        }
        let i = xs.partition_point(|x| *x <= p);
        let (x0, x1, y0, y1) = (xs[i - 1], xs[i], ys[i - 1], ys[i]);
        y0 + (y1 - y0) * (p - x0) / (x1 - x0)
    }
}

/// The expected calibration error: in `bins` equal bins of the raw probability, the gap
/// between the mean probability and the share that happened, weighted by count.
pub fn calibration_error(p: &[f64], y: &[bool], bins: usize) -> Result<f64, String> {
    check(p, y)?;
    if bins == 0 {
        return Err("at least one bin".into());
    }
    let mut sums = vec![(0.0, 0.0, 0.0); bins]; // (sum of p, sum of y, count)
    for (p, y) in p.iter().zip(y) {
        let b = ((p * bins as f64) as usize).min(bins - 1);
        sums[b].0 += p;
        sums[b].1 += f64::from(u8::from(*y));
        sums[b].2 += 1.0;
    }
    let n = p.len() as f64;
    Ok(sums
        .iter()
        .filter(|(_, _, c)| *c > 0.0)
        .map(|(sp, sy, c)| c / n * (sy / c - sp / c).abs())
        .sum())
}

fn check(p: &[f64], y: &[bool]) -> Result<(), String> {
    if p.is_empty() || p.len() != y.len() {
        return Err("one outcome for each probability, and at least one".into());
    }
    if p.iter().any(|v| !(0.0..=1.0).contains(v)) {
        return Err("a probability is between 0 and 1".into());
    }
    Ok(())
}
