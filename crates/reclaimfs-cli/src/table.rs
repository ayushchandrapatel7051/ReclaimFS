//! The human-readable volume table.

use std::ffi::OsStr;
use std::io::{self, Write};

use reclaimfs_core::volumes::Volume;

use crate::format::{iec, printable};

/// Writes one line per volume. The mount point comes last because it is the only column whose width
/// on screen is hard to predict.
pub(crate) fn write(out: &mut impl Write, volumes: &[Volume]) -> io::Result<()> {
    if volumes.is_empty() {
        return writeln!(out, "No mounted volumes found.");
    }

    let header = [
        "DEVICE",
        "TYPE",
        "TOTAL",
        "USED",
        "AVAILABLE",
        "RESERVED",
        "MOUNT POINT",
    ]
    .map(str::to_owned);
    let rows: Vec<[String; 7]> = std::iter::once(header)
        .chain(volumes.iter().map(row))
        .collect();
    let width = |column: usize| {
        rows.iter()
            .map(|row| row[column].chars().count())
            .max()
            .unwrap_or_default()
    };
    let widths: [usize; 6] = std::array::from_fn(width);

    for [device, kind, total, used, available, reserved, mount_point] in &rows {
        writeln!(
            out,
            "{device:<0$}  {kind:<1$}  {total:>2$}  {used:>3$}  {available:>4$}  {reserved:>5$}  {mount_point}",
            widths[0], widths[1], widths[2], widths[3], widths[4], widths[5],
        )?;
    }
    Ok(())
}

fn row(volume: &Volume) -> [String; 7] {
    let mut mount_point = printable(volume.mount_point.as_os_str());
    if volume.read_only {
        mount_point.push_str(" (read-only)");
    }
    // Unknown sizes leave their columns empty, and the line says once why.
    let [total, used, available, reserved] = if let Some(capacity) = volume.capacity {
        [
            capacity.total_bytes,
            capacity.used_bytes,
            capacity.available_bytes,
            capacity.reserved_bytes,
        ]
        .map(iec)
    } else {
        mount_point.push_str(" (size unknown");
        if let Some(problem) = &volume.problem {
            mount_point.push_str(": ");
            mount_point.push_str(&printable(OsStr::new(problem)));
        }
        mount_point.push(')');
        Default::default()
    };
    [
        printable(&volume.device),
        volume.file_system.clone(),
        total,
        used,
        available,
        reserved,
        mount_point,
    ]
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;
    use std::path::PathBuf;

    use reclaimfs_core::volumes::Capacity;

    use super::*;

    fn volume(device: &str, mount_point: impl Into<PathBuf>, total_bytes: u64) -> Volume {
        Volume {
            mount_id: 1,
            mount_point: mount_point.into(),
            device: device.into(),
            file_system: "ext4".into(),
            read_only: false,
            capacity: Some(Capacity {
                total_bytes,
                // Every column has a different size, so that a mixed-up column shows.
                used_bytes: total_bytes / 2,
                available_bytes: total_bytes / 8 * 3,
                reserved_bytes: total_bytes / 8,
            }),
            problem: None,
        }
    }

    fn render(volumes: &[Volume]) -> String {
        let mut out = Vec::new();
        write(&mut out, volumes).unwrap();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn columns_line_up_when_widths_differ() {
        let output = render(&[
            volume("/dev/sda1", "/", 1024),
            volume("/dev/mapper/data", "/data", 500 * 1024 * 1024 * 1024),
        ]);
        let expected = "\
DEVICE            TYPE      TOTAL       USED  AVAILABLE  RESERVED  MOUNT POINT
/dev/sda1         ext4    1.0 KiB      512 B      384 B     128 B  /
/dev/mapper/data  ext4  500.0 GiB  250.0 GiB  187.5 GiB  62.5 GiB  /data
";
        assert_eq!(output, expected);
    }

    #[test]
    fn read_only_volumes_are_marked() {
        let mut disc = volume("/dev/sr0", "/media/disc", 1024);
        disc.read_only = true;
        assert!(render(&[disc]).ends_with("  /media/disc (read-only)\n"));
    }

    #[test]
    fn names_cannot_break_the_line_or_control_the_terminal() {
        let name = OsString::from_vec(b"/media/a\nb\x1b[2J\xff".to_vec());
        let output = render(&[volume("/dev/sdb1", name, 1024)]);
        assert!(output.ends_with("  /media/a\\nb\\u{1b}[2J\u{fffd}\n"));
        assert_eq!(output.lines().count(), 2);
    }

    #[test]
    fn an_unknown_size_is_said_once_with_the_reason() {
        let mut hidden = volume("/dev/sdb1", "/data", 0);
        hidden.capacity = None;
        hidden.problem = Some("Permission\ndenied".to_owned());
        hidden.read_only = true;
        let output = render(&[volume("/dev/sda1", "/", 1024), hidden]);
        let expected = "\
DEVICE     TYPE    TOTAL   USED  AVAILABLE  RESERVED  MOUNT POINT
/dev/sda1  ext4  1.0 KiB  512 B      384 B     128 B  /
/dev/sdb1  ext4                                       /data (read-only) (size unknown: Permission\\ndenied)
";
        assert_eq!(output, expected);
    }

    #[test]
    fn an_empty_list_says_so() {
        assert_eq!(render(&[]), "No mounted volumes found.\n");
    }
}
