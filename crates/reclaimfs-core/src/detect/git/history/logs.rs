//! What the logs of a repository say: where it was cloned from, and whether somebody worked in it.
//!
//! Git drops old entries, bare repositories keep no logs by themselves, and a `reftable` repository
//! keeps them in a form that is not read here. So a missing entry proves nothing.

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::time::Instant;

use super::{CancelToken, lines, read, read_if_there, tags};

/// How much later than the clone its `packed-refs` can have been written, in seconds. Git writes it just
/// before the entry in the log.
const SAME_TIME: i64 = 5;

/// The clone that a repository began with.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Cloned {
    pub(super) url: Vec<u8>,
    /// When, in seconds. `None` if the entry does not say it in the usual way.
    seconds: Option<i64>,
}

/// Reads an entry such as `<old> <new> Name <address> 1700000000 +0100\tclone: from <url>`.
fn parse_clone(line: &[u8]) -> Option<Cloned> {
    let url = message(line).strip_prefix(b"clone: from ")?;
    let about = line.split(|&byte| byte == b'\t').next()?;
    let seconds = about.rsplit(|&byte| byte == b' ').nth(1);
    Some(Cloned {
        url: url.to_vec(),
        seconds: seconds.and_then(|text| std::str::from_utf8(text).ok()?.parse().ok()),
    })
}

/// The part of `packed-refs` that a clone wrote, or nothing if Git has written the file again since:
/// then it also holds tags that were set here. A new clone has no branch of its own in it.
pub(super) fn tags_of_clone(git_directory: &Path, cloned: &Cloned) -> Result<Vec<u8>, String> {
    let path = git_directory.join("packed-refs");
    let packed = read_if_there(&path)?;
    let has_branch =
        lines(&packed).any(|line| line.windows(12).any(|window| window == b" refs/heads/"));
    let is_of_clone = !has_branch
        && fs::symlink_metadata(&path)
            .ok()
            .zip(cloned.seconds)
            .is_some_and(|(file, seconds)| file.mtime() <= seconds.saturating_add(SAME_TIME));
    if !is_of_clone {
        return Ok(Vec::new());
    }
    Ok(tags(&packed).collect::<Vec<_>>().join(&b'\n'))
}

fn is_work(message: &[u8]) -> bool {
    let harmless: [&[u8]; 4] = [b"clone:", b"checkout:", b"reset:", b"branch:"];
    // `worktree add` writes an entry without a message, a commit never does.
    let moved_on = message.ends_with(b": Fast-forward");
    // What a server gave, in a mirror that keeps logs.
    let fetched = first_word(message) == b"fetch" && !is_written_here(message);
    !message.is_empty()
        && !moved_on
        && !fetched
        && !harmless.iter().any(|start| message.starts_with(start))
}

/// Direct reads of the logs share the deadline of the Git commands.
pub(super) struct Logs<'a> {
    root: &'a Path,
    deadline: Instant,
    cancel: &'a CancelToken,
    remaining: usize,
}

impl<'a> Logs<'a> {
    pub(super) fn new(root: &'a Path, deadline: Instant, cancel: &'a CancelToken) -> Self {
        Self {
            root,
            deadline,
            cancel,
            remaining: 65_536,
        }
    }

    fn check(&mut self) -> Result<(), String> {
        if self.cancel.is_cancelled() || Instant::now() >= self.deadline {
            return Err("reading its logs was cancelled or took too long".into());
        }
        self.remaining = self
            .remaining
            .checked_sub(1)
            .ok_or("too many entries in its logs")?;
        Ok(())
    }

    /// A remote name can have several parts. Check the intermediate directories too.
    fn path(&mut self, relative: &Path) -> Result<PathBuf, String> {
        let mut path = self.root.to_owned();
        for part in relative.components() {
            self.check()?;
            let Component::Normal(name) = part else {
                return Err("unexpected path in its logs".into());
            };
            path.push(name);
            match path.symlink_metadata() {
                Ok(meta) if meta.is_symlink() => return Err("a link leads out of its logs".into()),
                Ok(_) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => return Err("its logs could not be read".into()),
            }
        }
        Ok(path)
    }

    /// The clone, if the log of `HEAD` still begins with it.
    pub(super) fn cloned(&mut self) -> Result<Option<Cloned>, String> {
        let head = read_if_there(&self.path(Path::new("logs/HEAD"))?)?;
        Ok(lines(&head).next().and_then(parse_clone))
    }

    /// Whether somebody made a commit, on any branch or in any working tree.
    pub(super) fn has_work(&mut self) -> Result<bool, String> {
        for log in ["logs/HEAD", "logs/refs/heads"] {
            if self.any_log(Path::new(log), &is_work)? {
                return Ok(true);
            }
        }
        let worktrees = Path::new("worktrees");
        let entries = match fs::read_dir(self.path(worktrees)?) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(_) => return Err("its other working trees could not be read".into()),
        };
        for entry in entries {
            let entry = entry.map_err(|_| "its other working trees could not be read")?;
            if self.any_log(&worktrees.join(entry.file_name()).join("logs"), &is_work)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(super) fn has_exchange(&mut self, log: &Path) -> Result<bool, String> {
        self.any_log(log, &|message| {
            matches!(first_word(message), b"fetch" | b"pull" | b"update")
                && !is_written_here(message)
        })
    }

    /// Missing logs are normal. An unreadable or unexpected entry makes the answer uncertain.
    pub(super) fn any_log(
        &mut self,
        relative: &Path,
        matches: &dyn Fn(&[u8]) -> bool,
    ) -> Result<bool, String> {
        let path = self.path(relative)?;
        match path.symlink_metadata() {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
            _ => self.visit(&path, matches, 0),
        }
    }

    fn visit(
        &mut self,
        path: &Path,
        matches: &dyn Fn(&[u8]) -> bool,
        depth: usize,
    ) -> Result<bool, String> {
        self.check()?;
        if depth > 64 {
            return Err("its logs are nested too deeply".into());
        }
        let failure = "its logs could not be read";
        let meta = path.symlink_metadata().map_err(|_| failure)?;
        if meta.is_file() {
            return Ok(lines(&read(path)?).any(|line| matches(message(line))));
        }
        if !meta.is_dir() {
            return Err(failure.into());
        }
        for entry in fs::read_dir(path).map_err(|_| failure)? {
            let entry = entry.map_err(|_| failure)?;
            if self.visit(&entry.path(), matches, depth + 1)? {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

fn message(line: &[u8]) -> &[u8] {
    let tab = line.iter().position(|&byte| byte == b'\t');
    tab.map_or(&b""[..], |tab| &line[tab + 1..])
}

/// The command that wrote an entry, such as `fetch` in `fetch: fast-forward`.
fn first_word(message: &[u8]) -> &[u8] {
    let word = message
        .split(u8::is_ascii_whitespace)
        .next()
        .unwrap_or_default();
    word.strip_suffix(b":").unwrap_or(word)
}

/// Whether a remote-tracking branch may have been written without a server: by `update-ref`, or by
/// fetching from this disk.
pub(super) fn is_written_here(message: &[u8]) -> bool {
    match first_word(message) {
        b"fetch" | b"pull" => message.split(u8::is_ascii_whitespace).skip(1).any(|word| {
            let word = word.strip_suffix(b":").unwrap_or(word);
            word == b"."
                || word.starts_with(b"/")
                || word.starts_with(b"./")
                || word.starts_with(b"../")
                || word.starts_with(b"file:")
        }),
        // A push, and what a clone or `git remote` writes for `origin/HEAD`.
        b"update" | b"clone" | b"remote" => false,
        _ => true,
    }
}
