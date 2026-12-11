//! Timing fits: Kaplan–Meier survival curves for reply delay, with silence censored where
//! reading stopped, and the timing fit a timing form runs on. Reply delay is drawn from
//! the person's own heavy-tailed curve, never from a mean (§14, Barabási 2005).

/// One wait: how long until the event, or until watching stopped without it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wait {
    pub duration: f64,
    /// The event was seen at `duration`. If not, the wait is censored there.
    pub observed: bool,
}

/// A Kaplan–Meier curve: the share still waiting, which falls only at event times.
#[derive(Clone, Debug, PartialEq)]
pub struct Survival {
    /// Each event time, with the share still waiting just after it.
    steps: Vec<(f64, f64)>,
}

impl Survival {
    pub fn fit(waits: &[Wait]) -> Result<Survival, String> {
        if waits
            .iter()
            .any(|w| !(w.duration.is_finite() && w.duration >= 0.0))
        {
            return Err("every duration is a finite number, zero or more".into());
        }
        let mut sorted = waits.to_vec();
        sorted.sort_by(|a, b| a.duration.total_cmp(&b.duration));
        let mut steps = Vec::new();
        let mut surviving = 1.0;
        let mut i = 0;
        while i < sorted.len() {
            let t = sorted[i].duration;
            let at_risk = (sorted.len() - i) as f64;
            let ended = sorted[i..].iter().take_while(|w| w.duration == t);
            let (count, events) =
                ended.fold((0, 0), |(n, e), w| (n + 1, e + usize::from(w.observed)));
            if events > 0 {
                surviving *= 1.0 - events as f64 / at_risk;
                steps.push((t, surviving));
            }
            i += count;
        }
        Ok(Survival { steps })
    }

    /// The share still waiting at `t`, counting events at `t` as done.
    pub fn at(&self, t: f64) -> f64 {
        self.steps
            .iter()
            .take_while(|(time, _)| *time <= t)
            .last()
            .map_or(1.0, |(_, s)| *s)
    }

    /// The first time the share still waiting is at or below `share`. `None` if it never
    /// falls that far.
    pub fn time_at(&self, share: f64) -> Option<f64> {
        if share >= 1.0 {
            return Some(0.0);
        }
        self.steps
            .iter()
            .find(|(_, s)| *s <= share)
            .map(|(t, _)| *t)
    }

    /// The time by which half have ended, if half ever do.
    pub fn median(&self) -> Option<f64> {
        self.time_at(0.5)
    }

    /// The event times and the share still waiting just after each.
    pub fn steps(&self) -> &[(f64, f64)] {
        &self.steps
    }
}

/// The shares of the replies inside the window at which a timing fit gives the delay.
pub const KNOT_LEVELS: [f64; 7] = [0.0, 0.1, 0.25, 0.5, 0.75, 0.9, 1.0];

/// A timing fit: the chance of a reply inside the window, and the delay by which each
/// share in [`KNOT_LEVELS`] of the replies inside the window has come. The first knot is
/// the earliest reply seen and the last is the latest inside the window.
#[derive(Clone, Debug, PartialEq)]
pub struct Timing {
    pub reply: f64,
    pub window: f64,
    pub knots: [f64; 7],
}

impl Timing {
    /// Fit from waits, with silence censored where reading stopped.
    pub fn fit(waits: &[Wait], window: f64) -> Result<Timing, String> {
        let curve = Survival::fit(waits)?;
        let reply = 1.0 - curve.at(window);
        let inside: Vec<f64> = curve
            .steps
            .iter()
            .filter(|(t, _)| *t <= window)
            .map(|(t, _)| *t)
            .collect();
        let (Some(&first), Some(&last)) = (inside.first(), inside.last()) else {
            return Err("no reply came inside the window, so there is no delay to fit".into());
        };
        let mut knots = [first, 0.0, 0.0, 0.0, 0.0, 0.0, last];
        for (k, level) in KNOT_LEVELS.iter().enumerate().take(6).skip(1) {
            knots[k] = curve
                .time_at(1.0 - level * reply)
                .ok_or("the curve does not reach a knot inside the window")?;
        }
        Ok(Timing {
            reply,
            window,
            knots,
        })
    }

    /// The delay at share `v` of the replies inside the window, from 0 to 1, read
    /// linearly between the knots.
    pub fn delay_at(&self, v: f64) -> f64 {
        delay_at(&self.knots, v)
    }
}

/// The delay at share `v`, read linearly between knots at [`KNOT_LEVELS`].
pub fn delay_at(knots: &[f64; 7], v: f64) -> f64 {
    let v = v.clamp(0.0, 1.0);
    let k = KNOT_LEVELS
        .iter()
        .rposition(|l| *l <= v)
        .unwrap_or(0)
        .min(5);
    let (l0, l1) = (KNOT_LEVELS[k], KNOT_LEVELS[k + 1]);
    knots[k] + (knots[k + 1] - knots[k]) * (v - l0) / (l1 - l0)
}
