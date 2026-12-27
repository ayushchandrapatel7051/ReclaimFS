//! What a repository holds that nothing else has.
//!
//! A repository inside an item goes away with it. A clean working tree says nothing about commits,
//! stashes and other working trees, so those are asked for here. Most repositories in caches were made
//! by a tool, which leaves traces of where its commits came from. Whatever stays unclear counts as
//! "holds something".

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::ffi::OsStr;
use std::fs;
use std::io::{self, Read};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::Instant;

use super::{Git, command, read_all, run_with_input};
use crate::scan::CancelToken;
use logs::{Logs, is_written_here, tags_of_clone};

mod logs;

/// The settings that say where the commits came from.
const WHENCE: &str =
    r"^(remote\..*\.(url|pushurl|mirror|fetch)|url\..*\.(insteadof|pushinsteadof)|core\.worktree)$";

/// Something that would be lost together with a repository.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::detect) enum OnlyHere {
    Commits,
    Stashes,
    WorkingTrees,
}

/// Where the Git files of a repository are.
struct Layout {
    /// What belongs to this working tree alone, such as its `HEAD`.
    own: PathBuf,
    /// What all working trees share: the history.
    common: PathBuf,
    bare: bool,
}

/// What the configuration says, as far as it tells where commits came from.
#[derive(Debug, Default)]
struct Config {
    remotes: BTreeMap<Vec<u8>, Remote>,
    /// `url.<base>.insteadOf`: the start of a URL, what Git uses instead, and whether only for a push.
    rewrites: Vec<(Vec<u8>, Vec<u8>, bool)>,
    /// Where the files of a submodule are.
    work_tree: Option<PathBuf>,
}

#[derive(Debug, Default)]
struct Remote {
    urls: Vec<Vec<u8>>,
    push_urls: Vec<Vec<u8>>,
    mirror: bool,
    /// Whether it fetches every ref under its own name.
    fetches_all: bool,
}

/// Where a URL leads.
#[derive(Debug, PartialEq, Eq)]
enum Source {
    Server,
    Disk(PathBuf),
}

/// Where the remotes of a repository lead.
#[derive(Debug, Default)]
struct Places<'a> {
    /// The names of the remotes that lead to a server and nowhere else.
    servers: Vec<&'a [u8]>,
    disks: Vec<PathBuf>,
    /// Whether any remote leads to a server.
    has_server: bool,
}

/// What of a history is somewhere else.
#[derive(Debug, Default)]
struct Vouched {
    /// Everything: a copy of a server, in branches of its own.
    all: bool,
    /// Commits that are, and what is before them, as lines such as `^<hash>`.
    commits: Vec<u8>,
    /// Where the objects of the repositories are that were asked, so that their commits can be read.
    objects: Vec<PathBuf>,
}

/// The refs of a history, as `for-each-ref` names them.
struct Refs(Vec<u8>);

impl Refs {
    fn all(&self) -> impl Iterator<Item = (&[u8], &[u8])> {
        lines(&self.0).filter_map(|line| {
            let space = line.iter().position(|&byte| byte == b' ')?;
            Some((&line[..space], &line[space + 1..]))
        })
    }

    fn below<'a>(&'a self, prefix: &'a [u8]) -> impl Iterator<Item = &'a [u8]> {
        self.all()
            .filter(move |(_, name)| name.starts_with(prefix))
            .map(|(hash, _)| hash)
    }
}

/// What removing `item` would take from the repository at `root`, which lies in it or is it. `root` is
/// a working tree or a bare repository. An error is a sentence without a full stop.
pub(in crate::detect) fn only_here(
    root: &Path,
    item: &Path,
    cancel: &CancelToken,
) -> Result<BTreeSet<OnlyHere>, String> {
    let git = Git::find(std::env::var_os("PATH").as_deref(), cancel)?;
    git.only_here(root, item, cancel)
}

impl Git {
    fn only_here(
        &self,
        root: &Path,
        item: &Path,
        cancel: &CancelToken,
    ) -> Result<BTreeSet<OnlyHere>, String> {
        let layout = layout(root)?;
        let deadline = Instant::now() + self.limit;
        let mut found = BTreeSet::new();
        // The history of a linked working tree or a submodule can be outside of the item. It stays then.
        if !layout.common.starts_with(item) {
            // Only a commit that a detached `HEAD` of a linked working tree alone points to goes.
            let head = read(&layout.own.join("HEAD"))?;
            if layout.own != layout.common && !head.starts_with(b"ref:") {
                let range = ["HEAD", "--not", "--branches", "--tags", "--remotes"];
                if self.has_commit(&layout.own, &range, Vec::new(), &[], deadline, cancel)? {
                    found.insert(OnlyHere::Commits);
                }
            }
            return Ok(found);
        }
        let mut git_directories = vec![(layout.common.clone(), layout.bare)];
        modules(&layout.common.join("modules"), &mut git_directories)?;
        for (directory, bare) in git_directories {
            self.in_history(&directory, bare, item, deadline, cancel, &mut found)?;
        }
        Ok(found)
    }

    fn in_history(
        &self,
        directory: &Path,
        bare: bool,
        item: &Path,
        deadline: Instant,
        cancel: &CancelToken,
        found: &mut BTreeSet<OnlyHere>,
    ) -> Result<(), String> {
        // Its configuration is read, so it has to be the user's own.
        let owner = fs::symlink_metadata(directory).map_err(|_| "it could not be read")?;
        if owner.uid() != self.user {
            return Err("it belongs to another user".into());
        }
        if has_working_tree_outside(&directory.join("worktrees"), item)? {
            found.insert(OnlyHere::WorkingTrees);
        }
        let refs = self.refs(directory, deadline, cancel)?;
        if refs.all().any(|(_, name)| name == b"refs/stash") {
            found.insert(OnlyHere::Stashes);
        }
        let mut asked = HashSet::new();
        let vouched = self.vouched(directory, bare, &refs, item, &mut asked, deadline, cancel)?;
        if vouched.all {
            return Ok(());
        }
        // Stashes are said by themselves.
        let range = ["--exclude=refs/stash", "--all"];
        let Vouched {
            commits, objects, ..
        } = vouched;
        if self.has_commit(directory, &range, commits, &objects, deadline, cancel)? {
            found.insert(OnlyHere::Commits);
        }
        Ok(())
    }

    /// What of the history at `directory` is somewhere that stays when `item` goes. A repository that
    /// goes with the item vouches only for what it got from somewhere else itself, and `asked` keeps
    /// two from vouching for each other.
    #[expect(clippy::too_many_arguments, reason = "it calls itself for each source")]
    fn vouched(
        &self,
        directory: &Path,
        bare: bool,
        refs: &Refs,
        item: &Path,
        asked: &mut HashSet<PathBuf>,
        deadline: Instant,
        cancel: &CancelToken,
    ) -> Result<Vouched, String> {
        let mut vouched = Vouched::default();
        if !asked.insert(directory.to_path_buf()) {
            return Ok(vouched);
        }
        let config = self.config(directory, deadline, cancel)?;
        let start = match &config.work_tree {
            Some(work_tree) => directory.join(work_tree),
            None if bare => directory.to_path_buf(),
            None => directory.parent().unwrap_or(directory).to_path_buf(),
        };
        let mut places = config.places(&start);
        let fetched = read_if_there(&directory.join("FETCH_HEAD"))?;
        let sources: Vec<_> = lines(&fetched)
            .map(|line| config.source(fetched_from(line), false, &start))
            .collect();
        // A URL can have been changed since. The log says where a clone came from.
        let mut logs = Logs::new(directory, deadline, cancel);
        let clone = logs.cloned()?;
        let origin = clone
            .as_ref()
            .map(|clone| config.source(&clone.url, false, &start));
        if let Some(Source::Disk(path)) = &origin {
            places.servers.clear();
            places.has_server = false;
            if !places.disks.contains(path) {
                places.disks.push(path.clone());
            }
        }
        let only_servers = places.disks.is_empty() && !places.servers.is_empty();

        // A mirror and the cache of Go hold what their server gave, in branches of their own.
        let is_copy = places.servers.iter().any(|name| {
            let remote = &config.remotes[*name];
            remote.mirror && remote.fetches_all
        }) && !directory.join("reftable").exists();
        if bare
            && only_servers
            && (is_copy || is_of_go(directory))
            && !places.came_from_elsewhere(&sources)
            && !logs.has_work()?
        {
            vouched.all = true;
            return Ok(vouched);
        }
        if origin.is_none() {
            places.keep_reached(&mut logs, &sources)?;
        }
        let Places {
            servers,
            mut disks,
            mut has_server,
        } = places;

        // `refs/commit` is where Cargo and uv keep a commit that they asked a server for.
        exclude(&mut vouched.commits, refs.below(b"refs/commit/"));
        let from_server = lines(&fetched)
            .zip(&sources)
            .filter(|(_, source)| **source == Source::Server);
        exclude(&mut vouched.commits, from_server.map(|(line, _)| line));
        for name in servers {
            let prefix = [b"refs/remotes/", name, b"/"].concat();
            let log = Path::new("logs").join(path_from(&prefix));
            if !logs.any_log(&log, &is_written_here)? {
                exclude(&mut vouched.commits, refs.below(&prefix));
            }
        }
        // The caches of Cargo and uv fetch without naming a remote, and have no branches.
        if config.remotes.is_empty() && refs.below(b"refs/heads/").next().is_none() {
            if !sources.is_empty() && sources.iter().all(|source| *source == Source::Server) {
                has_server = true;
                exclude(&mut vouched.commits, refs.below(b"refs/remotes/"));
            }
            disks.extend(sources.into_iter().filter_map(|source| match source {
                Source::Disk(path) => Some(path),
                Source::Server => None,
            }));
        }
        // What is before the boundary of a shallow clone came from where it was cloned.
        if has_server && disks.is_empty() {
            exclude(
                &mut vouched.commits,
                lines(&read_if_there(&directory.join("shallow"))?),
            );
        }
        // In a clone in which nothing was done, the tags came with it. One can be on a commit that no
        // branch has.
        if let Some(clone) = &clone
            && only_servers
            && !logs.has_work()?
        {
            let tags = tags_of_clone(directory, clone)?;
            exclude(&mut vouched.commits, lines(&tags));
        }

        for path in disks {
            self.ask_disk(&path, item, asked, &mut vouched, deadline, cancel)?;
        }
        Ok(vouched)
    }

    /// Adds what a repository on this disk has now. It is left out if it cannot be asked.
    fn ask_disk(
        &self,
        path: &Path,
        item: &Path,
        asked: &mut HashSet<PathBuf>,
        vouched: &mut Vouched,
        deadline: Instant,
        cancel: &CancelToken,
    ) -> Result<(), String> {
        let Ok(source) = layout(path) else {
            return Ok(());
        };
        let is_own = fs::symlink_metadata(&source.common).is_ok_and(|it| it.uid() == self.user);
        let objects = source.common.join("objects");
        // Objects that it borrows from the item go with the item.
        if !is_own || borrows_from(&objects, item)? {
            return Ok(());
        }
        let goes_along = source.common.starts_with(item);
        // One that goes along is itself asked where it has things from.
        if !goes_along && is_incomplete(&source.common)? {
            return Ok(());
        }
        let refs = self.refs(&source.common, deadline, cancel)?;
        if goes_along {
            let (common, bare) = (&source.common, source.bare);
            let inner = self.vouched(common, bare, &refs, item, asked, deadline, cancel)?;
            if inner.all {
                exclude(&mut vouched.commits, refs.all().map(|(hash, _)| hash));
            }
            vouched.commits.extend(inner.commits);
            vouched.objects.extend(inner.objects);
        } else {
            exclude(&mut vouched.commits, refs.all().map(|(hash, _)| hash));
        }
        vouched.objects.push(objects);
        Ok(())
    }

    fn refs(
        &self,
        git_directory: &Path,
        deadline: Instant,
        cancel: &CancelToken,
    ) -> Result<Refs, String> {
        let mut list = self.in_git_directory(git_directory);
        list.args(["for-each-ref", "--format=%(objectname) %(refname)"]);
        let answer = run_with_input(list, Vec::new(), deadline, cancel, read_all)?;
        Ok(Refs(answer.successful()?))
    }

    /// The configuration as Git reads it, with what it includes.
    fn config(
        &self,
        git_directory: &Path,
        deadline: Instant,
        cancel: &CancelToken,
    ) -> Result<Config, String> {
        let mut list = self.in_git_directory(git_directory);
        list.args(["config", "--includes", "-z", "--get-regexp", WHENCE]);
        let answer = run_with_input(list, Vec::new(), deadline, cancel, read_all)?;
        // It ends with 1 if no setting matches.
        if answer.status.code() == Some(1) && answer.value.is_empty() {
            return Ok(Config::default());
        }
        Ok(parse_config(&answer.successful()?))
    }

    /// Whether the range holds a commit. `without` are lines such as `^<hash>`.
    fn has_commit(
        &self,
        git_directory: &Path,
        range: &[&str],
        without: Vec<u8>,
        objects: &[PathBuf],
        deadline: Instant,
        cancel: &CancelToken,
    ) -> Result<bool, String> {
        let mut list = self.in_git_directory(git_directory);
        list.args(["rev-list", "--max-count=1", "--ignore-missing", "--stdin"]);
        list.args(range);
        // A repository that was asked can be ahead. Its commits have to be readable here, or Git
        // cannot tell that ours are before them.
        let borrowed: Vec<&[u8]> = objects
            .iter()
            .map(|path| path.as_os_str().as_bytes())
            // The variable separates paths with colons.
            .filter(|path| !path.contains(&b':'))
            .collect();
        if !borrowed.is_empty() {
            let borrowed = OsStr::from_bytes(&borrowed.join(&b':')).to_owned();
            list.env("GIT_ALTERNATE_OBJECT_DIRECTORIES", borrowed);
        }
        let answer = run_with_input(list, without, deadline, cancel, read_all)?.successful()?;
        Ok(!answer.is_empty())
    }

    /// A call about a history, without a working tree. It only reads commits and refs, so nothing that
    /// the configuration names gets started.
    fn in_git_directory(&self, git_directory: &Path) -> std::process::Command {
        let mut command = command(&self.program);
        let mut option = std::ffi::OsString::from("--git-dir=");
        option.push(git_directory);
        command.arg(option).arg("--no-optional-locks");
        if self.version >= super::NEVER_FETCHES {
            command.arg("--no-lazy-fetch");
        }
        command.args(["-c", "core.hooksPath=/dev/null"]);
        command.env("GIT_NO_REPLACE_OBJECTS", "1");
        command
    }
}

fn layout(root: &Path) -> Result<Layout, String> {
    let dot_git = root.join(".git");
    let (own, bare) = match fs::symlink_metadata(&dot_git) {
        Ok(entry) if entry.is_dir() => (dot_git, false),
        Ok(_) => {
            let text = read(&dot_git)?;
            let target = text
                .strip_prefix(b"gitdir: ")
                .ok_or("its .git file could not be understood")?;
            (root.join(path_from(target.trim_ascii_end())), false)
        }
        Err(_) => (root.to_path_buf(), true),
    };
    let own = fs::canonicalize(own).map_err(|_| "its history could not be found")?;
    let common = read_if_there(&own.join("commondir"))?;
    let common = if common.is_empty() {
        own.clone()
    } else {
        fs::canonicalize(own.join(path_from(common.trim_ascii_end())))
            .map_err(|_| "its history could not be found")?
    };
    Ok(Layout { own, common, bare })
}

/// The histories of the submodules, also of those that are not checked out.
fn modules(directory: &Path, found: &mut Vec<(PathBuf, bool)>) -> Result<(), String> {
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(_) => return Err("its submodules could not be read".into()),
    };
    for entry in entries {
        let entry = entry.map_err(|_| "its submodules could not be read")?;
        if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        let path = entry.path();
        if path.join("HEAD").is_file() {
            // A submodule is not bare, it only has its files elsewhere.
            found.push((path.clone(), false));
            modules(&path.join("modules"), found)?;
        } else {
            // A name of a submodule can hold slashes.
            modules(&path, found)?;
        }
    }
    Ok(())
}

fn has_working_tree_outside(worktrees: &Path, item: &Path) -> Result<bool, String> {
    let entries = match fs::read_dir(worktrees) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(_) => return Err("its other working trees could not be read".into()),
    };
    for entry in entries {
        let entry = entry.map_err(|_| "its other working trees could not be read")?;
        let link = read_if_there(&entry.path().join("gitdir"))?;
        // A working tree that cannot be seen may be on a drive that is not plugged in.
        let target = path_from(link.trim_ascii_end());
        if !entry.path().join(target).starts_with(item) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Refuse a history that cannot be checked in full. A prefix alone can hide a local change.
fn read_file(path: &Path) -> io::Result<Vec<u8>> {
    const LIMIT: u64 = 8 * 1024 * 1024;
    let flags = rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK;
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(flags.bits().cast_signed())
        .open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() > LIMIT {
        return Err(io::Error::other(
            "expected a regular Git file of at most 8 MiB",
        ));
    }
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Err(io::Error::other("the Git file grew too large"));
    }
    Ok(bytes)
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    read_file(path).map_err(|error| format!("its history could not be read: {error}"))
}

/// The contents, or nothing if there is no such file.
fn read_if_there(path: &Path) -> Result<Vec<u8>, String> {
    match read_file(path) {
        Ok(bytes) => Ok(bytes),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(format!("its history could not be read: {error}")),
    }
}

fn path_from(bytes: &[u8]) -> PathBuf {
    OsStr::from_bytes(bytes).into()
}

fn lines(text: &[u8]) -> impl Iterator<Item = &[u8]> {
    text.split(|&byte| byte == b'\n')
        .map(<[u8]>::trim_ascii_end)
        .filter(|line| !line.is_empty())
}

/// Adds `^<hash>` for every line that starts with one.
fn exclude<'a>(input: &mut Vec<u8>, found: impl Iterator<Item = &'a [u8]>) {
    for line in found {
        let hash = line
            .split(u8::is_ascii_whitespace)
            .next()
            .unwrap_or_default();
        if matches!(hash.len(), 40 | 64) && hash.iter().all(u8::is_ascii_hexdigit) {
            input.push(b'^');
            input.extend_from_slice(hash);
            input.push(b'\n');
        }
    }
}

/// The URL of a line of `FETCH_HEAD`, such as `<hash>\t\tbranch 'main' of <url>`. For a `HEAD` the
/// line has nothing but the URL.
fn fetched_from(line: &[u8]) -> &[u8] {
    let about = line
        .rsplit(|&byte| byte == b'\t')
        .next()
        .unwrap_or_default();
    let of = about.windows(4).rposition(|window| window == b" of ");
    of.map_or(about, |at| &about[at + 4..])
}

/// Adds `^<hash>` for what a tag of `packed-refs` names, and for what an annotated one points to.
fn tags(packed: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut in_tag = false;
    lines(packed).filter_map(move |line| {
        if let Some(peeled) = line.strip_prefix(b"^") {
            return in_tag.then_some(peeled);
        }
        in_tag = line.windows(11).any(|window| window == b" refs/tags/");
        in_tag.then_some(line)
    })
}

/// Reads the output of `git config -z`: the key, a line break and the value, ended by a zero byte.
fn parse_config(output: &[u8]) -> Config {
    let mut config = Config::default();
    for entry in output.split(|&byte| byte == 0) {
        let Some(line_end) = entry.iter().position(|&byte| byte == b'\n') else {
            continue;
        };
        let (key, value) = (&entry[..line_end], &entry[line_end + 1..]);
        if key == b"core.worktree" {
            config.work_tree = Some(path_from(value));
            continue;
        }
        // The name in the middle can hold dots, the one at the end cannot.
        let Some(dot) = key.iter().rposition(|&byte| byte == b'.') else {
            continue;
        };
        let (start, setting) = (&key[..dot], &key[dot + 1..]);
        if let Some(name) = start.strip_prefix(b"remote.") {
            let remote = config.remotes.entry(name.to_vec()).or_default();
            match setting {
                b"url" => remote.urls.push(value.to_vec()),
                b"pushurl" => remote.push_urls.push(value.to_vec()),
                b"mirror" => remote.mirror = value == b"true",
                b"fetch" => remote.fetches_all |= value == b"+refs/*:refs/*",
                _ => {}
            }
        } else if let Some(base) = start.strip_prefix(b"url.") {
            let for_push = setting == b"pushinsteadof";
            config
                .rewrites
                .push((value.to_vec(), base.to_vec(), for_push));
        }
    }
    config
}

impl Config {
    /// Where the remotes lead, for a fetch and for a push. `base` is where a relative URL starts.
    fn places(&self, base: &Path) -> Places<'_> {
        let mut places = Places::default();
        for (name, remote) in &self.remotes {
            let fetch = remote.urls.iter().map(|url| self.source(url, false, base));
            // Without a `pushurl`, a push goes to the URL, rewritten in its own way.
            let for_push = remote.push_urls.is_empty();
            let pushed = if for_push {
                &remote.urls
            } else {
                &remote.push_urls
            };
            let push = pushed.iter().map(|url| self.source(url, for_push, base));
            let mut only_server = !remote.urls.is_empty();
            for source in fetch.chain(push) {
                match source {
                    Source::Server => places.has_server = true,
                    Source::Disk(path) => {
                        only_server = false;
                        if !places.disks.contains(&path) {
                            places.disks.push(path);
                        }
                    }
                }
            }
            if only_server {
                places.servers.push(name);
            }
        }
        places
    }

    /// Where Git goes for a URL, after `insteadOf` and, for a push, `pushInsteadOf`.
    fn source(&self, url: &[u8], push: bool, base: &Path) -> Source {
        let longest = |for_push: bool| {
            self.rewrites
                .iter()
                .filter(|(start, _, only_push)| *only_push == for_push && url.starts_with(start))
                .max_by_key(|(start, _, _)| start.len())
        };
        let rewrite = push
            .then(|| longest(true))
            .flatten()
            .or_else(|| longest(false));
        let url = match rewrite {
            Some((start, instead, _)) => [instead.as_slice(), &url[start.len()..]].concat(),
            None => url.to_vec(),
        };
        if let Some(path) = url.strip_prefix(b"file://") {
            return Source::Disk(path_from(&percent_decoded(path)));
        }
        // `host:path` is a server, and so is anything with a protocol. A helper such as `ext::` can
        // be anything, and counts as a place on this disk that cannot be asked.
        let colon = url.iter().position(|&byte| byte == b':');
        let slash = url.iter().position(|&byte| byte == b'/');
        let is_server = colon.is_some_and(|colon| {
            slash.is_none_or(|slash| colon < slash) && url.get(colon + 1) != Some(&b':')
        });
        if is_server {
            Source::Server
        } else {
            Source::Disk(base.join(path_from(&url)))
        }
    }
}

impl Places<'_> {
    /// Drops the servers of which nothing shows that they were ever reached. A repository that began
    /// with `git init`, or whose log is too old, can name a server that has nothing of it yet.
    /// `sources` is where the last fetch went.
    fn keep_reached(&mut self, logs: &mut Logs<'_>, sources: &[Source]) -> Result<(), String> {
        if sources.contains(&Source::Server) {
            return Ok(());
        }
        let mut reached = Vec::new();
        // The logs name only the remote, not where it led then.
        if !self.came_from_elsewhere(sources) {
            for name in &self.servers {
                let prefix = [b"logs/refs/remotes/", *name].concat();
                if logs.has_exchange(&path_from(&prefix))? {
                    reached.push(*name);
                }
            }
        }
        self.has_server = !reached.is_empty();
        self.servers = reached;
        Ok(())
    }

    /// Whether the last fetch was from a folder that no remote names now. Perhaps one did until its URL
    /// was changed.
    fn came_from_elsewhere(&self, sources: &[Source]) -> bool {
        // Git leaves out the `.git` at the end.
        let is_named = |path: &Path| {
            let mut with_ending = path.as_os_str().to_owned();
            with_ending.push(".git");
            self.disks
                .iter()
                .any(|disk| disk == path || *disk == with_ending)
        };
        sources
            .iter()
            .any(|source| matches!(source, Source::Disk(path) if !is_named(path)))
    }
}

/// Whether a repository may lack a part of its history or of its files: a shallow or a partial clone.
fn is_incomplete(git_directory: &Path) -> Result<bool, String> {
    if !read_if_there(&git_directory.join("shallow"))?.is_empty() {
        return Ok(true);
    }
    match fs::read_dir(git_directory.join("objects/pack")) {
        // What cannot be read cannot count either.
        Ok(mut entries) => Ok(entries.any(|entry| {
            entry.map_or(true, |entry| {
                Path::new(&entry.file_name()).extension() == Some(OsStr::new("promisor"))
            })
        })),
        Err(error) => Ok(error.kind() != std::io::ErrorKind::NotFound),
    }
}

/// Whether the objects in `objects` are partly taken from a folder in the item.
fn borrows_from(objects: &Path, item: &Path) -> Result<bool, String> {
    let alternates = read_if_there(&objects.join("info/alternates"))?;
    Ok(lines(&alternates).any(|line| {
        let path = objects.join(path_from(line));
        fs::canonicalize(&path).unwrap_or(path).starts_with(item)
    }))
}

fn percent_decoded(text: &[u8]) -> Vec<u8> {
    let mut decoded = Vec::with_capacity(text.len());
    let mut rest = text;
    while let Some((&first, after)) = rest.split_first() {
        let code = after
            .get(..2)
            .filter(|_| first == b'%')
            .and_then(|hex| u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok());
        if let Some(byte) = code {
            decoded.push(byte);
            rest = &after[2..];
        } else {
            decoded.push(first);
            rest = after;
        }
    }
    decoded
}

/// The cache of Go: `<hash>` is a bare repository, and `<hash>.info` next to it says `git3:<url>`.
fn is_of_go(directory: &Path) -> bool {
    let mut info = directory.as_os_str().to_owned();
    info.push(".info");
    directory.parent().and_then(Path::file_name) == Some(OsStr::new("vcs"))
        && read(Path::new(&info)).is_ok_and(|text| text.starts_with(b"git"))
}

#[cfg(test)]
mod tests;
