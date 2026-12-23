//! Parser for `/proc/<pid>/mountinfo`, described in `proc_pid_mountinfo(5)`.
//!
//! It works on bytes because a mount point can contain any byte except NUL.

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;

use super::VolumeError;

/// The device number the kernel assigned to a filesystem.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct DeviceNumber {
    pub(crate) major: u32,
    pub(crate) minor: u32,
}

/// One mounted filesystem, or one mounted part of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Mount {
    pub(crate) id: u64,
    pub(crate) device_number: DeviceNumber,
    /// The directory inside the filesystem that is mounted. `/` unless this is a bind mount or a
    /// subvolume.
    pub(crate) root: OsString,
    /// The mount point.
    pub(crate) target: PathBuf,
    pub(crate) read_only: bool,
    pub(crate) file_system: String,
    pub(crate) source: OsString,
    /// The options of the filesystem as the kernel writes them, with their escapes.
    pub(crate) super_options: OsString,
}

/// Parses the whole table and fails on the first line that is not in the documented format, because
/// a line that was silently dropped would be a volume missing from the result.
pub(crate) fn parse(table: &[u8]) -> Result<Vec<Mount>, VolumeError> {
    table
        .split(|&byte| byte == b'\n')
        .enumerate()
        .filter(|(_, line)| !line.is_empty())
        .map(|(index, line)| {
            parse_line(line).ok_or_else(|| VolumeError::MalformedMount {
                line: index + 1,
                content: String::from_utf8_lossy(line).into_owned(),
            })
        })
        .collect()
}

fn parse_line(line: &[u8]) -> Option<Mount> {
    // Fields are separated by exactly one space. Two in a row mean an empty mount source.
    let mut fields = line.split(|&byte| byte == b' ');
    let id = parse_number(fields.next()?)?;
    let _parent_id = fields.next()?;
    let device_number = parse_device_number(fields.next()?)?;
    let root = unescape(fields.next()?);
    let target = PathBuf::from(unescape(fields.next()?));
    let mount_options = fields.next()?;
    // Any number of optional fields such as `shared:1` can follow, ended by a single hyphen.
    fields.find(|field| *field == b"-")?;
    let file_system = unescape(fields.next()?).to_string_lossy().into_owned();
    let source = unescape(fields.next()?);
    let super_options = fields.next()?;

    Some(Mount {
        id,
        device_number,
        root,
        target,
        read_only: is_read_only(mount_options) || is_read_only(super_options),
        file_system,
        source,
        super_options: OsString::from_vec(super_options.to_vec()),
    })
}

fn parse_device_number(field: &[u8]) -> Option<DeviceNumber> {
    let (major, minor) = std::str::from_utf8(field).ok()?.split_once(':')?;
    Some(DeviceNumber {
        major: major.parse().ok()?,
        minor: minor.parse().ok()?,
    })
}

fn parse_number(field: &[u8]) -> Option<u64> {
    std::str::from_utf8(field).ok()?.parse().ok()
}

fn is_read_only(options: &[u8]) -> bool {
    options
        .split(|&byte| byte == b',')
        .any(|option| option == b"ro")
}

/// Decodes the octal escapes that the kernel writes for spaces, tabs, newlines, backslashes and `#`.
pub(crate) fn unescape(field: &[u8]) -> OsString {
    let mut bytes = Vec::with_capacity(field.len());
    let mut rest = field;
    while let [first, tail @ ..] = rest {
        if let [
            b'\\',
            a @ b'0'..=b'3',
            b @ b'0'..=b'7',
            c @ b'0'..=b'7',
            tail @ ..,
        ] = rest
        {
            bytes.push(((a - b'0') << 6) | ((b - b'0') << 3) | (c - b'0'));
            rest = tail;
        } else {
            bytes.push(*first);
            rest = tail;
        }
    }
    OsString::from_vec(bytes)
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    use super::*;

    fn parse_one(line: &[u8]) -> Mount {
        let mut mounts = parse(line).unwrap();
        assert_eq!(mounts.len(), 1);
        mounts.remove(0)
    }

    #[test]
    fn reads_every_field() {
        let line =
            b"36 35 8:17 /projects /data rw,noatime shared:1 - ext4 /dev/sdb1 rw,errors=continue\n";
        let expected = Mount {
            id: 36,
            device_number: DeviceNumber {
                major: 8,
                minor: 17,
            },
            root: "/projects".into(),
            target: "/data".into(),
            read_only: false,
            file_system: "ext4".into(),
            source: "/dev/sdb1".into(),
            super_options: "rw,errors=continue".into(),
        };
        assert_eq!(parse_one(line), expected);
    }

    #[test]
    fn accepts_any_number_of_optional_fields() {
        for optional in [
            "",
            "shared:1 ",
            "shared:1 master:2 propagate_from:3 unbindable ",
        ] {
            let line = format!("36 35 8:1 / /data rw {optional}- ext4 /dev/sda1 rw");
            assert_eq!(
                parse_one(line.as_bytes()).source,
                "/dev/sda1",
                "{optional:?}"
            );
        }
    }

    #[test]
    fn decodes_octal_escapes() {
        let line = br"36 35 8:1 / /media/a\040b\011c\012d\134e\043f rw - ext4 /dev/sda1 rw";
        assert_eq!(
            parse_one(line).target,
            PathBuf::from("/media/a b\tc\nd\\e#f")
        );
    }

    #[test]
    fn leaves_anything_else_after_a_backslash_alone() {
        for text in [r"/a\", r"/a\04", r"/a\08x", r"/a\777", r"/a\x41"] {
            assert_eq!(unescape(text.as_bytes()), OsStr::new(text));
        }
    }

    #[test]
    fn keeps_mount_points_that_are_not_utf8() {
        let line = b"36 35 8:1 / /media/caf\xe9\\040bar rw - ext4 /dev/sda1 rw";
        assert_eq!(
            parse_one(line).target.as_os_str().as_bytes(),
            b"/media/caf\xe9 bar",
        );
    }

    #[test]
    fn accepts_an_empty_source() {
        let mount = parse_one(b"36 35 0:40 / /data rw - tmpfs  ro,size=1k");
        assert_eq!(mount.source, "");
        assert!(mount.read_only);
    }

    #[test]
    fn is_read_only_when_the_mount_or_the_filesystem_is() {
        let cases = [
            ("rw,noatime", "rw", false),
            ("ro,noatime", "rw", true),
            ("rw,noatime", "ro", true),
            // Only the whole option counts, not a name that contains it.
            ("rw", "rw,errors=remount-ro", false),
        ];
        for (mount_options, super_options, expected) in cases {
            let line =
                format!("36 35 8:1 / /data {mount_options} - ext4 /dev/sda1 {super_options}");
            assert_eq!(parse_one(line.as_bytes()).read_only, expected, "{line}");
        }
    }

    #[test]
    fn reports_the_line_that_does_not_follow_the_format() {
        let malformed = [
            "36 35 8:1 / /data rw shared:1 ext4 /dev/sda1 rw",
            "36 35 8:1 / /data rw - ext4 /dev/sda1",
            "36 35 8 / /data rw - ext4 /dev/sda1 rw",
            "36 35 8:x / /data rw - ext4 /dev/sda1 rw",
            "x 35 8:1 / /data rw - ext4 /dev/sda1 rw",
            "36",
        ];
        for bad in malformed {
            let table = format!("21 1 8:2 / / rw - ext4 /dev/sda2 rw\n{bad}\n");
            let error = parse(table.as_bytes()).unwrap_err();
            assert_eq!(
                error.to_string(),
                format!("line 2 of /proc/self/mountinfo is not in the expected format: {bad:?}"),
            );
        }
    }

    #[test]
    fn an_empty_table_has_no_mounts() {
        assert_eq!(parse(b"").unwrap(), []);
    }
}
