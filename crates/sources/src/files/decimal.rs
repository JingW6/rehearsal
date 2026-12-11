//! Amounts as decimal strings, from file to record. No amount passes through a float.

/// Read an amount as a file writes it and give it back as a signed decimal string with
/// the digits the file wrote: `"(1,234.50)"` is `"-1234.50"`. `decimal_comma` reads
/// `"1.234,50"` as one thousand two hundred and thirty-four and a half.
pub fn parse(text: &str, decimal_comma: bool) -> Result<String, String> {
    let bad = || format!("`{text}` is not an amount");
    let mut s: String = text
        .chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '\'' | '\u{a0}' | '\u{202f}'))
        .collect();
    let mut negative = false;
    if s.starts_with('(') && s.ends_with(')') && s.len() > 2 {
        negative = true;
        s = s[1..s.len() - 1].to_owned();
    }
    if let Some(rest) = s.strip_suffix('-') {
        negative = !negative;
        s = rest.to_owned();
    }
    // A currency sign may sit on either side of the sign.
    let sign_at = |s: &mut String, negative: &mut bool| {
        if let Some(rest) = s.strip_prefix('-') {
            *negative = !*negative;
            *s = rest.to_owned();
        } else if let Some(rest) = s.strip_prefix('+') {
            *s = rest.to_owned();
        }
    };
    sign_at(&mut s, &mut negative);
    let symbol_len = s
        .char_indices()
        .find(|(_, c)| c.is_ascii_digit() || *c == '.' || *c == ',' || *c == '-' || *c == '+')
        .map(|(i, _)| i)
        .unwrap_or(s.len());
    if symbol_len > 0 {
        let symbol = &s[..symbol_len];
        if !symbol.chars().all(is_currency_sign) {
            return Err(bad());
        }
        s = s[symbol_len..].to_owned();
        sign_at(&mut s, &mut negative);
    }
    let (group, point) = if decimal_comma {
        ('.', ',')
    } else {
        (',', '.')
    };
    let mut whole = String::new();
    let mut fraction: Option<String> = None;
    for c in s.chars() {
        match (c, &mut fraction) {
            (d, None) if d.is_ascii_digit() => whole.push(d),
            (d, Some(f)) if d.is_ascii_digit() => f.push(d),
            (g, None) if g == group && !whole.is_empty() => {}
            (p, None) if p == point => fraction = Some(String::new()),
            _ => return Err(bad()),
        }
    }
    if whole.is_empty() && fraction.as_deref().is_none_or(str::is_empty) {
        return Err(bad());
    }
    if whole.is_empty() {
        whole.push('0');
    }
    let mut out = String::new();
    let is_zero = whole
        .chars()
        .chain(fraction.iter().flat_map(|f| f.chars()))
        .all(|c| c == '0');
    if negative && !is_zero {
        out.push('-');
    }
    out.push_str(whole.trim_start_matches('0'));
    if out.is_empty() || out == "-" {
        out.push('0');
    }
    if let Some(f) = fraction.filter(|f| !f.is_empty()) {
        out.push('.');
        out.push_str(&f);
    }
    Ok(out)
}

fn is_currency_sign(c: char) -> bool {
    matches!(c, '$' | '£' | '€' | '¥' | '₹' | '₩' | '₽' | '₺' | '₪' | '¢')
}

/// The form an amount takes in a content key: no trailing zeros after the point, no
/// point when nothing follows it, and zero unsigned. `"-12.50"` and `"-12.5"` are one.
pub fn canonical(amount: &str) -> String {
    let (negative, digits) = match amount.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, amount.strip_prefix('+').unwrap_or(amount)),
    };
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    let whole = whole.trim_start_matches('0');
    let fraction = fraction.trim_end_matches('0');
    let whole = if whole.is_empty() { "0" } else { whole };
    let mut out = String::new();
    if negative && !(whole == "0" && fraction.is_empty()) {
        out.push('-');
    }
    out.push_str(whole);
    if !fraction.is_empty() {
        out.push('.');
        out.push_str(fraction);
    }
    out
}

/// The amount with its sign turned over.
pub fn negate(amount: &str) -> String {
    match amount.strip_prefix('-') {
        Some(rest) => rest.to_owned(),
        None if canonical(amount) == "0" => amount.to_owned(),
        None => format!("-{amount}"),
    }
}

/// The exact sum of amounts already in record form, or `None` if it does not fit.
pub fn sum<'a>(amounts: impl IntoIterator<Item = &'a str>) -> Option<String> {
    let mut total: i128 = 0;
    let mut scale: u32 = 0;
    for a in amounts {
        let (value, s) = scaled(a)?;
        if s > scale {
            total = total.checked_mul(10i128.checked_pow(s - scale)?)?;
            scale = s;
        }
        total = total.checked_add(value.checked_mul(10i128.checked_pow(scale - s)?)?)?;
    }
    let negative = total < 0;
    let digits = total.unsigned_abs().to_string();
    let scale = scale as usize;
    let digits = format!("{digits:0>width$}", width = scale + 1);
    let (whole, fraction) = digits.split_at(digits.len() - scale);
    let mut out = String::new();
    if negative {
        out.push('-');
    }
    out.push_str(whole);
    if scale > 0 {
        out.push('.');
        out.push_str(fraction);
    }
    Some(out)
}

fn scaled(amount: &str) -> Option<(i128, u32)> {
    let (negative, digits) = match amount.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, amount),
    };
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    let joined = format!("{whole}{fraction}");
    if joined.is_empty() || !joined.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let value: i128 = joined.parse().ok()?;
    Some((
        if negative { -value } else { value },
        u32::try_from(fraction.len()).ok()?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amounts_keep_the_digits_the_file_wrote() {
        assert_eq!(parse("-12.50", false).unwrap(), "-12.50");
        assert_eq!(parse("(1,234.50)", false).unwrap(), "-1234.50");
        assert_eq!(parse("$-12.50", false).unwrap(), "-12.50");
        assert_eq!(parse("-$12.50", false).unwrap(), "-12.50");
        assert_eq!(parse("12.50-", false).unwrap(), "-12.50");
        assert_eq!(parse("+0.10", false).unwrap(), "0.10");
        assert_eq!(parse("-0.00", false).unwrap(), "0.00");
        assert_eq!(parse("1.234,56", true).unwrap(), "1234.56");
        assert_eq!(parse("€ 1 234,56", true).unwrap(), "1234.56");
        assert_eq!(parse(".5", false).unwrap(), "0.5");
        // More digits than a float can hold survive as written.
        assert_eq!(
            parse("12345678901234567.89", false).unwrap(),
            "12345678901234567.89"
        );
        for bad in ["", "twelve", "1.2.3", "12..5", "--", "$", "1e3"] {
            assert!(parse(bad, false).is_err(), "{bad}");
        }
    }

    #[test]
    fn sums_are_exact() {
        assert_eq!(sum(["0.10", "0.20"]).unwrap(), "0.30");
        assert_eq!(sum(["-12.50", "12.5"]).unwrap(), "0.00");
        assert_eq!(sum(["100", "-0.01"]).unwrap(), "99.99");
        assert_eq!(negate("-30.00"), "30.00");
        assert_eq!(negate("30.00"), "-30.00");
        assert_eq!(canonical("-0.00"), "0");
        assert_eq!(canonical("0012.300"), "12.3");
    }
}
