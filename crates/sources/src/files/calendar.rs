//! Calendar files (iCalendar, `.ics`): each event is one record.
//!
//! A repeating event is one record that carries its rule in `recurrence`; a changed
//! occurrence (`RECURRENCE-ID`) is a record of its own. The source time of an event is
//! when it was last changed, not when it happens, so a meeting next year does not move
//! the watermark past today.

use std::collections::BTreeMap;

use kernel::nouns::{Span, Time};

use super::envelope::{Body, CalendarEvent, Record, handle};
use super::time;
use super::{Context, Parse, Parsed, Problem, zone_of};

/// One content line after unfolding: its name, parameters and value, and the line of
/// the file it starts on.
#[derive(Clone, Debug)]
struct Line {
    at: usize,
    name: String,
    params: BTreeMap<String, String>,
    value: String,
}

pub(crate) fn parse(bytes: &[u8], cx: &Context) -> Parse {
    let text = std::str::from_utf8(bytes).map_err(|e| {
        vec![Problem::new(
            format!("byte {}", e.valid_up_to()),
            "the file is not UTF-8 text",
        )]
    })?;
    let lines = unfold(text)?;
    let mut problems = Vec::new();
    let mut parsed = Parsed {
        records: Vec::new(),
        skipped: Vec::new(),
    };
    let mut open: Vec<(String, usize)> = Vec::new();
    let mut props: Vec<Line> = Vec::new();
    let mut saw_calendar = false;
    for line in lines {
        match line.name.as_str() {
            "BEGIN" => {
                let what = line.value.to_ascii_uppercase();
                if open.is_empty() && what != "VCALENDAR" {
                    return Err(vec![Problem::new(
                        format!("line {}", line.at),
                        "this is not a calendar file: it does not begin with BEGIN:VCALENDAR",
                    )]);
                }
                saw_calendar = true;
                if what == "VEVENT" {
                    props.clear();
                }
                open.push((what, line.at));
            }
            "END" => {
                let what = line.value.to_ascii_uppercase();
                match open.pop() {
                    Some((began, _)) if began == what => {}
                    Some((began, from)) => {
                        return Err(vec![Problem::new(
                            format!("line {}", line.at),
                            format!("END:{what} closes BEGIN:{began} of line {from}"),
                        )]);
                    }
                    None => {
                        return Err(vec![Problem::new(
                            format!("line {}", line.at),
                            format!("END:{what} closes nothing"),
                        )]);
                    }
                }
                let parent = open.last().map(|(w, _)| w.as_str());
                match (what.as_str(), parent) {
                    ("VEVENT", _) => match event(&props, cx) {
                        Ok(r) => parsed.records.push(r),
                        Err(p) => problems.push(p),
                    },
                    ("VTODO" | "VJOURNAL" | "VFREEBUSY", Some("VCALENDAR")) => {
                        parsed.skipped.push(Problem::new(
                            format!("line {}", line.at),
                            format!("a {what}, not an event"),
                        ));
                    }
                    _ => {}
                }
            }
            _ => {
                if open.last().is_some_and(|(w, _)| w == "VEVENT") {
                    props.push(line);
                }
            }
        }
    }
    if let Some((what, from)) = open.last() {
        problems.push(Problem::new(
            format!("line {from}"),
            format!("BEGIN:{what} is never closed: the file ends inside it"),
        ));
    }
    if !saw_calendar {
        problems.push(Problem::new("the whole file", "it holds no calendar"));
    }
    if problems.is_empty() {
        Ok(parsed)
    } else {
        Err(problems)
    }
}

/// Join folded lines and split each into name, parameters and value.
fn unfold(text: &str) -> Result<Vec<Line>, Vec<Problem>> {
    let mut logical: Vec<(usize, String)> = Vec::new();
    for (i, raw) in text.split('\n').enumerate() {
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        if let Some(rest) = raw.strip_prefix([' ', '\t']) {
            match logical.last_mut() {
                Some((_, l)) => l.push_str(rest),
                None => {
                    return Err(vec![Problem::new(
                        format!("line {}", i + 1),
                        "the file starts with a continued line",
                    )]);
                }
            }
        } else if !raw.is_empty() {
            logical.push((i + 1, raw.trim_start_matches('\u{feff}').to_owned()));
        }
    }
    let mut out = Vec::new();
    let mut problems = Vec::new();
    for (at, l) in logical {
        match split_line(&l) {
            Some((name, params, value)) => out.push(Line {
                at,
                name,
                params,
                value,
            }),
            None => problems.push(Problem::new(
                format!("line {at}"),
                format!("`{}` is not a calendar line (NAME:value)", shorten(&l)),
            )),
        }
    }
    if problems.is_empty() {
        Ok(out)
    } else {
        Err(problems)
    }
}

fn shorten(s: &str) -> String {
    let mut out: String = s.chars().take(40).collect();
    if s.chars().count() > 40 {
        out.push('…');
    }
    out
}

fn split_line(l: &str) -> Option<(String, BTreeMap<String, String>, String)> {
    let mut quoted = false;
    let mut colon = None;
    for (i, c) in l.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ':' if !quoted => {
                colon = Some(i);
                break;
            }
            _ => {}
        }
    }
    let colon = colon?;
    let (head, value) = (&l[..colon], &l[colon + 1..]);
    let mut parts = Vec::new();
    let mut part = String::new();
    quoted = false;
    for c in head.chars() {
        match c {
            '"' => quoted = !quoted,
            ';' if !quoted => parts.push(std::mem::take(&mut part)),
            c => part.push(c),
        }
    }
    parts.push(part);
    let name = parts.remove(0).to_ascii_uppercase();
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return None;
    }
    let mut params = BTreeMap::new();
    for p in parts {
        let (k, v) = p.split_once('=')?;
        params.insert(k.to_ascii_uppercase(), v.to_owned());
    }
    Some((name, params, value.to_owned()))
}

fn event(props: &[Line], cx: &Context) -> Result<Record, Problem> {
    let first_line = props.first().map(|l| l.at).unwrap_or(0);
    let get = |name: &str| props.iter().find(|l| l.name == name);
    let uid = get("UID").map(|l| unescape(&l.value));
    let at = match &uid {
        Some(u) => format!("event {u} (line {first_line})"),
        None => format!("event at line {first_line}"),
    };
    let fail = |why: String| Problem::new(&at, why);
    let start_line = get("DTSTART").ok_or_else(|| fail("it has no DTSTART".into()))?;
    let (start, all_day) = moment(start_line, cx).map_err(&fail)?;
    let end = match (get("DTEND"), get("DURATION")) {
        (Some(l), _) => Some(moment(l, cx).map_err(&fail)?.0),
        (None, Some(l)) => Some(start.plus(duration(&l.value).map_err(&fail)?)),
        (None, None) => None,
    };
    let mut changed = None;
    for name in ["LAST-MODIFIED", "CREATED", "DTSTAMP"] {
        if let Some(l) = get(name) {
            changed = Some(moment(l, cx).map_err(&fail)?.0);
            break;
        }
    }
    let mut attendees = Vec::new();
    let mut responses = BTreeMap::new();
    for l in props.iter().filter(|l| l.name == "ATTENDEE") {
        let who = address(&l.value);
        if let Some(state) = l.params.get("PARTSTAT") {
            responses.insert(who.clone(), state.to_ascii_lowercase());
        }
        attendees.push(who);
    }
    let text = |name: &str| get(name).map(|l| unescape(&l.value));
    let native_id = match (uid, get("RECURRENCE-ID")) {
        (Some(u), Some(r)) => format!("{u} {}", r.value),
        (Some(u), None) => u,
        (None, _) => format!("line {first_line}"),
    };
    Ok(Record {
        source_ts: changed.unwrap_or(start),
        account_id: cx.options.account.clone().unwrap_or_default(),
        native_id,
        edited_at: None,
        body: Body::Event(CalendarEvent {
            organiser: get("ORGANIZER")
                .map(|l| address(&l.value))
                .unwrap_or_default(),
            start,
            end,
            all_day,
            title: text("SUMMARY").unwrap_or_default(),
            description: text("DESCRIPTION"),
            location: text("LOCATION"),
            attendees,
            responses,
            recurrence: get("RRULE").map(|l| l.value.clone()),
            status: get("STATUS").map(|l| l.value.to_ascii_lowercase()),
        }),
    })
}

fn address(value: &str) -> String {
    let v = value.trim();
    let v = v
        .get(..7)
        .filter(|p| p.eq_ignore_ascii_case("mailto:"))
        .map_or(v, |_| &v[7..]);
    handle(v)
}

/// A DATE or DATE-TIME property: the time, and whether it is a date with no time.
fn moment(l: &Line, cx: &Context) -> Result<(Time, bool), String> {
    let v = l.value.trim();
    let bad = || format!("{} `{v}` is not a date or a time", l.name);
    let num = |from: usize, to: usize| -> Result<i32, String> {
        let part = v.get(from..to).ok_or_else(bad)?;
        if !part.bytes().all(|b| b.is_ascii_digit()) {
            return Err(bad());
        }
        part.parse().map_err(|_| bad())
    };
    let (y, mo, d) = (num(0, 4)? as i16, num(4, 6)? as i8, num(6, 8)? as i8);
    let is_date = l
        .params
        .get("VALUE")
        .is_some_and(|x| x.eq_ignore_ascii_case("DATE"))
        || v.len() == 8;
    if is_date {
        if v.len() != 8 {
            return Err(bad());
        }
        return Ok((time::utc(y, mo, d, 0, 0, 0)?, true));
    }
    if v.as_bytes().get(8) != Some(&b'T') || !(v.len() == 15 || v.len() == 16) {
        return Err(bad());
    }
    let (h, mi, s) = (num(9, 11)? as i8, num(11, 13)? as i8, num(13, 15)? as i8);
    let t = if v.ends_with('Z') {
        time::utc(y, mo, d, h, mi, s)?
    } else if v.len() == 16 {
        return Err(bad());
    } else if let Some(zone) = l.params.get("TZID") {
        time::local(y, mo, d, h, mi, s, zone.trim_matches('"'))?
    } else {
        let zone = zone_of(cx.options, "floating calendar times").map_err(|p| p[0].why.clone())?;
        time::local(y, mo, d, h, mi, s, zone)?
    };
    Ok((t, false))
}

/// An iCalendar duration: `PT1H30M`, `P1D`, `P2W`, `-PT15M`.
fn duration(v: &str) -> Result<Span, String> {
    let bad = || format!("DURATION `{v}` is not a length of time");
    let (sign, rest) = match v.strip_prefix('-') {
        Some(r) => (-1, r),
        None => (1, v.strip_prefix('+').unwrap_or(v)),
    };
    let rest = rest.strip_prefix('P').ok_or_else(bad)?;
    let mut total: i64 = 0;
    let mut in_time = false;
    let mut digits = String::new();
    for c in rest.chars() {
        match c {
            'T' => in_time = true,
            '0'..='9' => digits.push(c),
            unit => {
                let n: i64 = digits.parse().map_err(|_| bad())?;
                digits.clear();
                total += n * match (unit, in_time) {
                    ('W', false) => 604_800,
                    ('D', false) => 86_400,
                    ('H', true) => 3_600,
                    ('M', true) => 60,
                    ('S', true) => 1,
                    _ => return Err(bad()),
                };
            }
        }
    }
    if !digits.is_empty() {
        return Err(bad());
    }
    Ok(Span(sign * total))
}

fn unescape(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    let mut chars = v.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n' | 'N') => out.push('\n'),
                Some(other) => out.push(other),
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_read() {
        assert_eq!(duration("PT1H30M").unwrap(), Span(5_400));
        assert_eq!(duration("P1D").unwrap(), Span(86_400));
        assert_eq!(duration("-PT15M").unwrap(), Span(-900));
        assert!(duration("1H").is_err());
        assert!(duration("PT1D").is_err());
    }
}
