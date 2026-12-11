//! Small helpers on text and time shared by the modules.

use kernel::nouns::Time;

/// Lower case, letters and digits only, single spaces: what two claims are compared on.
pub(crate) fn norm(text: &str) -> String {
    words(text).join(" ")
}

/// The words of a text, lower case, split on anything that is not a letter or a digit.
pub(crate) fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// What a text costs in a prompt: a token for every four bytes, rounded up.
pub(crate) fn tokens(text: &str) -> usize {
    text.len().div_ceil(4)
}

/// A day as the card shows it: `1 Oct 2026`.
pub(crate) fn day(t: Time) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let s = t.to_string();
    let year = &s[0..4];
    let month: usize = s[5..7].parse().unwrap_or(1);
    let d: u32 = s[8..10].parse().unwrap_or(1);
    format!("{d} {} {year}", MONTHS[month.clamp(1, 12) - 1])
}

/// The first eight bytes of a digest, as a seed.
pub(crate) fn seed_of(text: &str) -> u64 {
    let hex = kernel::ledger::digest(&text);
    u64::from_str_radix(&hex[..16], 16).unwrap_or(0)
}

/// A JSON list of strings, for `IN (SELECT value FROM json_each(?))`.
pub(crate) fn list<S: AsRef<str>>(items: &[S]) -> String {
    let items: Vec<&str> = items.iter().map(AsRef::as_ref).collect();
    serde_json::to_string(&items).expect("strings serialize")
}

/// One line of a Markdown table cell: no pipe and no line break inside.
pub(crate) fn cell(text: &str) -> String {
    text.replace('|', "\\|").replace(['\n', '\r'], " ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_are_written_as_the_card_shows_them() {
        assert_eq!(
            day(Time::parse("2026-10-01T09:00:00Z").unwrap()),
            "1 Oct 2026"
        );
        assert_eq!(
            day(Time::parse("2027-12-31T23:59:59Z").unwrap()),
            "31 Dec 2027"
        );
    }

    #[test]
    fn claims_compare_on_their_words() {
        assert_eq!(norm("  A date — is at RISK! "), "a date is at risk");
        assert_eq!(tokens("abcde"), 2);
    }
}
