//! Bank and card statements in OFX: version 1 (SGML, where a value's closing tag may be
//! left out) and version 2 (XML). QFX is OFX with Quicken's tags added, and reads the
//! same. Investment statements are left out, and the receipt says so.

use std::collections::BTreeMap;

use kernel::nouns::Time;

use super::envelope::{Body, Record, Transaction};
use super::table::{OfxPart, Rows};
use super::{Context, Parse, Parsed, Problem, decimal, time};

/// An element: its tag, its value if it is a leaf, and its children, with the line it
/// starts on.
#[derive(Debug, Default)]
struct Element {
    tag: String,
    line: usize,
    value: Option<String>,
    children: Vec<Element>,
}

impl Element {
    fn child(&self, tag: &str) -> Option<&Element> {
        self.children.iter().find(|c| c.tag == tag)
    }

    fn all<'a>(&'a self, tag: &'a str) -> impl Iterator<Item = &'a Element> + 'a {
        self.children.iter().filter(move |c| c.tag == tag)
    }

    fn text(&self, tag: &str) -> Option<&str> {
        self.child(tag)?.value.as_deref()
    }

    fn find_all<'a>(&'a self, tag: &str, out: &mut Vec<&'a Element>) {
        for c in &self.children {
            if c.tag == tag {
                out.push(c);
            } else {
                c.find_all(tag, out);
            }
        }
    }
}

/// The element tree of an OFX file, from its `<OFX>` element.
fn root(bytes: &[u8]) -> Result<Element, Vec<Problem>> {
    // OFX 1 declares CHARSET:1252 or similar; values outside ASCII are read as Latin-1
    // when the file is not UTF-8.
    let text = match std::str::from_utf8(bytes) {
        Ok(t) => t.to_owned(),
        Err(_) => bytes.iter().map(|b| *b as char).collect(),
    };
    let start = find_ofx(&text).ok_or_else(|| {
        vec![Problem::new(
            "the whole file",
            "this is not an OFX file: it has no <OFX> element",
        )]
    })?;
    tree(&text, start)
}

/// A statement's parts as rows for a pack's layout (`table`): each row's cells are the
/// part's own tags, with the statement's account tags (`ACCTID`, `BANKID`) and its
/// currency, `CURDEF`, on every row. A transaction in another currency (`CURRENCY` or
/// `ORIGCURRENCY`) has that currency as its `CURDEF`, as the built-in importer reads it.
pub(crate) fn rows(bytes: &[u8], part: OfxPart) -> Result<Rows, Vec<Problem>> {
    let root = root(bytes)?;
    let mut statements = Vec::new();
    root.find_all("STMTRS", &mut statements);
    root.find_all("CCSTMTRS", &mut statements);
    if statements.is_empty() {
        return Err(vec![Problem::new(
            "the whole file",
            "it holds no bank or card statement (STMTRS or CCSTMTRS)",
        )]);
    }
    let leaves = |e: &Element, cells: &mut BTreeMap<String, String>| {
        for c in &e.children {
            if let Some(v) = &c.value {
                cells.insert(c.tag.clone(), v.trim().to_owned());
            }
        }
    };
    let mut rows = Vec::new();
    for st in statements {
        let mut common = BTreeMap::new();
        if let Some(account) = st.child("BANKACCTFROM").or_else(|| st.child("CCACCTFROM")) {
            leaves(account, &mut common);
        }
        if let Some(c) = st.text("CURDEF") {
            common.insert("CURDEF".to_owned(), c.trim().to_owned());
        }
        let parts: Vec<&Element> = match part {
            OfxPart::Transactions => st
                .child("BANKTRANLIST")
                .map(|l| l.all("STMTTRN").collect())
                .unwrap_or_default(),
            OfxPart::Balance => st.child("LEDGERBAL").into_iter().collect(),
        };
        for p in parts {
            let mut cells = common.clone();
            leaves(p, &mut cells);
            if let Some(name) = p.child("PAYEE").and_then(|payee| payee.text("NAME")) {
                cells
                    .entry("NAME".to_owned())
                    .or_insert_with(|| name.trim().to_owned());
            }
            if let Some(code) = p
                .child("CURRENCY")
                .or_else(|| p.child("ORIGCURRENCY"))
                .and_then(|c| c.text("CURSYM"))
            {
                cells.insert("CURDEF".to_owned(), code.trim().to_owned());
            }
            rows.push((format!("line {}", p.line), p.line as u64, cells));
        }
    }
    Ok(rows)
}

pub(crate) fn parse(bytes: &[u8], cx: &Context) -> Parse {
    let root = root(bytes)?;
    let mut problems = Vec::new();
    let mut parsed = Parsed {
        records: Vec::new(),
        skipped: Vec::new(),
    };
    let mut statements = Vec::new();
    root.find_all("STMTRS", &mut statements);
    root.find_all("CCSTMTRS", &mut statements);
    let mut investments = Vec::new();
    root.find_all("INVSTMTRS", &mut investments);
    for inv in investments {
        parsed.skipped.push(Problem::new(
            format!("line {}", inv.line),
            "an investment statement: this importer reads bank and card statements",
        ));
    }
    if statements.is_empty() && parsed.skipped.is_empty() {
        return Err(vec![Problem::new(
            "the whole file",
            "it holds no bank or card statement (STMTRS or CCSTMTRS)",
        )]);
    }
    for st in statements {
        let account = st
            .child("BANKACCTFROM")
            .or_else(|| st.child("CCACCTFROM"))
            .and_then(|a| a.text("ACCTID"))
            .map(str::to_owned)
            .or_else(|| cx.options.account.clone());
        let Some(account) = account else {
            problems.push(Problem::new(
                format!("statement at line {}", st.line),
                "it names no account (ACCTID)",
            ));
            continue;
        };
        let currency = st.text("CURDEF").map(str::to_owned);
        let Some(list) = st.child("BANKTRANLIST") else {
            continue;
        };
        for tr in list.all("STMTTRN") {
            match transaction(tr, &account, currency.as_deref()) {
                Ok(r) => parsed.records.push(r),
                Err(p) => problems.push(p),
            }
        }
    }
    if problems.is_empty() {
        Ok(parsed)
    } else {
        Err(problems)
    }
}

fn transaction(tr: &Element, account: &str, currency: Option<&str>) -> Result<Record, Problem> {
    let fitid = tr.text("FITID");
    let at = match fitid {
        Some(id) => format!("transaction {id} (line {})", tr.line),
        None => format!("transaction at line {}", tr.line),
    };
    let fail = |why: String| Problem::new(&at, why);
    let posted = tr
        .text("DTPOSTED")
        .ok_or_else(|| fail("it has no DTPOSTED".into()))?;
    let (date, when) = ofx_time(posted).map_err(&fail)?;
    let amount = tr
        .text("TRNAMT")
        .ok_or_else(|| fail("it has no TRNAMT".into()))?;
    let amount = decimal::parse(amount, false).map_err(&fail)?;
    let counterparty = tr
        .text("NAME")
        .or_else(|| tr.child("PAYEE").and_then(|p| p.text("NAME")))
        .unwrap_or_default()
        .to_owned();
    let currency = tr
        .child("CURRENCY")
        .or_else(|| tr.child("ORIGCURRENCY"))
        .and_then(|c| c.text("CURSYM"))
        .or(currency)
        .map(str::to_owned);
    Ok(Record {
        source_ts: when,
        account_id: account.to_owned(),
        native_id: fitid.map_or_else(|| format!("line {}", tr.line), str::to_owned),
        edited_at: None,
        body: Body::Transaction(Transaction {
            account: account.to_owned(),
            date,
            amount,
            currency,
            counterparty,
            memo: tr.text("MEMO").filter(|m| !m.is_empty()).map(str::to_owned),
            pending: false,
            source_line: tr.line as u64,
        }),
    })
}

/// An OFX time: `YYYYMMDD[HHMMSS[.XXX]][[±h[.mm]:TZ]]`. The date as written is the
/// statement's date; with no offset the time is UTC, as the standard says.
pub(crate) fn ofx_time(v: &str) -> Result<(String, Time), String> {
    let bad = || format!("`{v}` is not an OFX date");
    let (stamp, zone) = match v.split_once('[') {
        Some((s, z)) => (s.trim(), Some(z.trim_end_matches(']'))),
        None => (v.trim(), None),
    };
    let digits: String = stamp.chars().take_while(char::is_ascii_digit).collect();
    if digits.len() < 8 {
        return Err(bad());
    }
    let n = |from: usize, to: usize| -> Result<i32, String> {
        digits
            .get(from..to)
            .map_or(Ok(0), |s| s.parse().map_err(|_| bad()))
    };
    let (y, mo, d) = (n(0, 4)? as i16, n(4, 6)? as i8, n(6, 8)? as i8);
    let (h, mi, s) = (n(8, 10)? as i8, n(10, 12)? as i8, n(12, 14)? as i8);
    let east = match zone {
        None => 0,
        Some(z) => {
            let hours = z.split(':').next().unwrap_or("0");
            let hours: f64 = hours.parse().map_err(|_| bad())?;
            (hours * 3600.0).round() as i32
        }
    };
    let when = time::offset(y, mo, d, h, mi, s, east)?;
    Ok((format!("{y:04}-{mo:02}-{d:02}"), when))
}

fn find_ofx(text: &str) -> Option<usize> {
    let upper = text.to_ascii_uppercase();
    upper.find("<OFX>")
}

/// Build the element tree from `<OFX>` on. A start tag followed by text is a leaf; its
/// closing tag may be left out (OFX 1). A start tag followed by another tag opens an
/// aggregate, which must be closed.
fn tree(text: &str, start: usize) -> Result<Element, Vec<Problem>> {
    let line_at = {
        let mut starts = BTreeMap::new();
        let mut line = 1;
        starts.insert(0usize, 1usize);
        for (i, c) in text.char_indices() {
            if c == '\n' {
                line += 1;
                starts.insert(i + 1, line);
            }
        }
        move |pos: usize| {
            *starts
                .range(..=pos)
                .next_back()
                .map(|(_, l)| l)
                .unwrap_or(&1)
        }
    };
    let mut stack: Vec<Element> = vec![Element {
        tag: String::new(),
        line: 1,
        ..Default::default()
    }];
    let mut pos = start;
    let bytes = text.as_bytes();
    while pos < text.len() {
        let Some(lt) = text[pos..].find('<').map(|i| pos + i) else {
            break;
        };
        let Some(gt) = text[lt..].find('>').map(|i| lt + i) else {
            return Err(vec![Problem::new(
                format!("line {}", line_at(lt)),
                "a tag is never closed with `>`",
            )]);
        };
        let tag = text[lt + 1..gt].trim();
        pos = gt + 1;
        if tag.starts_with('?') || tag.starts_with('!') {
            continue;
        }
        if let Some(name) = tag.strip_prefix('/') {
            let name = name.trim().to_ascii_uppercase();
            // The closing tag of a leaf already read: nothing to do.
            if stack
                .last()
                .and_then(|e| e.children.last())
                .is_some_and(|c| c.tag == name && c.value.is_some() && c.children.is_empty())
            {
                continue;
            }
            let Some(depth) = stack.iter().rposition(|e| e.tag == name) else {
                return Err(vec![Problem::new(
                    format!("line {}", line_at(lt)),
                    format!("</{name}> closes nothing that is open"),
                )]);
            };
            if depth != stack.len() - 1 {
                let inner = &stack[stack.len() - 1];
                return Err(vec![Problem::new(
                    format!("line {}", line_at(lt)),
                    format!(
                        "</{name}> comes before <{}> of line {} is closed",
                        inner.tag, inner.line
                    ),
                )]);
            }
            let done = stack.pop().expect("an element is open");
            stack
                .last_mut()
                .expect("the root stays")
                .children
                .push(done);
            if name == "OFX" {
                break;
            }
            continue;
        }
        let name = tag
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_ascii_uppercase();
        let next_lt = text[pos..].find('<').map_or(text.len(), |i| pos + i);
        let value = text[pos..next_lt].trim();
        let line = line_at(lt);
        if !value.is_empty() {
            let element = Element {
                tag: name,
                line,
                value: Some(xml_unescape(value)),
                children: Vec::new(),
            };
            stack
                .last_mut()
                .expect("the root stays")
                .children
                .push(element);
            pos = next_lt;
        } else if bytes.get(next_lt + 1) == Some(&b'/')
            && text[next_lt + 2..]
                .split('>')
                .next()
                .is_some_and(|t| t.trim().eq_ignore_ascii_case(&name))
        {
            // An empty leaf such as <MEMO></MEMO>.
            stack
                .last_mut()
                .expect("the root stays")
                .children
                .push(Element {
                    tag: name,
                    line,
                    value: Some(String::new()),
                    children: Vec::new(),
                });
        } else {
            stack.push(Element {
                tag: name,
                line,
                value: None,
                children: Vec::new(),
            });
        }
    }
    if stack.len() > 1 {
        let open = &stack[stack.len() - 1];
        return Err(vec![Problem::new(
            format!("line {}", open.line),
            format!("<{}> is never closed: the file ends inside it", open.tag),
        )]);
    }
    let mut root = stack.pop().expect("the root stays");
    root.children
        .pop()
        .filter(|e| e.tag == "OFX")
        .ok_or_else(|| vec![Problem::new("the whole file", "it has no <OFX> element")])
}

fn xml_unescape(v: &str) -> String {
    v.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ofx_times_keep_the_statement_date() {
        let (date, t) = ofx_time("20261208120000.000[-5:EST]").unwrap();
        assert_eq!(date, "2026-12-08");
        assert_eq!(t.to_string(), "2026-12-08T17:00:00Z");
        let (date, t) = ofx_time("20261209").unwrap();
        assert_eq!(date, "2026-12-09");
        assert_eq!(t.to_string(), "2026-12-09T00:00:00Z");
        let (_, t) = ofx_time("20261209000000[+5.5:IST]").unwrap();
        assert_eq!(t.to_string(), "2026-12-08T18:30:00Z");
        assert!(ofx_time("2026").is_err());
        assert!(ofx_time("20261308").is_err());
    }
}
