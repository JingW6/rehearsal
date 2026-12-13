//! Exact amounts of money for the forms that write them. An amount is read from a plain
//! decimal string, such as `-1234.50`, the way the kernel's decimal contract stores it,
//! and is written back the same way: whole units of its last place, never a float. Sums
//! keep the larger number of places, products the places of both.

use std::cmp::Ordering;
use std::fmt;

use num_bigint::{BigInt, Sign};

use kernel::nouns::Value;

/// An amount: `units` of 10 to the power of minus `scale`.
#[derive(Clone, Debug)]
pub(crate) struct Dec {
    units: BigInt,
    scale: u32,
}

impl Dec {
    /// A plain decimal string: an optional minus, digits with no leading zero, and an
    /// optional point followed by digits. Anything else, such as `1,234.50` or `1e3`, is
    /// not an amount.
    pub fn parse(text: &str) -> Option<Dec> {
        let digits = text.strip_prefix('-').unwrap_or(text);
        let (whole, fraction) = match digits.split_once('.') {
            Some((w, f)) if !f.is_empty() => (w, f),
            Some(_) => return None,
            None => (digits, ""),
        };
        let plain = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
        if whole.is_empty()
            || (whole.len() > 1 && whole.starts_with('0'))
            || !plain(whole)
            || !plain(fraction)
        {
            return None;
        }
        let mut units: BigInt = format!("{whole}{fraction}").parse().ok()?;
        if text.starts_with('-') {
            units = -units;
        }
        Some(Dec {
            units,
            scale: u32::try_from(fraction.len()).ok()?,
        })
    }

    /// A number as written in shortest form, which reads back as the same number: `0.1`
    /// is one tenth, not the binary fraction nearest it.
    pub fn from_number(n: f64) -> Option<Dec> {
        n.is_finite().then(|| Dec::parse(&n.to_string()))?
    }

    /// An amount held in a value: a decimal string, or a number.
    pub fn of(value: &Value) -> Option<Dec> {
        match value {
            Value::Text(t) => Dec::parse(t),
            Value::Number(n) => Dec::from_number(*n),
            _ => None,
        }
    }

    /// The nearest number, for comparing with times and rates; never written back.
    pub fn to_f64(&self) -> f64 {
        self.to_string().parse().unwrap_or(f64::NAN)
    }

    fn at_scale(&self, scale: u32) -> BigInt {
        &self.units * BigInt::from(10).pow(scale - self.scale)
    }

    pub fn add(&self, other: &Dec) -> Dec {
        let scale = self.scale.max(other.scale);
        Dec {
            units: self.at_scale(scale) + other.at_scale(scale),
            scale,
        }
    }

    pub fn sub(&self, other: &Dec) -> Dec {
        let scale = self.scale.max(other.scale);
        Dec {
            units: self.at_scale(scale) - other.at_scale(scale),
            scale,
        }
    }

    pub fn mul(&self, other: &Dec) -> Dec {
        Dec {
            units: &self.units * &other.units,
            scale: self.scale + other.scale,
        }
    }
}

impl PartialEq for Dec {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Dec {}

impl Ord for Dec {
    fn cmp(&self, other: &Self) -> Ordering {
        let scale = self.scale.max(other.scale);
        self.at_scale(scale).cmp(&other.at_scale(scale))
    }
}

impl PartialOrd for Dec {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Dec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let scale = self.scale as usize;
        let digits = format!("{:0>width$}", self.units.magnitude(), width = scale + 1);
        let (whole, fraction) = digits.split_at(digits.len() - scale);
        // Zero has no sign, so `-0.00` is written `0.00`.
        if self.units.sign() == Sign::Minus {
            f.write_str("-")?;
        }
        f.write_str(whole)?;
        if !fraction.is_empty() {
            write!(f, ".{fraction}")?;
        }
        Ok(())
    }
}
