//! Logistic regression, fitted by `linfa-logistic` (design §06: logistic fits come from a
//! crate). The objective is the sum of log losses plus `alpha / 2` times the squared
//! coefficients; the intercept is not penalised, and `alpha = 0` is the plain
//! maximum-likelihood fit.

use linfa::Dataset;
use linfa::traits::Fit;
use linfa_logistic::LogisticRegression;
use ndarray::{Array1, Array2};

/// A fitted logistic model: `p = sigmoid(intercept + coefs · x)`.
#[derive(Clone, Debug, PartialEq)]
pub struct Logistic {
    pub intercept: f64,
    pub coefs: Vec<f64>,
}

impl Logistic {
    /// The probability of a yes for one row of features, in the order fitted.
    pub fn probability(&self, x: &[f64]) -> f64 {
        let z: f64 = self.intercept + self.coefs.iter().zip(x).map(|(w, v)| w * v).sum::<f64>();
        sigmoid(z)
    }
}

/// `1 / (1 + e^-z)`, computed without overflow.
pub fn sigmoid(z: f64) -> f64 {
    if z >= 0.0 {
        1.0 / (1.0 + (-z).exp())
    } else {
        let e = z.exp();
        e / (1.0 + e)
    }
}

/// `ln(p / (1 - p))`.
pub fn logit(p: f64) -> f64 {
    (p / (1.0 - p)).ln()
}

/// Fit one row of features per outcome. Both outcomes must occur.
pub fn fit(x: &[Vec<f64>], y: &[bool], alpha: f64) -> Result<Logistic, String> {
    let k = x.first().map_or(0, Vec::len);
    if x.is_empty() || x.len() != y.len() {
        return Err("a fit needs one row of features for each outcome".into());
    }
    if x.iter().any(|row| row.len() != k) || x.iter().flatten().any(|v| !v.is_finite()) {
        return Err("every row has the same number of finite features".into());
    }
    if !(alpha.is_finite() && alpha >= 0.0) {
        return Err("the penalty is a finite number, zero or more".into());
    }
    let records = Array2::from_shape_vec((x.len(), k), x.concat()).map_err(|e| e.to_string())?;
    let data = Dataset::new(records, Array1::from(y.to_vec()));
    let model = LogisticRegression::default()
        .alpha(alpha)
        .gradient_tolerance(1e-10)
        .max_iterations(5_000)
        .fit(&data)
        .map_err(|e| e.to_string())?;
    Ok(Logistic {
        intercept: model.intercept(),
        coefs: model.params().to_vec(),
    })
}
