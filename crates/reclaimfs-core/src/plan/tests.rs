use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

use super::*;
use crate::detect::testing::Sample;
use crate::detect::{Places, analyse};
use crate::duplicates::{SearchOptions, find};
use crate::scan::{CancelToken, ScanOptions};

fn web_app() -> Sample {
    Sample::new(&[
        ("web-app/package.json", "{}"),
        ("web-app/package-lock.json", "{}"),
        ("web-app/node_modules/.package-lock.json", "{}"),
        ("web-app/node_modules/a/index.js", "0"),
    ])
}

#[test]
fn what_was_found_gets_into_the_plan_and_what_was_not_stays() {
    let sample = web_app();
    let scan = sample.scan();
    let options = AnalysisOptions {
        places: Places {
            home: Some(sample.path().join("home")),
            ..Places::default()
        },
        ..AnalysisOptions::default()
    };
    let analysis = analyse(&scan, &options, &CancelToken::default()).unwrap();
    let id = |path: &str| scan.tree.find(&sample.path().join(path)).unwrap().id();
    let choices = [
        Choice::Finding(id("web-app/node_modules")),
        Choice::Finding(id("web-app")),
        // Picked twice.
        Choice::Finding(id("web-app/node_modules")),
    ];
    let plan = propose(&scan, &analysis, None, &choices, &options);
    let paths: Vec<&Path> = plan
        .items()
        .iter()
        .map(|item| item.path.as_path())
        .collect();
    assert_eq!(paths, [sample.path().join("web-app/node_modules")]);
    assert_eq!(plan.left_out().len(), 1);
    assert_eq!(plan.left_out()[0].path, sample.path().join("web-app"));
    assert_eq!(plan.reclaimable(), plan.items()[0].reclaimable);
}

/// Longer than the header of a database, and different for every letter.
fn content(letter: char) -> String {
    letter.to_string().repeat(70_000)
}

/// Files with the same content, each long enough to be compared.
fn twins(paths: &[&str]) -> Sample {
    let same = content('a');
    let files: Vec<_> = paths.iter().map(|&path| (path, same.as_str())).collect();
    Sample::new(&files)
}

fn options_of(sample: &Sample) -> AnalysisOptions {
    AnalysisOptions {
        places: Places {
            home: Some(sample.path().join("home")),
            ..Places::default()
        },
        ..AnalysisOptions::default()
    }
}

/// A scan of a sample, with what was found in it.
struct Looked<'a> {
    sample: &'a Sample,
    options: AnalysisOptions,
    scan: Scan,
    analysis: Analysis,
    duplicates: Duplicates,
}

impl<'a> Looked<'a> {
    fn at(sample: &'a Sample) -> Self {
        Self::with(sample, options_of(sample))
    }

    fn with(sample: &'a Sample, options: AnalysisOptions) -> Self {
        let scan = sample.scan();
        let analysis = analyse(&scan, &options, &CancelToken::default()).unwrap();
        let duplicates = Self::search(&scan, &analysis.managed);
        Self {
            sample,
            options,
            scan,
            analysis,
            duplicates,
        }
    }

    fn search(scan: &Scan, managed: &[NodeId]) -> Duplicates {
        let search = SearchOptions {
            min_bytes: 0,
            threads: None,
            now: i64::MAX,
        };
        let cancel = CancelToken::default();
        find(scan, managed, &search, None, &cancel, |_| {}).unwrap()
    }

    fn id(&self, path: &str) -> NodeId {
        let path = self.sample.path().join(path);
        self.scan.tree.find(&path).unwrap().id()
    }

    fn propose(&self, choices: &[Choice]) -> Plan {
        let duplicates = Some(&self.duplicates);
        propose(
            &self.scan,
            &self.analysis,
            duplicates,
            choices,
            &self.options,
        )
    }

    fn copies(&self, paths: &[&str]) -> Plan {
        let choices: Vec<_> = paths.iter().map(|p| Choice::Copy(self.id(p))).collect();
        self.propose(&choices)
    }

    fn inside(&self, path: &Path) -> String {
        let path = path.strip_prefix(self.sample.path()).unwrap();
        path.to_str().unwrap().to_owned()
    }

    /// The items, in the order of their paths.
    fn items(&self, plan: &Plan) -> Vec<String> {
        let mut all: Vec<_> = plan.items().iter().map(|i| self.inside(&i.path)).collect();
        all.sort();
        all
    }

    /// What stays and why, in the order of the paths.
    fn left(&self, plan: &Plan) -> Vec<(String, String)> {
        let mut all: Vec<_> = plan
            .left_out()
            .iter()
            .map(|l| (self.inside(&l.path), l.reasons.join(" ")))
            .collect();
        all.sort();
        all
    }

    /// Asserts that nothing of `path` got in, and that the reason says `why`.
    fn refuses(&self, path: &str, why: &str) {
        let plan = self.copies(&[path]);
        assert_eq!(self.items(&plan), Vec::<String>::new(), "{path}");
        let left = self.left(&plan);
        let reason = &left.iter().find(|(p, _)| p == path).unwrap().1;
        assert!(reason.contains(why), "{path}: {reason}");
    }

    fn offers(&self, path: &str) {
        let plan = self.copies(&[path]);
        assert_eq!(self.items(&plan), [path], "{:?}", self.left(&plan));
    }
}

fn stays(plan: &Plan) -> &Path {
    let Subject::Copy { stays } = &plan.items()[0].subject else {
        panic!("{:?}", plan.items());
    };
    stays
}

#[test]
fn a_picked_copy_gets_in_and_says_which_file_stays() {
    let sample = twins(&["a/report.pdf", "b/model.gguf", "c/disk.iso"]);
    let looked = Looked::at(&sample);
    let plan = looked.copies(&["b/model.gguf"]);
    assert_eq!(looked.items(&plan), ["b/model.gguf"]);
    let item = &plan.items()[0];
    assert_eq!(item.risk, Risk::Review);
    assert_eq!(item.reasons, ["Only you know which copy you need."]);
    assert_eq!(stays(&plan), sample.path().join("a/report.pdf"));
    assert!(item.evidence[0].contains("a/report.pdf has the same content"));
    assert_eq!(item.reclaimable, Reclaimable::Exact(item.allocated_bytes));
    assert_eq!(plan.reclaimable(), item.reclaimable);
    looked.offers("c/disk.iso");
}

#[test]
fn a_file_without_a_known_copy_stays() {
    let sample = twins(&["a/one", "b/two"]);
    sample.add("c/alone", &content('z'));
    let looked = Looked::at(&sample);
    looked.refuses("c/alone", "No other file");

    let choices = [Choice::Copy(looked.id("a/one"))];
    let plan = propose(
        &looked.scan,
        &looked.analysis,
        None,
        &choices,
        &looked.options,
    );
    assert_eq!(plan.items(), []);
    assert!(looked.left(&plan)[0].1.contains("were not compared"));
}

#[test]
fn one_copy_of_a_group_always_stays() {
    let sample = twins(&["a/one", "b/two", "c/three"]);
    let looked = Looked::at(&sample);
    let plan = looked.copies(&["a/one", "b/two", "c/three"]);
    assert_eq!(plan.items(), []);
    assert_eq!(plan.left_out().len(), 3);
    assert!(
        looked.left(&plan)[0]
            .1
            .contains("All files with this content")
    );
    assert_eq!(plan.reclaimable(), Reclaimable::Exact(0));

    let plan = looked.copies(&["a/one", "c/three"]);
    assert_eq!(looked.items(&plan), ["a/one", "c/three"]);
    assert_eq!(stays(&plan), sample.path().join("b/two"));
    let each = plan.items()[0].allocated_bytes;
    assert_eq!(plan.reclaimable(), Reclaimable::Exact(2 * each));
}

#[test]
fn a_copy_that_cannot_be_read_any_more_does_not_count_as_staying() {
    let sample = twins(&["a/one", "b/two"]);
    let looked = Looked::at(&sample);
    set_mode(&sample.path().join("b/two"), 0o000);
    looked.refuses("a/one", "can no longer be read");
    set_mode(&sample.path().join("b/two"), 0o600);
    looked.offers("a/one");
}

#[test]
fn a_copy_that_changed_since_the_scan_does_not_count_as_staying() {
    let sample = twins(&["a/one", "b/two"]);
    let looked = Looked::at(&sample);
    move_away(&sample.path().join("b/two"), &sample.path().join("b/old"));
    sample.add("b/two", "other");
    looked.refuses("a/one", "can no longer be read");
}

#[test]
fn a_copy_in_the_trash_does_not_count_as_staying() {
    let sample = twins(&["a/one", "b/.Trash-1000/two"]);
    let mut looked = Looked::at(&sample);
    // A search that looked into every folder.
    looked.duplicates = Looked::search(&looked.scan, &[]);
    looked.refuses("a/one", "in the trash");
}

#[test]
fn a_name_outside_of_the_scan_keeps_a_file() {
    let sample = twins(&["data/a/one", "data/b/two", "data/c/three"]);
    link(&sample, "data/a/one", "elsewhere");
    let scan = sample.scan_below("data");
    let options = options_of(&sample);
    let analysis = analyse(&scan, &options, &CancelToken::default()).unwrap();
    let duplicates = Looked::search(&scan, &analysis.managed);
    let looked = Looked {
        sample: &sample,
        options,
        scan,
        analysis,
        duplicates,
    };
    looked.refuses("data/a/one", "a name outside of the scanned folder");
    looked.offers("data/b/two");
}

#[test]
fn a_file_goes_under_all_of_its_names_and_its_space_counts_once() {
    let sample = twins(&["a/one", "b/two"]);
    link(&sample, "a/one", "a/again");
    let looked = Looked::at(&sample);
    // Picking the second name is picking the file.
    let plan = looked.copies(&["a/one"]);
    assert_eq!(looked.items(&plan), ["a/again", "a/one"]);
    let sizes: Vec<_> = plan.items().iter().map(|i| i.allocated_bytes).collect();
    let size = sizes.iter().sum();
    assert_eq!(sizes.iter().filter(|&&bytes| bytes > 0).count(), 1);
    assert_eq!(plan.reclaimable(), Reclaimable::Exact(size));
    for item in plan.items() {
        assert_eq!(item.reclaimable, Reclaimable::Exact(0));
    }
    let both = looked.copies(&["a/one", "a/again"]);
    assert_eq!(both, plan);
}

#[test]
fn all_names_of_a_file_stay_if_one_of_them_has_to() {
    let sample = twins(&["a/one", "b/two"]);
    link(&sample, "a/one", "a/server.pem");
    let looked = Looked::at(&sample);
    let plan = looked.copies(&["a/one"]);
    assert_eq!(plan.items(), []);
    let left = looked.left(&plan);
    assert!(left[0].0 == "a/one" && left[0].1.contains("other name"));
    assert!(left[1].0 == "a/server.pem" && left[1].1.contains("key"));
}

#[test]
fn a_file_that_programs_find_by_its_path_stays() {
    let database = format!("SQLite format 3\0{}", content('s'));
    let refused = [
        ("app.sqlite", "database"),
        ("app.db-wal", "database"),
        ("Server.KEY", "key or secrets"),
        ("id_ed25519", "key or secrets"),
        (".env.local", "key or secrets"),
        ("disk.qcow2", "virtual machine"),
        ("disk.IMG", "virtual machine"),
        ("pg/base/1234", "folder of a database"),
        ("restic/data/ab/abcd", "part of a backup"),
        ("borg/data/0/1", "part of a backup"),
        ("kopia/p/abc.f", "part of a backup"),
    ];
    let offered = [
        "notes.txt",
        "env.md",
        ".env.example",
        "img",
        "disk.iso",
        "web-app/data/one",
    ];
    let sample = twins(&["spare"]);
    for (path, _) in refused {
        sample.add(path, &content('a'));
    }
    for path in offered {
        sample.add(path, &content('a'));
    }
    sample.add("pg/PG_VERSION", "17");
    for file in ["config", "index/a", "keys/a", "snapshots/a"] {
        sample.add(&format!("restic/{file}"), "0");
    }
    sample.add("borg/config", "[repository]");
    sample.add("borg/README", "This is a Borg Backup repository.\n");
    sample.add("kopia/kopia.repository.f", "{}");
    // Looks a little like one.
    sample.add("web-app/config", "0");
    sample.add("web-app/README", "This is a small app.");
    sample.add("data.bin", &database);
    sample.add("data.copy", &database);
    let mut looked = Looked::at(&sample);
    // Also where the search did not leave a folder out.
    looked.duplicates = Looked::search(&looked.scan, &[]);
    for (path, why) in refused {
        looked.refuses(path, why);
    }
    looked.refuses("data.bin", "It is a database");
    for path in offered {
        looked.offers(path);
    }
}

#[test]
fn a_database_that_starts_above_the_scanned_folder_counts() {
    let same = content('a');
    let sample = Sample::new(&[
        ("pg/PG_VERSION", "17"),
        ("pg/base/one", &same),
        ("pg/base/two", &same),
    ]);
    let options = options_of(&sample);
    let scan = sample.scan_below("pg/base");
    let analysis = analyse(&scan, &options, &CancelToken::default()).unwrap();
    let duplicates = Looked::search(&scan, &[]);
    let one = scan.tree.find(&sample.path().join("pg/base/one")).unwrap();
    let choices = [Choice::Copy(one.id())];
    let plan = propose(&scan, &analysis, Some(&duplicates), &choices, &options);
    assert_eq!(plan.items(), []);
    let reasons = plan.left_out()[0].reasons.join(" ");
    assert!(reasons.contains("folder of a database"), "{reasons}");
}

#[test]
fn a_copy_in_a_folder_of_a_program_stays() {
    let sample = twins(&["a/one", ".tool/two"]);
    let mut looked = Looked::at(&sample);
    looked.duplicates = Looked::search(&looked.scan, &[]);
    looked.refuses(".tool/two", "belongs to a program");
    looked.offers("a/one");
}

#[test]
fn a_copy_in_a_folder_to_keep_stays_and_is_the_one_to_compare_with() {
    let sample = twins(&["a/one", "b/two", "kept/three"]);
    let mut options = options_of(&sample);
    options.keep = vec![sample.path().join("kept")];
    let looked = Looked::with(&sample, options);
    looked.refuses("kept/three", "chose to keep");
    let plan = looked.copies(&["a/one"]);
    assert_eq!(stays(&plan), sample.path().join("kept/three"));
}

#[test]
fn a_copy_in_a_protected_place_stays() {
    let sample = twins(&["a/one", "b/two"]);
    let mut options = options_of(&sample);
    options.places.downloads = Some(sample.path().join("a/one"));
    let looked = Looked::with(&sample, options);
    looked.refuses("a/one", "keep your things");
    looked.offers("b/two");
}

#[test]
fn an_extra_copy_of_a_document_may_go() {
    let sample = twins(&["Documents/thesis.odt", "b/thesis.odt"]);
    let mut options = options_of(&sample);
    options.places.documents = vec![sample.path().join("Documents")];
    Looked::with(&sample, options).offers("Documents/thesis.odt");
}

#[test]
fn git_decides_for_a_copy_in_a_repository() {
    let same = content('a');
    let sample = twins(&["spare"]);
    for (path, contents) in [
        ("clean/.gitignore", "ignored\n"),
        ("clean/tracked", &same),
        ("clean/ignored", &same),
        ("dirty/.gitignore", "ignored\n"),
        ("dirty/ignored", &same),
        ("broken/.git/HEAD", "nothing"),
        ("broken/file", &same),
    ] {
        sample.add(path, contents);
    }
    repository(&sample, "clean");
    repository(&sample, "dirty");
    sample.add("dirty/draft", "unsaved");
    let looked = Looked::at(&sample);
    looked.offers("clean/ignored");
    looked.refuses("clean/tracked", "Git tracks it.");
    looked.refuses("dirty/ignored", "has an uncommitted change");
    looked.refuses("broken/file", "Git could not be asked");
}

#[test]
fn a_repository_around_the_home_directory_counts_only_for_what_it_tracks() {
    let same = content('a');
    let sample = Sample::new(&[("tracked", &same), ("loose", &same), ("other", &same)]);
    git(sample.path(), &["init", "-q"]);
    git(sample.path(), &["add", "tracked"]);
    git(sample.path(), &["commit", "-q", "-m", "start"]);
    let mut options = options_of(&sample);
    options.places.home = Some(sample.path().to_path_buf());
    let looked = Looked::with(&sample, options);
    looked.offers("loose");
    looked.refuses("tracked", "Git tracks it.");
}

/// Picks copies and the folder `web-app/node_modules` together.
fn with_modules(looked: &Looked<'_>, copies: &[&str]) -> Plan {
    let mut choices = vec![Choice::Finding(looked.id("web-app/node_modules"))];
    choices.extend(copies.iter().map(|path| Choice::Copy(looked.id(path))));
    looked.propose(&choices)
}

fn web_app_with_a_copy() -> Sample {
    let same = content('a');
    let sample = web_app();
    sample.add("web-app/node_modules/a/blob", &same);
    sample.add("notes/blob", &same);
    sample.add("more/blob", &same);
    sample
}

#[test]
fn what_lies_in_a_picked_folder_is_not_picked_twice() {
    let sample = web_app_with_a_copy();
    let mut looked = Looked::at(&sample);
    looked.duplicates = Looked::search(&looked.scan, &[]);
    let plan = with_modules(&looked, &["web-app/node_modules/a/blob"]);
    assert_eq!(looked.items(&plan), ["web-app/node_modules"]);
    assert!(looked.left(&plan)[0].1.contains("goes with it"));
    assert_eq!(plan.reclaimable(), plan.items()[0].reclaimable);
}

#[test]
fn a_copy_that_goes_with_a_folder_does_not_count_as_staying() {
    let sample = web_app_with_a_copy();
    let mut looked = Looked::at(&sample);
    looked.duplicates = Looked::search(&looked.scan, &[]);
    let plan = with_modules(&looked, &["notes/blob"]);
    // The third file stays, outside of the folder.
    assert_eq!(looked.items(&plan), ["notes/blob", "web-app/node_modules"]);
    let Subject::Copy { stays } = &plan.items()[1].subject else {
        panic!("{plan:?}");
    };
    assert_eq!(stays, &sample.path().join("more/blob"));

    let plan = with_modules(&looked, &["notes/blob", "more/blob"]);
    assert_eq!(looked.items(&plan), ["web-app/node_modules"]);
    assert!(
        looked.left(&plan)[0]
            .1
            .contains("go with what else you picked")
    );
}

#[test]
fn a_finding_in_another_picked_finding_goes_with_it() {
    let sample = web_app();
    let looked = Looked::at(&sample);
    let mut analysis = looked.analysis.clone();
    let mut inner = analysis.findings[0].clone();
    inner.id = looked.id("web-app/node_modules/a");
    inner.path = sample.path().join("web-app/node_modules/a");
    analysis.findings.push(inner.clone());
    let outer = Choice::Finding(looked.id("web-app/node_modules"));
    let choices = [Choice::Finding(inner.id), outer];
    let plan = propose(&looked.scan, &analysis, None, &choices, &looked.options);
    assert_eq!(looked.items(&plan), ["web-app/node_modules"]);
    assert_eq!(plan.left_out()[0].path, inner.path);
    assert_eq!(plan.reclaimable(), plan.items()[0].reclaimable);
}

/// Btrfs may compress a file or share its blocks, so what the sizes say is the most that comes back.
#[test]
fn the_amounts_of_a_plan_are_upper_limits_where_the_sizes_do_not_tell() {
    let sample = web_app_with_a_copy();
    let mut looked = Looked::at(&sample);
    looked.scan.file_system = Some("btrfs".to_owned());
    looked.analysis = analyse(&looked.scan, &looked.options, &CancelToken::default()).unwrap();
    let plan = with_modules(&looked, &["more/blob"]);
    assert_eq!(plan.items().len(), 2, "{:?}", plan.left_out());
    let [modules, copy] = plan.items() else {
        panic!("{plan:?}")
    };
    assert_eq!(
        modules.reclaimable,
        Reclaimable::AtMost(modules.allocated_bytes)
    );
    let both = modules.allocated_bytes + copy.allocated_bytes;
    assert_eq!(plan.reclaimable(), Reclaimable::AtMost(both));
    assert_eq!(
        looked.analysis.reclaimable,
        Reclaimable::AtMost(modules.allocated_bytes)
    );
}

/// The plan for these choices and the check of it, made now.
fn planned(looked: &Looked<'_>, choices: &[Choice]) -> (Plan, impl Fn(&Plan) -> Recheck) {
    let plan = looked.propose(choices);
    assert!(!plan.items().is_empty(), "{:?}", plan.left_out());
    let options = looked.options.clone();
    let check = move |plan: &Plan| {
        let cancel = CancelToken::default();
        Recheck::new(plan, &ScanOptions::default(), &options, &cancel).unwrap()
    };
    (plan, check)
}

#[test]
fn a_change_in_the_repository_is_seen_right_before_the_removal() {
    let sample = web_app();
    sample.add("web-app/.gitignore", "node_modules\n");
    repository(&sample, "web-app");
    let looked = Looked::at(&sample);
    let choices = [Choice::Finding(looked.id("web-app/node_modules"))];
    let (plan, check) = planned(&looked, &choices);
    let recheck = check(&plan);
    assert_eq!(recheck.objections(&plan.items()[0]), Vec::<String>::new());

    sample.add("web-app/draft.js", "unsaved");
    std::thread::sleep(std::time::Duration::from_millis(3100));
    let objections = recheck.objections(&plan.items()[0]);
    assert_eq!(
        objections,
        ["The repository around it has an uncommitted change."]
    );
}

#[test]
fn what_a_tool_made_is_no_change_even_if_git_does_not_ignore_it() {
    let sample = web_app();
    git(&sample.path().join("web-app"), &["init", "-q"]);
    git(
        &sample.path().join("web-app"),
        &["add", "package.json", "package-lock.json"],
    );
    git(
        &sample.path().join("web-app"),
        &["commit", "-q", "-m", "start"],
    );
    let looked = Looked::at(&sample);
    let choices = [Choice::Finding(looked.id("web-app/node_modules"))];
    let (plan, check) = planned(&looked, &choices);
    assert_eq!(
        check(&plan).objections(&plan.items()[0]),
        Vec::<String>::new()
    );

    git(
        &sample.path().join("web-app"),
        &["add", "-f", "node_modules"],
    );
    git(
        &sample.path().join("web-app"),
        &["commit", "-q", "-m", "keep"],
    );
    let objections = check(&plan).objections(&plan.items()[0]);
    assert!(
        objections.contains(&"Git tracks files in it.".to_owned()),
        "{objections:?}"
    );
}

#[test]
fn a_change_in_a_repository_inside_an_item_speaks_against_it() {
    let sample = web_app();
    sample.add("web-app/node_modules/b/readme", "text");
    repository(&sample, "web-app/node_modules/b");
    // As if it had been pushed to a server. Without that it is the only copy, which speaks against it too.
    let package = sample.path().join("web-app/node_modules/b");
    git(
        &package,
        &["remote", "add", "origin", "https://example.com/b.git"],
    );
    let pushed = ["update-ref", "-m", "update by push"];
    let tracking = ["refs/remotes/origin/main", "HEAD"];
    git(&package, &[&pushed[..], &tracking[..]].concat());
    let looked = Looked::at(&sample);
    let choices = [Choice::Finding(looked.id("web-app/node_modules"))];
    let (plan, check) = planned(&looked, &choices);
    let recheck = check(&plan);
    assert_eq!(recheck.objections(&plan.items()[0]), Vec::<String>::new());
    sample.add("web-app/node_modules/b/draft", "unsaved");
    std::thread::sleep(std::time::Duration::from_millis(3100));
    let objections = recheck.objections(&plan.items()[0]);
    assert_eq!(
        objections,
        ["A repository in it has an uncommitted change."]
    );
}

#[test]
fn the_empty_git_file_in_the_cache_of_uv_is_no_repository() {
    let sample = Sample::new(&[
        (
            "uv/CACHEDIR.TAG",
            "Signature: 8a477f597d28d172789f06886806bc55\n",
        ),
        ("uv/archive-v0/a.py", ""),
        ("uv/sdists-v10/.git", ""),
    ]);
    let looked = Looked::at(&sample);
    let choices = [Choice::Finding(looked.id("uv"))];
    let (plan, check) = planned(&looked, &choices);
    assert_eq!(looked.items(&plan), ["uv"]);
    let objections = check(&plan).objections(&plan.items()[0]);
    assert_eq!(objections, Vec::<String>::new());
    // One in another folder may be a damaged repository.
    sample.add("uv/archive-v0/.git", "");
    let objections = check(&plan).objections(&plan.items()[0]);
    assert!(
        objections
            .iter()
            .any(|reason| reason.contains("Git could not be asked")),
        "{objections:?}"
    );
}

#[test]
fn a_program_that_starts_to_use_an_item_speaks_against_it() {
    let sample = web_app();
    let looked = Looked::at(&sample);
    let choices = [Choice::Finding(looked.id("web-app/node_modules"))];
    let (plan, check) = planned(&looked, &choices);
    let recheck = check(&plan);
    let mut child = Command::new("sleep")
        .arg("60")
        .current_dir(sample.path().join("web-app/node_modules/a"))
        .spawn()
        .unwrap();
    let objections = recheck.objections(&plan.items()[0]);
    child.kill().unwrap();
    child.wait().unwrap();
    assert_eq!(objections, ["A running program uses it: sleep."]);
    assert_eq!(recheck.objections(&plan.items()[0]), Vec::<String>::new());
}

#[test]
fn a_finding_that_is_something_else_now_or_has_a_new_reason_is_refused() {
    let sample = web_app();
    let looked = Looked::at(&sample);
    let choices = [Choice::Finding(looked.id("web-app/node_modules"))];
    let (plan, check) = planned(&looked, &choices);
    move_away(
        &sample.path().join("web-app/package-lock.json"),
        &sample.path().join("web-app/old"),
    );
    let objections = check(&plan).objections(&plan.items()[0]);
    assert!(!objections.is_empty(), "{objections:?}");

    move_away(
        &sample
            .path()
            .join("web-app/node_modules/.package-lock.json"),
        &sample.path().join("web-app/mark"),
    );
    move_away(
        &sample.path().join("web-app/package.json"),
        &sample.path().join("web-app/manifest"),
    );
    let objections = check(&plan).objections(&plan.items()[0]);
    assert!(!objections.is_empty(), "{objections:?}");
}

#[test]
fn a_copy_is_checked_again_before_it_goes() {
    let sample = twins(&["a/one", "b/two", "c/three"]);
    let looked = Looked::at(&sample);
    let choices = [
        Choice::Copy(looked.id("a/one")),
        Choice::Copy(looked.id("b/two")),
    ];
    let (plan, check) = planned(&looked, &choices);
    let recheck = check(&plan);
    for item in plan.items() {
        assert_eq!(recheck.objections(item), Vec::<String>::new());
    }

    // One gets a repository around it that tracks it, the other one a name elsewhere.
    git(&sample.path().join("a"), &["init", "-q"]);
    git(&sample.path().join("a"), &["add", "one"]);
    git(&sample.path().join("a"), &["commit", "-q", "-m", "start"]);
    let outside = twins(&["spare"]);
    fs::hard_link(sample.path().join("b/two"), outside.path().join("name")).unwrap();
    let recheck = check(&plan);
    assert_eq!(recheck.objections(&plan.items()[0]), ["Git tracks it."]);
    assert_eq!(
        recheck.objections(&plan.items()[1]),
        ["It has a name outside of the scanned folder now."]
    );

    move_away(&sample.path().join("b/two"), &sample.path().join("b/away"));
    let objections = check(&plan).objections(&plan.items()[1]);
    assert_eq!(objections, ["It is no longer there."]);
}

fn link(sample: &Sample, file: &str, name: &str) {
    fs::hard_link(sample.path().join(file), sample.path().join(name)).unwrap();
}

#[expect(
    clippy::disallowed_methods,
    reason = "changes a file that this test created"
)]
fn set_mode(path: &Path, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

#[expect(
    clippy::disallowed_methods,
    reason = "moves a file that this test created"
)]
fn move_away(from: &Path, to: &Path) {
    fs::rename(from, to).unwrap();
}

/// Runs Git with its own identity and none of the user's settings.
fn git(directory: &Path, arguments: &[&str]) {
    let output = Command::new("git")
        .current_dir(directory)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
        .args(["-c", "commit.gpgsign=false", "-c", "maintenance.auto=false"])
        .args(arguments)
        .output()
        .unwrap();
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "git {arguments:?}: {error}");
}

/// Makes a repository with one commit of what is there.
fn repository(sample: &Sample, path: &str) {
    let root = sample.path().join(path);
    git(&root, &["init", "-q"]);
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "start"]);
}

#[test]
fn a_change_in_a_submodule_counts_for_what_lies_around_it() {
    let sample = web_app();
    sample.add("web-app/.gitignore", "node_modules\n");
    sample.add("library/code", "text");
    repository(&sample, "library");
    let root = sample.path().join("web-app");
    git(&root, &["init", "-q"]);
    let library = sample.path().join("library");
    let library = library.to_str().unwrap();
    let allow = "protocol.file.allow=always";
    git(
        &root,
        &["-c", allow, "submodule", "add", "-q", library, "engine"],
    );
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "start"]);
    let looked = Looked::at(&sample);
    let choices = [Choice::Finding(looked.id("web-app/node_modules"))];
    let (plan, check) = planned(&looked, &choices);
    let recheck = check(&plan);
    assert_eq!(recheck.objections(&plan.items()[0]), Vec::<String>::new());
    sample.add("web-app/engine/draft", "unsaved");
    std::thread::sleep(std::time::Duration::from_millis(3100));
    let objections = recheck.objections(&plan.items()[0]);
    assert_eq!(
        objections,
        ["The repository around it has an uncommitted change."]
    );
}

#[test]
fn another_name_of_the_picked_file_does_not_count_as_staying() {
    let sample = twins(&["a/one", "b/two"]);
    let looked = Looked::at(&sample);
    // Since the search, the other copy was replaced by a link to the picked one.
    move_away(&sample.path().join("b/two"), &sample.path().join("b/old"));
    link(&sample, "a/one", "b/two");
    let plan = looked.copies(&["a/one"]);
    assert_eq!(plan.items(), []);
}
