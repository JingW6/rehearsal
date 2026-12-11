//! Plain-text ledgers: Beancount, and hledger (or Ledger) journals.
//!
//! Each posting of a transaction is one record: its account, its signed amount, and the
//! transaction's payee as the counterparty. A posting with no amount takes what balances
//! the others, worked out in decimal. Directives other than transactions are left out.

use super::envelope::{Body, Record, Transaction};
use super::{Context, Parse, Parsed, Problem, decimal, time};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Dialect {
    Beancount,
    Hledger,
}

struct Head {
    line: usize,
    date: String,
    pending: bool,
    counterparty: String,
    memo: Option<String>,
}

struct Posting {
    line: usize,
    account: String,
    /// The amount and its commodity, if written.
    amount: Option<(String, String)>,
    /// A cost or a price: the postings need not sum to zero in one commodity.
    priced: bool,
}

pub(crate) fn parse(bytes: &[u8], _cx: &Context, dialect: Dialect) -> Parse {
    let text = std::str::from_utf8(bytes).map_err(|e| {
        vec![Problem::new(
            format!("byte {}", e.valid_up_to()),
            "the file is not UTF-8 text",
        )]
    })?;
    let mut problems = Vec::new();
    let mut parsed = Parsed {
        records: Vec::new(),
        skipped: Vec::new(),
    };
    let mut current: Option<(Head, Vec<Posting>)> = None;
    let mut directives = 0usize;
    fn finish(
        done: Option<(Head, Vec<Posting>)>,
        parsed: &mut Parsed,
        problems: &mut Vec<Problem>,
    ) {
        if let Some((head, postings)) = done {
            match balance(head, postings) {
                Ok(records) => parsed.records.extend(records),
                Err(p) => problems.push(p),
            }
        }
    }
    let mut skipping_block = false;
    for (i, raw) in text.lines().enumerate() {
        let line_no = i + 1;
        let line = strip_comment(raw, dialect);
        if line.trim().is_empty() {
            continue;
        }
        let indented = raw.starts_with([' ', '\t']);
        if indented {
            if skipping_block {
                continue;
            }
            let Some((_, postings)) = current.as_mut() else {
                problems.push(Problem::new(
                    format!("line {line_no}"),
                    "an indented line outside any transaction",
                ));
                continue;
            };
            let body = line.trim();
            if is_metadata(body, dialect) {
                continue;
            }
            match posting(body, line_no, dialect) {
                Ok(p) => postings.push(p),
                Err(why) => problems.push(Problem::new(format!("line {line_no}"), why)),
            }
            continue;
        }
        finish(current.take(), &mut parsed, &mut problems);
        skipping_block = false;
        match head(line.trim_end(), line_no, dialect) {
            Ok(Some(h)) => current = Some((h, Vec::new())),
            Ok(None) => {
                directives += 1;
                skipping_block = true;
            }
            Err(why) => problems.push(Problem::new(format!("line {line_no}"), why)),
        }
    }
    finish(current.take(), &mut parsed, &mut problems);
    if directives > 0 {
        parsed.skipped.push(Problem::new(
            "the whole file",
            format!("{directives} lines that are not transactions (accounts, prices, options and the like)"),
        ));
    }
    if problems.is_empty() {
        Ok(parsed)
    } else {
        Err(problems)
    }
}

fn strip_comment(raw: &str, dialect: Dialect) -> &str {
    let mut quoted = false;
    for (i, c) in raw.char_indices() {
        match c {
            '"' if dialect == Dialect::Beancount => quoted = !quoted,
            ';' if !quoted => return &raw[..i],
            '#' if !quoted && dialect == Dialect::Hledger && raw[..i].trim().is_empty() => {
                return &raw[..i];
            }
            _ => {}
        }
    }
    raw
}

fn is_metadata(body: &str, dialect: Dialect) -> bool {
    dialect == Dialect::Beancount
        && body.split_once(':').is_some_and(|(k, _)| {
            k.chars().next().is_some_and(|c| c.is_ascii_lowercase()) && !k.contains(' ')
        })
}

/// A line at the left margin: a transaction's first line, `None` for any other
/// directive, or why it cannot be read.
fn head(line: &str, line_no: usize, dialect: Dialect) -> Result<Option<Head>, String> {
    if line.starts_with(['*', '#', '%', '|']) {
        return Ok(None);
    }
    let Some((date, rest)) = date_prefix(line) else {
        return Ok(None);
    };
    let rest = rest.trim();
    match dialect {
        Dialect::Beancount => {
            let (flag, rest) = match rest.split_once(char::is_whitespace) {
                Some((f, r)) => (f, r.trim()),
                None => (rest, ""),
            };
            let pending = match flag {
                "*" | "txn" => false,
                "!" => true,
                _ => return Ok(None),
            };
            let strings = quoted_strings(rest)?;
            let (counterparty, memo) = match strings.as_slice() {
                [] => (String::new(), None),
                [narration] => (narration.clone(), None),
                [payee, narration, ..] => (
                    payee.clone(),
                    Some(narration.clone()).filter(|n| !n.is_empty()),
                ),
            };
            Ok(Some(Head {
                line: line_no,
                date,
                pending,
                counterparty,
                memo,
            }))
        }
        Dialect::Hledger => {
            // DATE[=DATE2] [STATUS] [(CODE)] DESCRIPTION
            let rest = rest.strip_prefix('=').map_or(rest, |r| {
                r.split_once(char::is_whitespace)
                    .map_or("", |(_, more)| more.trim())
            });
            let (pending, rest) = match rest.chars().next() {
                Some('!') => (true, rest[1..].trim()),
                Some('*') => (false, rest[1..].trim()),
                _ => (false, rest),
            };
            let rest = if rest.starts_with('(') {
                rest.split_once(')').map_or(rest, |(_, r)| r.trim())
            } else {
                rest
            };
            let (counterparty, memo) = match rest.split_once('|') {
                Some((payee, note)) => (
                    payee.trim().to_owned(),
                    Some(note.trim().to_owned()).filter(|n| !n.is_empty()),
                ),
                None => (rest.trim().to_owned(), None),
            };
            Ok(Some(Head {
                line: line_no,
                date,
                pending,
                counterparty,
                memo,
            }))
        }
    }
}

/// `YYYY-MM-DD`, `YYYY/MM/DD` or `YYYY.MM.DD` at the start of a line, as `YYYY-MM-DD`.
fn date_prefix(line: &str) -> Option<(String, &str)> {
    let b = line.as_bytes();
    if b.len() < 10 {
        return None;
    }
    let sep = b[4];
    if !matches!(sep, b'-' | b'/' | b'.') || b[7] != sep {
        return None;
    }
    let digits = |r: std::ops::Range<usize>| b[r].iter().all(u8::is_ascii_digit);
    if !(digits(0..4) && digits(5..7) && digits(8..10)) {
        return None;
    }
    if b.get(10)
        .is_some_and(|c| !c.is_ascii_whitespace() && *c != b'=')
    {
        return None;
    }
    Some((
        format!("{}-{}-{}", &line[0..4], &line[5..7], &line[8..10]),
        &line[10..],
    ))
}

fn quoted_strings(s: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                let mut v = String::new();
                loop {
                    match chars.next() {
                        Some('\\') => v.extend(chars.next()),
                        Some('"') => break,
                        Some(c) => v.push(c),
                        None => return Err("a quoted string is never closed".into()),
                    }
                }
                out.push(v);
            }
            '#' | '^' => {
                // Tags and links: to the next space.
                while chars.peek().is_some_and(|c| !c.is_whitespace()) {
                    chars.next();
                }
            }
            c if c.is_whitespace() => {}
            other => {
                return Err(format!(
                    "`{other}` where a quoted payee or narration belongs"
                ));
            }
        }
    }
    Ok(out)
}

fn posting(body: &str, line: usize, dialect: Dialect) -> Result<Posting, String> {
    let body = body.strip_prefix(['!', '*']).map_or(body, str::trim_start);
    let (account, rest) = match dialect {
        // Beancount accounts have no spaces.
        Dialect::Beancount => body.split_once(char::is_whitespace).unwrap_or((body, "")),
        // hledger ends an account at two spaces or a tab.
        Dialect::Hledger => {
            let end = body
                .find('\t')
                .into_iter()
                .chain(body.find("  "))
                .min()
                .unwrap_or(body.len());
            (&body[..end], &body[end..])
        }
    };
    let account = account.trim().trim_matches(['(', ')', '[', ']']).to_owned();
    if account.is_empty() {
        return Err("a posting with no account".into());
    }
    let rest = rest.trim();
    let cut = rest.find(['@', '{', '=']).unwrap_or(rest.len());
    let priced = rest[cut..].starts_with(['@', '{']);
    let amount_text = rest[..cut].trim();
    let amount = if amount_text.is_empty() {
        None
    } else {
        Some(amount(amount_text)?)
    };
    Ok(Posting {
        line,
        account,
        amount,
        priced,
    })
}

/// `12.50 USD`, `USD 12.50`, `$12.50`, `-$12.50`, `$-12.50`: the decimal and the
/// commodity.
fn amount(text: &str) -> Result<(String, String), String> {
    let is_number_char = |c: char| c.is_ascii_digit() || matches!(c, '.' | ',' | '-' | '+');
    let start = text
        .find(|c: char| c.is_ascii_digit() || c == '.')
        .ok_or_else(|| format!("`{text}` is not an amount"))?;
    let mut num_start = start;
    // A sign written before the number, or before a symbol before it.
    if text[..start].ends_with(['-', '+']) {
        num_start -= 1;
    }
    let end = text[start..]
        .find(|c: char| !is_number_char(c))
        .map_or(text.len(), |i| start + i);
    let before = text[..num_start].trim();
    let after = text[end..].trim();
    let (sign, before) = match before.strip_prefix('-') {
        Some(rest) => ("-", rest.trim()),
        None => ("", before),
    };
    let commodity = match (before, after) {
        ("", "") => String::new(),
        (c, "") | ("", c) => c.trim_matches('"').to_owned(),
        _ => return Err(format!("`{text}` names two commodities")),
    };
    if commodity.contains(char::is_whitespace)
        || commodity.starts_with(|c: char| c.is_ascii_digit())
    {
        return Err(format!("`{text}` is not an amount"));
    }
    let number = decimal::parse(&format!("{sign}{}", &text[num_start..end]), false)
        .map_err(|_| format!("`{text}` is not an amount"))?;
    Ok((number, commodity))
}

/// Fill the one posting with no amount, check the rest sum to zero, and make one record
/// per posting.
fn balance(head: Head, mut postings: Vec<Posting>) -> Result<Vec<Record>, Problem> {
    let at = format!("transaction at line {}", head.line);
    if postings.is_empty() {
        return Err(Problem::new(at, "it has no postings"));
    }
    let blanks: Vec<usize> = (0..postings.len())
        .filter(|i| postings[*i].amount.is_none())
        .collect();
    let mut commodities: Vec<&str> = postings
        .iter()
        .filter_map(|p| p.amount.as_ref().map(|(_, c)| c.as_str()))
        .collect();
    commodities.sort();
    commodities.dedup();
    let priced = postings.iter().any(|p| p.priced);
    let sum = || {
        decimal::sum(
            postings
                .iter()
                .filter_map(|p| p.amount.as_ref().map(|(a, _)| a.as_str())),
        )
    };
    match blanks.as_slice() {
        [] => {
            if !priced && commodities.len() == 1 {
                let total =
                    sum().ok_or_else(|| Problem::new(&at, "its amounts are too large to add"))?;
                if decimal::canonical(&total) != "0" {
                    return Err(Problem::new(
                        &at,
                        format!("it does not balance: the postings sum to {total}"),
                    ));
                }
            }
        }
        [blank] => {
            if priced || commodities.len() != 1 {
                return Err(Problem::new(
                    &at,
                    "the posting with no amount cannot be worked out: the others are in more than one commodity or carry a price",
                ));
            }
            let total =
                sum().ok_or_else(|| Problem::new(&at, "its amounts are too large to add"))?;
            let commodity = commodities[0].to_owned();
            postings[*blank].amount = Some((decimal::negate(&total), commodity));
        }
        _ => return Err(Problem::new(&at, "more than one posting has no amount")),
    }
    let when = time::utc(
        head.date[0..4].parse().unwrap_or(0),
        head.date[5..7].parse().unwrap_or(0),
        head.date[8..10].parse().unwrap_or(0),
        0,
        0,
        0,
    )
    .map_err(|why| Problem::new(&at, why))?;
    Ok(postings
        .into_iter()
        .map(|p| {
            let (amount, commodity) = p.amount.expect("every posting has an amount by now");
            Record {
                source_ts: when,
                account_id: p.account.clone(),
                native_id: format!("line {}", p.line),
                edited_at: None,
                body: Body::Transaction(Transaction {
                    account: p.account,
                    date: head.date.clone(),
                    amount,
                    currency: Some(commodity).filter(|c| !c.is_empty()),
                    counterparty: head.counterparty.clone(),
                    memo: head.memo.clone(),
                    pending: head.pending,
                    source_line: p.line as u64,
                }),
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amounts_split_into_number_and_commodity() {
        assert_eq!(amount("12.50 USD").unwrap(), ("12.50".into(), "USD".into()));
        assert_eq!(
            amount("-12.50 USD").unwrap(),
            ("-12.50".into(), "USD".into())
        );
        assert_eq!(amount("$12.50").unwrap(), ("12.50".into(), "$".into()));
        assert_eq!(amount("-$12.50").unwrap(), ("-12.50".into(), "$".into()));
        assert_eq!(amount("$-12.50").unwrap(), ("-12.50".into(), "$".into()));
        assert_eq!(
            amount("EUR 1,234.50").unwrap(),
            ("1234.50".into(), "EUR".into())
        );
        assert!(amount("USD").is_err());
        assert!(
            amount("12.50 3D").is_err(),
            "a commodity does not start with a digit"
        );
        assert!(amount("12.50 USD EUR 3").is_err());
    }
}
