//! Sentence 4 of the issue, the windows: 4 working hours for chat, 2 working days for
//! email, in the recipient's working hours when a calendar gives them, otherwise yours
//! (Monday to Friday, 09:00 to 18:00).

mod support;

use jiff::tz::TimeZone;
use kernel::nouns::{EntityId, Span};
use scoring::calendar::{CHAT, Calendars, EMAIL, Window, WorkingHours};
use support::{hours, t};

fn utc_office() -> Calendars {
    Calendars::only(WorkingHours::office(TimeZone::UTC))
}

fn due(window: Window, opened: &str, calendars: &Calendars, to: &str) -> String {
    window
        .due(t(opened), hours(4), &EntityId::new(to), calendars)
        .unwrap()
        .to_string()
}

#[test]
fn chat_is_due_four_working_hours_later_and_the_weekend_does_not_count() {
    let c = utc_office();
    // Monday 10:00: inside one day.
    assert_eq!(
        due(CHAT, "2026-03-02T10:00:00Z", &c, "maya"),
        "2026-03-02T14:00:00Z"
    );
    // Friday 16:00: two hours on Friday, two on Monday.
    assert_eq!(
        due(CHAT, "2026-03-06T16:00:00Z", &c, "maya"),
        "2026-03-09T11:00:00Z"
    );
    // Sent at night: the clock starts at 09:00.
    assert_eq!(
        due(CHAT, "2026-03-03T22:30:00Z", &c, "maya"),
        "2026-03-04T13:00:00Z"
    );
}

#[test]
fn email_is_due_two_working_days_later() {
    let c = utc_office();
    // Monday 10:00: the same time on Wednesday.
    assert_eq!(
        due(EMAIL, "2026-03-02T10:00:00Z", &c, "maya"),
        "2026-03-04T10:00:00Z"
    );
    // Saturday: Monday and Tuesday, whole.
    assert_eq!(
        due(EMAIL, "2026-03-07T12:00:00Z", &c, "maya"),
        "2026-03-10T18:00:00Z"
    );
}

#[test]
fn the_recipient_s_calendar_counts_when_one_is_given() {
    let mut c = utc_office();
    let tokyo = TimeZone::get("Asia/Tokyo").unwrap();
    c.of.insert(EntityId::new("priya"), WorkingHours::office(tokyo));
    // 08:00 UTC is 17:00 in Tokyo: one hour on Monday there, three on Tuesday.
    assert_eq!(
        due(CHAT, "2026-03-02T08:00:00Z", &c, "priya"),
        "2026-03-03T03:00:00Z"
    );
    // Someone without a calendar: your hours.
    assert_eq!(
        due(CHAT, "2026-03-02T08:00:00Z", &c, "maya"),
        "2026-03-02T13:00:00Z"
    );
}

#[test]
fn a_change_of_clock_is_the_zone_s() {
    let london = TimeZone::get("Europe/London").unwrap();
    let c = Calendars::only(WorkingHours::office(london));
    // Friday 17:00 in London (UTC+0). The clocks go forward on Sunday 29 March, so
    // Monday 12:00 in London is 11:00 UTC.
    assert_eq!(
        due(CHAT, "2026-03-27T17:00:00Z", &c, "maya"),
        "2026-03-30T11:00:00Z"
    );
}

#[test]
fn a_horizon_window_is_on_the_clock() {
    let c = utc_office();
    assert_eq!(
        Window::Horizon
            .due(
                t("2026-03-07T12:00:00Z"),
                Span(3_600),
                &EntityId::new("maya"),
                &c
            )
            .unwrap()
            .to_string(),
        "2026-03-07T13:00:00Z"
    );
}

#[test]
fn hours_with_no_working_time_are_refused() {
    let mut none = WorkingHours::office(TimeZone::UTC);
    none.days = [false; 7];
    assert!(none.after(t("2026-03-02T10:00:00Z"), hours(4)).is_err());
}
