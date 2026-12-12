//! The clock delivery reads: local dates, batch times and working days in one time zone,
//! the machine's in the app (design §08 "Nudge and check-in", defaults "Batches").

use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use kernel::nouns::{Span, Time};

pub const DAY: Span = Span(86_400);

/// Minutes after midnight, wall clock.
pub type Minutes = u32;

/// The local date of a moment.
pub fn date(zone: &TimeZone, t: Time) -> Date {
    Timestamp::from_second(t.0)
        .unwrap_or(Timestamp::UNIX_EPOCH)
        .to_zoned(zone.clone())
        .date()
}

/// The moment a local date's wall clock reads `minutes`. A time the clocks skip is read
/// as the zone reads it: the moment after the gap.
pub fn at(zone: &TimeZone, d: Date, minutes: Minutes) -> Time {
    let minutes = minutes.min(24 * 60 - 1);
    let civil = d.at((minutes / 60) as i8, (minutes % 60) as i8, 0, 0);
    match civil.to_zoned(zone.clone()) {
        Ok(z) => Time(z.timestamp().as_second()),
        Err(_) => Time(i64::from(d.day()) * DAY.0),
    }
}

/// The first moment of a local date.
pub fn start_of(zone: &TimeZone, d: Date) -> Time {
    at(zone, d, 0)
}

/// The first moment of the local date after this one.
pub fn start_of_next(zone: &TimeZone, d: Date) -> Time {
    start_of(zone, d.tomorrow().unwrap_or(d))
}

/// Days from `from` to `to`, by local date.
pub fn days_between(from: Date, to: Date) -> i64 {
    i64::from((to - from).get_days())
}

/// Monday is 0.
pub fn weekday(d: Date) -> usize {
    d.weekday().to_monday_zero_offset() as usize
}

/// The latest batch at or before `now`: today's, or the last of an earlier day.
pub fn last_slot(zone: &TimeZone, times: &[Minutes], now: Time) -> Option<Time> {
    let mut d = date(zone, now);
    for _ in 0..3 {
        let best = times
            .iter()
            .map(|m| at(zone, d, *m))
            .filter(|t| *t <= now)
            .max();
        if best.is_some() {
            return best;
        }
        d = d.yesterday().ok()?;
    }
    None
}

/// The next batch after `now`: later today, or the first of a later day.
pub fn next_slot(zone: &TimeZone, times: &[Minutes], now: Time) -> Option<Time> {
    let mut d = date(zone, now);
    for _ in 0..3 {
        let best = times
            .iter()
            .map(|m| at(zone, d, *m))
            .filter(|t| *t > now)
            .min();
        if best.is_some() {
            return best;
        }
        d = d.tomorrow().ok()?;
    }
    None
}

/// When a check-in meant for the working day before `deadline` is offered, and when it is
/// too late: the start of the last working day before the deadline's date, and the start
/// of that date. With no working day in the week, the day before.
pub fn before_date(zone: &TimeZone, working: &[bool; 7], deadline: Time) -> (Time, Time) {
    let day = date(zone, deadline);
    let cutoff = start_of(zone, day);
    let mut d = day.yesterday().unwrap_or(day);
    if working.contains(&true) {
        while !working[weekday(d)] {
            d = d.yesterday().unwrap_or(d);
        }
    }
    (start_of(zone, d), cutoff)
}

/// The latest weekly time at or before `now`: `weekday` (Monday 0) at `minutes`.
pub fn last_weekly(zone: &TimeZone, weekday_at: (usize, Minutes), now: Time) -> Time {
    let (day, minutes) = weekday_at;
    let mut d = date(zone, now);
    for _ in 0..8 {
        if weekday(d) == day {
            let t = at(zone, d, minutes);
            if t <= now {
                return t;
            }
        }
        d = d.yesterday().unwrap_or(d);
    }
    at(zone, d, minutes)
}

/// The next weekly time after `now`.
pub fn next_weekly(zone: &TimeZone, weekday_at: (usize, Minutes), now: Time) -> Time {
    let (day, minutes) = weekday_at;
    let mut d = date(zone, now);
    for _ in 0..8 {
        if weekday(d) == day {
            let t = at(zone, d, minutes);
            if t > now {
                return t;
            }
        }
        d = d.tomorrow().unwrap_or(d);
    }
    at(zone, d, minutes)
}
