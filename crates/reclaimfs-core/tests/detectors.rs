//! What the detectors find, what they leave alone, and whether the space they promise is what the
//! filesystem gives back. These are the exit criteria of phase 3 in `PLAN.md`.

#![expect(
    clippy::unwrap_used,
    reason = "clippy.toml exempts test functions, but not the helpers they call"
)]

mod common;
#[path = "detectors/samples.rs"]
mod samples;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::os::unix::fs::{MetadataExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;

use common::{Tree, du};
use reclaimfs_core::detect::{
    Analysis, AnalysisOptions, Finding, GitState, Places, Reclaimable, Risk, analyse, reclaimable,
};
use reclaimfs_core::plan::protection_of_place;
use reclaimfs_core::scan::{self, CancelToken, Scan, ScanOptions};
use samples::SAMPLES;

fn scan(tree: &Tree) -> Scan {
    let options = ScanOptions::default();
    scan::scan(tree.root(), &options, &CancelToken::default(), |_| {}).unwrap()
}

fn analysis(scan: &Scan) -> Analysis {
    let options = AnalysisOptions {
        // A repository around the home directory says nothing about what is in it. Otherwise it would
        // make a difference whether that of ReclaimFS, where the trees are, has uncommitted changes.
        places: Places {
            home: Some(scan.tree.root().path().join("home")),
            ..Places::default()
        },
        now: i64::MAX,
        ..AnalysisOptions::default()
    };
    analyse(scan, &options, &CancelToken::default()).unwrap()
}

/// The findings by path below the tree. The history of repositories is left out.
fn found(tree: &Tree, analysis: &Analysis) -> BTreeMap<String, (&'static str, Risk)> {
    let below = |finding: &Finding| {
        let path = finding.path.strip_prefix(tree.root()).unwrap();
        path.to_str().unwrap().to_owned()
    };
    analysis
        .findings
        .iter()
        .filter(|finding| finding.detector != "git-history")
        .map(|finding| (below(finding), (finding.detector, finding.risk)))
        .collect()
}

#[test]
fn no_place_that_is_protected_holds_what_is_rightly_offered() {
    let tree = Tree::new("places");
    let home = tree.root().join("home");
    let places = Places {
        cache: Some(home.join(".cache")),
        config: Some(home.join(".config")),
        data: Some(home.join(".local/share")),
        downloads: Some(home.join("Downloads")),
        home: Some(home),
        ..Places::default()
    };
    let refused: Vec<_> = SAMPLES
        .iter()
        .filter_map(|sample| {
            let reason = protection_of_place(&tree.root().join(sample.path), &places)?;
            Some((sample.path, reason))
        })
        .collect();
    assert_eq!(refused, []);
}

/// Runs the real Git in a directory of the tree, without the settings of whoever runs the tests.
fn git(tree: &Tree, directory: &str, arguments: &[&str]) {
    let output = Command::new("git")
        .current_dir(tree.root().join(directory))
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .args(["-c", "user.name=test", "-c", "user.email=test@localhost"])
        .args(["-c", "init.defaultBranch=main"])
        .args(arguments)
        .output()
        .unwrap();
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "git {arguments:?}: {errors}");
}

/// Makes the directory a repository in which everything is committed.
fn commit(tree: &Tree, directory: &str) {
    git(tree, directory, &["init", "-q"]);
    git(tree, directory, &["add", "--all"]);
    git(tree, directory, &["commit", "-q", "-m", "first"]);
}

/// Every file below a directory with its contents and the time it was changed.
fn contents(directory: &Path) -> BTreeMap<PathBuf, (i64, i64, Vec<u8>)> {
    let mut all = BTreeMap::new();
    let mut directories = vec![directory.to_path_buf()];
    while let Some(directory) = directories.pop() {
        for entry in fs::read_dir(directory).unwrap() {
            let path = entry.unwrap().path();
            let metadata = fs::symlink_metadata(&path).unwrap();
            let bytes = if metadata.is_dir() {
                directories.push(path.clone());
                Vec::new()
            } else {
                fs::read(&path).unwrap()
            };
            all.insert(path, (metadata.mtime(), metadata.mtime_nsec(), bytes));
        }
    }
    all
}

/// A tree with all samples.
fn samples() -> Tree {
    let tree = Tree::new("samples");
    let root = tree.root().to_str().unwrap();
    for (path, text) in SAMPLES.iter().flat_map(|sample| sample.files) {
        tree.text(path, &text.replace("{root}", root));
    }
    tree
}

#[test]
fn every_detector_finds_its_sample_and_nothing_else() {
    let tree = samples();
    let scan = scan(&tree);
    let expected: BTreeMap<_, _> = SAMPLES
        .iter()
        .map(|sample| (sample.path.to_owned(), (sample.detector, sample.risk)))
        .collect();
    assert_eq!(found(&tree, &analysis(&scan)), expected);
}

#[test]
fn what_a_person_put_next_to_the_work_of_a_tool_rules_out_low() {
    let mut missed = BTreeSet::new();
    for added in ["results.csv", "thesis/chapter-1.txt"] {
        let tree = samples();
        for sample in SAMPLES {
            tree.text(&format!("{}/{added}", sample.path), "a week of work");
        }
        let found = found(&tree, &analysis(&scan(&tree)));
        // Not to recognise it any more is fine as well.
        let low = SAMPLES.iter().filter(|sample| {
            found
                .get(sample.path)
                .is_some_and(|(_, risk)| *risk == Risk::Low)
        });
        missed.extend(low.map(|sample| sample.detector));
    }
    assert_eq!(missed, BTreeSet::new());
}

#[test]
fn directories_that_only_look_like_the_work_of_a_tool_are_left_alone() {
    let tree = Tree::new("decoys");
    for (path, text) in [
        // Tracked by Git, although it has everything that identifies the output of a build.
        (
            "tracked/package.json",
            r#"{"scripts": {"build": "react-scripts build"}}"#,
        ),
        ("tracked/package-lock.json", "{}"),
        ("tracked/build/asset-manifest.json", "{}"),
        ("tracked/build/index.html", "<!doctype html>"),
        ("tracked/build/static/js/main.0a1b2c3d.js", "0"),
        // The names alone.
        ("archery/target/arrow.svg", "<svg/>"),
        ("travel/venv/notes.md", "# Bergen\n"),
        ("travel/.venv/notes.md", "# Oslo\n"),
        ("recipes/node_modules/soup.md", "# Soup\n"),
        ("recipes/.next/monday.md", "# Next week\n"),
        ("carpentry/build/table.md", "# A table\n"),
        ("carpentry/vendor/prices.csv", "oak,12\n"),
        // Next to a manifest, but written by hand.
        (
            "homepage/package.json",
            r#"{"scripts": {"build": "vite build"}}"#,
        ),
        ("homepage/dist/index.html", "<!doctype html>"),
        ("homepage/dist/style.css", "body {}"),
        ("homepage/build/deploy.sh", "#!/bin/sh\n"),
        ("homepage/out/draft.html", "<p>"),
        ("desktop/build.gradle.kts", "plugins { java }\n"),
        ("desktop/build/icon.png", "0"),
        ("desktop/build/scripts/release.gradle", "\n"),
        ("tool/Cargo.toml", "[package]\n"),
        ("tool/target/plan.md", "# Target for this year\n"),
        ("service/pom.xml", "<project/>"),
        ("service/target/plan.md", "# Target for this year\n"),
        ("phone/pubspec.yaml", "name: phone\n"),
        ("phone/build/notes.md", "# Build notes\n"),
        // `cmake .` was run in the source, so this directory is the source.
        ("engine/CMakeLists.txt", "project(engine)\n"),
        (
            "engine/CMakeCache.txt",
            "CMAKE_HOME_DIRECTORY:INTERNAL={root}/engine\n",
        ),
        ("engine/CMakeFiles/cmake.check_cache", "# generated\n"),
        // The mark of a cache with other contents.
        ("sketches/CACHEDIR.TAG", "just a note\n"),
        // In an installed package, and in the extension of an editor.
        (
            "installed/node_modules/.package-lock.json",
            r#"{"packages": {"node_modules/native": {}}}"#,
        ),
        ("installed/package.json", "{}"),
        ("installed/package-lock.json", "{}"),
        ("installed/node_modules/native/Cargo.toml", "[package]\n"),
        (
            "installed/node_modules/native/target/.rustc_info.json",
            "{}",
        ),
        ("home/.editor/extensions/lint/package.json", "{}"),
        ("home/.editor/extensions/lint/package-lock.json", "{}"),
        (
            "home/.editor/extensions/lint/node_modules/.package-lock.json",
            "{}",
        ),
    ] {
        tree.text(path, &text.replace("{root}", tree.root().to_str().unwrap()));
    }
    commit(&tree, "tracked");
    let found = found(&tree, &analysis(&scan(&tree)));
    // This one belongs to the last example. Nothing in it may be listed a second time.
    let expected = BTreeMap::from([(
        "installed/node_modules".to_owned(),
        ("node-modules", Risk::Low),
    )]);
    assert_eq!(found, expected);
}

#[test]
fn a_home_directory_in_git_protects_only_what_it_tracks() {
    let tree = Tree::new("home-in-git");
    for (path, text) in [
        (".gitconfig", "[user]\n"),
        (
            "scripts/package.json",
            r#"{"scripts": {"build": "react-scripts build"}}"#,
        ),
        ("scripts/package-lock.json", "{}"),
        ("scripts/build/asset-manifest.json", "{}"),
        ("scripts/build/static/js/main.0a1b2c3d.js", "0"),
    ] {
        tree.text(&format!("home/{path}"), text);
    }
    commit(&tree, "home");
    // Not committed: a file of the user, a project without a repository, a cache and an extension.
    for (path, text) in [
        ("draft.md", "# Draft\n"),
        ("code/web-app/package.json", "{}"),
        ("code/web-app/package-lock.json", "{}"),
        ("code/web-app/node_modules/.package-lock.json", "{}"),
        (".npm/_cacache/content-v2/a", "0"),
        (".npm/_cacache/index-v5/a", "0"),
        (".editor/extensions/lint/package.json", "{}"),
        (
            ".editor/extensions/lint/node_modules/.package-lock.json",
            "{}",
        ),
    ] {
        tree.text(&format!("home/{path}"), text);
    }
    let analysis = analysis(&scan(&tree));
    let expected = [
        ("home/.npm/_cacache", ("npm-cache", Risk::Low)),
        (
            "home/code/web-app/node_modules",
            ("node-modules", Risk::Low),
        ),
    ];
    let expected = expected.map(|(path, found)| (path.to_owned(), found));
    assert_eq!(found(&tree, &analysis), expected.into());
    // `scripts` has a manifest. The home directory has a repository, but is no project.
    let mut projects: Vec<_> = analysis
        .projects
        .iter()
        .map(|project| (project.name.to_str().unwrap(), project.git.clone()))
        .collect();
    projects.sort_by_key(|(name, _)| *name);
    assert_eq!(projects, [("scripts", None), ("web-app", None)]);
}

/// A repository with packages, build output and a file that is not committed yet, unless `committed`.
fn repository(committed: bool) -> Tree {
    let tree = Tree::new("repository");
    for sample in &SAMPLES[..3] {
        for (path, text) in sample.files {
            tree.text(path, text);
        }
    }
    tree.text("web-app/api/Cargo.toml", "[package]\n");
    tree.text("web-app/api/Cargo.lock", "version = 4\n");
    tree.text("web-app/api/target/.rustc_info.json", "{}");
    tree.text("web-app/.gitignore", "node_modules/\n.next/\ntarget/\n");
    tree.text("web-app/src/index.ts", "0;\n");
    commit(&tree, "web-app");
    if !committed {
        tree.text("web-app/src/new.ts", "1;\n");
    }
    tree
}

#[test]
fn everything_in_a_repository_with_uncommitted_changes_is_protected() {
    let paths = [
        "web-app/.next",
        "web-app/api/target",
        "web-app/node_modules",
    ];
    for (committed, state, risk) in [
        (true, GitState::Clean, Risk::Low),
        (false, GitState::Changed { count: 1 }, Risk::Protected),
    ] {
        let tree = repository(committed);
        let analysis = analysis(&scan(&tree));
        let found = found(&tree, &analysis);
        let inside = |path: &&str| found.get(*path).map(|&(_, risk)| risk);
        let risks: Vec<_> = paths.iter().map(inside).collect();
        assert_eq!(risks, [Some(risk); 3], "{found:?}");
        // The project next to it has nothing to do with it.
        assert_eq!(found["site/node_modules"].1, Risk::Low);
        let project = analysis
            .projects
            .iter()
            .find(|project| project.path.ends_with("web-app"));
        assert_eq!(project.unwrap().git, Some(state));
    }
}

#[test]
fn asking_git_changes_nothing_in_the_repository() {
    let tree = repository(true);
    let history = tree.root().join("web-app/.git");
    // The index is out of date now, and Git would like to refresh it.
    let file = tree.root().join("web-app/src/index.ts");
    let mut touch = Command::new("touch");
    let touched = touch.args(["-d", "2020-01-01"]).arg(file).status();
    assert!(touched.unwrap().success());

    let before = contents(&history);
    let analysis = analysis(&scan(&tree));
    assert_eq!(contents(&history), before);
    let states: Vec<_> = analysis
        .projects
        .iter()
        .map(|project| &project.git)
        .collect();
    assert!(states.contains(&&Some(GitState::Clean)), "{states:?}");
}

/// Two projects whose packages are links to the files in one store, as pnpm makes them, and build
/// output that is linked inside itself.
fn linked_projects() -> Tree {
    let tree = Tree::new("linked");
    tree.directory("store/files/00");
    for (file, length) in [
        ("shared", 300_000),
        ("only-one", 200_000),
        ("copied", 100_000),
    ] {
        tree.file(format!("store/files/00/{file}"), length);
    }
    for project in ["site", "blog"] {
        let packages = format!("{project}/node_modules/.pnpm/left-pad@1.3.0/node_modules/left-pad");
        tree.directory(&packages);
        tree.text(
            &format!("{project}/package.json"),
            r#"{"dependencies": {}}"#,
        );
        tree.text(
            &format!("{project}/pnpm-lock.yaml"),
            "lockfileVersion: '9.0'\n",
        );
        tree.text(
            &format!("{project}/node_modules/.modules.yaml"),
            "layoutVersion: 5\n",
        );
        tree.hard_link("store/files/00/shared", format!("{packages}/index.js"));
        tree.file(format!("{packages}/copied.js"), 100_000);
    }
    // The store no longer has this one, so the last project that uses it holds the only link.
    tree.hard_link(
        "store/files/00/only-one",
        "blog/node_modules/.pnpm/only-one.js",
    );
    tree.text("cli-tool/Cargo.toml", "[package]\n");
    tree.text("cli-tool/Cargo.lock", "version = 4\n");
    tree.text("cli-tool/target/.rustc_info.json", "{}");
    tree.directory("cli-tool/target/debug/deps");
    tree.file("cli-tool/target/debug/deps/tool-1a2b", 400_000);
    tree.hard_link(
        "cli-tool/target/debug/deps/tool-1a2b",
        "cli-tool/target/debug/tool",
    );
    tree
}

/// ext4 is the one filesystem of the tests on which no two files share a block.
fn is_ext4(path: &Path) -> bool {
    rustix::fs::statfs(path).unwrap().f_type == 0xef53
}

/// What `du` reports less after these directories of the tree are gone.
#[expect(
    clippy::disallowed_methods,
    reason = "removes directories that this test created"
)]
fn freed(tree: &Tree, directories: &[&Path]) -> u64 {
    let before = du(tree.root(), false).allocated_bytes;
    for directory in directories {
        assert!(directory.starts_with(tree.root()));
        fs::remove_dir_all(directory).unwrap();
    }
    before - du(tree.root(), false).allocated_bytes
}

#[test]
fn the_filesystem_gives_back_what_was_predicted() {
    let names = ["blog/node_modules", "cli-tool/target", "site/node_modules"];
    // Every selection of the three, from each one alone to all of them together.
    for selection in 1..1 << names.len() {
        let tree = linked_projects();
        let scan = scan(&tree);
        let analysis = analysis(&scan);
        assert_eq!(
            found(&tree, &analysis).into_keys().collect::<Vec<_>>(),
            names
        );
        let selected: Vec<&Finding> = (0..)
            .zip(names)
            .filter(|(position, _)| selection & (1 << position) != 0)
            .map(|(_, name)| {
                let mut findings = analysis.findings.iter();
                findings
                    .find(|finding| finding.path.ends_with(name))
                    .unwrap()
            })
            .collect();
        let together = reclaimable(&scan, selected.iter().map(|finding| finding.id));
        // Where files can share blocks, the sizes are upper limits, and nothing says what the packages of
        // pnpm give back.
        if let [finding] = &selected[..]
            && (is_ext4(tree.root()) || finding.reclaimable != Reclaimable::Unknown)
        {
            assert_eq!(finding.reclaimable, together);
        }
        assert_eq!(
            matches!(together, Reclaimable::Exact(_)),
            is_ext4(tree.root()),
            "{together:?}"
        );
        if selected.len() == names.len() {
            assert_eq!(analysis.low_risk, together);
        }
        let paths: Vec<_> = selected
            .iter()
            .map(|finding| finding.path.as_path())
            .collect();
        assert_eq!(together.bytes(), Some(freed(&tree, &paths)), "{paths:?}");
    }
}

#[test]
fn the_categories_add_up_to_what_was_scanned() {
    for tree in [samples(), linked_projects(), repository(false)] {
        let scan = scan(&tree);
        let analysis = analysis(&scan);
        let sum: u64 = analysis
            .categories
            .iter()
            .map(|category| category.allocated_bytes)
            .sum();
        assert_eq!(sum, scan.tree.root().allocated_bytes());
        assert_eq!(sum, du(tree.root(), false).allocated_bytes);
    }
}

#[test]
fn an_environment_whose_python_is_gone_is_broken() {
    let tree = Tree::new("broken");
    for sample in SAMPLES
        .iter()
        .filter(|sample| sample.path == "ml-lab/.venv")
    {
        for (path, text) in sample.files {
            tree.text(path, text);
        }
    }
    symlink(
        "/usr/bin/python-that-is-gone",
        tree.root().join("ml-lab/.venv/bin/python"),
    )
    .unwrap();
    let analysis = analysis(&scan(&tree));
    let kinds: Vec<_> = analysis.findings[0]
        .issues
        .iter()
        .map(|issue| issue.kind)
        .collect();
    assert_eq!(kinds, [reclaimfs_core::detect::IssueKind::Broken]);
}
