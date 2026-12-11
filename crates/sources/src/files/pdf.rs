//! PDF: the text of every page, as one document record keyed by the hash of the bytes.
//! A page with no text layer, such as a scan, is listed on the receipt.

use kernel::nouns::Time;
use lopdf::Document as Pdf;

use super::envelope::{Body, Document, Record};
use super::{Context, Parse, Parsed, Problem, time};

pub(crate) fn parse(bytes: &[u8], cx: &Context) -> Parse {
    // Readers recover what they can from a file cut short, which would store part of it
    // as if it were whole. A PDF ends with `%%EOF`.
    let tail = &bytes[bytes.len().saturating_sub(1024)..];
    if !tail.windows(5).any(|w| w == b"%%EOF") {
        return Err(vec![Problem::new(
            "the whole file",
            "it is not a PDF this importer can read: it does not end with %%EOF, so it may be cut short",
        )]);
    }
    let pdf = Pdf::load_mem(bytes).map_err(|e| {
        vec![Problem::new(
            "the whole file",
            format!("it is not a PDF this importer can read: {e}"),
        )]
    })?;
    if pdf.is_encrypted() {
        return Err(vec![Problem::new(
            "the whole file",
            "it is encrypted, and no password is kept",
        )]);
    }
    let pages = pdf.get_pages();
    if pages.is_empty() {
        return Err(vec![Problem::new("the whole file", "it has no pages")]);
    }
    let mut problems = Vec::new();
    let mut skipped = Vec::new();
    let mut texts = Vec::new();
    for number in pages.keys() {
        match pdf.extract_text(&[*number]) {
            Ok(t) if t.trim().is_empty() => {
                skipped.push(Problem::new(
                    format!("page {number}"),
                    "it has no text layer",
                ));
            }
            Ok(t) => texts.push(t.trim_end().to_owned()),
            Err(e) => problems.push(Problem::new(
                format!("page {number}"),
                format!("its text cannot be read: {e}"),
            )),
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    let info = |key: &[u8]| -> Option<String> {
        let info = pdf.trailer.get_deref(b"Info", &pdf).ok()?.as_dict().ok()?;
        let value = info.get_deref(key, &pdf).ok()?;
        lopdf::decode_text_string(value)
            .ok()
            .filter(|s| !s.trim().is_empty())
    };
    let changed = info(b"ModDate")
        .or_else(|| info(b"CreationDate"))
        .and_then(|d| pdf_date(&d));
    Ok(Parsed {
        records: vec![Record {
            source_ts: changed.unwrap_or(cx.fetched_at),
            account_id: cx.options.account.clone().unwrap_or_default(),
            native_id: cx.sha256.to_owned(),
            edited_at: None,
            body: Body::Document(Document {
                sha256: cx.sha256.to_owned(),
                media_type: "application/pdf".into(),
                title: info(b"Title"),
                body_text: texts.join("\n\n"),
                pages: pages.len() as u32,
            }),
        }],
        skipped,
    })
}

/// A PDF date: `D:YYYYMMDDHHmmSSOHH'mm'`, where every part after the year may be left
/// out and O is `+`, `-` or `Z`.
fn pdf_date(text: &str) -> Option<Time> {
    let s = text.trim().strip_prefix("D:").unwrap_or(text.trim());
    let digits: String = s.chars().take_while(char::is_ascii_digit).collect();
    if digits.len() < 4 {
        return None;
    }
    let n = |from: usize, to: usize, default: i32| -> Option<i32> {
        match digits.get(from..to) {
            Some(p) => p.parse().ok(),
            None => Some(default),
        }
    };
    let (y, mo, d) = (n(0, 4, 0)?, n(4, 6, 1)?, n(6, 8, 1)?);
    let (h, mi, sec) = (n(8, 10, 0)?, n(10, 12, 0)?, n(12, 14, 0)?);
    let zone = &s[digits.len()..];
    let east = match zone.chars().next() {
        Some(sign @ ('+' | '-')) => {
            let z: String = zone[1..].chars().filter(char::is_ascii_digit).collect();
            let hours: i32 = z.get(0..2)?.parse().ok()?;
            let minutes: i32 = z.get(2..4).map_or(Some(0), |m| m.parse().ok())?;
            let total = hours * 3600 + minutes * 60;
            if sign == '-' { -total } else { total }
        }
        _ => 0,
    };
    time::offset(
        y as i16, mo as i8, d as i8, h as i8, mi as i8, sec as i8, east,
    )
    .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pdf_dates_read() {
        assert_eq!(
            pdf_date("D:20261208104300+01'00'").unwrap().to_string(),
            "2026-12-08T09:43:00Z"
        );
        assert_eq!(
            pdf_date("D:20261208044300-05'00'").unwrap().to_string(),
            "2026-12-08T09:43:00Z"
        );
        assert_eq!(
            pdf_date("D:20261208").unwrap().to_string(),
            "2026-12-08T00:00:00Z"
        );
        assert_eq!(
            pdf_date("D:20261208104300Z").unwrap().to_string(),
            "2026-12-08T10:43:00Z"
        );
        assert!(pdf_date("yesterday").is_none());
    }
}
