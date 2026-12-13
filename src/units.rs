//! Human-readable size and price parsing plus size formatting.
//!
//! Meta and OculusDB expose sizes and prices as formatted strings sized for
//! display. V3 stores best-effort numeric versions alongside them so sorting
//! and filtering do not require re-parsing every row.

/// Formats bytes for the UI (`?` when the value is unknown).
pub(crate) fn mb(bytes: u64) -> String {
    if bytes == 0 {
        "?".into()
    } else if bytes >= 1073741824 {
        format!("{:.2} GB", bytes as f64 / 1073741824.0)
    } else {
        format!("{:.1} MB", bytes as f64 / 1048576.0)
    }
}

/// Parses `"1.2 GB"`, `"512MB"`, `"1,5 GB"`, `"17.02 KB"`… into bytes.
pub(crate) fn parse_size(text: &str) -> Option<u64> {
    let text = text
        .trim()
        .trim_start_matches(['~', '≈', '>', '<', ' '])
        .trim();
    if text.is_empty() {
        return None;
    }
    let split = text.find(|c: char| c.is_ascii_alphabetic())?;
    let (number, unit) = text.split_at(split);
    let factor = match unit.trim().to_ascii_uppercase().as_str() {
        "B" | "BYTE" | "BYTES" => 1.0,
        "KB" | "KIB" => 1024.0,
        "MB" | "MIB" => 1024.0 * 1024.0,
        "GB" | "GIB" => 1024.0 * 1024.0 * 1024.0,
        "TB" | "TIB" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    let value = decimal(number)?;
    if value < 0.0 {
        return None;
    }
    Some((value * factor).round() as u64)
}

/// Parses a formatted price into hundredths plus the currency marker found.
///
/// `"Free"`/`"Gratis"` become `0`; unknown text yields `None`. The currency is
/// the symbol or ISO code present in the text (`$`, `€`, `USD`, …), because the
/// formatted value does not always identify the exact dollar variant.
pub(crate) fn parse_price(text: &str) -> (Option<i64>, String) {
    let text = text.trim();
    if text.is_empty() {
        return (None, String::new());
    }
    let lower = text.to_lowercase();
    if matches!(
        lower.as_str(),
        "free" | "gratis" | "gratuit" | "gratuito" | "kostenlos" | "grátis"
    ) {
        return (Some(0), String::new());
    }
    let cents = amount(text).map(|v| (v * 100.0).round() as i64);
    (cents, currency(text))
}

/// Reads the first numeric run, allowing decimal/thousands separators.
///
/// This deliberately stops at the first non-numeric character, so Meta's odd
/// `"0.-01"` free-price marker resolves to `0` rather than `1`.
fn amount(text: &str) -> Option<f64> {
    let start = text.find(|c: char| c.is_ascii_digit())?;
    let rest = &text[start..];
    let end = rest
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == ','))
        .unwrap_or(rest.len());
    decimal(&rest[..end])
}

/// Parses a digit run with `.`/`,` separators using the last separator as the
/// decimal point when it is followed by one or two digits.
fn decimal(raw: &str) -> Option<f64> {
    let digits: String = raw
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == '.' || *c == ',')
        .collect();
    if digits.is_empty() {
        return None;
    }
    let normalized = match digits.rfind(['.', ',']) {
        Some(i) if !digits[i + 1..].is_empty() && digits[i + 1..].len() <= 2 => {
            format!(
                "{}.{}",
                digits[..i].replace(['.', ','], ""),
                &digits[i + 1..]
            )
        }
        _ => digits.replace(['.', ','], ""),
    };
    normalized.parse::<f64>().ok()
}

fn currency(text: &str) -> String {
    for symbol in [
        '$', '€', '£', '¥', '₹', '₩', '₽', '₺', '₴', '₪', '₫', '฿', '₱', '₦', '₡', '₵', '₸', '₮',
    ] {
        if text.contains(symbol) {
            return symbol.to_string();
        }
    }
    let upper = text.to_uppercase();
    for code in [
        "USD", "EUR", "GBP", "JPY", "CAD", "AUD", "CHF", "CNY", "KRW", "INR", "BRL", "MXN", "SEK",
        "NOK", "DKK", "PLN", "TRY", "RUB", "UAH", "ILS", "AED", "SAR", "TWD", "HKD", "SGD", "NZD",
        "ZAR",
    ] {
        if upper
            .split(|c: char| !c.is_ascii_alphabetic())
            .any(|token| token == code)
        {
            return code.to_string();
        }
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_binary_sizes() {
        assert_eq!(parse_size("1.2 GB"), Some(1288490189));
        assert_eq!(parse_size("512MB"), Some(536870912));
        assert_eq!(parse_size("1,5 GB"), Some(1610612736));
        assert_eq!(parse_size("17.02 KB"), Some(17428));
        assert_eq!(parse_size("0.5 MB"), Some(524288));
        assert_eq!(parse_size("?"), None);
        assert_eq!(parse_size(""), None);
    }

    #[test]
    fn parses_prices_with_currency_and_free_markers() {
        assert_eq!(parse_price("$9.99"), (Some(999), "$".into()));
        assert_eq!(parse_price("€19,99"), (Some(1999), "€".into()));
        assert_eq!(parse_price("1.299,99 €"), (Some(129999), "€".into()));
        assert_eq!(parse_price("19.99 USD"), (Some(1999), "USD".into()));
        assert_eq!(parse_price("0.-01"), (Some(0), String::new()));
        assert_eq!(parse_price("Free"), (Some(0), String::new()));
        assert_eq!(parse_price("Gratis"), (Some(0), String::new()));
        assert_eq!(parse_price(""), (None, String::new()));
    }

    #[test]
    fn formats_sizes() {
        assert_eq!(mb(0), "?");
        assert_eq!(mb(1048576), "1.0 MB");
        assert_eq!(mb(1073741824), "1.00 GB");
    }
}
