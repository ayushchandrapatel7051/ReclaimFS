//! Which folders belong to programs, so that a search for duplicates leaves them out.

#![expect(
    clippy::unwrap_used,
    reason = "clippy.toml exempts test functions, but not the helpers they call"
)]

mod common;

use common::Tree;
use reclaimfs_core::detect::{Analysis, AnalysisOptions, Places, analyse};
use reclaimfs_core::duplicates::{self, Listed, SearchOptions};
use reclaimfs_core::scan::{self, CancelToken, Scan, ScanOptions};

fn tree(label: &str, files: &[&str]) -> Tree {
    let tree = Tree::new(label);
    for path in files {
        tree.text(path, "");
    }
    tree
}

/// Scans a folder of the tree. The home directory, the cache and the data directory are those in it.
fn analysed(tree: &Tree, below: &str) -> (Scan, Analysis) {
    let root = tree.root().join(below);
    let options = ScanOptions::default();
    let scan = scan::scan(&root, &options, &CancelToken::default(), |_| {}).unwrap();
    let home = tree.root().join("home");
    let options = AnalysisOptions {
        places: Places {
            cache: Some(home.join("my-cache")),
            data: Some(home.join("my-data")),
            home: Some(home),
            ..Places::default()
        },
        ..AnalysisOptions::default()
    };
    let analysis = analyse(&scan, &options, &CancelToken::default()).unwrap();
    (scan, analysis)
}

/// The folders that belong to programs, by their path below the scanned one. That one is `.`.
fn managed(tree: &Tree, below: &str) -> Vec<String> {
    let (scan, analysis) = analysed(tree, below);
    let root = scan.tree.root().path();
    let mut found: Vec<_> = analysis
        .managed
        .iter()
        .map(|&id| {
            let path = scan.tree.node(id).path();
            let inside = path.strip_prefix(&root).unwrap().to_str().unwrap();
            if inside.is_empty() { "." } else { inside }.to_owned()
        })
        .collect();
    found.sort();
    found
}

/// Folders of programs. Each entry has the folder that has to be found, and files that make it.
const MANAGED: &[(&str, &[&str])] = &[
    // Hidden folders, also inside folders of the user.
    ("photos/.thumbnails", &["photos/.thumbnails/a.png"]),
    ("web-app/.git", &["web-app/.git/HEAD"]),
    // Packages that no detector recognises, because nothing says how to get them back.
    ("loose/node_modules", &["loose/node_modules/a/index.js"]),
    ("py/site-packages", &["py/site-packages/six.py"]),
    ("py/dist-packages", &["py/dist-packages/six.py"]),
    ("old/bower_components", &["old/bower_components/a/a.js"]),
    ("old/elm-stuff", &["old/elm-stuff/a"]),
    ("ios/Pods", &["ios/Podfile", "ios/Pods/A/a.m"]),
    ("mac/Pods", &["mac/Pods/Manifest.lock"]),
    (
        "kit/Carthage",
        &["kit/Cartfile", "kit/Carthage/Checkouts/a"],
    ),
    ("elixir/deps", &["elixir/mix.exs", "elixir/deps/a/a.ex"]),
    ("php/vendor", &["php/composer.json", "php/vendor/a/a.php"]),
    (
        "service/vendor",
        &["service/go.mod", "service/vendor/modules.txt"],
    ),
    (
        "ruby/vendor/bundle",
        &["ruby/Gemfile", "ruby/vendor/bundle/a.rb"],
    ),
    (
        "ruby/vendor/cache",
        &["ruby/Gemfile", "ruby/vendor/cache/a.gem"],
    ),
    (
        "crates/serde",
        &["crates/serde/.cargo-checksum.json", "crates/serde/lib.rs"],
    ),
    // Bare repositories, whatever their name.
    (
        "mirrors/web-app",
        &[
            "mirrors/web-app/HEAD",
            "mirrors/web-app/objects/aa/bb",
            "mirrors/web-app/refs/heads/main",
        ],
    ),
    // Environments, SDKs and prefixes that say what they are by what they hold.
    (
        "ml-lab/env",
        &[
            "ml-lab/env/pyvenv.cfg",
            "ml-lab/env/bin/python",
            "ml-lab/env/lib/a.py",
        ],
    ),
    ("science", &["science/conda-meta/history", "science/bin/a"]),
    (
        "Android",
        &["Android/platform-tools/adb", "Android/platforms/a"],
    ),
    (
        "games/prefix",
        &["games/prefix/system.reg", "games/prefix/drive_c/a.dll"],
    ),
    // Browsers: their profiles, and unpacked programs.
    (
        "scraper/profile",
        &["scraper/profile/Local State", "scraper/profile/Default/a"],
    ),
    (
        "portable/profile.default",
        &[
            "portable/profile.default/prefs.js",
            "portable/profile.default/times.json",
        ],
    ),
    (
        "tools/Browser",
        &["tools/Browser/application.ini", "tools/Browser/omni.ja"],
    ),
    ("tools/editor", &["tools/editor/resources/app.asar"]),
    // Virtual machines, containers and models where a tool keeps them.
    ("VMs/test", &["VMs/test/test.vbox", "VMs/test/test.vdi"]),
    ("vmware/win", &["vmware/win/win.vmx", "vmware/win/win.vmdk"]),
    ("home/my-data", &["home/my-data/docker/a"]),
    ("home/my-cache", &["home/my-cache/a/b"]),
    ("home/snap", &["home/snap/app/a"]),
    ("shared/huggingface/hub", &["shared/huggingface/hub/a"]),
    ("shared/torch/hub", &["shared/torch/hub/a"]),
    ("shared/lm-studio/models", &["shared/lm-studio/models/a"]),
    // Libraries and apps that keep their files in one folder.
    (
        "library/steamapps",
        &[
            "library/steamapps/libraryfolders.vdf",
            "library/steamapps/common/a",
        ],
    ),
    ("second/steamapps", &["second/steamapps/appmanifest_70.acf"]),
    (
        "lightroom/A Previews.lrdata",
        &["lightroom/A Previews.lrdata/a"],
    ),
    (
        "Mine.photoslibrary",
        &[
            "Mine.photoslibrary/database/a",
            "Mine.photoslibrary/originals/b",
        ],
    ),
    ("Editor.app", &["Editor.app/Contents/Info.plist"]),
    // The trash, also that of Windows.
    ("disk/.Trash-1000", &["disk/.Trash-1000/files/a"]),
    ("disk/$RECYCLE.BIN", &["disk/$RECYCLE.BIN/a"]),
    // Other systems on a disk.
    ("windows/Windows", &["windows/Windows/System32/a.dll"]),
    ("windows/Program Files", &["windows/Program Files/a/a.exe"]),
    ("linux/etc", &["linux/etc/os-release"]),
    ("linux/usr", &["linux/usr/bin/a"]),
    ("linux/var/lib", &["linux/var/lib/a"]),
];

/// Folders of the user that look almost like one of those above.
const OWN: &[&str] = &[
    "carpentry/vendor/prices.csv",
    "game-mod/prefs.js",
    "game-mod/application.ini",
    "settings/Default/a",
    "unpacked/app.asar",
    "api/go.mod",
    "api/vendor/by-hand.go",
    "rails/Gemfile",
    "rails/vendor/assets/a.js",
    "notes/bundle/a",
    "notes/cache/a",
    "walking/Pods/map.jpg",
    "walking/Carthage/ruins.jpg",
    "diving/deps/chart.png",
    "sculpture/objects/a.stl",
    "sculpture/refs/b.jpg",
    "letters/HEAD",
    "letters/objects/a",
    "my-models/hub/a.gguf",
    "my-models/models/b.safetensors",
    "disks/debian.vmdk",
    "disks/old.vmx",
    "downloads/pyvenv.cfg",
    "downloads/system.reg",
    "trip/platforms/a",
    "library-of-dad/steamapps/notes.txt",
    "scans/Old.photoslibrary/a.jpg",
    "designs/Poster.app/draft.psd",
    "windows-course/Windows/essay.odt",
    "windows-course/Program Files/list.txt",
    "travel/etc/tickets.pdf",
    "travel/usr/a",
    "home/Documents/a.txt",
    "home/steamapps/a",
    "backup/2024/web-app/src/index.js",
    "Trash/poem.txt",
];

#[test]
fn folders_of_programs_are_found_and_those_of_the_user_are_not() {
    let files: Vec<_> = MANAGED
        .iter()
        .flat_map(|(_, files)| files.iter())
        .chain(OWN)
        .copied()
        .collect();
    let unique: std::collections::BTreeSet<_> = files.into_iter().collect();
    let tree = tree("kinds", &unique.into_iter().collect::<Vec<_>>());
    // Only the outermost folder counts.
    tree.text("backup/2024/web-app/node_modules/.cache/a", "");
    let mut expected: Vec<_> = MANAGED
        .iter()
        .map(|&(folder, _)| folder)
        .chain(["backup/2024/web-app/node_modules"])
        .collect();
    expected.sort_unstable();
    assert_eq!(managed(&tree, ""), expected);
}

#[test]
fn what_is_scanned_is_judged_by_where_it_lies_and_what_it_holds() {
    let tree = tree(
        "roots",
        &[
            "home/.dotfiles/themes/dark/a",
            "home/.dotfiles/themes/.cache/a",
            "home/.config/editor/themes/a",
            "home/.local/bin/a",
            "home/my-cache/thumbnails/a",
            "home/my-data/app/a",
            "home/snap/app/a",
            "web-app/node_modules/left-pad/lib/a",
            "web-app/.git/objects/aa/bb",
            "web-app/.git/HEAD",
            "web-app/.git/refs/heads/main",
            "disk/.Trash-1000/files/a",
            "shared/huggingface/hub/models--a/blobs/b",
            "library/steamapps/common/game/a",
            "env/pyvenv.cfg",
            "env/bin/python",
            "env/lib/a.py",
            ".hidden/photos/a.jpg",
        ],
    );
    let everything: &[&str] = &["."];
    let cases: &[(&str, &[&str])] = &[
        // Never because of its own name.
        (".hidden", &[]),
        ("home/.config", &[]),
        ("web-app/node_modules", &[]),
        // What is inside is judged as usual.
        ("home/.dotfiles", &["themes/.cache"]),
        // Inside a hidden folder of the user.
        (".hidden/photos", &[]),
        ("home/.dotfiles/themes", &[".cache"]),
        // Inside a folder of programs.
        ("home/.config/editor", everything),
        ("home/.local/bin", everything),
        ("home/my-cache", everything),
        ("home/my-cache/thumbnails", everything),
        ("home/my-data/app", everything),
        ("home/snap/app", everything),
        ("web-app/node_modules/left-pad", everything),
        ("web-app/node_modules/left-pad/lib", everything),
        ("web-app/.git", everything),
        ("web-app/.git/objects", everything),
        ("disk/.Trash-1000/files", everything),
        ("shared/huggingface/hub/models--a", everything),
        ("library/steamapps/common/game", everything),
        // What it holds proves it.
        ("env", everything),
    ];
    for &(below, expected) in cases {
        assert_eq!(managed(&tree, below), expected, "{below}");
    }
}

#[test]
fn a_file_with_one_name_in_a_folder_of_a_program_is_left_out() {
    let tree = Tree::new("linked-duplicates");
    tree.directory("web-app/node_modules");
    tree.directory("documents");
    for name in [
        "documents/linked",
        "documents/first",
        "documents/second",
        "web-app/node_modules/packaged",
    ] {
        tree.file(name, 100_000);
    }
    tree.hard_link("documents/linked", "web-app/node_modules/linked");

    let (scan, analysis) = analysed(&tree, "");
    let options = SearchOptions {
        min_bytes: 0,
        threads: None,
        now: 0,
    };
    let cancel = CancelToken::default();
    let found =
        duplicates::find(&scan, &analysis.managed, &options, None, &cancel, |_| {}).unwrap();
    let everything = Listed {
        offset: 0,
        groups: usize::MAX,
        files: usize::MAX,
    };
    let report = found.report(&scan, &[], everything);
    let groups: Vec<Vec<_>> = report
        .groups
        .iter()
        .map(|group| group.files.iter().map(|file| file.path.clone()).collect())
        .collect();
    let expected = ["documents/first", "documents/second"].map(|path| tree.root().join(path));
    assert_eq!(groups, [expected.to_vec()]);
    // The linked file has its size in `documents`, so only the other one is in what was left out.
    assert!(report.left_out_bytes >= 100_000);
}
