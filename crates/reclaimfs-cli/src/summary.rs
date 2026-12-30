//! The human-readable result of a scan: the largest entries, the total, and what could not be read.

use std::ffi::OsStr;
use std::io::{self, Write};
use std::path::Path;

use reclaimfs_core::scan::{EntryInfo, ScanReport, VolumeUsage};
use reclaimfs_core::tree::{Boundary, Kind};

use crate::format::{iec, printable};

/// How many unreadable directories are named before the rest are only counted.
const UNREADABLE_SHOWN: usize = 10;

/// The entries directly inside the scanned directory that are not listed by name.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Rest {
    pub(crate) count: usize,
    pub(crate) allocated_bytes: u64,
    /// Whether everything below them could be read. If not, the size is a lower limit.
    pub(crate) complete: bool,
}

/// Writes the table of the largest entries, if there is anything to list, and the line with the total.
/// Without `rest` the table is left out. A scan of a whole volume gets a line about the volume.
pub(crate) fn write(
    out: &mut impl Write,
    report: &ScanReport,
    rest: Option<Rest>,
) -> io::Result<()> {
    if let Some(rest) = rest {
        let total = report.allocated_bytes;
        let mut rows: Vec<[String; 3]> = report
            .largest
            .iter()
            .map(|entry| row(entry, total))
            .collect();
        if rest.count > 0 {
            rows.push([
                size(rest.allocated_bytes, rest.complete),
                share(rest.allocated_bytes, total),
                counted(rest.count as u64, "more item", "more items"),
            ]);
        }
        if !rows.is_empty() {
            let width = rows.iter().map(|row| row[0].len()).fold(4, usize::max);
            writeln!(out, "{:>width$}  SHARE  NAME", "SIZE")?;
            for [size, share, name] in &rows {
                writeln!(out, "{size:>width$}  {share:>5}  {name}")?;
            }
            writeln!(out)?;
        }
    }

    let (tenths, limit) = (
        report.elapsed_ms.saturating_add(50) / 100,
        if report.complete { "" } else { "At least " },
    );
    writeln!(
        out,
        "{limit}{} in {} and {}, scanned in {}.{} s",
        iec(report.allocated_bytes),
        counted(report.file_count.into(), "file", "files"),
        counted(report.directory_count.into(), "directory", "directories"),
        tenths / 10,
        tenths % 10,
    )?;
    if let Some(volume) = report.volume {
        writeln!(out, "{}", volume_line(volume))?;
    }
    Ok(())
}

/// Compares what the volume has in use with what the scan of all of it found.
fn volume_line(volume: VolumeUsage) -> String {
    let used = iec(volume.used_bytes);
    match volume.missing_bytes {
        None => format!(
            "The volume has {used} in use, less than the scan found. Copies of a file can share \
             their space."
        ),
        // Below 1% of what is in use.
        Some(missing)
            if missing == 0 || u128::from(missing) * 100 < u128::from(volume.used_bytes) =>
        {
            format!("The scan found nearly all of the {used} that the volume has in use.")
        }
        Some(missing) => format!(
            "The volume has {used} in use. The scan did not find {} of that.",
            iec(missing)
        ),
    }
}

/// Says that the settings left something out, and where they are. Writes nothing if they did not.
pub(crate) fn write_left_out(
    out: &mut impl Write,
    count: usize,
    settings: &Path,
) -> io::Result<()> {
    if count == 0 {
        return Ok(());
    }
    writeln!(
        out,
        "{} left out, as set in {}.",
        counted(count as u64, "file or folder was", "files and folders were"),
        printable(settings.as_os_str()),
    )
}

/// Says why the sizes of an incomplete scan are lower limits. Writes nothing for a complete one.
pub(crate) fn write_unreadable(err: &mut impl Write, report: &ScanReport) -> io::Result<()> {
    if report.unreadable_count == 0 {
        return Ok(());
    }
    writeln!(
        err,
        "reclaimfs: {} could not be read, so the real size is larger:",
        counted(report.unreadable_count as u64, "directory", "directories"),
    )?;
    let shown = report.unreadable.iter().take(UNREADABLE_SHOWN);
    let more = report.unreadable_count.saturating_sub(shown.len());
    for directory in shown {
        writeln!(
            err,
            "  {}: {}",
            printable(directory.path.as_os_str()),
            printable(OsStr::new(&directory.reason)),
        )?;
    }
    if more > 0 {
        writeln!(err, "  and {} more", grouped(more as u64))?;
    }
    Ok(())
}

/// A count with its noun, for example `1 file` or `48,211 files`.
pub(crate) fn counted(count: u64, one: &str, many: &str) -> String {
    format!("{} {}", grouped(count), if count == 1 { one } else { many })
}

/// Digits in groups of three, for example `48,211`.
pub(crate) fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

/// The same rule as `formatShare` in the desktop app: only nothing reads as 0%, and only everything
/// reads as 100%.
fn share(part: u64, whole: u64) -> String {
    if part == 0 {
        return "0%".to_owned();
    }
    let (hundredfold, whole) = (u128::from(part) * 100, u128::from(whole.max(1)));
    if hundredfold < whole {
        "<1%".to_owned()
    } else if hundredfold > 99 * whole && hundredfold < 100 * whole {
        ">99%".to_owned()
    } else {
        format!("{}%", (hundredfold + whole / 2) / whole)
    }
}

fn size(bytes: u64, complete: bool) -> String {
    let limit = if complete { "" } else { ">" };
    format!("{limit}{}", iec(bytes))
}

/// Size, share and name. An entry the scan did not enter has a reason in place of a size.
fn row(entry: &EntryInfo, total: u64) -> [String; 3] {
    let mut name = printable(&entry.name);
    match entry.kind {
        Kind::Directory => name.push('/'),
        Kind::Symlink => name.push('@'),
        Kind::File | Kind::Other => {}
    }
    let Some(boundary) = entry.boundary else {
        return [
            size(entry.allocated_bytes, entry.complete),
            share(entry.allocated_bytes, total),
            name,
        ];
    };
    match (boundary, &entry.mounted) {
        (Boundary::MountPoint, Some(mounted)) => {
            name.push_str(" (another volume: ");
            name.push_str(&printable(&mounted.device));
            name.push_str(", ");
            name.push_str(&printable(OsStr::new(&mounted.file_system)));
            name.push(')');
        }
        (Boundary::MountPoint, None) => name.push_str(" (another volume is mounted here)"),
        (Boundary::OtherFileSystem, _) => name.push_str(" (another filesystem)"),
        (Boundary::Excluded, _) => name.push_str(" (excluded)"),
    }
    [String::new(), String::new(), name]
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    use reclaimfs_core::scan::{Mounted, UnreadableDirectory};

    use super::*;

    const KIB: u64 = 1024;
    const MIB: u64 = 1024 * KIB;
    const GIB: u64 = 1024 * MIB;

    const NOTHING: Rest = Rest {
        count: 0,
        allocated_bytes: 0,
        complete: true,
    };

    fn entry(name: impl Into<OsString>, kind: Kind, allocated_bytes: u64) -> EntryInfo {
        EntryInfo {
            name: name.into(),
            kind,
            allocated_bytes,
            apparent_bytes: 0,
            file_count: 0,
            modified: 0,
            complete: true,
            hard_linked: false,
            counted_elsewhere: false,
            boundary: None,
            mounted: None,
        }
    }

    fn report(allocated_bytes: u64, largest: Vec<EntryInfo>) -> ScanReport {
        ScanReport {
            root: "/data".into(),
            allocated_bytes,
            apparent_bytes: 0,
            file_count: 48_211,
            directory_count: 6_040,
            complete: true,
            unreadable_count: 0,
            unreadable: Vec::new(),
            excluded_count: 0,
            volume: None,
            vanished_count: 0,
            largest,
            elapsed_ms: 849,
        }
    }

    fn render(report: &ScanReport, rest: Option<Rest>) -> String {
        let mut out = Vec::new();
        write(&mut out, report, rest).unwrap();
        String::from_utf8(out).unwrap()
    }

    fn render_unreadable(count: usize) -> String {
        let mut incomplete = report(0, Vec::new());
        incomplete.unreadable_count = count;
        incomplete.unreadable = (0..count)
            .map(|index| UnreadableDirectory {
                path: format!("/data/{index:02}").into(),
                reason: "Permission denied".to_owned(),
            })
            .collect();
        let mut err = Vec::new();
        write_unreadable(&mut err, &incomplete).unwrap();
        String::from_utf8(err).unwrap()
    }

    #[test]
    fn table_with_the_rest_and_the_total() {
        let largest = vec![
            entry("node_modules", Kind::Directory, 4 * GIB + 800 * MIB),
            entry("src", Kind::Directory, 120 * MIB),
            entry("package-lock.json", Kind::File, MIB + 200 * KIB),
        ];
        let rest = Rest {
            count: 3,
            allocated_bytes: 12 * KIB,
            complete: true,
        };
        let expected = "     SIZE  SHARE  NAME
  4.8 GiB    97%  node_modules/
120.0 MiB     2%  src/
  1.2 MiB    <1%  package-lock.json
 12.0 KiB    <1%  3 more items

4.9 GiB in 48,211 files and 6,040 directories, scanned in 0.8 s
";
        let total = 4 * GIB + 930 * MIB;
        assert_eq!(render(&report(total, largest), Some(rest)), expected);
    }

    #[test]
    fn kinds_boundaries_and_lower_limits_are_marked() {
        let at = |name: &str, kind, boundary| EntryInfo {
            boundary: Some(boundary),
            ..entry(name, kind, 0)
        };
        let mut partial = entry("partial", Kind::Directory, 3 * KIB);
        partial.complete = false;
        let mut incomplete = report(
            4 * KIB,
            vec![
                partial,
                entry("link", Kind::Symlink, 0),
                entry("pipe", Kind::Other, 0),
                at("disk", Kind::Directory, Boundary::MountPoint),
                at("over", Kind::File, Boundary::MountPoint),
                at("subvolume", Kind::Directory, Boundary::OtherFileSystem),
                at("skipped", Kind::Directory, Boundary::Excluded),
            ],
        );
        incomplete.complete = false;
        let rest = Rest {
            count: 1,
            allocated_bytes: 0,
            complete: false,
        };
        let expected = "    SIZE  SHARE  NAME
>3.0 KiB    75%  partial/
     0 B     0%  link@
     0 B     0%  pipe
                 disk/ (another volume is mounted here)
                 over (another volume is mounted here)
                 subvolume/ (another filesystem)
                 skipped/ (excluded)
    >0 B     0%  1 more item

At least 4.0 KiB in 48,211 files and 6,040 directories, scanned in 0.8 s
";
        assert_eq!(render(&incomplete, Some(rest)), expected);
    }

    #[test]
    fn what_is_mounted_is_named_and_made_safe_to_print() {
        let mut disk = entry("disk", Kind::Directory, 0);
        disk.boundary = Some(Boundary::MountPoint);
        disk.mounted = Some(Mounted {
            mount_id: 10,
            device: "/dev/sd\nb1".into(),
            file_system: "ext4\x1b".to_owned(),
        });
        let output = render(&report(KIB, vec![disk]), Some(NOTHING));
        assert!(
            output.contains("  disk/ (another volume: /dev/sd\\nb1, ext4\\u{1b})\n"),
            "{output}"
        );
    }

    #[test]
    fn a_whole_volume_is_compared_with_what_was_found() {
        let line = |used_bytes, missing_bytes| {
            let mut whole = report(KIB, Vec::new());
            whole.volume = Some(VolumeUsage {
                used_bytes,
                missing_bytes,
            });
            let output = render(&whole, None);
            assert_eq!(output.lines().count(), 2, "{output}");
            output.lines().last().unwrap().to_owned()
        };
        let nearly_all = "The scan found nearly all of the 100.0 GiB that the volume has in use.";
        assert_eq!(line(100 * GIB, Some(0)), nearly_all);
        assert_eq!(line(100 * GIB, Some(GIB - 1)), nearly_all);
        assert_eq!(
            line(100 * GIB, Some(GIB)),
            "The volume has 100.0 GiB in use. The scan did not find 1.0 GiB of that."
        );
        assert_eq!(
            line(100 * GIB, None),
            "The volume has 100.0 GiB in use, less than the scan found. Copies of a file can share \
             their space."
        );
    }

    #[test]
    fn only_the_total_without_a_table() {
        let mut small = report(512, vec![entry("a", Kind::File, 512)]);
        small.file_count = 1;
        small.directory_count = 1;
        small.elapsed_ms = 12_350;
        let total = "512 B in 1 file and 1 directory, scanned in 12.4 s\n";
        assert_eq!(render(&small, None), total);
        small.largest.clear();
        assert_eq!(render(&small, Some(NOTHING)), total);
    }

    #[test]
    fn names_cannot_break_the_line_or_control_the_terminal() {
        let name = OsString::from_vec(b"a\nb\x1b[2J\xff".to_vec());
        let output = render(
            &report(KIB, vec![entry(name, Kind::File, KIB)]),
            Some(NOTHING),
        );
        assert!(
            output.contains("  100%  a\\nb\\u{1b}[2J\u{fffd}\n"),
            "{output}"
        );
    }

    #[test]
    fn only_nothing_is_0_percent_and_only_everything_is_100_percent() {
        let cases = [
            (0, 1000, "0%"),
            (0, 0, "0%"),
            (1, 1000, "<1%"),
            (10, 1000, "1%"),
            (25, 1000, "3%"),
            (990, 1000, "99%"),
            (991, 1000, ">99%"),
            (999, 1000, ">99%"),
            (1000, 1000, "100%"),
            (u64::MAX - 1, u64::MAX, ">99%"),
        ];
        for (part, whole, expected) in cases {
            assert_eq!(share(part, whole), expected, "{part} of {whole}");
        }
    }

    #[test]
    fn numbers_are_grouped_in_threes() {
        for (number, expected) in [
            (0, "0"),
            (999, "999"),
            (1000, "1,000"),
            (123_456, "123,456"),
            (1_234_567, "1,234,567"),
        ] {
            assert_eq!(grouped(number), expected);
        }
    }

    #[test]
    fn what_was_left_out_is_said_in_one_line() {
        let line = |count| {
            let mut out = Vec::new();
            write_left_out(&mut out, count, Path::new("/home/user/a\nb.toml")).unwrap();
            String::from_utf8(out).unwrap()
        };
        assert_eq!(line(0), "");
        assert_eq!(
            line(1),
            "1 file or folder was left out, as set in /home/user/a\\nb.toml.\n"
        );
        assert_eq!(
            line(2),
            "2 files and folders were left out, as set in /home/user/a\\nb.toml.\n"
        );
    }

    #[test]
    fn a_complete_scan_has_nothing_to_warn_about() {
        assert_eq!(render_unreadable(0), "");
    }

    #[test]
    fn every_unreadable_directory_is_named_up_to_ten() {
        assert_eq!(
            render_unreadable(1),
            "reclaimfs: 1 directory could not be read, so the real size is larger:\n\
             \x20 /data/00: Permission denied\n",
        );
        let ten = render_unreadable(10);
        assert_eq!(ten.lines().count(), 11);
        assert!(ten.ends_with("  /data/09: Permission denied\n"), "{ten}");

        let many = render_unreadable(17);
        assert!(many.starts_with("reclaimfs: 17 directories could not be read"));
        assert_eq!(many.lines().count(), 12);
        assert!(
            many.ends_with("  /data/09: Permission denied\n  and 7 more\n"),
            "{many}"
        );
    }

    #[test]
    fn unreadable_paths_are_made_safe_to_print() {
        let mut incomplete = report(0, Vec::new());
        incomplete.unreadable_count = 1;
        incomplete.unreadable = vec![UnreadableDirectory {
            path: "/data/a\nb".into(),
            reason: "denied".to_owned(),
        }];
        let mut err = Vec::new();
        write_unreadable(&mut err, &incomplete).unwrap();
        assert!(err.ends_with(b"  /data/a\\nb: denied\n"));
    }
}
