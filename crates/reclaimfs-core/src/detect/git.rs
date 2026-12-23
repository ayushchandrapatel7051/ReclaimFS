//! Asks the installed Git about working trees, without writing anything.
//!
//! A wrong "clean" could cost somebody their work, so whatever is unclear is an error. Git must not
//! write, contact a remote or start a program that a repository names.

use std::collections::{BTreeSet, HashSet};
use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use crate::scan::CancelToken;

mod history;
pub(super) use history::{OnlyHere, only_here};

/// How long all questions about one repository may take.
const LIMIT: Duration = Duration::from_secs(20);
/// How many repositories are asked about at once.
const AT_ONCE: usize = 8;
/// The first version that takes filter settings from the environment, under any name.
const SWITCHES_FILTERS_OFF: (u32, u32) = (2, 31);
/// The first version with `--no-lazy-fetch`.
const NEVER_FETCHES: (u32, u32) = (2, 45);
/// The settings that name a content filter or make a clone partial.
const SETTINGS: &str =
    r"^(filter\.|extensions\.partialclone$|remote\..*\.(promisor|partialclonefilter)$)";

/// What Git says about one working tree.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Status {
    /// Files that Git tracks and that differ from the last commit, staged or not.
    pub(super) changed: u64,
    /// What Git neither tracks nor ignores, relative to the working tree. A directory stands for
    /// everything in it.
    pub(super) untracked: Vec<PathBuf>,
    /// Every directory that holds something that Git tracks, at any depth, relative to the working tree.
    /// The working tree itself is the empty path. The directory of a submodule is one of them.
    pub(super) tracked: HashSet<PathBuf>,
    /// The directories of the submodules, relative to the working tree.
    pub(super) submodules: HashSet<PathBuf>,
    /// When the last commit was made, in Unix seconds. `None` if there is none.
    pub(super) last_commit: Option<i64>,
}

/// Whether a working tree starts at this directory.
pub(super) fn is_root(directory: &Path) -> bool {
    directory.join(".git").symlink_metadata().is_ok()
}

/// Asks about several working trees at once. The answers are in the order of `roots`. An error is a
/// sentence without a full stop that says why the state is unknown.
pub(super) fn inspect(roots: &[PathBuf], cancel: &CancelToken) -> Vec<Result<Status, String>> {
    if roots.is_empty() {
        return Vec::new();
    }
    match Git::find(env::var_os("PATH").as_deref(), cancel) {
        Ok(git) => git.inspect_all(roots, cancel),
        Err(reason) => roots.iter().map(|_| Err(reason.clone())).collect(),
    }
}

/// Every file that Git tracks in the working tree at `root`, relative to it. An error is a sentence
/// without a full stop, as for [`inspect`].
pub(super) fn tracked_files(root: &Path, cancel: &CancelToken) -> Result<HashSet<PathBuf>, String> {
    let git = Git::find(env::var_os("PATH").as_deref(), cancel)?;
    git.check_owner(root)?;
    let mut list = git.in_tree(root, &[]);
    list.args(["ls-files", "-z"]);
    let answer = run(list, Instant::now() + git.limit, cancel, read_all)?.successful()?;
    Ok(answer
        .split(|&byte| byte == 0)
        .filter(|path| !path.is_empty())
        .map(|path| OsStr::from_bytes(path).into())
        .collect())
}

/// The installed Git.
#[derive(Debug)]
struct Git {
    program: PathBuf,
    version: (u32, u32),
    limit: Duration,
    /// Only repositories of this user are inspected.
    user: u32,
}

impl Git {
    fn find(search: Option<&OsStr>, cancel: &CancelToken) -> Result<Self, String> {
        // A relative entry would be looked up in the working tree, where the repository decides what
        // is there.
        let program = env::split_paths(search.unwrap_or_default())
            .filter(|directory| directory.is_absolute())
            .map(|directory| directory.join("git"))
            .find(|program| {
                fs::metadata(program)
                    .is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0)
            })
            .ok_or("Git is not installed")?;
        let mut command = command(&program);
        command.arg("version");
        let answer = run(command, Instant::now() + LIMIT, cancel, read_all)?.successful()?;
        let version = parse_version(&answer).ok_or("the version of Git could not be read")?;
        Ok(Self {
            program,
            version,
            limit: LIMIT,
            user: rustix::process::geteuid().as_raw(),
        })
    }

    fn inspect_all(&self, roots: &[PathBuf], cancel: &CancelToken) -> Vec<Result<Status, String>> {
        let next = AtomicUsize::new(0);
        let work = || {
            let mut done = Vec::new();
            loop {
                let position = next.fetch_add(1, Ordering::Relaxed);
                let Some(root) = roots.get(position) else {
                    return done;
                };
                done.push((position, self.inspect(root, cancel)));
            }
        };
        let mut answers: Vec<_> = roots
            .iter()
            .map(|_| Err("it was not inspected".into()))
            .collect();
        thread::scope(|scope| {
            let workers: Vec<_> = (0..AT_ONCE.min(roots.len()))
                .map(|_| scope.spawn(work))
                .collect();
            for worker in workers {
                for (position, answer) in worker.join().unwrap_or_default() {
                    answers[position] = answer;
                }
            }
        });
        answers
    }

    fn inspect(&self, root: &Path, cancel: &CancelToken) -> Result<Status, String> {
        self.check_owner(root)?;
        let deadline = Instant::now() + self.limit;

        let mut config = self.in_tree(root, &[]);
        config.args(["config", "--includes", "-z", "--get-regexp", SETTINGS]);
        let answer = run(config, deadline, cancel, read_all)?;
        // It ends with 1 if no setting matches.
        let settings = if answer.status.code() == Some(1) && answer.value.is_empty() {
            Settings::default()
        } else {
            parse_settings(&answer.successful()?)
        };
        if settings.partial && self.version < NEVER_FETCHES {
            return Err("it is a partial clone, and this Git could contact its remote".into());
        }
        if !settings.filters.is_empty() && self.version < SWITCHES_FILTERS_OFF {
            return Err("it uses a content filter, which this Git cannot switch off".into());
        }
        let off = without_filters(&settings.filters);

        let mut status = self.in_tree(root, &off);
        status.args([
            "status",
            "--porcelain=v2",
            "--branch",
            "--no-ahead-behind",
            "-z",
            "--no-renames",
            "--untracked-files=normal",
            "--ignore-submodules=dirty",
        ]);
        let changes = parse_status(&run(status, deadline, cancel, read_all)?.successful()?)?;

        let mut list = self.in_tree(root, &off);
        list.args(["ls-files", "-s", "-v", "-z"]);
        let index = run(list, deadline, cancel, |output| {
            parse_index(output, |path| root.join(path).symlink_metadata().is_ok())
        })?
        .successful()??;

        let last_commit = if changes.has_commit {
            let mut log = self.in_tree(root, &off);
            log.args(["rev-list", "-1", "--timestamp", "HEAD", "--"]);
            let answer = run(log, deadline, cancel, read_all)?.successful()?;
            Some(parse_timestamp(&answer).ok_or("the last commit could not be read")?)
        } else {
            None
        };
        Ok(Status {
            changed: changes.changed,
            untracked: changes.untracked,
            tracked: index.tracked,
            submodules: index.submodules,
            last_commit,
        })
    }

    /// The configuration of another user is not to be trusted.
    fn check_owner(&self, root: &Path) -> Result<(), String> {
        let dot_git = root.join(".git");
        let entries = [
            fs::symlink_metadata(root),
            fs::symlink_metadata(&dot_git),
            fs::metadata(&dot_git),
        ];
        for entry in entries {
            let entry = entry.map_err(|_| "it could not be read")?;
            if entry.uid() != self.user {
                return Err("it belongs to another user".into());
            }
        }
        Ok(())
    }

    /// A call about one working tree, with `settings` on top of its configuration.
    fn in_tree(&self, root: &Path, settings: &[(OsString, &str)]) -> Command {
        let mut command = command(&self.program);
        // `ls-files` lists only what is below the current directory.
        command.current_dir(root);
        let option = |name: &str, path: &Path| {
            let mut option = OsString::from(name);
            option.push(path);
            option
        };
        command.arg(option("--git-dir=", &root.join(".git")));
        command.arg(option("--work-tree=", root));
        command.arg("--no-optional-locks");
        if self.version >= NEVER_FETCHES {
            command.arg("--no-lazy-fetch");
        }
        // Empty means off for every version. Old ones would run a program called "false".
        command.args(["-c", "core.fsmonitor="]);
        command.args(["-c", "core.untrackedCache=false"]);
        command.args(["-c", "core.hooksPath=/dev/null"]);
        if !settings.is_empty() {
            command.env("GIT_CONFIG_COUNT", settings.len().to_string());
            for (number, (key, value)) in settings.iter().enumerate() {
                command.env(format!("GIT_CONFIG_KEY_{number}"), key);
                command.env(format!("GIT_CONFIG_VALUE_{number}"), value);
            }
        }
        command
    }
}

/// Git with an environment that does not change what it looks at.
fn command(program: &Path) -> Command {
    let mut command = Command::new(program);
    for (name, _) in env::vars_os() {
        if name.as_bytes().starts_with(b"GIT_") {
            command.env_remove(name);
        }
    }
    command
        .env("LC_ALL", "C")
        .env("GIT_TERMINAL_PROMPT", "0")
        // No protocol is allowed, so nothing can reach a remote.
        .env("GIT_ALLOW_PROTOCOL", "")
        .current_dir("/");
    command
}

/// What a finished program left behind.
#[derive(Debug)]
struct Answer<T> {
    status: ExitStatus,
    value: T,
    errors: Vec<u8>,
}

impl<T> Answer<T> {
    /// What was read, unless Git failed or says that it left something out.
    fn successful(self) -> Result<T, String> {
        let mut lines = self
            .errors
            .split(|&byte| byte == b'\n')
            .filter(|line| !line.is_empty());
        let complaint = if self.status.success() {
            // It goes on after these, and what it could not look at is missing from the answer.
            lines.find(|line| {
                line.starts_with(b"error:") || line.starts_with(b"warning: could not open")
            })
        } else {
            lines.next()
        };
        match complaint {
            Some(line) => {
                let line = String::from_utf8_lossy(line);
                Err(format!("Git reported: {}", line.trim_end_matches('.')))
            }
            None if self.status.success() => Ok(self.value),
            None => Err("Git failed without saying why".into()),
        }
    }
}

/// Runs a program until it ends, the deadline passes or the analysis is cancelled. `read` gets its
/// output while it runs.
fn run<T: Send>(
    command: Command,
    deadline: Instant,
    cancel: &CancelToken,
    read: impl FnOnce(&mut dyn BufRead) -> io::Result<T> + Send,
) -> Result<Answer<T>, String> {
    run_with_input(command, Vec::new(), deadline, cancel, read)
}

/// The same with something for the program to read.
fn run_with_input<T: Send>(
    mut command: Command,
    input: Vec<u8>,
    deadline: Instant,
    cancel: &CancelToken,
    read: impl FnOnce(&mut dyn BufRead) -> io::Result<T> + Send,
) -> Result<Answer<T>, String> {
    let why_stop = || {
        if cancel.is_cancelled() {
            Some("the analysis was cancelled")
        } else {
            (Instant::now() >= deadline).then_some("Git took too long")
        }
    };
    if let Some(reason) = why_stop() {
        return Err(reason.into());
    }
    command
        .stdin(if input.is_empty() {
            Stdio::null()
        } else {
            Stdio::piped()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => "Git is not installed".to_owned(),
        _ => format!("Git could not be started: {error}"),
    })?;
    let (output, errors) = (child.stdout.take(), child.stderr.take());
    let stdin = child.stdin.take();
    thread::scope(|scope| {
        if let Some(mut stdin) = stdin {
            // A program that ends early says why in its status.
            scope.spawn(move || stdin.write_all(&input));
        }
        // Both are drained at the same time, so that neither can fill up and block the program.
        let (done, is_done) = mpsc::channel::<()>();
        let output = scope.spawn(move || {
            let _done = done;
            let mut output = BufReader::new(output.ok_or(io::ErrorKind::BrokenPipe)?);
            let value = read(&mut output);
            io::copy(&mut output, &mut io::sink())?;
            value
        });
        let errors = scope.spawn(move || {
            let mut first = Vec::new();
            if let Some(mut errors) = errors {
                (&mut errors).take(64 * 1024).read_to_end(&mut first)?;
                io::copy(&mut errors, &mut io::sink())?;
            }
            io::Result::Ok(first)
        });
        let status = loop {
            if let Some(reason) = why_stop() {
                // It may have ended in the meantime, which is just as good.
                let _ = child.kill();
                let _ = child.wait();
                return Err(reason.into());
            }
            let wait = Duration::from_millis(10);
            if is_done.recv_timeout(wait) == Err(RecvTimeoutError::Timeout) {
                continue;
            }
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => thread::sleep(Duration::from_millis(1)),
                Err(error) => return Err(format!("Git could not be waited for: {error}")),
            }
        };
        let unreadable = || "the answer of Git could not be read".to_owned();
        Ok(Answer {
            status,
            value: output
                .join()
                .ok()
                .and_then(Result::ok)
                .ok_or_else(unreadable)?,
            errors: errors
                .join()
                .ok()
                .and_then(Result::ok)
                .ok_or_else(unreadable)?,
        })
    })
}

fn read_all(output: &mut dyn BufRead) -> io::Result<Vec<u8>> {
    let mut all = Vec::new();
    output.read_to_end(&mut all)?;
    Ok(all)
}

/// Reads "git version 2.53.0".
fn parse_version(answer: &[u8]) -> Option<(u32, u32)> {
    let text = std::str::from_utf8(answer).ok()?;
    let mut numbers = text.strip_prefix("git version ")?.trim_end().split('.');
    Some((numbers.next()?.parse().ok()?, numbers.next()?.parse().ok()?))
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Settings {
    /// The names of the content filters.
    filters: BTreeSet<Vec<u8>>,
    partial: bool,
}

/// Reads the output of `git config -z`: the key, a line break and the value, ended by a zero byte.
fn parse_settings(output: &[u8]) -> Settings {
    let mut settings = Settings::default();
    for entry in output.split(|&byte| byte == 0) {
        let key = entry
            .split(|&byte| byte == b'\n')
            .next()
            .unwrap_or_default();
        if let Some(filter) = key.strip_prefix(b"filter.") {
            // The name of a filter can hold dots, the name of the setting cannot.
            if let Some(dot) = filter.iter().rposition(|&byte| byte == b'.') {
                settings.filters.insert(filter[..dot].to_vec());
            }
        } else if !key.is_empty() {
            settings.partial = true;
        }
    }
    settings
}

/// Settings that keep every one of these filters from running a program.
fn without_filters(filters: &BTreeSet<Vec<u8>>) -> Vec<(OsString, &'static str)> {
    let off = [
        ("clean", ""),
        ("smudge", ""),
        ("process", ""),
        ("required", "false"),
    ];
    filters
        .iter()
        .flat_map(|filter| {
            off.map(|(setting, value)| {
                let key = [b"filter.", filter.as_slice(), b".", setting.as_bytes()].concat();
                (OsString::from_vec(key), value)
            })
        })
        .collect()
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Changes {
    changed: u64,
    untracked: Vec<PathBuf>,
    has_commit: bool,
}

/// Reads the output of `git status --porcelain=v2 --branch -z --no-renames`.
fn parse_status(output: &[u8]) -> Result<Changes, String> {
    let mut changes = Changes {
        has_commit: true,
        ..Changes::default()
    };
    for record in output.split(|&byte| byte == 0) {
        match record {
            [] => {}
            [b'#', ..] => {
                if record == b"# branch.oid (initial)" {
                    changes.has_commit = false;
                }
            }
            [b'1' | b'u', b' ', ..] => changes.changed += 1,
            [b'?', b' ', path @ ..] => {
                let path = path.strip_suffix(b"/").unwrap_or(path);
                changes.untracked.push(OsStr::from_bytes(path).into());
            }
            _ => return Err("the answer of Git could not be read".into()),
        }
    }
    Ok(changes)
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Index {
    tracked: HashSet<PathBuf>,
    submodules: HashSet<PathBuf>,
}

/// Reads the output of `git ls-files -s -v -z`, such as `H 100644 <object> 0<tab><path>`.
///
/// Git can be told to take a file for unchanged, or to leave it out of the working tree. It then
/// does not report changes to it, so such a file must not be there: `is_present` says whether it is.
fn parse_index(
    output: &mut dyn BufRead,
    is_present: impl Fn(&Path) -> bool,
) -> io::Result<Result<Index, String>> {
    let mut index = Index::default();
    let mut record = Vec::new();
    let mut last = None;
    loop {
        record.clear();
        if output.read_until(0, &mut record)? == 0 {
            return Ok(Ok(index));
        }
        let record = record.strip_suffix(&[0]).unwrap_or(&record);
        let parts = record
            .iter()
            .position(|&byte| byte == b'\t')
            .filter(|&tab| tab > 8)
            .map(|tab| (&record[..tab], &record[tab + 1..]));
        let Some((about, path)) = parts else {
            return Ok(Err("the answer of Git could not be read".into()));
        };
        let path = Path::new(OsStr::from_bytes(path));
        let tag = about[0];
        if (tag.is_ascii_lowercase() || tag == b'S') && is_present(path) {
            return Ok(Err(
                "Git is told not to look for changes in some files".into()
            ));
        }
        let directory = if about[2..].starts_with(b"160000 ") {
            index.submodules.insert(path.to_path_buf());
            path
        } else {
            path.parent().unwrap_or(Path::new(""))
        };
        // Files of one directory follow each other.
        if last.as_deref() != Some(directory) {
            for above in directory.ancestors() {
                if !index.tracked.insert(above.to_path_buf()) {
                    break;
                }
            }
            last = Some(directory.to_path_buf());
        }
    }
}

/// Reads "1700000000 <commit>".
fn parse_timestamp(answer: &[u8]) -> Option<i64> {
    let text = std::str::from_utf8(answer).ok()?;
    text.split_ascii_whitespace().next()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::fs::File;
    use std::time::SystemTime;

    use super::super::testing::Sample;
    use super::*;

    /// Runs Git to build a repository, with its own identity and none of the user's settings.
    fn git(directory: &Path, arguments: &[&str]) {
        let output = command(Path::new("git"))
            .current_dir(directory)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_ALLOW_PROTOCOL", "file")
            .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
            .args([
                "-c",
                "commit.gpgsign=false",
                "-c",
                "init.defaultBranch=main",
                // Git would tidy up in the background after a commit, and change files during a test.
                "-c",
                "maintenance.auto=false",
            ])
            .args(["-c", "protocol.file.allow=always"])
            .args(arguments)
            .output()
            .unwrap();
        // A merge with a conflict ends with 1.
        let conflict = arguments[0] == "merge" && output.status.code() == Some(1);
        assert!(
            output.status.success() || conflict,
            "git {arguments:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    /// A repository in `web-app` with one commit of these files.
    fn repository(files: &[(&str, &str)]) -> (Sample, PathBuf) {
        let sample = Sample::new(&[("web-app/", "")]);
        for (path, contents) in files {
            sample.add(&format!("web-app/{path}"), contents);
        }
        let root = sample.path().join("web-app");
        git(&root, &["init", "-q"]);
        commit(&root);
        (sample, root)
    }

    fn commit(root: &Path) {
        git(root, &["add", "-A"]);
        git(root, &["commit", "-q", "--allow-empty", "-m", "change"]);
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "changes a file that this test created"
    )]
    fn overwrite(path: &Path, contents: &str) {
        fs::write(path, contents).unwrap();
    }

    /// Makes the index stale, so that Git has to read the file again.
    #[expect(
        clippy::disallowed_methods,
        reason = "changes a file that this test created"
    )]
    fn touch(path: &Path) {
        let file = File::options().read(true).open(path).unwrap();
        let earlier = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        file.set_modified(earlier).unwrap();
    }

    fn ask(root: &Path) -> Result<Status, String> {
        inspect(&[root.to_path_buf()], &CancelToken::default()).remove(0)
    }

    fn paths(paths: &[&str]) -> HashSet<PathBuf> {
        paths.iter().map(PathBuf::from).collect()
    }

    fn installed() -> Git {
        Git::find(env::var_os("PATH").as_deref(), &CancelToken::default()).unwrap()
    }

    /// Everything below a directory, with contents and time of the last change.
    fn everything(directory: &Path) -> BTreeMap<PathBuf, (SystemTime, u64, Vec<u8>)> {
        let mut found = BTreeMap::new();
        let mut left = vec![directory.to_path_buf()];
        while let Some(path) = left.pop() {
            let entry = fs::symlink_metadata(&path).unwrap();
            let contents = if entry.is_dir() {
                left.extend(fs::read_dir(&path).unwrap().map(|e| e.unwrap().path()));
                Vec::new()
            } else {
                fs::read(&path).unwrap()
            };
            let about = (entry.modified().unwrap(), entry.len(), contents);
            found.insert(path, about);
        }
        found
    }

    #[test]
    fn a_clean_tree_says_what_it_tracks() {
        let (_sample, root) = repository(&[
            (".gitignore", "node_modules/\n"),
            ("src/app/main.js", "run()"),
            ("src/app/util.js", "help()"),
            ("node_modules/a/index.js", ""),
        ]);
        let status = ask(&root).unwrap();
        assert_eq!(status.changed, 0);
        assert_eq!(status.untracked, Vec::<PathBuf>::new());
        assert_eq!(status.tracked, paths(&["", "src", "src/app"]));
        assert_eq!(status.submodules, paths(&[]));
        assert!(status.last_commit.unwrap() > 1_700_000_000);
    }

    #[test]
    fn changes_and_untracked_entries_are_reported() {
        let (sample, root) = repository(&[("a.txt", "a"), ("b.txt", "b"), ("c.txt", "c")]);
        overwrite(&root.join("a.txt"), "changed");
        overwrite(&root.join("b.txt"), "staged");
        git(&root, &["add", "b.txt"]);
        sample.add("web-app/draft.md", "new");
        sample.add("web-app/notes/one.md", "new");
        sample.add("web-app/notes/two.md", "new");
        sample.add("web-app/with space\nand line", "new");
        let invalid = OsStr::from_bytes(b"caf\xe9");
        File::create_new(root.join(invalid)).unwrap();

        let mut status = ask(&root).unwrap();
        assert_eq!(status.changed, 2);
        status.untracked.sort();
        let expected: [&OsStr; 4] = [
            invalid,
            "draft.md".as_ref(),
            "notes".as_ref(),
            "with space\nand line".as_ref(),
        ];
        assert_eq!(status.untracked, expected.map(PathBuf::from));
    }

    #[test]
    fn a_conflict_is_a_change() {
        let (_sample, root) = repository(&[("a.txt", "a")]);
        git(&root, &["checkout", "-q", "-b", "other"]);
        overwrite(&root.join("a.txt"), "other");
        commit(&root);
        git(&root, &["checkout", "-q", "main"]);
        overwrite(&root.join("a.txt"), "main");
        commit(&root);
        git(&root, &["merge", "-q", "other"]);
        assert_eq!(ask(&root).unwrap().changed, 1);
    }

    #[test]
    fn without_a_commit_staged_files_are_changes() {
        let sample = Sample::new(&[("cli-tool/main.rs", "")]);
        let root = sample.path().join("cli-tool");
        git(&root, &["init", "-q"]);
        let status = ask(&root).unwrap();
        assert_eq!((status.changed, status.last_commit), (0, None));
        assert_eq!(status.untracked, [PathBuf::from("main.rs")]);
        git(&root, &["add", "main.rs"]);
        let status = ask(&root).unwrap();
        assert_eq!((status.changed, status.last_commit), (1, None));
    }

    #[test]
    fn linked_trees_and_detached_heads_are_read() {
        let (sample, root) = repository(&[("a.txt", "a")]);
        git(&root, &["worktree", "add", "-q", "../copy"]);
        let copy = sample.path().join("copy");
        assert!(is_root(&copy) && copy.join(".git").is_file());
        assert_eq!(ask(&copy).unwrap().tracked, paths(&[""]));
        sample.add("copy/new.txt", "");
        assert_eq!(ask(&copy).unwrap().untracked.len(), 1);
        assert_eq!(ask(&root).unwrap().untracked.len(), 0);

        git(&root, &["checkout", "-q", "--detach"]);
        assert!(ask(&root).unwrap().last_commit.is_some());
    }

    /// A repository in `web-app` with a submodule in `libs/engine`.
    fn with_submodule() -> (Sample, PathBuf) {
        let (sample, root) = repository(&[("a.txt", "a")]);
        sample.add("engine/engine.c", "int main;");
        let engine = sample.path().join("engine");
        git(&engine, &["init", "-q"]);
        commit(&engine);
        let source = engine.to_str().unwrap();
        git(&root, &["submodule", "add", "-q", source, "libs/engine"]);
        commit(&root);
        (sample, root)
    }

    #[test]
    fn a_submodule_is_listed_and_asked_about_by_itself() {
        let (_sample, root) = with_submodule();
        let inner = root.join("libs/engine");
        let status = ask(&root).unwrap();
        assert_eq!(status.submodules, paths(&["libs/engine"]));
        assert_eq!(status.tracked, paths(&["", "libs", "libs/engine"]));

        overwrite(&inner.join("engine.c"), "changed");
        assert_eq!(ask(&root).unwrap().changed, 0);
        assert_eq!(ask(&inner).unwrap().changed, 1);
        commit(&inner);
        assert_eq!(ask(&root).unwrap().changed, 1);
    }

    #[test]
    fn whatever_is_unclear_is_an_error() {
        let sample = Sample::new(&[("broken/.git/", ""), ("loose/.git", "gitdir: nowhere")]);
        for path in ["broken", "loose"] {
            let reason = ask(&sample.path().join(path)).unwrap_err();
            assert!(reason.starts_with("Git reported: fatal:"), "{reason}");
            assert!(!reason.ends_with('.'));
        }
        assert_eq!(
            ask(&sample.path().join("gone")).unwrap_err(),
            "it could not be read"
        );

        let (_sample, root) = repository(&[("a.txt", "a")]);
        overwrite(&root.join(".git/index"), "not an index");
        assert!(ask(&root).unwrap_err().starts_with("Git reported: "));
    }

    #[test]
    fn a_change_that_git_is_told_to_overlook_is_not_taken_for_clean() {
        for flag in ["--assume-unchanged", "--skip-worktree"] {
            let (_sample, root) = repository(&[("settings.toml", "a")]);
            git(&root, &["update-index", flag, "settings.toml"]);
            overwrite(&root.join("settings.toml"), "my own");
            assert_eq!(
                ask(&root).unwrap_err(),
                "Git is told not to look for changes in some files",
                "{flag}"
            );
        }
        // What a sparse checkout leaves out is not there to be changed.
        let (_sample, root) = repository(&[("docs/a.md", ""), ("src/b.rs", "")]);
        git(&root, &["sparse-checkout", "set", "src"]);
        assert!(!root.join("docs").exists());
        assert_eq!(ask(&root).unwrap().changed, 0);
    }

    #[test]
    fn nothing_in_the_repository_is_written() {
        let (sample, root) = repository(&[("a.txt", "a"), ("b.txt", "b")]);
        sample.add("web-app/new.txt", "");
        touch(&root.join("a.txt"));
        let before = everything(&root.join(".git"));
        assert_eq!(ask(&root).unwrap().changed, 0);
        assert_eq!(everything(&root.join(".git")), before);
    }

    #[test]
    fn a_filter_that_a_repository_names_does_not_run() {
        let cases = [("clean", "false"), ("clean", "true"), ("process", "true")];
        for (setting, required) in cases {
            // A name may hold dots and an equals sign.
            let attributes = (".gitattributes", "*.txt filter=a.b=c\n");
            let (sample, root) = repository(&[attributes, ("a.txt", "a")]);
            let marker = sample.path().join("ran");
            let program = format!("touch '{}'; cat", marker.display());
            let config = fs::read_to_string(root.join(".git/config")).unwrap();
            let filter = format!(
                "[filter \"a.b=c\"]\n\t{setting} = \"{program}\"\n\trequired = {required}\n"
            );
            overwrite(&root.join(".git/config"), &(config + &filter));
            touch(&root.join("a.txt"));
            assert_eq!(ask(&root).unwrap().changed, 0, "{setting} {required}");
            assert!(!marker.exists(), "{setting} {required}");
            // Without the precautions it does run.
            let _ = command(Path::new("git"))
                .current_dir(&root)
                .arg("status")
                .output();
            assert!(marker.exists(), "{setting} {required}");
        }
    }

    #[test]
    fn no_other_program_that_a_repository_names_runs() {
        let (sample, root) = with_submodule();
        let inner = root.join("libs/engine");
        let marker = sample.path().join("ran");
        let program = format!("touch '{}'; false", marker.display());
        git(&root, &["config", "core.fsmonitor", &program]);
        git(&inner, &["config", "core.fsmonitor", &program]);
        git(&inner, &["config", "filter.x.clean", &program]);
        sample.add("web-app/libs/engine/.gitattributes", "* filter=x\n");
        touch(&inner.join("engine.c"));
        assert!(ask(&root).is_ok());
        assert!(!marker.exists());
        let _ = command(Path::new("git"))
            .current_dir(&root)
            .arg("status")
            .output();
        assert!(marker.exists());
    }

    #[test]
    fn an_old_git_is_not_trusted_with_what_it_cannot_switch_off() {
        let (_sample, root) = repository(&[("a.txt", "a")]);
        let old = |version| Git {
            version,
            ..installed()
        };
        let ask = |git: Git| git.inspect(&root, &CancelToken::default());
        assert!(ask(old((2, 30))).is_ok_and(|status| status.changed == 0) || has_own_filters());

        git(&root, &["config", "filter.x.clean", "cat"]);
        assert_eq!(
            ask(old((2, 30))).unwrap_err(),
            "it uses a content filter, which this Git cannot switch off"
        );
        assert!(ask(old((2, 31))).is_ok());

        git(&root, &["config", "remote.origin.promisor", "true"]);
        assert_eq!(
            ask(old((2, 44))).unwrap_err(),
            "it is a partial clone, and this Git could contact its remote"
        );
        assert!(ask(installed()).is_ok());
    }

    /// Whether the user who runs the tests has set up a filter, such as Git LFS.
    fn has_own_filters() -> bool {
        command(Path::new("git"))
            .args(["config", "--get-regexp", r"^filter\."])
            .output()
            .is_ok_and(|output| output.status.success())
    }

    #[test]
    fn a_repository_of_another_user_is_not_inspected() {
        let (_sample, root) = repository(&[]);
        let git = installed();
        let other = Git {
            user: git.user + 1,
            program: "/does/not/exist".into(),
            ..git
        };
        let answer = other.inspect(&root, &CancelToken::default());
        assert_eq!(answer.unwrap_err(), "it belongs to another user");
    }

    #[test]
    fn a_missing_git_is_named() {
        let sample = Sample::new(&[("bin/git", "not executable")]);
        let search = sample.path().join("bin").into_os_string();
        for search in [None, Some(search.as_os_str()), Some(OsStr::new(".:bin"))] {
            let found = Git::find(search, &CancelToken::default());
            assert_eq!(found.unwrap_err(), "Git is not installed");
        }
    }

    #[test]
    fn a_program_is_stopped_when_time_is_up_or_the_analysis_is_cancelled() {
        let sleep = || {
            let mut command = Command::new("sleep");
            command.arg("60");
            command
        };
        let started = Instant::now();
        let soon = started + Duration::from_millis(50);
        let answer = run(sleep(), soon, &CancelToken::default(), read_all);
        assert_eq!(answer.unwrap_err(), "Git took too long");

        let cancel = CancelToken::default();
        let later = started + LIMIT;
        thread::scope(|scope| {
            scope.spawn(|| {
                thread::sleep(Duration::from_millis(50));
                cancel.cancel();
            });
            let answer = run(sleep(), later, &cancel, read_all);
            assert_eq!(answer.unwrap_err(), "the analysis was cancelled");
        });
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn answers_are_in_the_order_of_the_questions() {
        let sample = Sample::new(&[]);
        let roots: Vec<_> = (0..20)
            .map(|number| {
                let root = sample.path().join(format!("project-{number}"));
                sample.add(&format!("project-{number}/{number}.txt"), "");
                git(&root, &["init", "-q"]);
                root
            })
            .collect();
        let answers = inspect(&roots, &CancelToken::default());
        for (number, answer) in answers.into_iter().enumerate() {
            let untracked = answer.unwrap().untracked;
            assert_eq!(untracked, [PathBuf::from(format!("{number}.txt"))]);
        }
    }

    #[test]
    fn status_output_is_counted_by_kind() {
        let output = b"# branch.oid 1234\0# branch.head main\0\
            1 .M N... 100644 100644 100644 aa aa a.txt\0\
            u UU N... 100644 100644 100644 100644 aa bb cc b.txt\0\
            ? notes/\0? with space\nand line\0";
        let changes = parse_status(output).unwrap();
        assert_eq!((changes.changed, changes.has_commit), (2, true));
        let untracked = ["notes", "with space\nand line"].map(PathBuf::from);
        assert_eq!(changes.untracked, untracked);
        assert!(
            !parse_status(b"# branch.oid (initial)\0")
                .unwrap()
                .has_commit
        );
        assert!(parse_status(b"something else\0").is_err());
    }

    #[test]
    fn the_index_is_read_with_its_directories_and_submodules() {
        let parse =
            |mut output: &[u8], present: bool| parse_index(&mut output, |_| present).unwrap();
        let index = parse(
            b"H 100644 aa 0\ta/b/one\0H 100644 aa 0\ta/b/two\0\
              H 160000 bb 0\tlibs/engine\0M 100644 cc 2\tz\0",
            true,
        )
        .unwrap();
        assert_eq!(
            index.tracked,
            paths(&["", "a", "a/b", "libs", "libs/engine"])
        );
        assert_eq!(index.submodules, paths(&["libs/engine"]));
        assert_eq!(parse(b"", true).unwrap(), Index::default());
        for hidden in [&b"h 100644 aa 0\ta\0"[..], b"S 100644 aa 0\ta\0"] {
            assert!(parse(hidden, true).is_err());
            assert!(parse(hidden, false).is_ok());
        }
        assert!(parse(b"garbage\0", true).is_err());
    }

    #[test]
    fn settings_and_versions_are_parsed() {
        let settings = parse_settings(
            b"filter.lfs.clean\ngit-lfs clean\0filter.a.b.required\ntrue\0\
              filter.lfs.smudge\nx\ny\0",
        );
        assert_eq!(settings.filters, [b"a.b".to_vec(), b"lfs".to_vec()].into());
        assert!(!settings.partial);
        assert!(parse_settings(b"extensions.partialclone\norigin\0").partial);
        assert_eq!(without_filters(&settings.filters).len(), 8);

        assert_eq!(parse_version(b"git version 2.53.0\n"), Some((2, 53)));
        assert_eq!(
            parse_version(b"git version 2.39.3 (Vendor)\n"),
            Some((2, 39))
        );
        assert_eq!(parse_version(b"other 1.0"), None);
    }

    #[test]
    fn a_complaint_about_something_left_out_is_an_error() {
        let answer = |code: i32, errors: &str| Answer {
            status: std::os::unix::process::ExitStatusExt::from_raw(code << 8),
            value: (),
            errors: errors.into(),
        };
        assert_eq!(answer(0, "").successful(), Ok(()));
        assert_eq!(answer(0, "warning: in a setting\n").successful(), Ok(()));
        assert_eq!(
            answer(
                0,
                "warning: could not open directory 'x/': Permission denied\n"
            )
            .successful(),
            Err("Git reported: warning: could not open directory 'x/': Permission denied".into())
        );
        assert_eq!(
            answer(128, "fatal: bad object HEAD.\nmore\n").successful(),
            Err("Git reported: fatal: bad object HEAD".into())
        );
        assert!(answer(1, "").successful().is_err());
    }
}
