//! What the space of a scanned directory is used for.

use std::collections::HashMap;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use serde::Serialize;

use super::finding::{Finding, Group, Risk};
use super::measure::Reclaimable;
use super::places::Places;
use super::projects::Project;
use super::survey::Survey;
use super::total_of;
use crate::scan::Scan;
use crate::tree::{Kind, NodeId, NodeRef, ScanTree};

/// What something is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum Category {
    /// The system and installed programs.
    Applications,
    /// Projects, and the compilers and SDKs that they need.
    Development,
    /// Models for machine learning.
    AiModels,
    /// Images, containers and volumes of Docker and similar programs.
    Containers,
    /// The user's download directory.
    Downloads,
    /// What programs can create or download again.
    Caches,
    /// The user's directories for documents.
    Documents,
    /// Pictures, music and videos.
    Media,
    /// Deleted files that still take up their space.
    Trash,
    /// Everything else.
    Other,
}

/// The space of one [`Category`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CategoryTotal {
    /// What it is for.
    pub category: Category,
    /// Disk space in use.
    pub allocated_bytes: u64,
    /// Whether everything in it could be read. If not, the size is a lower limit.
    pub complete: bool,
    /// What the filesystem gets back if every finding in it that is not protected is removed. Unknown
    /// for a category that no detector knows anything about.
    pub reclaimable: Reclaimable,
}

/// In the order of the enum, so that a category is its own position.
const ALL: [Category; 10] = [
    Category::Applications,
    Category::Development,
    Category::AiModels,
    Category::Containers,
    Category::Downloads,
    Category::Caches,
    Category::Documents,
    Category::Media,
    Category::Trash,
    Category::Other,
];

/// Where the system keeps itself and installed programs.
const PROGRAMS: [&str; 13] = [
    "/bin",
    "/boot",
    "/etc",
    "/lib",
    "/lib32",
    "/lib64",
    "/libx32",
    "/opt",
    "/sbin",
    "/snap",
    "/usr",
    "/var/lib/flatpak",
    "/var/lib/snapd",
];

/// The same in the home directory: apps, and the extensions of code editors.
const PROGRAMS_AT_HOME: [&str; 8] = [
    "snap",
    ".var/app",
    ".vscode/extensions",
    ".vscode-insiders/extensions",
    ".vscode-oss/extensions",
    ".vscode-server/extensions",
    ".cursor/extensions",
    ".windsurf/extensions",
];

/// Directories of installed packages. A model in them is a part of a package.
const PACKAGES: [&[u8]; 3] = [b"node_modules", b"site-packages", b"dist-packages"];

/// Folders in which tools keep models, by the name of the folder around them and their own.
const MODEL_FOLDERS: [(&[u8], &[u8]); 5] = [
    (b"huggingface", b"hub"),
    (b"torch", b"hub"),
    (b".ollama", b"models"),
    (b".lmstudio", b"models"),
    (b"lm-studio", b"models"),
];

/// Files that are models, whatever their size.
const MODELS: [&str; 3] = ["gguf", "ggml", "safetensors"];
/// Files that can be models if they are large.
const LARGE_MODELS: [&str; 4] = ["pt", "pth", "ckpt", "onnx"];
const LARGE_DATA: &str = "h5";
const LARGE: u64 = 50 * 1024 * 1024;

const MEDIA: [&str; 30] = [
    "jpg", "jpeg", "png", "gif", "webp", "heic", "heif", "tif", "tiff", "bmp", "cr2", "cr3", "nef",
    "arw", "dng", "psd", "mp3", "flac", "wav", "ogg", "opus", "m4a", "aac", "mp4", "mkv", "mov",
    "avi", "webm", "m4v", "wmv",
];

/// What an entry hands on to what is in it.
#[derive(Debug, Clone, Copy)]
struct State {
    category: Category,
    /// Inside a finding. Everything in it belongs to it.
    found: bool,
    /// Inside installed packages or the storage of containers. A model in there is a part of them.
    closed: bool,
    /// Inside installed programs. A folder in which one keeps models counts, a single file does not.
    program: bool,
}

/// What is known about a directory by its path or id, besides its name.
#[derive(Debug, Default, Clone)]
struct Marks {
    /// The places that it is. A later one wins over an earlier one.
    places: Vec<Category>,
    project: bool,
    finding: Option<Group>,
}

impl State {
    const START: Self = Self {
        category: Category::Other,
        found: false,
        closed: false,
        program: false,
    };

    /// The state of the directory with this name, in a directory with this state and name.
    fn enter(mut self, around: &[u8], name: &[u8], marks: Option<&Marks>) -> Self {
        // Nothing in the trash is anything else.
        if self.category == Category::Trash {
            return self;
        }
        let places = marks.map_or(&[][..], |marks| &marks.places);
        if places.contains(&Category::Trash) || name == b".Trash" || name.starts_with(b".Trash-") {
            self.category = Category::Trash;
            return self;
        }
        if self.found {
            return self;
        }
        self.closed |= PACKAGES.contains(&name);
        // A folder of models keeps what is in it, unless something was recognised there.
        if self.category != Category::AiModels {
            for &place in places {
                self.category = place;
                self.program |= place == Category::Applications;
                self.closed |= place == Category::Containers;
            }
            if marks.is_some_and(|marks| marks.project) {
                self.category = Category::Development;
            }
            if MODEL_FOLDERS.contains(&(around, name)) && !self.closed {
                self.category = Category::AiModels;
            }
        }
        if let Some(group) = marks.and_then(|marks| marks.finding) {
            self.found = true;
            self.category = match group {
                Group::Cache if self.category == Category::AiModels => Category::AiModels,
                Group::Cache => Category::Caches,
                Group::Dependencies
                | Group::BuildOutput
                | Group::Toolchain
                | Group::DeviceData
                | Group::History => Category::Development,
            };
        }
        self
    }

    /// The category of a file in a directory with this state.
    fn of_file(self, file: NodeRef<'_>) -> Category {
        if self.found
            || matches!(self.category, Category::Trash | Category::AiModels)
            || file.kind() != Kind::File
        {
            return self.category;
        }
        let name = file.name().as_bytes();
        let Some(dot) = name
            .iter()
            .rposition(|&byte| byte == b'.')
            .filter(|&dot| dot > 0)
        else {
            return self.category;
        };
        let extension = &name[dot + 1..];
        let is = |known: &&str| extension.eq_ignore_ascii_case(known.as_bytes());
        let is_large = file.apparent_bytes() > LARGE;
        let is_model =
            MODELS.iter().any(is) || (is_large && (LARGE_MODELS.iter().any(is) || is(&LARGE_DATA)));
        if is_model && !self.closed && !self.program {
            Category::AiModels
        } else if self.category == Category::Other && MEDIA.iter().any(is) {
            Category::Media
        } else {
            self.category
        }
    }
}

/// The paths that mean something, and what they are. For the same path, a later one wins.
fn known_places(places: &Places) -> Vec<(PathBuf, Category)> {
    let mut known = Vec::new();
    let mut add = |path: PathBuf, category| known.push((path, category));
    if let Some(downloads) = &places.downloads {
        add(downloads.clone(), Category::Downloads);
    }
    for directory in &places.documents {
        add(directory.clone(), Category::Documents);
    }
    for directory in &places.media {
        add(directory.clone(), Category::Media);
    }
    if let Some(cache) = &places.cache {
        add(cache.clone(), Category::Caches);
    }
    add("/var/cache".into(), Category::Caches);
    for path in [
        "/var/lib/docker",
        "/var/lib/containerd",
        "/var/lib/containers",
    ] {
        add(path.into(), Category::Containers);
    }
    for path in PROGRAMS {
        add(path.into(), Category::Applications);
    }
    if let Some(home) = &places.home {
        for path in PROGRAMS_AT_HOME {
            add(home.join(path), Category::Applications);
        }
    }
    if let Some(data) = &places.data {
        for path in ["containers", "docker"] {
            add(data.join(path), Category::Containers);
        }
        for path in ["flatpak", "zed/extensions"] {
            add(data.join(path), Category::Applications);
        }
        add(data.join("Trash"), Category::Trash);
    }
    add("/usr/share/ollama".into(), Category::AiModels);
    known
}

/// What the pass over the tree found out.
struct Sorted {
    bytes: [u64; ALL.len()],
    complete: [bool; ALL.len()],
    /// The category of every directory.
    directories: HashMap<NodeId, State>,
}

fn last_name(path: &Path) -> &[u8] {
    path.file_name().map_or(&[], OsStrExt::as_bytes)
}

/// Goes through the tree once. Every category starts empty, except that of the scanned directory,
/// which has everything. An entry whose category differs from that of its directory moves its size.
fn sort(
    tree: &ScanTree,
    known: &[(PathBuf, Category)],
    marks: &mut HashMap<NodeId, Marks>,
) -> Sorted {
    let root = tree.root();
    let root_path = root.path();
    // The scanned directory can lie in some of the places. The others are looked up below it.
    let mut above: HashMap<&Path, Marks> = HashMap::new();
    for (path, category) in known {
        if root_path.starts_with(path) {
            above.entry(path).or_default().places.push(*category);
        } else if let Some(node) = tree.find(path) {
            marks.entry(node.id()).or_default().places.push(*category);
        }
    }
    let mut state = State::START;
    let prefixes: Vec<_> = root_path.ancestors().collect();
    for &prefix in prefixes.iter().rev() {
        let mut here = above.remove(prefix).unwrap_or_default();
        if prefix == root_path
            && let Some(own) = marks.get(&NodeId::ROOT)
        {
            here.places.extend(&own.places);
            here.project = own.project;
            here.finding = own.finding;
        }
        let around = prefix.parent().map_or(&[][..], last_name);
        state = state.enter(around, last_name(prefix), Some(&here));
    }

    let mut sorted = Sorted {
        bytes: [0; ALL.len()],
        complete: [true; ALL.len()],
        directories: HashMap::from([(NodeId::ROOT, state)]),
    };
    sorted.bytes[state.category as usize] = root.allocated_bytes();
    sorted.complete[state.category as usize] = !root.is_unreadable();
    let root_name = last_name(&root_path);

    // Entries of one directory mostly follow each other.
    let mut last = (NodeId::ROOT, state);
    for node in tree.nodes() {
        let Some(parent) = node.parent() else {
            continue;
        };
        if parent.id() != last.0 {
            // Directories come before their contents, so it is there.
            let Some(&state) = sorted.directories.get(&parent.id()) else {
                continue;
            };
            last = (parent.id(), state);
        }
        let around = last.1;
        let category = if node.kind() == Kind::Directory {
            let around_name = if parent.id() == NodeId::ROOT {
                root_name
            } else {
                parent.name().as_bytes()
            };
            let state = around.enter(around_name, node.name().as_bytes(), marks.get(&node.id()));
            sorted.directories.insert(node.id(), state);
            if node.is_unreadable() {
                sorted.complete[state.category as usize] = false;
            }
            state.category
        } else {
            around.of_file(node)
        };
        if category != around.category {
            let size = node.allocated_bytes();
            let from = &mut sorted.bytes[around.category as usize];
            *from = from.saturating_sub(size);
            let to = &mut sorted.bytes[category as usize];
            *to = to.saturating_add(size);
        }
    }
    sorted
}

/// What comes back in each category if all findings in it that are not protected are removed.
fn reclaimable_of(
    tree: &ScanTree,
    findings: &[Finding],
    sorted: &Sorted,
) -> [Reclaimable; ALL.len()] {
    let mut found: [Option<Vec<&Finding>>; ALL.len()] = std::array::from_fn(|_| None);
    for finding in findings {
        if let Some(state) = sorted.directories.get(&finding.id) {
            let of = found[state.category as usize].get_or_insert_default();
            if finding.risk != Risk::Protected {
                of.push(finding);
            }
        }
    }
    found.map(|findings| findings.map_or(Reclaimable::Unknown, |findings| total_of(tree, findings)))
}

/// Sorts every byte of the scan into one category.
pub(super) fn totals(
    scan: &Scan,
    survey: &Survey,
    places: &Places,
    projects: &[Project],
    findings: &[Finding],
) -> Vec<CategoryTotal> {
    let projects = projects.iter().map(|project| project.id);
    totals_of(&scan.tree, &survey.trash, places, projects, findings)
}

fn totals_of(
    tree: &ScanTree,
    trash: &[NodeId],
    places: &Places,
    projects: impl IntoIterator<Item = NodeId>,
    findings: &[Finding],
) -> Vec<CategoryTotal> {
    let mut marks: HashMap<NodeId, Marks> = HashMap::new();
    for &id in trash {
        marks.entry(id).or_default().places.push(Category::Trash);
    }
    for id in projects {
        marks.entry(id).or_default().project = true;
    }
    for finding in findings {
        marks.entry(finding.id).or_default().finding = Some(finding.group);
    }
    let sorted = sort(tree, &known_places(places), &mut marks);
    let reclaimable = reclaimable_of(tree, findings, &sorted);
    let mut totals: Vec<_> = ALL
        .into_iter()
        .map(|category| CategoryTotal {
            category,
            allocated_bytes: sorted.bytes[category as usize],
            complete: sorted.complete[category as usize],
            reclaimable: reclaimable[category as usize],
        })
        .filter(|total| total.allocated_bytes > 0)
        .collect();
    totals.sort_by_key(|total| {
        let is_other = total.category == Category::Other;
        (is_other, std::cmp::Reverse(total.allocated_bytes))
    });
    totals
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, HashSet};
    use std::ffi::OsStr;

    use super::super::finding::{Confidence, Ecosystem, Restoration};
    use super::*;
    use crate::scan::Entry;
    use crate::tree::TreeBuilder;

    const MIB: u64 = 1024 * 1024;

    fn entry(kind: Kind, bytes: u64) -> Entry {
        Entry {
            kind,
            allocated_bytes: bytes,
            apparent_bytes: bytes,
            modified: 0,
            device: 1,
            inode: 0,
            links: 1,
            owned: true,
        }
    }

    /// A tree in memory. Directories have a size of one, so that each shows up in the totals. A path
    /// that ends in a slash is a directory.
    fn tree(root: &str, files: &[(&str, u64)]) -> ScanTree {
        let mut builder = TreeBuilder::new(root.into(), &entry(Kind::Directory, 1));
        let mut directories = HashMap::from([(PathBuf::new(), NodeId::ROOT)]);
        for &(path, bytes) in files {
            let parts: Vec<_> = path.trim_end_matches('/').split('/').collect();
            let mut at = PathBuf::new();
            let mut parent = NodeId::ROOT;
            for (position, &part) in parts.iter().enumerate() {
                at.push(part);
                let is_file = position + 1 == parts.len() && !path.ends_with('/');
                parent = *directories.entry(at.clone()).or_insert_with(|| {
                    let entry = if is_file {
                        entry(Kind::File, bytes)
                    } else {
                        entry(Kind::Directory, 1)
                    };
                    builder.add(parent, OsStr::new(part), &entry, None).unwrap()
                });
            }
        }
        builder.finish()
    }

    fn places() -> Places {
        let home = |path: &str| PathBuf::from("/home/user").join(path);
        Places {
            home: Some("/home/user".into()),
            cache: Some(home(".cache")),
            data: Some(home(".local/share")),
            downloads: Some(home("Downloads")),
            documents: vec![home("Documents")],
            media: vec![home("Pictures")],
        }
    }

    fn finding(id: NodeId, group: Group, risk: Risk, reclaimable: Reclaimable) -> Finding {
        Finding {
            id,
            path: PathBuf::new(),
            detector: "test",
            title: "Test",
            group,
            ecosystem: Ecosystem::Other,
            project: None,
            allocated_bytes: 0,
            complete: true,
            modified: 0,
            reclaimable,
            confidence: Confidence::Confirmed,
            risk,
            reasons: Vec::new(),
            evidence: Vec::new(),
            issues: Vec::new(),
            restoration: Restoration::default(),
            cleanup: None,
        }
    }

    /// The category of the one large file, in a tree with this root.
    fn category_of(root: &str, path: &str, projects: &[&str], found: &[(&str, Group)]) -> Category {
        let tree = tree(root, &[(path, 100 * MIB)]);
        let id = |path: &&str| tree.find(&Path::new(root).join(path)).unwrap().id();
        let findings: Vec<_> = found
            .iter()
            .map(|(path, group)| finding(id(path), *group, Risk::Low, Reclaimable::Exact(1)))
            .collect();
        let projects = projects.iter().map(id);
        totals_of(&tree, &[], &places(), projects, &findings)[0].category
    }

    #[test]
    fn every_place_has_its_category() {
        use Category::{
            AiModels, Applications, Caches, Containers, Documents, Downloads, Media, Other, Trash,
        };
        let cases = [
            ("home/user/Downloads/a.iso", Downloads),
            ("home/user/Documents/a.txt", Documents),
            ("home/user/Pictures/a.txt", Media),
            ("home/user/.cache/a", Caches),
            ("var/cache/a", Caches),
            ("usr/lib/a", Applications),
            ("var/lib/flatpak/a", Applications),
            ("home/user/.var/app/a", Applications),
            ("home/user/.vscode/extensions/a/model.onnx", Applications),
            ("var/lib/docker/overlay2/a", Containers),
            ("home/user/.local/share/containers/a.gguf", Containers),
            ("home/user/.local/share/Trash/files/a.mp4", Trash),
            ("mnt/.Trash-1000/files/a.gguf", Trash),
            ("usr/share/ollama/.ollama/models/blobs/a", AiModels),
            ("home/user/.cache/huggingface/hub/a", AiModels),
            ("home/user/.cache/torch/hub/a", AiModels),
            ("home/user/.ollama/models/a", AiModels),
            ("home/user/.lmstudio/models/a", AiModels),
            ("home/user/Downloads/a.GGUF", AiModels),
            ("data/a.safetensors", AiModels),
            ("data/a.pt", AiModels),
            ("data/node_modules/x/a.onnx", Other),
            ("data/venv/site-packages/huggingface/hub/a", Other),
            ("usr/lib/a.gguf", Applications),
            ("data/holiday.JPG", Media),
            ("home/user/Documents/a.mp3", Documents),
            ("data/.mp3", Other),
            ("var/lib/other/a", Other),
        ];
        for (path, expected) in cases {
            assert_eq!(category_of("/", path, &[], &[]), expected, "{path}");
        }
    }

    #[test]
    fn the_more_specific_rule_wins() {
        let project = ["home/user/Documents/web-app"];
        let in_project = "home/user/Documents/web-app/photo.png";
        assert_eq!(
            category_of("/", in_project, &project, &[]),
            Category::Development
        );
        let model = "home/user/Documents/web-app/a.gguf";
        assert_eq!(category_of("/", model, &project, &[]), Category::AiModels);
        let packages = [("home/user/Downloads/dist", Group::Dependencies)];
        let inside = "home/user/Downloads/dist/a.gguf";
        assert_eq!(
            category_of("/", inside, &[], &packages),
            Category::Development
        );
        let cache = [("data/hf", Group::Cache)];
        assert_eq!(
            category_of("/", "data/hf/a.gguf", &[], &cache),
            Category::Caches
        );
        let models = [("data/huggingface/hub/x", Group::Cache)];
        let blob = "data/huggingface/hub/x/blob";
        assert_eq!(category_of("/", blob, &[], &models), Category::AiModels);
    }

    #[test]
    fn the_scanned_directory_can_lie_in_a_place() {
        let cases = [
            ("/home/user/Downloads", "a", Category::Downloads),
            ("/home/user/Documents/old", "a", Category::Documents),
            ("/home/user/.cache/huggingface", "hub/a", Category::AiModels),
            ("/home/user/.ollama/models/blobs", "a", Category::AiModels),
            (
                "/home/user/.local/share/Trash/files",
                "a.gguf",
                Category::Trash,
            ),
            ("/usr/lib/node_modules", "a.gguf", Category::Applications),
            ("/data", "a", Category::Other),
        ];
        for (root, path, expected) in cases {
            assert_eq!(category_of(root, path, &[], &[]), expected, "{root}");
        }
    }

    #[test]
    fn a_small_file_is_no_model_by_an_extension_that_others_use_too() {
        let tree = tree("/data", &[("a.pt", MIB), ("b.h5", 60 * MIB)]);
        let totals = totals_of(&tree, &[], &places(), [], &[]);
        let bytes: Vec<_> = totals
            .iter()
            .map(|total| (total.category, total.allocated_bytes))
            .collect();
        assert_eq!(
            bytes,
            [(Category::AiModels, 60 * MIB), (Category::Other, MIB + 1)]
        );
    }

    #[test]
    fn what_comes_back_is_unknown_without_findings_and_leaves_out_the_protected() {
        let tree = tree(
            "/data",
            &[("api/target/a", 10), ("kept/target/a", 20), ("notes", 5)],
        );
        let id = |path| tree.find(Path::new(path)).unwrap().id();
        let exact = Reclaimable::Exact(11);
        let findings = [
            finding(
                id("/data/api/target"),
                Group::BuildOutput,
                Risk::Review,
                exact,
            ),
            finding(
                id("/data/kept/target"),
                Group::BuildOutput,
                Risk::Protected,
                exact,
            ),
        ];
        let totals = totals_of(&tree, &[], &places(), [], &findings);
        assert_eq!(totals[0].category, Category::Development);
        assert_eq!(totals[0].reclaimable, exact);
        assert_eq!(totals[1].category, Category::Other);
        assert_eq!(totals[1].reclaimable, Reclaimable::Unknown);

        let unmeasured = [finding(
            id("/data/api/target"),
            Group::Cache,
            Risk::Low,
            Reclaimable::Unknown,
        )];
        let totals = totals_of(&tree, &[], &places(), [], &unmeasured);
        let caches = totals
            .iter()
            .find(|total| total.category == Category::Caches);
        assert_eq!(caches.unwrap().reclaimable, Reclaimable::AtLeast(0));
    }

    #[test]
    fn everything_in_a_finding_counts_with_it() {
        let hub = "data/cache/huggingface/hub/a";
        let cache = [("data/cache", Group::Cache)];
        assert_eq!(category_of("/", hub, &[], &cache), Category::Caches);
        // This cache is the folder of models.
        let models = [("data/cache/huggingface/hub", Group::Cache)];
        assert_eq!(category_of("/", hub, &[], &models), Category::AiModels);
    }

    /// `SplitMix64`.
    struct Random(u64);

    impl Random {
        fn below(&mut self, limit: usize) -> usize {
            self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut value = self.0;
            value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            usize::try_from((value ^ (value >> 31)) % limit as u64).unwrap()
        }

        fn pick<T: Copy>(&mut self, from: &[T]) -> T {
            from[self.below(from.len())]
        }
    }

    /// Names that mean something to the rules, and some that do not.
    const NAMES: [&str; 24] = [
        "home",
        "user",
        ".cache",
        ".local",
        "share",
        "Downloads",
        "Documents",
        "Pictures",
        "usr",
        "var",
        "lib",
        "docker",
        "Trash",
        ".Trash-1000",
        "node_modules",
        "huggingface",
        "hub",
        ".ollama",
        "models",
        "data",
        "a.gguf",
        "b.jpg",
        "c.pt",
        "d",
    ];

    #[test]
    fn the_categories_of_random_trees_add_up_to_the_scanned_directory() {
        let mut seen = BTreeMap::new();
        for seed in 0..2000 {
            let mut random = Random(seed);
            let root = random.pick(&[
                "/",
                "/home",
                "/home/user",
                "/home/user/.cache",
                "/data",
                "/var/lib",
            ]);
            let mut builder = TreeBuilder::new(root.into(), &entry(Kind::Directory, 4096));
            let mut directories = vec![NodeId::ROOT];
            let mut taken = HashSet::new();
            for _ in 0..random.below(80) {
                let parent = random.pick(&directories);
                let name = random.pick(&NAMES);
                if !taken.insert((parent, name)) {
                    continue;
                }
                let kind = random.pick(&[Kind::Directory, Kind::Directory, Kind::File]);
                let mut entry = entry(kind, 4096 * random.below(30_000) as u64);
                if kind == Kind::File && random.below(5) == 0 {
                    entry.inode = random.below(4) as u64;
                    entry.links = 3;
                }
                let id = builder.add(parent, OsStr::new(name), &entry, None).unwrap();
                if kind == Kind::Directory {
                    directories.push(id);
                    if random.below(20) == 0 {
                        builder.mark_unreadable(id);
                    }
                }
            }
            let tree = builder.finish();
            let mut some = |count| -> Vec<NodeId> {
                (0..random.below(count))
                    .map(|_| random.pick(&directories))
                    .collect()
            };
            let (trash, projects, found) = (some(3), some(5), some(8));
            let mut findings: Vec<Finding> = Vec::new();
            for id in found {
                // Findings never lie in each other.
                let related = findings.iter().any(|other| {
                    let holds = |outer, inner| {
                        let inner = tree.node(inner);
                        inner.id() == outer || inner.ancestors().any(|above| above.id() == outer)
                    };
                    holds(other.id, id) || holds(id, other.id)
                });
                if !related {
                    let group = random.pick(&[Group::Cache, Group::Dependencies]);
                    let risk = random.pick(&[Risk::Low, Risk::Protected]);
                    let amount = random.pick(&[Reclaimable::Exact(0), Reclaimable::Unknown]);
                    findings.push(finding(id, group, risk, amount));
                }
            }
            let totals = totals_of(&tree, &trash, &places(), projects, &findings);

            let size = tree.root().allocated_bytes();
            let sum: u64 = totals.iter().map(|total| total.allocated_bytes).sum();
            assert_eq!(sum, size, "seed {seed}: {totals:?}");
            let complete = totals.iter().all(|total| total.complete);
            assert_eq!(complete, tree.root().is_complete(), "seed {seed}");
            let mut reclaimable = 0;
            for total in &totals {
                reclaimable += total.reclaimable.bytes().unwrap_or(0);
                assert!(
                    total.reclaimable.bytes().unwrap_or(0) <= size,
                    "seed {seed}"
                );
                *seen.entry(total.category as usize).or_insert(0) += 1;
            }
            assert!(reclaimable <= size, "seed {seed}");
        }
        // The names and places are enough to reach every category.
        assert_eq!(seen.len(), ALL.len(), "{seen:?}");
    }
}
