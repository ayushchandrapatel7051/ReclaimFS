//! Text shared by the outputs: names that are safe to print, sizes, dates and tables.

use std::ffi::OsStr;
use std::io::{self, Write};

use jiff::Timestamp;
use jiff::tz::TimeZone;

/// Makes a name safe to print. A file name can contain newlines and terminal escape sequences.
pub(crate) fn printable(name: &OsStr) -> String {
    let mut text = String::new();
    for character in name.to_string_lossy().chars() {
        if character.is_control() {
            text.extend(character.escape_default());
        } else {
            text.push(character);
        }
    }
    text
}

/// Formats a byte count with binary units and one decimal, for example `1.5 GiB`.
pub(crate) fn iec(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let tenths_of = |unit: u128| (u128::from(bytes) * 10 + unit / 2) / unit;
    let mut unit = 1024;
    let mut name = "KiB";
    for larger in ["MiB", "GiB", "TiB", "PiB", "EiB"] {
        // Compare after rounding, so that the output never says 1024.0 KiB.
        if tenths_of(unit) < 10_240 {
            break;
        }
        unit *= 1024;
        name = larger;
    }
    let tenths = tenths_of(unit);
    format!("{}.{} {name}", tenths / 10, tenths % 10)
}

/// A time in Unix seconds as `2026-12-21 14:05`, in the time zone of the user.
pub(crate) fn date(seconds: i64) -> String {
    Timestamp::from_second(seconds).map_or_else(
        |_| "an unknown date".to_owned(),
        |time| {
            time.to_zoned_datetime(TimeZone::system())
                .strftime("%Y-%m-%d %H:%M")
                .to_string()
        },
    )
}

/// Writes a header and rows in columns. All are aligned to the right except the last one, which holds
/// the path and can have any width.
pub(crate) fn write_columns<const N: usize>(
    out: &mut impl Write,
    header: [&str; N],
    rows: &[[String; N]],
) -> io::Result<()> {
    let mut widths = header.map(str::len);
    for row in rows {
        for (width, cell) in widths.iter_mut().zip(row) {
            *width = (*width).max(cell.chars().count());
        }
    }
    let header = header.map(str::to_owned);
    for row in std::iter::once(&header).chain(rows) {
        for (column, (cell, width)) in row.iter().zip(widths).enumerate() {
            if column + 1 < N {
                write!(out, "{cell:>width$}  ")?;
            } else {
                writeln!(out, "{cell}")?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::os::unix::ffi::OsStrExt;

    use super::*;

    #[test]
    fn iec_picks_the_unit_that_keeps_the_number_below_1024() {
        let cases = [
            (0, "0 B"),
            (1023, "1023 B"),
            (1024, "1.0 KiB"),
            (1536, "1.5 KiB"),
            (1024 * 1024 - 1, "1.0 MiB"),
            (1024 * 1024, "1.0 MiB"),
            (500 * 1024 * 1024 * 1024, "500.0 GiB"),
            (u64::MAX, "16.0 EiB"),
        ];
        for (bytes, expected) in cases {
            assert_eq!(iec(bytes), expected, "{bytes} bytes");
        }
    }

    #[test]
    fn printable_escapes_control_characters_and_replaces_other_bytes() {
        let name = OsStr::from_bytes(b"a\nb\x1b[2J\xff c");
        assert_eq!(printable(name), "a\\nb\\u{1b}[2J\u{fffd} c");
    }
}
