//! What the logs of a repository say: where it was cloned from, and whether somebody worked in it.
//!
//! Git drops old entries, bare repositories keep no logs by themselves, and a `reftable` repository
//! keeps them in a form that is not read here. So a missing entry proves nothing.

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use super::{lines, read, read_if_there, tags};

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

/// The clone, if the log of `HEAD` still begins with it.
pub(super) fn cloned(git_directory: &Path) -> Result<Option<Cloned>, String> {
    let head = read_if_there(&git_directory.join("logs/HEAD"))?;
    Ok(lines(&head).next().and_then(parse_clone))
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

/// Whether the logs show that somebody made a commit, on any branch or in any working tree.
pub(super) fn has_work(git_directory: &Path) -> Result<bool, String> {
    let logs = git_directory.join("logs");
    let mut all = vec![logs.join("HEAD"), logs.join("refs/heads")];
    if let Ok(entries) = fs::read_dir(git_directory.join("worktrees")) {
        all.extend(entries.flatten().map(|entry| entry.path().join("logs")));
    }
    for log in all {
        if any_log(&log, &is_work)? {
            return Ok(true);
        }
    }
    Ok(false)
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

/// Whether the logs of the branches of a remote show a fetch from it or a push to it.
pub(super) fn has_exchange(log: &Path) -> Result<bool, String> {
    any_log(log, &|message| {
        matches!(first_word(message), b"fetch" | b"pull" | b"update") && !is_written_here(message)
    })
}

/// Whether an entry of a log, or of a log in this folder, has a message like this.
pub(super) fn any_log(path: &Path, matches: &dyn Fn(&[u8]) -> bool) -> Result<bool, String> {
    match fs::read_dir(path) {
        Ok(entries) => {
            for entry in entries {
                let entry = entry.map_err(|_| "its logs could not be read")?;
                if any_log(&entry.path(), matches)? {
                    return Ok(true);
                }
            }
            Ok(false)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(_) => Ok(lines(&read(path)?).any(|line| matches(message(line)))),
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
