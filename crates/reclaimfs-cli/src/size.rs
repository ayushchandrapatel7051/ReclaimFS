//! Parses a size such as `500M`, as GNU tools accept it.

use thiserror::Error;

/// Why a text is not a size.
#[derive(Debug, Error)]
pub(crate) enum SizeError {
    #[error("not a size, use a number of bytes or a number with a unit, such as 500M or 1.5G")]
    Malformed,
    #[error("the size is too large, use one below 16 EiB, such as 500G")]
    TooLarge,
}

/// The number of bytes that `text` stands for. A fraction of a byte counts as a whole one, so that
/// "at least this large" stays true.
pub(crate) fn parse(text: &str) -> Result<u64, SizeError> {
    let number_length = text
        .find(|character: char| !character.is_ascii_digit() && character != '.')
        .unwrap_or(text.len());
    let (number, unit) = text.split_at(number_length);
    let unit: u64 = match unit.to_ascii_lowercase().as_str() {
        "" => 1,
        "k" | "kib" => 1 << 10,
        "m" | "mib" => 1 << 20,
        "g" | "gib" => 1 << 30,
        "t" | "tib" => 1 << 40,
        "kb" => 1_000,
        "mb" => 1_000_000,
        "gb" => 1_000_000_000,
        "tb" => 1_000_000_000_000,
        _ => return Err(SizeError::Malformed),
    };
    let (whole, fraction) = match number.split_once('.') {
        // Only a unit can be divided. A byte cannot.
        Some((whole, fraction)) if unit > 1 && is_digits(fraction) => (whole, fraction),
        Some(_) => return Err(SizeError::Malformed),
        None => (number, ""),
    };
    if !is_digits(whole) {
        return Err(SizeError::Malformed);
    }
    // From the last digit to the first, which is exact and cannot overflow however many there are.
    let fraction_bytes = fraction.bytes().rev().fold(0, |below, digit| {
        (u64::from(digit - b'0') * unit + below).div_ceil(10)
    });
    // Only digits are left, so the one way to fail is a number that does not fit.
    whole
        .parse::<u64>()
        .ok()
        .and_then(|whole| whole.checked_mul(unit))
        .and_then(|bytes| bytes.checked_add(fraction_bytes))
        .ok_or(SizeError::TooLarge)
}

fn is_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_and_both_kinds_of_units_are_read_in_any_case() {
        let cases = [
            ("0", 0),
            ("1234", 1234),
            ("1K", 1024),
            ("1k", 1024),
            ("1KiB", 1024),
            ("1kib", 1024),
            ("1KB", 1000),
            ("1kb", 1000),
            ("2M", 2 << 20),
            ("2MiB", 2 << 20),
            ("2MB", 2_000_000),
            ("3G", 3 << 30),
            ("3GiB", 3 << 30),
            ("3gB", 3_000_000_000),
            ("4T", 4 << 40),
            ("4TiB", 4 << 40),
            ("4TB", 4_000_000_000_000),
            ("18446744073709551615", u64::MAX),
        ];
        for (text, bytes) in cases {
            assert_eq!(parse(text).ok(), Some(bytes), "{text}");
        }
    }

    #[test]
    fn a_fraction_is_exact_and_rounded_up_to_a_whole_byte() {
        let cases = [
            ("1.5G", 3 << 29),
            ("0.5KB", 500),
            ("1.0005K", 1025),
            ("0.1K", 103),
            ("2.000M", 2 << 20),
            // More digits than any integer type holds.
            ("1.0000000000000000000000000000000000000000000000001K", 1025),
        ];
        for (text, bytes) in cases {
            assert_eq!(parse(text).ok(), Some(bytes), "{text}");
        }
    }

    #[test]
    fn everything_else_is_refused_with_an_example() {
        for text in [
            "", "M", "1.5", "1.M", ".5M", "1..5M", "1.2.3M", "-1", "+1", "1 M", " 1M", "1B", "1P",
            "1Mi", "1MiBs", "1e9", "0x10", "1,5G", "\u{661}M",
        ] {
            let error = parse(text).map_err(|error| error.to_string());
            assert!(
                matches!(&error, Err(message) if message.contains("such as 500M")),
                "{text:?}: {error:?}"
            );
        }
    }

    #[test]
    fn a_number_that_does_not_fit_is_refused_and_never_wraps() {
        for text in [
            "18446744073709551616",
            "99999999999999999999999999999999999999999",
            "16777216T",
            "18446744073709551615K",
            "18446744073709551.999KB",
        ] {
            assert!(matches!(parse(text), Err(SizeError::TooLarge)), "{text}");
        }
    }
}
