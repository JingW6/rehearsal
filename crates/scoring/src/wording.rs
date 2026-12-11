//! The rules as first worded (design §08, `Shadow.tla`, `Hindsight.tla`, `Settle.tla`),
//! one switch per flaw. For the property tests only: with one on, the code does what
//! that wording did.

/// Which wording the code follows. All off is the corrected rule.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Wording {
    pub open_on_reply: bool,
    pub latest_view: bool,
    pub no_watermark: bool,
    pub no_correction: bool,
}

/// A rule as first worded.
#[cfg(feature = "first-wording")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FirstWording {
    /// `[Shadow]`: the forecast is opened when the reply arrives.
    OpenOnReply,
    /// `[Hindsight]`: the forecast reads everything stored and the latest belief.
    LatestView,
    /// `[Settle]`: silence settles when the window closes, whatever has been read.
    NoWatermark,
    /// `[Settle]`: a later record that contradicts a resolution changes nothing.
    NoCorrection,
}

#[cfg(feature = "first-wording")]
impl Wording {
    pub(crate) fn of(flaws: &[FirstWording]) -> Wording {
        Wording {
            open_on_reply: flaws.contains(&FirstWording::OpenOnReply),
            latest_view: flaws.contains(&FirstWording::LatestView),
            no_watermark: flaws.contains(&FirstWording::NoWatermark),
            no_correction: flaws.contains(&FirstWording::NoCorrection),
        }
    }
}
