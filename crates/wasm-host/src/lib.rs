//! The WebAssembly host (package 6.2, sentences 5, 6 and 13; design §03 "Code is opt-in
//! and pinned", §08 "Pack trust and code", `[Trust]`).
//!
//! A code pack's form, observer, source or selection policy runs as a WebAssembly
//! component behind the fixed interface in `wit/pack.wit`:
//!
//! - [`inspect`] reads what a component imports and exports before anything runs. A
//!   component that asks for a file, the network, a clock or anything else the kernel
//!   does not hand it is refused, and so is one that does not export its kind's one
//!   function with its fixed signature.
//! - [`Host`] runs a component under a fuel limit and a memory limit, with no WASI: the
//!   only import ever linked is a form's model port, and only when the kernel hands one.
//!   Every call starts from a fresh instance, so nothing is carried from one call to the
//!   next and the same input gives the same output.
//! - [`allow`] and [`permitted`]: code is off until you allow it, and permission belongs
//!   to one content hash. Upgrading the pack re-pins it, which turns the code off again;
//!   bytes changed on disk since you allowed them do not run.
//! - [`adapters`]: each kind behind the kernel trait it extends, so a running component is
//!   an [`Observer`](kernel::api::Observer), a [`Source`](kernel::api::Source), a
//!   [`Behaviour`](kernel::api::Behaviour) or a selection policy like any other.
//! - [`observer_key`] and [`form_version`]: a component's version in a set-up key is its
//!   content hash, so forecasts from a component start unscored and a new component
//!   starts a new track record.
//!
//! The library keeps one table of its own beside the store's (`code_allowed`), and reads
//! the pack pins of package 3.6.

#![forbid(unsafe_code)]

pub mod adapters;
mod allow;
mod check;
mod code;
mod keys;
mod run;

use std::fmt;

use serde::{Deserialize, Serialize};

pub use allow::{Allowed, Permit, Review, Reviewed, allow, permitted, review};
pub use check::{Inspection, inspect};
pub use code::{CodePack, Component, code_pack, components_of};
pub use keys::{form_version, observer_key, observer_key_with};
#[cfg(feature = "first-wording")]
pub use run::start_as_first_worded;
pub use run::{Host, Model, Running, start};

/// The interface every component implements, as text.
pub const WIT: &str = include_str!("../wit/pack.wit");

/// The interface package, with its version.
pub const PACKAGE: &str = "rehearsal:pack@1.0.0";

/// The one import a component may have: a form's model port.
pub const MODEL: &str = "rehearsal:pack/model@1.0.0";

/// The four extension points that may take code (design §03).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Form,
    Observer,
    Source,
    Policy,
}

impl Kind {
    pub const ALL: [Kind; 4] = [Kind::Form, Kind::Observer, Kind::Source, Kind::Policy];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Form => "form",
            Kind::Observer => "observer",
            Kind::Source => "source",
            Kind::Policy => "policy",
        }
    }

    /// The interface the component exports.
    pub fn interface(self) -> &'static str {
        match self {
            Kind::Form => "rehearsal:pack/form@1.0.0",
            Kind::Observer => "rehearsal:pack/observer@1.0.0",
            Kind::Source => "rehearsal:pack/source@1.0.0",
            Kind::Policy => "rehearsal:pack/policy@1.0.0",
        }
    }

    /// Its one function.
    pub fn function(self) -> &'static str {
        match self {
            Kind::Form => "react",
            Kind::Observer | Kind::Source => "read",
            Kind::Policy => "choose",
        }
    }

    /// What the kernel hands a component of this kind: a form, the model port. Nothing
    /// else, for any kind.
    pub fn may_import(self, name: &str) -> bool {
        self == Kind::Form && name == MODEL
    }

    pub fn parse(text: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.name() == text)
    }
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// How much one call may use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Fuel: about one unit per WebAssembly instruction.
    pub fuel: u64,
    /// Linear memory, in bytes, across the instance.
    pub memory: usize,
}

impl Default for Limits {
    /// About a few hundred milliseconds of work, and 64 MiB.
    fn default() -> Self {
        Limits {
            fuel: 500_000_000,
            memory: 64 << 20,
        }
    }
}

/// Why a component did not run, or stopped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// It imports something the kernel does not hand a component: `what` says which
    /// sort ("a file", "the network", "a clock", …), `import` names it.
    Asks { import: String, what: &'static str },
    /// It is not a component of its kind: not a component at all, a missing export, or
    /// an export with another signature.
    Shape(String),
    /// It ran out of fuel.
    Fuel,
    /// It went over its memory limit.
    Memory,
    /// It stopped with a trap, or returned an error or an answer that does not parse.
    Failed(String),
    /// It is not allowed to run: code off, not allowed at this hash, or changed on disk.
    Off(String),
    /// Its pack or its file could not be read.
    Missing(String),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::Asks { import, what } => write!(
                f,
                "it asks for {what} ({import}): a component gets no files, no network and no \
                 clock except what the kernel hands it"
            ),
            Refusal::Shape(why) => write!(f, "{why}"),
            Refusal::Fuel => write!(f, "it ran out of fuel and was stopped"),
            Refusal::Memory => write!(f, "it went over its memory limit and was stopped"),
            Refusal::Failed(why) => write!(f, "it failed: {why}"),
            Refusal::Off(why) => write!(f, "{why}"),
            Refusal::Missing(why) => write!(f, "{why}"),
        }
    }
}

impl std::error::Error for Refusal {}

/// The rules of `[Trust]` as first worded (`spec/tla/Trust.tla`), one switch per flaw.
/// For the property tests only.
#[cfg(feature = "first-wording")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FirstWording {
    /// A component's version is not in its set-up key: a badge earned by one version
    /// is shown on the next.
    BadgeFollowsPack,
    /// Permission given to any commit of a pack lets its code run.
    AllowFollowsPack,
}

/// Which wording the host follows. All off is the corrected rule.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Wording {
    pub(crate) badge_follows_pack: bool,
    pub(crate) allow_follows_pack: bool,
}

impl Wording {
    /// The corrected rules: what the app uses.
    pub const FIXED: Wording = Wording {
        badge_follows_pack: false,
        allow_follows_pack: false,
    };

    /// The rules with these flaws.
    #[cfg(feature = "first-wording")]
    pub fn first_worded(flaws: &[FirstWording]) -> Wording {
        Wording {
            badge_follows_pack: flaws.contains(&FirstWording::BadgeFollowsPack),
            allow_follows_pack: flaws.contains(&FirstWording::AllowFollowsPack),
        }
    }
}

/// The hex SHA-256 of some bytes: a component's content hash.
pub fn hash_of(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
