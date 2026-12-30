//! The folders whose files belong to programs.
//!
//! Everything here goes by the names in the scan. No file is read.

use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use super::finding::Finding;
use super::known_folders::{
    CONTAINERS, CONTAINERS_IN_DATA, MODEL_FOLDERS, PACKAGES, PROGRAMS, PROGRAMS_AT_HOME,
    PROGRAMS_IN_DATA,
};
use super::places::Places;
use super::survey::{SYSTEM, Survey};
use crate::scan::Scan;
use crate::tree::{Kind, NodeId, NodeRef, ScanTree};

/// More names that only a package manager gives a folder.
const MORE_PACKAGES: [&[u8]; 2] = [b"bower_components", b"elm-stuff"];

/// The hidden folders at home in which well-known programs keep their things. A scan that starts
/// inside one of them is a scan of what a program owns. Other hidden folders, such as one for dotfiles,
/// can be the user's own.
const TOOLS_AT_HOME: [&str; 29] = [
    ".android",
    ".cache",
    ".cargo",
    ".config",
    ".cursor",
    ".docker",
    ".gnupg",
    ".gradle",
    ".lmstudio",
    ".local",
    ".m2",
    ".mozilla",
    ".npm",
    ".nuget",
    ".nvm",
    ".ollama",
    ".pub-cache",
    ".pyenv",
    ".rustup",
    ".ssh",
    ".steam",
    ".thunderbird",
    ".var",
    ".vscode",
    ".vscode-insiders",
    ".vscode-oss",
    ".vscode-server",
    ".windsurf",
    ".wine",
];

/// The folders of Windows on a disk that holds it.
const WINDOWS: [&str; 4] = [
    "Windows",
    "Program Files",
    "Program Files (x86)",
    "ProgramData",
];

/// The folders of a Linux system on a disk that holds another one.
const LINUX: [&str; 10] = [
    "bin", "boot", "etc", "lib", "lib32", "lib64", "opt", "sbin", "snap", "usr",
];

// What a folder holds that says something about it or about a folder in it.
const HEAD: u32 = 1;
const OBJECTS: u32 = 1 << 1;
const REFS: u32 = 1 << 2;
const PYVENV: u32 = 1 << 3;
const BIN: u32 = 1 << 4;
const LIB: u32 = 1 << 5;
const CONDA: u32 = 1 << 6;
const PLATFORM_TOOLS: u32 = 1 << 7;
const PLATFORMS: u32 = 1 << 8;
const DRIVE_C: u32 = 1 << 9;
const SYSTEM_REG: u32 = 1 << 10;
const CRATE: u32 = 1 << 11;
const MACHINE: u32 = 1 << 12;
const COMPOSER: u32 = 1 << 13;
const GO_MOD: u32 = 1 << 14;
const GO_MODULES: u32 = 1 << 15;
const GEMFILE: u32 = 1 << 16;
const MIX: u32 = 1 << 17;
const PODFILE: u32 = 1 << 18;
const PODS_LOCK: u32 = 1 << 19;
const CARTFILE: u32 = 1 << 20;
const STEAM: u32 = 1 << 21;
const SYSTEM32: u32 = 1 << 22;
const OS_RELEASE: u32 = 1 << 23;
const LOCAL_STATE: u32 = 1 << 24;
const DEFAULT_PROFILE: u32 = 1 << 25;
const PREFS: u32 = 1 << 26;
const PROFILE_TIMES: u32 = 1 << 27;
const MOZILLA_APP: u32 = 1 << 28;
const MOZILLA_ARCHIVE: u32 = 1 << 29;
const ELECTRON_CODE: u32 = 1 << 30;

/// The marks of every folder that has any.
type Marks = HashMap<NodeId, u32>;

/// The outermost folders whose files belong to a program. A program relies on every one of its files,
/// also if another file has the same content, so a single file in there is nothing to remove.
///
/// These are the folders that a detector recognised, hidden folders, installed packages, repositories,
/// the storage of containers and virtual machines, the folders of the system and the trash. A folder
/// that the user chose to scan is never one of them because of its own name. It is the only one if it
/// lies where everything belongs to a program.
pub(super) fn folders(
    scan: &Scan,
    survey: &Survey,
    places: &Places,
    findings: &[Finding],
) -> Vec<NodeId> {
    let tree = &scan.tree;
    let root = tree.root();
    let root_path = root.path();
    let mut known: HashSet<NodeId> = findings
        .iter()
        .map(|finding| finding.id)
        .chain(survey.trash.iter().copied())
        .collect();
    let programs = program_places(places);
    if tree.is_disk() {
        for part in root.children() {
            let mount = Path::new(part.name());
            if programs.iter().any(|path| mount.starts_with(path)) || lies_in_program(mount, places)
            {
                known.insert(part.id());
            }
        }
    }
    for path in programs {
        if root_path.starts_with(&path) {
            return vec![NodeId::ROOT];
        }
        known.extend(tree.find(&path).map(NodeRef::id));
    }
    if lies_in_program(&root_path, places) {
        return vec![NodeId::ROOT];
    }
    let marks = marks(tree);
    add_what_lies_deeper(tree, &marks, &mut known);

    let holds = |id| marks.get(&id).copied().unwrap_or(0);
    if known.contains(&NodeId::ROOT) || belongs_by_contents(holds(NodeId::ROOT)) {
        return vec![NodeId::ROOT];
    }
    let mut inside = HashSet::new();
    let mut folders = Vec::new();
    // Directories come before their contents.
    for node in tree.nodes() {
        let Some(parent) = node.parent().filter(|_| node.kind() == Kind::Directory) else {
            continue;
        };
        if inside.contains(&parent.id()) {
            inside.insert(node.id());
        } else if known.contains(&node.id())
            || belongs_by_contents(holds(node.id()))
            || belongs_by_name(node, parent, &marks)
        {
            inside.insert(node.id());
            folders.push(node.id());
        }
    }
    folders
}

/// The paths at and below which everything belongs to programs.
fn program_places(places: &Places) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = SYSTEM
        .iter()
        .chain(&PROGRAMS)
        .chain(&CONTAINERS)
        .map(Into::into)
        .collect();
    if let Some(home) = &places.home {
        paths.extend(PROGRAMS_AT_HOME.iter().map(|path| home.join(path)));
    }
    if let Some(data) = &places.data {
        let below = CONTAINERS_IN_DATA.iter().chain(&PROGRAMS_IN_DATA);
        paths.extend(below.map(|path| data.join(path)));
    }
    // A setting that names the home directory or one around it does not give it away.
    let own = [&places.cache, &places.data].into_iter().flatten();
    paths.extend(own.filter(|path| !places.is_too_wide(path)).cloned());
    paths
}

/// Whether a folder around the scanned one shows that all of it belongs to a program.
fn lies_in_program(root: &Path, places: &Places) -> bool {
    let is_in_tool = places.home.as_ref().is_some_and(|home| {
        TOOLS_AT_HOME.iter().any(|tool| {
            let tool = home.join(tool);
            root != tool && root.starts_with(tool)
        })
    });
    let around: Vec<&[u8]> = root
        .parent()
        .into_iter()
        .flat_map(Path::components)
        .map(|part| part.as_os_str().as_bytes())
        .collect();
    is_in_tool
        || around.iter().any(|&name| {
            PACKAGES.contains(&name)
                || MORE_PACKAGES.contains(&name)
                || is_trash(name)
                || name == b".git"
                || name == b"steamapps"
        })
        || around
            .windows(2)
            .any(|pair| MODEL_FOLDERS.contains(&(pair[0], pair[1])))
}

/// The trash folders that the survey does not know: those of Windows, and the ones around a scan.
fn is_trash(name: &[u8]) -> bool {
    name == b".Trash" || name.starts_with(b".Trash-") || name.eq_ignore_ascii_case(b"$RECYCLE.BIN")
}

fn last_name(node: NodeRef<'_>) -> &[u8] {
    // The name of the scanned directory is its whole path.
    let name = Path::new(node.name()).file_name();
    name.map_or(&[], OsStrExt::as_bytes)
}

/// Goes through all names once and notes for each folder what it holds.
fn marks(tree: &ScanTree) -> Marks {
    let mut marks = Marks::new();
    for node in tree.nodes() {
        let Some(parent) = node.parent() else {
            continue;
        };
        let name = node.name().as_bytes();
        let mark = if node.kind() == Kind::Directory {
            match name {
                b"objects" => OBJECTS,
                b"refs" => REFS,
                b"bin" | b"Scripts" => BIN,
                b"lib" | b"Lib" => LIB,
                b"conda-meta" => CONDA,
                b"platform-tools" => PLATFORM_TOOLS,
                b"platforms" | b"build-tools" => PLATFORMS,
                b"drive_c" => DRIVE_C,
                b"System32" => SYSTEM32,
                b"Default" => DEFAULT_PROFILE,
                _ => 0,
            }
        } else {
            match name {
                b"HEAD" => HEAD,
                b"pyvenv.cfg" => PYVENV,
                b"system.reg" => SYSTEM_REG,
                b".cargo-checksum.json" => CRATE,
                b"composer.json" => COMPOSER,
                b"go.mod" => GO_MOD,
                b"modules.txt" => GO_MODULES,
                b"Gemfile" => GEMFILE,
                b"mix.exs" => MIX,
                b"Podfile" | b"Podfile.lock" => PODFILE,
                b"Manifest.lock" => PODS_LOCK,
                b"Cartfile" => CARTFILE,
                b"libraryfolders.vdf" => STEAM,
                b"os-release" => OS_RELEASE,
                b"Local State" => LOCAL_STATE,
                b"prefs.js" => PREFS,
                b"times.json" => PROFILE_TIMES,
                b"application.ini" => MOZILLA_APP,
                b"omni.ja" => MOZILLA_ARCHIVE,
                b"app.asar" => ELECTRON_CODE,
                _ if name.starts_with(b"appmanifest_") && name.ends_with(b".acf") => STEAM,
                // VirtualBox and VMware name the settings of a machine after its folder. Any other
                // such file can lie anywhere.
                _ if is_named_after(name, parent) => MACHINE,
                _ => 0,
            }
        };
        if mark != 0 {
            *marks.entry(parent.id()).or_default() |= mark;
        }
    }
    marks
}

fn is_named_after(file: &[u8], folder: NodeRef<'_>) -> bool {
    file.strip_suffix(b".vbox")
        .or_else(|| file.strip_suffix(b".vmx"))
        .is_some_and(|stem| stem == last_name(folder))
}

/// Whether what a folder holds proves that a program made it and looks after it, whatever its name.
fn belongs_by_contents(holds: u32) -> bool {
    let all = |wanted| holds & wanted == wanted;
    // A bare repository, a virtual environment, an Android SDK and a Wine prefix.
    all(HEAD | OBJECTS | REFS)
        || all(PYVENV | BIN | LIB)
        || all(PLATFORM_TOOLS | PLATFORMS)
        || all(DRIVE_C | SYSTEM_REG)
        || holds & (CONDA | CRATE | MACHINE) != 0
        // The profile of a browser, also where a script or a portable browser put it, and an unpacked
        // Firefox or one of its relatives.
        || all(LOCAL_STATE | DEFAULT_PROFILE)
        || all(PREFS | PROFILE_TIMES)
        || all(MOZILLA_APP | MOZILLA_ARCHIVE)
}

/// Whether the name of a folder says that it belongs to a program, alone or together with what is next
/// to it or in it.
fn belongs_by_name(node: NodeRef<'_>, parent: NodeRef<'_>, marks: &Marks) -> bool {
    let name = node.name().as_bytes();
    let has = |id, mark| marks.get(&id).is_some_and(|holds| holds & mark != 0);
    let next_to = |mark| has(parent.id(), mark);
    let holds = |mark| has(node.id(), mark);
    if name.starts_with(b".")
        || PACKAGES.contains(&name)
        || MORE_PACKAGES.contains(&name)
        || is_trash(name)
        || MODEL_FOLDERS.contains(&(last_name(parent), name))
    {
        return true;
    }
    match name {
        b"Pods" => next_to(PODFILE) || holds(PODS_LOCK),
        b"Carthage" => next_to(CARTFILE),
        b"deps" => next_to(MIX),
        b"vendor" => next_to(COMPOSER) || (next_to(GO_MOD) && holds(GO_MODULES)),
        // The rest of `vendor` in a Ruby project is often written or copied by hand.
        b"bundle" | b"cache" => {
            last_name(parent) == b"vendor"
                && parent
                    .parent()
                    .is_some_and(|project| has(project.id(), GEMFILE))
        }
        b"steamapps" => holds(STEAM),
        _ => is_library(node, name),
    }
}

/// Whether this is a library or an app that keeps its files in one folder.
fn is_library(folder: NodeRef<'_>, name: &[u8]) -> bool {
    let child = |folder: NodeRef<'_>, name: &str| folder.child(OsStr::new(name)).is_some();
    // Previews and other data that Lightroom keeps next to a catalog.
    name.ends_with(b".lrdata")
        || name.ends_with(b".lrcat-data")
        || (name.ends_with(b".photoslibrary") && child(folder, "database"))
        || (name.ends_with(b".app")
            && folder
                .child(OsStr::new("Contents"))
                .is_some_and(|contents| child(contents, "Info.plist")))
}

/// Folders that are known by something further down: an unpacked Electron app, and another system on
/// a disk, for example next to this one on the same computer.
fn add_what_lies_deeper(tree: &ScanTree, marks: &Marks, known: &mut HashSet<NodeId>) {
    for (&id, &holds) in marks {
        let node = tree.node(id);
        if holds & ELECTRON_CODE != 0 && last_name(node) == b"resources" {
            known.extend(node.parent().map(NodeRef::id));
        } else if holds & SYSTEM32 != 0 && last_name(node) == b"Windows" {
            if let Some(disk) = node.parent() {
                let found = WINDOWS
                    .iter()
                    .filter_map(|name| disk.child(OsStr::new(name)));
                known.extend(found.map(NodeRef::id));
            }
        } else if holds & OS_RELEASE != 0 && last_name(node) == b"etc" {
            let system = node.parent();
            if let Some(system) = system.filter(|system| system.child(OsStr::new("usr")).is_some())
            {
                let found = LINUX
                    .iter()
                    .filter_map(|name| system.child(OsStr::new(name)));
                known.extend(found.map(NodeRef::id));
                let state = system.child(OsStr::new("var"));
                let state = state.and_then(|var| var.child(OsStr::new("lib")));
                known.extend(state.map(NodeRef::id));
            }
        }
    }
}
