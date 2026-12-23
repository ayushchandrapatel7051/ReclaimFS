//! Which files and directories running programs use, as far as the user may know.

use std::collections::{BTreeSet, HashSet};
use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};

/// Something that a running program uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct InUse {
    pub(super) path: PathBuf,
    /// The name of the program, for example `node`.
    pub(super) program: String,
}

/// The working directories, programs, open files and mapped files of all running programs of the user.
/// Those of other users cannot be seen.
pub(super) fn by_running_programs() -> Vec<InUse> {
    let own = std::process::id().to_string();
    let mut found = HashSet::new();
    let processes = fs::read_dir("/proc").into_iter().flatten().flatten();
    for process in processes {
        let name = process.file_name();
        let is_process = name.as_bytes().iter().all(u8::is_ascii_digit);
        if is_process && name != own.as_str() {
            of_process(&process.path(), &mut found);
        }
    }
    found
        .into_iter()
        .map(|(path, program)| InUse { path, program })
        .collect()
}

/// The programs that use something at or below `path`, each once. `None` if nobody can tell.
pub(crate) fn programs_using(path: &Path) -> Option<Vec<String>> {
    // Where this cannot be read, an empty answer would say nothing.
    fs::read_link("/proc/self/cwd").ok()?;
    let programs: BTreeSet<String> = by_running_programs()
        .into_iter()
        .filter(|used| used.path.starts_with(path))
        .map(|used| used.program)
        .collect();
    Some(programs.into_iter().collect())
}

/// Adds what one process uses. It can end at any moment, and most of it is closed to other users, so
/// whatever cannot be read is left out.
fn of_process(process: &Path, found: &mut HashSet<(PathBuf, String)>) {
    let cwd = fs::read_link(process.join("cwd")).ok();
    let mut paths: Vec<PathBuf> = fs::read_dir(process.join("fd"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|open| fs::read_link(open.path()).ok())
        .collect();
    paths.extend(fs::read_link(process.join("exe")).ok());
    if let Ok(maps) = fs::read(process.join("maps")) {
        paths.extend(mapped(&maps));
    }
    if let Ok(cmdline) = fs::read(process.join("cmdline")) {
        paths.extend(arguments(&cmdline, cwd.as_deref()));
    }
    paths.extend(cwd);
    paths.retain(|path| is_file_path(path));
    if paths.is_empty() {
        return;
    }
    let program = fs::read(process.join("comm")).unwrap_or_default();
    let program = String::from_utf8_lossy(program.trim_ascii_end()).into_owned();
    found.extend(paths.into_iter().map(|path| (path, program.clone())));
}

/// Pipes, sockets and the like have no absolute path. What is gone is no longer in the way.
fn is_file_path(path: &Path) -> bool {
    path.is_absolute() && !path.as_os_str().as_bytes().ends_with(b" (deleted)")
}

/// The files in `/proc/<pid>/maps`: the sixth field of a line, which can hold spaces.
fn mapped(maps: &[u8]) -> impl Iterator<Item = PathBuf> {
    maps.split(|&byte| byte == b'\n').filter_map(|line| {
        let mut rest = line;
        for _ in 0..5 {
            let end = rest.iter().position(|&byte| byte == b' ')?;
            rest = rest[end..].trim_ascii_start();
        }
        rest.starts_with(b"/").then(|| unescape(rest))
    })
}

/// `maps` writes a line break in a name as `\012`.
fn unescape(mut name: &[u8]) -> PathBuf {
    let mut bytes = Vec::with_capacity(name.len());
    while let Some((&first, rest)) = name.split_first() {
        if let Some(after) = name.strip_prefix(br"\012") {
            bytes.push(b'\n');
            name = after;
        } else {
            bytes.push(first);
            name = rest;
        }
    }
    OsStr::from_bytes(&bytes).into()
}

/// The arguments that are paths. A development server is often started as
/// `node node_modules/.bin/vite`, and then shows up nowhere else.
fn arguments(cmdline: &[u8], cwd: Option<&Path>) -> impl Iterator<Item = PathBuf> {
    cmdline
        .split(|&byte| byte == 0)
        .filter(|argument| argument.contains(&b'/'))
        .filter_map(move |argument| {
            let path = Path::new(OsStr::from_bytes(argument));
            let path = if path.is_absolute() {
                path.to_path_buf()
            } else {
                cwd?.join(path)
            };
            // Only the filesystem knows where `..` leads, since what is before it can be a symlink.
            if path.components().any(|part| part == Component::ParentDir) {
                fs::canonicalize(path).ok()
            } else {
                Some(path)
            }
        })
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::super::testing::Sample;
    use super::*;

    #[test]
    fn mapped_files_are_read_from_their_lines() {
        let maps = b"\
55d0-55d1 r-xp 00000000 08:01 1234    /data/web-app/node_modules/a/addon.node
7f00-7f01 r--p 00000000 08:01 1235    /data/ml lab/model  v2.bin
7f02-7f03 r--p 00000000 08:01 1236    /data/line\\012break
7f04-7f05 rw-p 00000000 00:00 0\x20
7f06-7f07 rw-p 00000000 00:00 0       [heap]
";
        let found: Vec<_> = mapped(maps).collect();
        let expected = [
            "/data/web-app/node_modules/a/addon.node",
            "/data/ml lab/model  v2.bin",
            "/data/line\nbreak",
        ];
        assert_eq!(found, expected.map(PathBuf::from));
    }

    #[test]
    fn arguments_with_a_slash_are_paths() {
        let cmdline = b"node\0node_modules/.bin/vite\0--port=5173\0/data/notes/a.md\0";
        let found = |cwd| arguments(cmdline, cwd).collect::<Vec<_>>();
        let expected = ["/data/web-app/node_modules/.bin/vite", "/data/notes/a.md"];
        assert_eq!(
            found(Some(Path::new("/data/web-app"))),
            expected.map(PathBuf::from)
        );
        assert_eq!(found(None), [PathBuf::from("/data/notes/a.md")]);
    }

    #[test]
    fn a_path_that_goes_up_is_resolved() {
        let sample = Sample::new(&[("web-app/src/", ""), ("cli-tool/run", "")]);
        let cwd = sample.path().join("web-app/src");
        let found: Vec<_> = arguments(b"../../cli-tool/run\0../gone/x\0", Some(&cwd)).collect();
        assert_eq!(found, [sample.path().join("cli-tool/run")]);
    }

    #[test]
    fn only_files_that_are_still_there_count() {
        for path in [
            "pipe:[12]",
            "socket:[34]",
            "anon_inode:[eventfd]",
            "/memfd:a (deleted)",
        ] {
            assert!(!is_file_path(Path::new(path)), "{path}");
        }
        assert!(is_file_path(Path::new("/data/web-app")));
    }

    #[test]
    fn what_a_running_program_uses_is_found() {
        let sample = Sample::new(&[("web-app/", "")]);
        let directory = sample.path().join("web-app");
        let mut child = Command::new("sleep")
            .arg("60")
            .current_dir(&directory)
            .spawn()
            .unwrap();
        let found = by_running_programs();
        child.kill().unwrap();
        child.wait().unwrap();
        let expected = InUse {
            path: directory,
            program: "sleep".into(),
        };
        assert!(found.contains(&expected));
        assert!(found.iter().all(|used| used.path.is_absolute()));
    }
}
