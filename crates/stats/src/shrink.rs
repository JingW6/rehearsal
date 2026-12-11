//! Shrinking (§08 "Shrinking"): every choice shrinks toward one anchor, your record for
//! the template, by the same weight, 20 ÷ (20 + scored forecasts). So the gaps between
//! choices always narrow, and narrow less as the record grows.

use kernel::questions::Distribution;

/// The number of scored forecasts at which the anchor and the runs weigh the same.
pub const ANCHOR_WEIGHT: f64 = 20.0;

/// The anchor's weight after `scored` scored forecasts.
pub fn weight(scored: usize) -> f64 {
    ANCHOR_WEIGHT / (ANCHOR_WEIGHT + scored as f64)
}

/// One number moved toward the anchor.
pub fn shrink(value: f64, anchor: f64, scored: usize) -> f64 {
    let w = weight(scored);
    w * anchor + (1.0 - w) * value
}

/// A distribution moved toward the anchor: each outcome's probability, or each
/// quantile's value, by the same weight. The anchor has the same outcomes, or the same
/// unit and quantile levels.
pub fn shrink_distribution(
    d: &Distribution,
    anchor: &Distribution,
    scored: usize,
) -> Result<Distribution, String> {
    match (d, anchor) {
        (Distribution::Outcomes(p), Distribution::Outcomes(a)) => {
            if !p.keys().eq(a.keys()) {
                return Err("the anchor's outcomes are not the forecast's".into());
            }
            Ok(Distribution::Outcomes(
                p.iter()
                    .map(|(k, v)| (k.clone(), shrink(*v, a[k], scored)))
                    .collect(),
            ))
        }
        (
            Distribution::Quantiles { unit, points },
            Distribution::Quantiles {
                unit: anchor_unit,
                points: a,
            },
        ) => {
            if unit != anchor_unit
                || points.len() != a.len()
                || points.iter().zip(a).any(|(p, q)| p.level != q.level)
            {
                return Err("the anchor's unit or quantile levels are not the forecast's".into());
            }
            let mut points = points.clone();
            for (p, q) in points.iter_mut().zip(a) {
                p.value = shrink(p.value, q.value, scored);
            }
            Ok(Distribution::Quantiles {
                unit: unit.clone(),
                points,
            })
        }
        _ => Err("the anchor is not in the forecast's answer shape".into()),
    }
}
