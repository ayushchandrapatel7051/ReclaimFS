use std::process::Command;

use super::super::super::testing::Sample;
use super::OnlyHere::{Commits, Stashes, WorkingTrees};
use super::*;

/// Runs Git with its own identity and none of the user's settings.
fn git(directory: &Path, arguments: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(directory)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
        .args(["-c", "commit.gpgsign=false", "-c", "tag.gpgsign=false"])
        .args([
            "-c",
            "init.defaultBranch=main",
            "-c",
            "maintenance.auto=false",
        ])
        .args(["-c", "protocol.file.allow=always"])
        .args(arguments)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {arguments:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn commit(root: &Path, message: &str) -> String {
    git(root, &["commit", "-q", "--allow-empty", "-m", message]);
    git(root, &["rev-parse", "HEAD"])
}

const ADDRESS: &str = "https://example.com/a.git";

/// A server in `server.git` that has `main`, and a tag on a commit that no branch has. It is reached
/// by a URL that looks like one of a server, through a rewrite that only the test knows.
struct World {
    sample: Sample,
    server: String,
}

impl World {
    fn new() -> Self {
        let sample = Sample::new(&[("work/", ""), ("item/", "")]);
        let work = sample.path().join("work");
        git(&work, &["init", "-q"]);
        commit(&work, "one");
        commit(&work, "two");
        git(&work, &["checkout", "-q", "--detach"]);
        commit(&work, "release");
        git(&work, &["tag", "-a", "-m", "v1", "v1.0"]);
        git(&work, &["checkout", "-q", "main"]);
        git(
            sample.path(),
            &["clone", "-q", "--bare", "work", "server.git"],
        );
        let server = format!("file://{}", sample.path().join("server.git").display());
        Self { sample, server }
    }

    fn item(&self) -> PathBuf {
        self.sample.path().join("item")
    }

    /// Runs Git as if the server was at the address of a real one. Neither the configuration nor the
    /// logs say that it is a folder, only `FETCH_HEAD` does.
    fn git_online(&self, directory: &Path, arguments: &[&str]) {
        let rewrite = format!("url.{}.insteadOf={ADDRESS}", self.server);
        git(directory, &[&["-c", &rewrite], arguments].concat());
    }

    /// Fetches as if from a server, so `FETCH_HEAD` names one too.
    fn fetch(&self, root: &Path, arguments: &[&str]) {
        self.git_online(root, &[&["fetch", "-q"], arguments].concat());
        let fetched = root.join(git(root, &["rev-parse", "--git-path", "FETCH_HEAD"]));
        let text = String::from_utf8(read(&fetched).unwrap()).unwrap();
        // Git leaves out the ending of both.
        let (folder, server) = (&self.server, ADDRESS);
        let [folder, server] = [folder, server].map(|url| url.strip_suffix(".git").unwrap());
        assert!(text.contains(folder), "{text}");
        write(&fetched, &text.replace(folder, server));
    }

    /// Clones into the item, from the address of a server.
    fn clone(&self, name: &str, options: &[&str]) -> PathBuf {
        let arguments = [&["clone", "-q"], options, &[ADDRESS, name]].concat();
        self.git_online(&self.item(), &arguments);
        self.item().join(name)
    }

    fn ask(&self, root: &Path) -> Vec<OnlyHere> {
        only_here(root, &self.item(), &CancelToken::default())
            .unwrap()
            .into_iter()
            .collect()
    }
}

#[test]
fn a_link_in_the_logs_is_not_evidence_of_a_server() {
    let sample = Sample::new(&[("other/main", "ref\tupdate by push\n"), ("logs/refs/", "")]);
    let link = sample.path().join("logs/refs/remotes");
    std::os::unix::fs::symlink("../../other", &link).unwrap();
    let cancel = CancelToken::default();
    let mut logs = Logs::new(sample.path(), Instant::now() + super::super::LIMIT, &cancel);
    assert!(logs.has_exchange(Path::new("logs/refs/remotes")).is_err());
    assert!(
        logs.has_exchange(Path::new("logs/refs/remotes/main"))
            .is_err()
    );
}

#[test]
fn checking_logs_honours_cancellation_and_the_deadline() {
    let sample = Sample::new(&[("logs/HEAD", "ref\tcommit: one\n")]);
    let cancel = CancelToken::default();
    assert!(
        Logs::new(sample.path(), Instant::now(), &cancel)
            .has_work()
            .is_err()
    );
    let mut logs = Logs::new(sample.path(), Instant::now() + super::super::LIMIT, &cancel);
    assert!(logs.has_work().unwrap());
    cancel.cancel();
    assert!(logs.has_work().is_err());
}

#[test]
fn large_or_linked_history_files_are_not_trusted() {
    let sample = Sample::new(&[("small", "local")]);
    let large = sample.path().join("packed-refs");
    sample.add("packed-refs", &"x".repeat(8 * 1024 * 1024 + 1));
    assert!(read_if_there(&large).is_err());
    let link = sample.path().join("FETCH_HEAD");
    std::os::unix::fs::symlink("small", &link).unwrap();
    assert!(read_if_there(&link).is_err());
}

#[test]
fn a_clone_in_which_nothing_was_done_holds_nothing() {
    let world = World::new();
    for (name, options) in [
        ("full", &[][..]),
        ("shallow", &["--depth", "1"]),
        ("shallow-tag", &["--depth", "1", "--branch", "v1.0"]),
        ("partial", &["--filter=blob:none"]),
        ("one-tag", &["--branch", "v1.0", "--single-branch"]),
    ] {
        let root = world.clone(name, options);
        assert_eq!(world.ask(&root), [], "{name}");
    }
    // CMake and pip check out a tag on a commit that no branch has.
    let root = world.clone("detached", &[]);
    git(&root, &["checkout", "-q", "v1.0"]);
    assert_eq!(world.ask(&root), []);
}

#[test]
fn what_a_tool_fetched_from_a_server_is_not_only_here() {
    let world = World::new();
    let root = world.clone("src", &[]);
    // As for a pull request: fetched by name, checked out, under no branch or tag.
    let request = world.sample.path().join("server.git");
    let tip = git(
        &request,
        &["commit-tree", "-m", "pr", "HEAD^{tree}", "-p", "HEAD"],
    );
    git(&request, &["update-ref", "refs/pull/1/head", &tip]);
    git(&root, &["fetch", "-q", &world.server, "refs/pull/1/head"]);
    git(&root, &["checkout", "-q", &tip]);
    let fetched = root.join(".git/FETCH_HEAD");
    let line = read(&fetched).unwrap();
    let line = String::from_utf8(line).unwrap();
    let from = line.split(" of ").next().unwrap().to_owned();
    write(&fetched, &format!("{from} of https://example.com/a\n"));
    assert_eq!(world.ask(&root), []);
    // From a folder on this disk, it says nothing about a server.
    write(&fetched, &format!("{from} of /data/gone\n"));
    assert_eq!(world.ask(&root), [Commits]);
}

#[expect(
    clippy::disallowed_methods,
    reason = "changes a file that this test created"
)]
fn write(path: &Path, contents: &str) {
    fs::write(path, contents).unwrap();
}

type Step = (&'static str, fn(&Path));

#[test]
fn a_commit_of_your_own_is_found_wherever_it_is() {
    let world = World::new();
    let steps: [Step; 5] = [
        ("on the branch", |root| {
            commit(root, "fix");
        }),
        ("on another branch", |root| {
            git(root, &["checkout", "-q", "-b", "topic"]);
            commit(root, "fix");
            git(root, &["checkout", "-q", "main"]);
        }),
        ("on a detached HEAD", |root| {
            git(root, &["checkout", "-q", "--detach"]);
            commit(root, "fix");
        }),
        ("under a tag only, and packed", |root| {
            git(root, &["checkout", "-q", "--detach"]);
            commit(root, "fix");
            git(root, &["tag", "mine"]);
            git(root, &["checkout", "-q", "main"]);
            git(root, &["pack-refs", "--all"]);
        }),
        ("in a note", |root| {
            git(root, &["notes", "add", "-m", "my note"]);
        }),
    ];
    for (number, (name, step)) in steps.into_iter().enumerate() {
        for (kind, options) in [("full", &[][..]), ("shallow", &["--depth", "1"])] {
            let root = world.clone(&format!("{kind}-{number}"), options);
            step(&root);
            assert_eq!(world.ask(&root), [Commits], "{kind}, {name}");
        }
    }
}

#[test]
fn a_repository_without_a_remote_or_with_one_that_is_gone_holds_its_commits() {
    let world = World::new();
    let alone = world.item().join("alone");
    fs::create_dir(&alone).unwrap();
    git(&alone, &["init", "-q"]);
    assert_eq!(world.ask(&alone), []);
    commit(&alone, "one");
    assert_eq!(world.ask(&alone), [Commits]);

    // A clone of a folder that is not there any more is the only copy.
    let copy = world.clone("copy", &[]);
    git(
        &copy,
        &["config", "remote.origin.url", "/data/gone/web-app"],
    );
    assert_eq!(world.ask(&copy), [Commits]);

    let removed = world.clone("removed", &[]);
    git(&removed, &["remote", "remove", "origin"]);
    assert_eq!(world.ask(&removed), [Commits]);
}

#[test]
fn stashes_and_other_working_trees_are_found() {
    let world = World::new();
    let root = world.clone("stash", &[]);
    // It is on a commit that no branch has, which counts once Git has packed the branches.
    git(&root, &["tag", "-d", "v1.0"]);
    write(&root.join("new.txt"), "a");
    git(&root, &["add", "new.txt"]);
    git(&root, &["stash", "-q"]);
    assert_eq!(world.ask(&root), [Stashes]);
    git(&root, &["pack-refs", "--all"]);
    assert_eq!(world.ask(&root), [Stashes]);

    let root = world.clone("main-tree", &[]);
    git(&root, &["worktree", "add", "-q", "../second"]);
    let second = world.item().join("second");
    // Both go together, and neither has anything of its own.
    assert_eq!(world.ask(&root), []);
    assert_eq!(world.ask(&second), []);
    git(&root, &["worktree", "add", "-q", "../../outside"]);
    assert_eq!(world.ask(&root), [WorkingTrees]);
}

#[test]
fn a_working_tree_whose_history_stays_loses_only_a_detached_head() {
    let world = World::new();
    git(world.sample.path(), &["clone", "-q", "work", "mine"]);
    let mine = world.sample.path().join("mine");
    git(
        &mine,
        &["worktree", "add", "-q", "-b", "topic", "../item/tree"],
    );
    let tree = world.item().join("tree");
    commit(&tree, "on a branch, which stays");
    assert_eq!(world.ask(&tree), []);
    git(&tree, &["checkout", "-q", "--detach"]);
    assert_eq!(world.ask(&tree), []);
    commit(&tree, "only HEAD has this");
    assert_eq!(world.ask(&tree), [Commits]);
}

#[test]
fn a_submodule_takes_its_history_along() {
    let world = World::new();
    let root = world.clone("main", &[]);
    // Somebody commits here, so a tag on a commit that no branch has would count.
    git(&root, &["tag", "-d", "v1.0"]);
    let source = world.sample.path().join("work");
    git(
        &root,
        &["submodule", "add", "-q", source.to_str().unwrap(), "engine"],
    );
    commit(&root, "with a submodule");
    git(&root, &["push", "-q", world.server.as_str(), "HEAD:main"]);
    // As a push to a remote by its name notes it.
    let noted = ["update-ref", "-m", "update by push"];
    git(
        &root,
        &[&noted[..], &["refs/remotes/origin/main", "HEAD"]].concat(),
    );
    assert_eq!(world.ask(&root), []);
    commit(&root.join("engine"), "fix");
    assert_eq!(world.ask(&root), [Commits]);
    assert_eq!(world.ask(&root.join("engine")), [Commits]);
    // Also when it is not checked out any more.
    git(&root, &["submodule", "deinit", "-q", "-f", "engine"]);
    assert_eq!(world.ask(&root), [Commits]);
}

/// The database and the checkout, as Cargo and uv make them: a bare repository that fetched into
/// its own names, a clone of it, and a reset to the commit.
#[test]
fn the_caches_of_cargo_and_uv_hold_nothing() {
    let world = World::new();
    let item = world.item();
    let server = world.sample.path().join("server.git");
    let tagged = git(&server, &["rev-parse", "v1.0^{commit}"]);
    git(&item, &["init", "-q", "--bare", "db"]);
    let db = item.join("db");
    let exact = format!("+{tagged}:refs/commit/{tagged}");
    git(
        &db,
        &[
            "fetch",
            "-q",
            &world.server,
            "+HEAD:refs/remotes/origin/HEAD",
            &exact,
        ],
    );
    assert_eq!(world.ask(&db), []);

    let url = format!("file://{}", db.display());
    git(&item, &["clone", "-q", &url, "checkout"]);
    let checkout = item.join("checkout");
    git(&checkout, &["reset", "-q", "--hard", &tagged]);
    assert_eq!(world.ask(&checkout), []);

    // Somebody patched the dependency in place.
    commit(&checkout, "patch");
    assert_eq!(world.ask(&checkout), [Commits]);
}

/// Go fetches branches and tags into branches and tags of a bare repository.
#[test]
fn the_cache_of_go_holds_nothing_and_a_bare_repository_of_your_own_does() {
    let world = World::new();
    let item = world.item();
    for (name, depth) in [("vcs/aaaa", None), ("vcs/bbbb", Some("--depth=1"))] {
        git(&item, &["init", "-q", "--bare", name]);
        let bare = item.join(name);
        git(
            &bare,
            &["remote", "add", "origin", "https://example.com/a.git"],
        );
        let mut arguments = vec!["-f"];
        arguments.extend(depth);
        arguments.extend(["origin", "refs/heads/*:refs/heads/*"]);
        arguments.push("refs/tags/*:refs/tags/*");
        world.fetch(&bare, &arguments);
    }
    let full = item.join("vcs/aaaa");
    // Another fetch since then had nothing new.
    write(&full.join("FETCH_HEAD"), "");
    assert_eq!(world.ask(&full), [Commits]);
    write(
        &item.join("vcs/aaaa.info"),
        "git3:https://example.com/a.git",
    );
    assert_eq!(world.ask(&full), []);
    assert_eq!(world.ask(&item.join("vcs/bbbb")), []);

    git(
        &item,
        &["clone", "-q", "--bare", &world.server, "backup.git"],
    );
    let backup = item.join("backup.git");
    git(&backup, &["remote", "remove", "origin"]);
    assert_eq!(world.ask(&backup), [Commits]);
}

/// pub keeps a mirror, and clones the packages from it.
#[test]
fn the_cache_of_pub_holds_nothing() {
    let world = World::new();
    let item = world.item();
    git(&item, &["clone", "-q", "--mirror", &world.server, "mirror"]);
    let mirror = item.join("mirror");
    git(
        &mirror,
        &["config", "remote.origin.url", "https://example.com/a.git"],
    );
    assert_eq!(world.ask(&mirror), []);
    let tagged = git(&mirror, &["rev-parse", "v1.0^{commit}"]);
    let path = mirror.to_str().unwrap();
    git(&item, &["clone", "-q", "--no-checkout", path, "package"]);
    let package = item.join("package");
    git(&package, &["checkout", "-q", &tagged]);
    assert_eq!(world.ask(&package), []);
}

/// `CMake` with a shallow clone of one commit: `init`, `fetch --depth 1` and a checkout.
#[test]
fn a_shallow_fetch_into_a_new_repository_holds_nothing() {
    let world = World::new();
    let root = world.item().join("dep-src");
    git(&world.item(), &["init", "-q", "dep-src"]);
    git(
        &root,
        &["remote", "add", "origin", "https://example.com/a.git"],
    );
    world.fetch(
        &root,
        &["--depth", "1", "origin", "+v1.0:refs/cmake/commit"],
    );
    git(&root, &["update-ref", "-d", "refs/cmake/commit"]);
    git(&root, &["checkout", "-q", "FETCH_HEAD"]);
    assert_eq!(world.ask(&root), []);
    // Without a word about a server, the boundary says nothing.
    let fetched = root.join(".git/FETCH_HEAD");
    let text = String::from_utf8(read(&fetched).unwrap()).unwrap();
    write(&fetched, "");
    assert_eq!(world.ask(&root), [Commits]);
    write(&fetched, &text);
    commit(&root, "fix");
    assert_eq!(world.ask(&root), [Commits]);
}

#[test]
fn a_filter_or_hook_does_not_run_and_a_broken_history_is_an_error() {
    let world = World::new();
    let root = world.clone("broken", &[]);
    commit(&root, "fix");
    write(&root.join(".git/HEAD"), "nonsense");
    let answer = only_here(&root, &world.item(), &CancelToken::default());
    assert!(answer.unwrap_err().starts_with("Git reported: "));
}

#[test]
fn what_is_read_from_the_files_of_git() {
    let config = b"remote.origin.url\nhttps://example.com/a\0remote.origin.mirror\ntrue\0\
        remote.origin.fetch\n+refs/*:refs/*\0remote.a.b.url\n../a b\0\
        url./data/.insteadof\nwork:\0url./backup/.pushinsteadof\nhttps://example.com/\0\
        core.worktree\n../../engine\0";
    let config = parse_config(config);
    assert!(config.remotes[&b"origin"[..]].mirror && config.remotes[&b"origin"[..]].fetches_all);
    assert_eq!(config.remotes[&b"a.b"[..]].urls, [b"../a b".to_vec()]);
    assert_eq!(config.work_tree, Some("../../engine".into()));

    let source = |url: &str, push| config.source(url.as_bytes(), push, Path::new("/data/web-app"));
    let disk = |path: &str| Source::Disk(path.into());
    assert_eq!(source("file:///data/a%20b", false), disk("/data/a b"));
    assert_eq!(source("../lib", false), disk("/data/web-app/../lib"));
    assert_eq!(source("ext::cat", false), disk("/data/web-app/ext::cat"));
    assert_eq!(source("git@example.com:a/b.git", false), Source::Server);
    assert_eq!(source("ssh://example.com/a", false), Source::Server);
    assert_eq!(source("work:a", false), disk("/data/a"));
    assert_eq!(source("https://example.com/a", false), Source::Server);
    assert_eq!(source("https://example.com/a", true), disk("/backup/a"));

    let url = b"https://example.com/a";
    for line in [
        &b"a\t\tbranch 'x' of https://example.com/a"[..],
        b"a\tnot-for-merge\thttps://example.com/a",
    ] {
        assert_eq!(fetched_from(line), url);
    }
    for here in [
        "",
        "fetch . main:refs/remotes/origin/main: storing head",
        "fetch -q /data/a: fast-forward",
        "pull file:///data/a: fast-forward",
    ] {
        assert!(is_written_here(here.as_bytes()), "{here}");
    }
    for server in [
        "fetch: fast-forward",
        "fetch -q origin: storing head",
        "update by push",
    ] {
        assert!(!is_written_here(server.as_bytes()), "{server}");
    }
}

/// Each case starts with a clone of a server that holds nothing, and then changes something.
#[test]
fn what_only_looks_as_if_a_server_had_it_is_found() {
    type Case = (&'static str, fn(&Path));
    let cases: [Case; 6] = [
        ("insteadOf leads to this disk", |root| {
            commit(root, "fix");
            git(
                root,
                &[
                    "update-ref",
                    "-m",
                    "update by push",
                    "refs/remotes/origin/main",
                    "HEAD",
                ],
            );
            git(
                root,
                &[
                    "config",
                    "url./data/gone/.insteadOf",
                    "https://example.com/",
                ],
            );
        }),
        ("a push goes to this disk", |root| {
            commit(root, "fix");
            git(root, &["config", "remote.origin.pushurl", "/data/gone"]);
            git(
                root,
                &[
                    "update-ref",
                    "-m",
                    "update by push",
                    "refs/remotes/origin/main",
                    "HEAD",
                ],
            );
        }),
        ("a tracking branch written by hand", |root| {
            git(root, &["checkout", "-q", "--detach"]);
            commit(root, "fix");
            git(root, &["update-ref", "refs/remotes/origin/mine", "HEAD"]);
        }),
        ("a tracking branch from git fetch .", |root| {
            git(root, &["checkout", "-q", "-b", "topic"]);
            commit(root, "fix");
            git(
                root,
                &["fetch", "-q", ".", "topic:refs/remotes/origin/topic"],
            );
        }),
        ("a remote that is a bundle", |root| {
            commit(root, "fix");
            git(root, &["bundle", "create", "-q", "../all.bundle", "--all"]);
            git(root, &["config", "remote.origin.url", "../all.bundle"]);
        }),
        ("a tag in a working tree that was removed", |root| {
            git(root, &["worktree", "add", "-q", "../other"]);
            let other = root.join("../other");
            commit(&other, "fix");
            git(&other, &["tag", "mine"]);
            git(root, &["worktree", "remove", "../other"]);
        }),
    ];
    for (name, change) in cases {
        let world = World::new();
        let root = world.clone("a", &[]);
        assert_eq!(world.ask(&root), [], "{name}");
        change(&root);
        assert_eq!(world.ask(&root), [Commits], "{name}");
    }
}

#[test]
fn a_source_that_stays_and_is_ahead_still_has_what_was_cloned() {
    let world = World::new();
    let source = world.sample.path().join("work");
    let item = world.item();
    let path = source.to_str().unwrap();
    git(&item, &["clone", "-q", path, "copy"]);
    git(&item, &["clone", "-q", "--shared", path, "shared"]);
    commit(&source, "later");
    assert_eq!(world.ask(&item.join("copy")), []);
    assert_eq!(world.ask(&item.join("shared")), []);
    // The tag is on a commit that no branch has, and the source keeps it.
    git(&item.join("copy"), &["checkout", "-q", "v1.0"]);
    assert_eq!(world.ask(&item.join("copy")), []);
}

/// A source that borrows its objects from the item loses them with it.
#[test]
fn a_source_that_borrows_from_the_item_does_not_count() {
    let world = World::new();
    let item = world.item();
    git(&item, &["init", "-q", "mine"]);
    commit(&item.join("mine"), "mine");
    git(
        world.sample.path(),
        &["clone", "-q", "--shared", "item/mine", "borrower"],
    );
    let mine = item.join("mine");
    git(&mine, &["remote", "add", "origin", "../../borrower"]);
    assert_eq!(world.ask(&mine), [Commits]);
}

#[test]
fn a_reftable_is_read_like_other_refs() {
    let world = World::new();
    let root = world.item().join("table");
    git(
        &world.item(),
        &["init", "-q", "--ref-format=reftable", "table"],
    );
    commit(&root, "one");
    assert_eq!(world.ask(&root), [Commits]);
    write(&root.join("new.txt"), "a");
    git(&root, &["add", "new.txt"]);
    git(&root, &["stash", "-q"]);
    assert_eq!(world.ask(&root), [Commits, Stashes]);
}

/// Git resolves the URL of a submodule that is relative to its own folder.
#[test]
fn a_submodule_with_a_relative_url_is_asked_at_the_right_place() {
    let world = World::new();
    let item = world.item();
    git(&item, &["init", "-q", "main"]);
    let root = item.join("main");
    let source = world.sample.path().join("work");
    git(
        &root,
        &[
            "submodule",
            "add",
            "-q",
            source.to_str().unwrap(),
            "libs/engine",
        ],
    );
    let engine = root.join("libs/engine");
    git(
        &engine,
        &["remote", "set-url", "origin", "../../../../work"],
    );
    commit(&root, "with a submodule");
    git(
        world.sample.path(),
        &["clone", "-q", "--bare", "item/main", "main.git"],
    );
    git(&root, &["remote", "add", "origin", "../../main.git"]);
    assert_eq!(world.ask(&root), []);
}

#[expect(clippy::disallowed_methods, reason = "moves what the test made")]
fn move_away(from: &Path, to: &Path) {
    fs::rename(from, to).unwrap();
}

#[test]
fn a_mirror_of_a_folder_that_is_gone_holds_its_commits() {
    let world = World::new();
    let work = world.sample.path().join("work").display().to_string();
    git(
        &world.item(),
        &["clone", "-q", "--mirror", &work, "backup.git"],
    );
    let backup = world.item().join("backup.git");
    assert_eq!(world.ask(&backup), []);
    move_away(Path::new(&work), &world.item().join("../moved"));
    assert_eq!(world.ask(&backup), [Commits]);
}

#[test]
fn a_source_that_goes_with_the_item_is_nowhere_else() {
    let world = World::new();
    let item = world.item();
    // A clone that was put into the place of the original.
    git(&item, &["init", "-q", "fork"]);
    commit(&item.join("fork"), "mine");
    git(&item, &["clone", "-q", "fork", "new"]);
    move_away(&item.join("fork"), &item.join("../old"));
    move_away(&item.join("new"), &item.join("fork"));
    commit(&item.join("fork"), "more");
    assert_eq!(world.ask(&item.join("fork")), [Commits]);
}

#[test]
fn two_repositories_in_one_item_are_not_a_copy_of_each_other() {
    let world = World::new();
    let item = world.item();
    git(&item, &["init", "-q", "work"]);
    commit(&item.join("work"), "mine");
    git(&item, &["clone", "-q", "--bare", "work", "backup.git"]);
    let work = item.join("work");
    git(&work, &["remote", "add", "backup", "../backup.git"]);
    let both = [world.ask(&work), world.ask(&item.join("backup.git"))];
    assert!(both.contains(&vec![Commits]), "{both:?}");
}

#[test]
fn a_source_on_this_disk_has_only_what_it_has_now() {
    // The name of the case, what the clone gets, and what happens to the source then.
    type Case = (&'static str, &'static [&'static str], fn(&Path));
    let cases: [Case; 3] = [
        ("the branch was deleted there", &[], |source| {
            git(source, &["checkout", "-q", "--detach", "main~1"]);
            git(source, &["branch", "-q", "-D", "main"]);
        }),
        (
            "shallow, and the source is gone",
            &["--depth", "1"],
            |source| {
                move_away(source, &source.with_file_name("moved"));
            },
        ),
        ("gone, but there is a server too", &[], |source| {
            let clone = source.with_file_name("item").join("clone");
            git(
                &clone,
                &["remote", "add", "other", "https://example.com/a.git"],
            );
            move_away(source, &source.with_file_name("moved"));
        }),
    ];
    let mut missed = Vec::new();
    for (name, options, change) in cases {
        let world = World::new();
        let source = world.sample.path().join("source");
        git(world.sample.path(), &["init", "-q", "source"]);
        commit(&source, "one");
        commit(&source, "two");
        let url = format!("file://{}", source.display());
        let mut arguments = vec!["clone", "-q"];
        arguments.extend(options);
        arguments.extend([url.as_str(), "clone"]);
        git(&world.item(), &arguments);
        let clone = world.item().join("clone");
        assert_eq!(world.ask(&clone), [], "{name}");
        change(&source);
        if world.ask(&clone) != [Commits] {
            missed.push(name);
        }
    }
    assert_eq!(missed, [""; 0]);
}

#[test]
fn a_tag_on_a_commit_from_another_working_tree_is_found() {
    let world = World::new();
    let root = world.clone("a", &[]);
    git(&root, &["worktree", "add", "-q", "../b"]);
    let other = world.item().join("b");
    commit(&other, "mine");
    git(&other, &["tag", "mine"]);
    assert_eq!(world.ask(&root), [Commits]);
}

#[test]
fn a_clone_from_this_disk_holds_its_commits_although_the_url_names_a_server_now() {
    let world = World::new();
    let work = world.sample.path().join("work");
    git(&world.item(), &["clone", "-q", work.to_str().unwrap(), "a"]);
    let root = world.item().join("a");
    // Nothing was pushed there yet. The logs still say `clone: from /…/work`.
    git(
        &root,
        &["remote", "set-url", "origin", "git@example.com:me/a.git"],
    );
    move_away(&work, &world.sample.path().join("moved"));
    assert_eq!(world.ask(&root), [Commits]);
}

/// The same as with a clone, but the log does not say where the history is from.
#[test]
fn a_server_that_was_never_reached_has_nothing() {
    let cases: [Step; 3] = [
        ("pulled from a folder", |root| {
            git(root, &["init", "-q"]);
            git(root, &["remote", "add", "origin", "../../work"]);
            git(root, &["pull", "-q", "origin", "main"]);
        }),
        ("cloned from a folder, and the log is too old", |root| {
            git(root, &["clone", "-q", "../../work", "."]);
            git(root, &["reflog", "expire", "--expire=now", "--all"]);
        }),
        ("written by hand, without a log", |root| {
            git(root, &["init", "-q"]);
            git(root, &["remote", "add", "origin", ADDRESS]);
            let id = commit(root, "mine");
            let file = root.join(".git/refs/remotes/origin/main");
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            write(&file, &format!("{id}\n"));
        }),
    ];
    for (name, make) in cases {
        let world = World::new();
        let root = world.item().join("a");
        fs::create_dir(&root).unwrap();
        make(&root);
        git(&root, &["remote", "set-url", "origin", ADDRESS]);
        let work = world.sample.path().join("work");
        move_away(&work, &work.with_file_name("moved"));
        assert_eq!(world.ask(&root), [Commits], "{name}");
    }
}

#[test]
fn a_fetch_or_a_push_shows_that_the_server_has_it() {
    let world = World::new();
    let root = world.item().join("a");
    git(&world.item(), &["init", "-q", "a"]);
    git(&root, &["remote", "add", "origin", ADDRESS]);
    world.fetch(&root, &["origin"]);
    git(&root, &["checkout", "-q", "main"]);
    assert_eq!(world.ask(&root), []);
    // The logs say it as well.
    let fetched = root.join(".git/FETCH_HEAD");
    write(&fetched, "");
    assert_eq!(world.ask(&root), []);
    commit(&root, "fix");
    assert_eq!(world.ask(&root), [Commits]);
    world.git_online(&root, &["push", "-q", "origin", "main"]);
    assert_eq!(world.ask(&root), []);
    // The logs are gone, and nothing was fetched since.
    git(&root, &["reflog", "expire", "--expire=now", "--all"]);
    assert_eq!(world.ask(&root), [Commits]);
    world.fetch(&root, &["origin"]);
    assert_eq!(world.ask(&root), []);
}

/// What the user guide advises: it notes again what the server has.
#[test]
fn fetching_again_with_the_tags_clears_up_a_doubt() {
    let world = World::new();
    let root = world.clone("a", &[]);
    git(&root, &["gc", "-q"]);
    git(&root, &["reflog", "expire", "--expire=now", "--all"]);
    assert_eq!(world.ask(&root), [Commits]);
    world.fetch(&root, &["--tags", "origin"]);
    assert_eq!(world.ask(&root), []);
    commit(&root, "fix");
    assert_eq!(world.ask(&root), [Commits]);
}

/// Without a branch in `packed-refs`, only its time says that Git wrote it again.
#[test]
fn a_tag_that_was_packed_later_without_any_branch_is_found() {
    let world = World::new();
    let root = world.clone("a", &["--branch", "v1.0"]);
    assert_eq!(world.ask(&root), []);
    git(&root, &["worktree", "add", "-q", "--detach", "../b"]);
    let other = world.item().join("b");
    commit(&other, "mine");
    git(&other, &["tag", "mine"]);
    git(&root, &["worktree", "remove", "../b"]);
    git(&root, &["pack-refs", "--all"]);
    let packed = root.join(".git/packed-refs");
    assert!(
        !read(&packed)
            .unwrap()
            .windows(11)
            .any(|it| it == b"refs/heads/")
    );
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
    set_time(&packed, later);
    assert_eq!(world.ask(&root), [Commits]);
}

#[expect(clippy::disallowed_methods, reason = "dates a file that the test made")]
fn set_time(path: &Path, time: std::time::SystemTime) {
    fs::File::open(path).unwrap().set_modified(time).unwrap();
}

#[test]
fn a_tag_that_did_not_come_with_the_clone_is_found_after_it_was_packed() {
    let cases: [Step; 3] = [
        ("detached working tree, removed", |root| {
            git(root, &["worktree", "add", "-q", "--detach", "../b"]);
            commit(&root.join("../b"), "mine");
            git(&root.join("../b"), &["tag", "mine"]);
            git(root, &["worktree", "remove", "../b"]);
        }),
        ("working tree and branch, removed", |root| {
            git(root, &["worktree", "add", "-q", "-b", "release", "../b"]);
            commit(&root.join("../b"), "mine");
            git(&root.join("../b"), &["tag", "mine"]);
            git(root, &["worktree", "remove", "../b"]);
            git(root, &["branch", "-q", "-D", "release"]);
        }),
        ("fetched from a folder that is gone", |root| {
            let old = root.join("../../old");
            git(&root.join("../.."), &["init", "-q", "old"]);
            commit(&old, "mine");
            git(&old, &["tag", "mine"]);
            git(
                root,
                &["fetch", "-q", "../../old", "refs/tags/*:refs/tags/*"],
            );
            move_away(&old, &old.with_file_name("gone"));
        }),
    ];
    let mut missed = Vec::new();
    for (name, change) in cases {
        let world = World::new();
        let root = world.clone("a", &[]);
        change(&root);
        assert_eq!(world.ask(&root), [Commits], "{name}");
        // Git does this by itself from time to time.
        git(&root, &["gc", "-q"]);
        if world.ask(&root) != [Commits] {
            missed.push(name);
        }
    }
    assert_eq!(missed, [""; 0]);
}

#[test]
fn a_mirror_in_which_somebody_worked_holds_the_commits() {
    let world = World::new();
    let root = world.clone("a.git", &["--mirror"]);
    assert_eq!(world.ask(&root), []);
    // Its own log of what it fetched is no work.
    git(&root, &["config", "core.logAllRefUpdates", "true"]);
    let work = world.sample.path().join("work");
    commit(&work, "three");
    git(&work, &["push", "-q", &world.server, "main"]);
    world.fetch(&root, &["origin"]);
    assert!(root.join("logs/refs/heads/main").exists());
    assert_eq!(world.ask(&root), []);
    git(&root, &["worktree", "add", "-q", "-b", "fix", "../b"]);
    commit(&world.item().join("b"), "mine");
    assert_eq!(world.ask(&root), [Commits]);
}

/// Git keeps no log of such a clone. Only a fetch from the folder leaves its name.
#[test]
fn a_mirror_that_fetched_from_a_folder_is_no_copy_of_a_server() {
    let world = World::new();
    let work = world.sample.path().join("work");
    let clone = ["clone", "-q", "--mirror", work.to_str().unwrap(), "a.git"];
    git(&world.item(), &clone);
    let root = world.item().join("a.git");
    git(&root, &["remote", "update"]);
    git(&root, &["remote", "set-url", "origin", ADDRESS]);
    move_away(&work, &work.with_file_name("moved"));
    assert_eq!(world.ask(&root), [Commits]);
}

#[test]
fn a_source_with_a_part_of_the_history_has_only_that_part() {
    let mut missed = Vec::new();
    for option in ["--depth=1", "--filter=blob:none"] {
        let world = World::new();
        git(&world.item(), &["init", "-q", "mine"]);
        let mine = world.item().join("mine");
        git(&mine, &["config", "uploadpack.allowFilter", "true"]);
        for text in ["one", "two"] {
            write(&mine.join("notes"), text);
            git(&mine, &["add", "notes"]);
            commit(&mine, text);
        }
        let url = format!("file://{}", mine.display());
        git(
            world.sample.path(),
            &["clone", "-q", "--bare", option, &url, "backup.git"],
        );
        git(&mine, &["remote", "add", "backup", "../../backup.git"]);
        if world.ask(&mine) != [Commits] {
            missed.push(option);
        }
    }
    assert_eq!(missed, [""; 0]);
}
