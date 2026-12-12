//! The judge (package 3.3, Builds 4 and 5; design §03 "Observer", §08 "What the judge may
//! settle"): a model with no tools that reads a reply against a pack's fixed rubric, and
//! the spot checks that keep it honest.
//!
//! - [`rubric`]: rubrics as a pack declares them, and the judge prompt of each version,
//!   pinned in the gateway's registry.
//! - [`observe`]: the judge as an observer. It reads only a question whose template names
//!   a rubric; the window, void conditions, erasure and silence are the kernel's.
//! - [`checks`]: one judged settlement in twenty is put to you, and a rubric version that
//!   agrees with you less than 85% of the time stops settling until it is revised.
//! - [`point`]: the pack check of the rubric point, on the pack's own fixtures and stored
//!   judge replies.
//!
//! Text from a record is data: the judge prompt carries it as untrusted content, and
//! nothing here follows it.

#![forbid(unsafe_code)]

use std::fmt;

use kernel::api::{KernelError, StoreError};

pub mod checks;
pub mod observe;
pub mod point;
pub mod rubric;

pub use checks::{Agreement, Check};
pub use observe::{Judge, JudgeObserver, Judged, Texts, Verdict};
pub use rubric::{Meaning, Rubric};

/// Why the judge did not act.
#[derive(Clone, Debug, PartialEq)]
pub enum JudgeError {
    /// The store refused a read or a write.
    Store(String),
    /// A rubric is not well formed, or its prompt is not pinned at its version.
    Rubric(Vec<String>),
    /// Something passed in names nothing held, or is not allowed.
    Invalid(String),
    /// The kernel refused.
    Kernel(String),
}

impl fmt::Display for JudgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            JudgeError::Store(e) => write!(f, "store: {e}"),
            JudgeError::Rubric(why) => write!(f, "rubric: {}", why.join("; ")),
            JudgeError::Invalid(why) => write!(f, "invalid: {why}"),
            JudgeError::Kernel(why) => write!(f, "kernel: {why}"),
        }
    }
}

impl std::error::Error for JudgeError {}

impl From<StoreError> for JudgeError {
    fn from(e: StoreError) -> Self {
        JudgeError::Store(e.0)
    }
}

impl From<KernelError> for JudgeError {
    fn from(e: KernelError) -> Self {
        JudgeError::Kernel(e.to_string())
    }
}
