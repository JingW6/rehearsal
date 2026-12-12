//! Exact quantities for number questions with a `decimal:XXX` unit. File values
//! keep their scale. Arithmetic, ordering and means use ratios of arbitrary-size
//! integers, including when an aggregate mean has a repeating expansion.

use std::{cmp::Ordering, fmt, str::FromStr};

use num_bigint::BigInt;
use num_rational::BigRational;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Hundredths, in the same order as the kernel's five empirical quantiles.
/// A fixed grid makes losses comparable and the per-forecast mean finite in base 10.
const LEVELS: [usize; 5] = [10, 25, 50, 75, 90];

pub fn valid_unit(unit: &str) -> bool {
    unit.len() == 3 && unit.bytes().all(|b| b.is_ascii_uppercase())
}

/// Decimal strings on the wire. Equality is numeric, so extra trailing zeroes
/// alone never cause a correction.
#[derive(Clone, Debug, Eq)]
pub struct Decimal {
    value: BigRational,
    scale: u32,
    preserve_scale: bool,
}

impl PartialEq for Decimal {
    fn eq(&self, other: &Self) -> bool {
        self.value == other.value
    }
}

impl Ord for Decimal {
    fn cmp(&self, other: &Self) -> Ordering {
        self.value.cmp(&other.value)
    }
}

impl PartialOrd for Decimal {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl FromStr for Decimal {
    type Err = &'static str;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let digits = text.strip_prefix('-').unwrap_or(text);
        let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
        if whole.is_empty()
            || text.ends_with('.')
            || (whole.starts_with('0') && whole.len() > 1)
            || !whole
                .bytes()
                .chain(fraction.bytes())
                .all(|b| b.is_ascii_digit())
        {
            return Err("expected a signed plain decimal string");
        }
        let scale = u32::try_from(fraction.len()).map_err(|_| "too many decimal places")?;
        let coefficient = text
            .replace('.', "")
            .parse::<BigInt>()
            .map_err(|_| "invalid decimal")?;
        Ok(Self {
            value: BigRational::new(coefficient, BigInt::from(10).pow(scale)),
            scale,
            preserve_scale: true,
        })
    }
}

impl fmt::Display for Decimal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Only a cross-forecast mean can repeat. Round just its printed copy.
        let scaled = &self.value * BigInt::from(10).pow(self.scale);
        let n = scaled.round().to_integer();
        let scale = self.scale as usize;
        let digits = format!("{:0>width$}", n.magnitude().to_string(), width = scale + 1);
        let (whole, tail) = digits.split_at(digits.len() - scale);
        let tail = if self.preserve_scale {
            tail
        } else {
            tail.trim_end_matches('0')
        };
        if n.sign() == num_bigint::Sign::Minus {
            f.write_str("-")?;
        }
        f.write_str(whole)?;
        if !tail.is_empty() {
            write!(f, ".{tail}")?;
        }
        Ok(())
    }
}

impl Serialize for Decimal {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Decimal {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        String::deserialize(d)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Amount {
    pub unit: String,
    pub amount: Decimal,
}

impl fmt::Display for Amount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.amount, self.unit)
    }
}

impl Decimal {
    fn computed(value: BigRational, scale: u32) -> Self {
        Self {
            value,
            scale,
            preserve_scale: false,
        }
    }

    /// Same linear interpolation between adjacent order statistics as ordinary
    /// numbers. Multiplication by a percentile adds at most two decimal places.
    pub fn quantiles(mut xs: Vec<&Self>) -> Option<[Self; 5]> {
        let last = xs.len().checked_sub(1)?;
        xs.sort_unstable();
        Some(LEVELS.map(|p| {
            let (lo, rem) = (last * p / 100, last * p % 100);
            let a = xs[lo];
            let b = xs[(lo + 1).min(last)];
            let delta = (&b.value - &a.value) * BigInt::from(rem) / BigInt::from(100);
            Self::computed(&a.value + delta, a.scale.max(b.scale) + 2)
        }))
    }

    /// The mean of the five pinball losses. Division by 500 adds at most three places.
    pub(crate) fn pinball(&self, points: &[Self; 5]) -> Self {
        let mut scale = self.scale;
        let mut sum = BigRational::default();
        for (point, level) in points.iter().zip(LEVELS) {
            scale = scale.max(point.scale);
            sum += if self >= point {
                (&self.value - &point.value) * BigInt::from(level)
            } else {
                (&point.value - &self.value) * BigInt::from(100 - level)
            };
        }
        Self::computed(sum / BigInt::from(500), scale + 3)
    }

    /// Interval scores for the 80% and 50% central intervals, widest first.
    pub fn intervals(&self, points: &[Self; 5]) -> [Self; 2] {
        [(0, 4, 10), (1, 3, 4)].map(|(lo, hi, factor)| {
            let (a, b) = (&points[lo], &points[hi]);
            let outside = &self.value - &self.clamp(a, b).value;
            let penalty = if self < a { -outside } else { outside };
            Self::computed(
                &b.value - &a.value + penalty * BigInt::from(factor),
                self.scale.max(a.scale).max(b.scale),
            )
        })
    }

    pub(crate) fn mean(xs: &[&Self]) -> Self {
        let total: BigRational = xs.iter().map(|x| &x.value).sum();
        let scale = xs.iter().map(|x| x.scale).max().unwrap_or(0);
        Self::computed(total / BigInt::from(xs.len()), scale + 12)
    }
}
