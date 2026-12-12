//! The window a rolling score is read over (Build 3; §08 "Window"): the last 60 scored
//! forecasts or the last 90 days, whichever holds more.

use kernel::nouns::Time;

use crate::Rules;

/// The items in the window at `now`, newest first. `at` is when an item was scored; an
/// item scored after `now` is not seen.
pub fn window<T>(mut items: Vec<T>, at: impl Fn(&T) -> Time, now: Time, rules: &Rules) -> Vec<T> {
    items.retain(|i| at(i) <= now);
    items.sort_by_key(|i| std::cmp::Reverse(at(i)));
    let by_count = items.len().min(rules.window_forecasts);
    let since = Time(now.0 - rules.window_span.0);
    let by_span = items.iter().take_while(|i| at(i) >= since).count();
    items.truncate(by_count.max(by_span));
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 86_400;

    #[test]
    fn the_window_is_sixty_forecasts_or_ninety_days_whichever_holds_more() {
        let rules = Rules::default();
        let now = Time(1_000 * DAY);
        // 100 forecasts, one a day: the last 90 days hold 91 of them, more than 60.
        let daily: Vec<Time> = (0..100).map(|d| Time(now.0 - d * DAY)).collect();
        assert_eq!(window(daily, |t| *t, now, &rules).len(), 91);
        // 100 forecasts, one a week: the last 90 days hold 13, so the last 60 count.
        let weekly: Vec<Time> = (0..100).map(|w| Time(now.0 - w * 7 * DAY)).collect();
        let w = window(weekly, |t| *t, now, &rules);
        assert_eq!(w.len(), 60);
        assert_eq!(w[0], now, "newest first");
        // Nothing scored after now is seen.
        let later = vec![Time(now.0 + DAY), now];
        assert_eq!(window(later, |t| *t, now, &rules), vec![now]);
    }
}
