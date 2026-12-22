//! The answer of GNU `du`, which the scanner has to match.

use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;

/// What `du -s` reports for one directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Totals {
    pub(crate) allocated_bytes: u64,
    pub(crate) apparent_bytes: u64,
    /// The `du` that answered, for failure messages.
    pub(crate) version: &'static str,
}

/// Measures a directory twice, for the allocated and the apparent size.
///
/// With `partial`, `du` has to exit with 1, which it does when it could not read everything. The total
/// it prints then is the reference.
pub(crate) fn du(root: &Path, partial: bool) -> Totals {
    let (program, version) = gnu_du();
    let measure = |extra: &[&str]| {
        let output = Command::new(program)
            .env("LC_ALL", "C")
            .args(["-x", "-s", "-B1"])
            .args(extra)
            .arg("--")
            .arg(root)
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(i32::from(partial)),
            "{version}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let size = output.stdout.split(|&byte| byte == b'\t').next().unwrap();
        std::str::from_utf8(size).unwrap().parse::<u64>().unwrap()
    };
    Totals {
        allocated_bytes: measure(&[]),
        apparent_bytes: measure(&["--apparent-size"]),
        version,
    }
}

/// Finds GNU `du`. Some systems install another one under that name and this one as `gnudu`.
fn gnu_du() -> (&'static str, &'static str) {
    static FOUND: OnceLock<(&str, String)> = OnceLock::new();
    let (program, version) = FOUND.get_or_init(|| {
        ["gnudu", "du"]
            .into_iter()
            .find_map(|program| {
                let output = Command::new(program).arg("--version").output().ok()?;
                let text = String::from_utf8_lossy(&output.stdout);
                let version = text.lines().next()?;
                version
                    .contains("(GNU coreutils)")
                    .then(|| (program, version.to_owned()))
            })
            .unwrap_or_else(|| {
                panic!("these tests need du from GNU coreutils, as `gnudu` or as `du`")
            })
    });
    (program, version)
}
