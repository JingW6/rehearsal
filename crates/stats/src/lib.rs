//! The arithmetic of forecasting (design §06, row "Statistics"; §08, "The numbers the
//! rules use"). Each result here is checked against reference values computed once with
//! an established package and stored in `tests/fixtures/`, with the script that made
//! them.
//!
//! - [`scores`]: the Brier score, (p − y)² for yes or no, and pinball loss, which rank;
//!   the log score and the interval score, which are reported beside them and never
//!   ranked on.
//! - [`logistic`]: logistic regression.
//! - [`survival`]: Kaplan–Meier curves, and the timing fit for reply delay.
//! - [`calibrate`]: Platt and isotonic maps, and the calibration error.
//! - [`resample`]: seeded percentile intervals, and the paired gap used for promotion.
//! - [`shrink`]: shrinking toward one anchor with weight 20 ÷ (20 + scored forecasts).
//! - [`conformal`]: adaptive conformal coverage, which gives the display threshold.

#![forbid(unsafe_code)]

pub mod calibrate;
pub mod conformal;
pub mod logistic;
pub mod resample;
pub mod scores;
pub mod shrink;
pub mod survival;
