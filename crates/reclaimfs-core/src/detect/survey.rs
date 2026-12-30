//! One pass over all names of a scan, which finds what is worth a closer look.

use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use super::finding::Ecosystem;
use super::{Clue, Detector};
use crate::scan::Scan;
use crate::tree::{Kind, NodeId, NodeRef};

/// Directories that belong to the system or its package manager. Nothing is looked for in them.
pub(super) const SYSTEM: [&str; 17] = [
    "/bin",
    "/boot",
    "/dev",
    "/etc",
    "/gnu",
    "/lib",
    "/lib32",
    "/lib64",
    "/nix",
    "/opt",
    "/proc",
    "/sbin",
    "/snap",
    "/sys",
    "/usr",
    "/var/cache",
    "/var/lib",
];

/// Files that say what a project needs.
const MANIFESTS: [(&str, Ecosystem); 19] = [
    ("package.json", Ecosystem::Node),
    ("deno.json", Ecosystem::Node),
    ("deno.jsonc", Ecosystem::Node),
    ("pyproject.toml", Ecosystem::Python),
    ("setup.py", Ecosystem::Python),
    ("setup.cfg", Ecosystem::Python),
    ("requirements.txt", Ecosystem::Python),
    ("Pipfile", Ecosystem::Python),
    ("environment.yml", Ecosystem::Python),
    ("Cargo.toml", Ecosystem::Rust),
    ("pom.xml", Ecosystem::Java),
    ("build.gradle", Ecosystem::Java),
    ("build.gradle.kts", Ecosystem::Java),
    ("settings.gradle", Ecosystem::Java),
    ("settings.gradle.kts", Ecosystem::Java),
    ("go.mod", Ecosystem::Go),
    ("go.work", Ecosystem::Go),
    ("CMakeLists.txt", Ecosystem::Cpp),
    ("pubspec.yaml", Ecosystem::Flutter),
];

/// A file that says what the project in its directory needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Manifest {
    pub(super) directory: NodeId,
    pub(super) ecosystem: Ecosystem,
}

/// What the names of a scan give away. Every list has directories before what is in them.
#[derive(Debug, Default)]
pub(super) struct Survey {
    /// Directories that a detector has to look at, and its position in the list of detectors.
    pub(super) candidates: Vec<(NodeId, usize)>,
    /// Directories with an entry called `.git`.
    pub(super) repositories: Vec<NodeId>,
    pub(super) manifests: Vec<Manifest>,
    /// Entries that were not measured, because something is mounted there or the user excluded them.
    pub(super) boundaries: Vec<NodeId>,
    /// Trash directories. Nothing is looked for in them.
    pub(super) trash: Vec<NodeId>,
}

impl Survey {
    pub(super) fn new(scan: &Scan, detectors: &[&dyn Detector]) -> Self {
        let mut survey = Self::default();
        if is_system(scan.tree.root().name()) {
            return survey;
        }
        let mut clues: HashMap<&[u8], Vec<(Clue, usize)>> = HashMap::new();
        for (position, detector) in detectors.iter().enumerate() {
            for &clue in detector.clues() {
                let (Clue::Named(name) | Clue::Holds(name) | Clue::Within(name)) = clue;
                clues
                    .entry(name.as_bytes())
                    .or_default()
                    .push((clue, position));
            }
        }
        let manifests: HashMap<&[u8], Ecosystem> = MANIFESTS
            .iter()
            .map(|&(name, ecosystem)| (name.as_bytes(), ecosystem))
            .collect();
        // Directories come before their contents, so whether to skip one is known by the time that
        // something in it comes up.
        let mut skipped: HashSet<NodeId> = SYSTEM
            .iter()
            .filter_map(|path| scan.tree.find(Path::new(path)))
            .map(NodeRef::id)
            .collect();

        for node in scan.tree.nodes() {
            let is_directory = node.kind() == Kind::Directory;
            if is_directory
                && node.parent().is_some_and(NodeRef::is_disk_heading)
                && is_system(node.name())
            {
                skipped.insert(node.id());
            }
            if is_directory && is_trash(node) {
                survey.trash.push(node.id());
                skipped.insert(node.id());
            }
            let in_skipped = node
                .parent()
                .is_some_and(|parent| skipped.contains(&parent.id()));
            if in_skipped && is_directory {
                skipped.insert(node.id());
            }
            if node.boundary().is_some() {
                survey.boundaries.push(node.id());
                continue;
            }
            if in_skipped || skipped.contains(&node.id()) {
                continue;
            }
            survey.add(node, &clues, &manifests);
            if is_directory && node.name() == ".git" {
                skipped.insert(node.id());
            }
        }
        survey.candidates.sort_unstable();
        survey.candidates.dedup();
        survey.repositories.sort_unstable();
        survey.manifests.sort_by_key(|manifest| manifest.directory);
        survey
    }

    fn add(
        &mut self,
        node: NodeRef<'_>,
        clues: &HashMap<&[u8], Vec<(Clue, usize)>>,
        manifests: &HashMap<&[u8], Ecosystem>,
    ) {
        let is_directory = node.kind() == Kind::Directory;
        // The name of the scanned directory is its whole path.
        let name = Path::new(node.name()).file_name().unwrap_or_default();
        for &(clue, detector) in clues.get(name.as_bytes()).into_iter().flatten() {
            match clue {
                Clue::Named(_) if is_directory => self.candidates.push((node.id(), detector)),
                Clue::Within(_) if is_directory => self.candidates.extend(
                    node.children()
                        .filter(|child| child.kind() == Kind::Directory)
                        .map(|child| (child.id(), detector)),
                ),
                Clue::Holds(_) => {
                    if let Some(parent) = node.parent() {
                        self.candidates.push((parent.id(), detector));
                    }
                }
                Clue::Named(_) | Clue::Within(_) => {}
            }
        }
        let Some(parent) = node.parent() else {
            return;
        };
        if name == ".git" {
            self.repositories
                .extend(repository_of(node).map(NodeRef::id));
        } else if !is_directory && let Some(&ecosystem) = manifests.get(name.as_bytes()) {
            self.manifests.push(Manifest {
                directory: parent.id(),
                ecosystem,
            });
        }
    }
}

/// The working tree that an entry marks, if it is a `.git`.
///
/// uv puts an empty `.git` file into a folder of its cache, so that nothing built there takes the
/// repository around the cache for its own. Any other `.git` that Git cannot read may be a damaged
/// repository, and what is in it stays protected.
pub(crate) fn repository_of(entry: NodeRef<'_>) -> Option<NodeRef<'_>> {
    let folder = entry.parent().filter(|_| entry.name() == ".git")?;
    let is_empty = entry.kind() == Kind::File && entry.apparent_bytes() == 0;
    let version = folder.name().as_bytes().strip_prefix(b"sdists-v");
    let is_of_uv =
        is_empty && version.is_some_and(|version| version.iter().all(u8::is_ascii_digit));
    (!is_of_uv).then_some(folder)
}

/// Whether a file with this name says what a project needs.
pub(super) fn is_manifest(name: &OsStr) -> bool {
    MANIFESTS.iter().any(|(manifest, _)| name == *manifest)
}

/// Whether this is a trash directory of the desktop: the one of the user, or one at the top of another
/// volume.
fn is_trash(directory: NodeRef<'_>) -> bool {
    let name = directory.name().as_bytes();
    match name {
        b"Trash" => ["files", "info"]
            .iter()
            .all(|part| directory.child(OsStr::new(part)).is_some()),
        b".Trash" => true,
        _ => name.starts_with(b".Trash-"),
    }
}

fn is_system(path: &OsStr) -> bool {
    let path = Path::new(path);
    SYSTEM.iter().any(|system| path.starts_with(system))
}

#[cfg(test)]
mod tests {
    use super::super::finding::Recognised;
    use super::super::testing::Sample;
    use super::super::view::DirView;
    use super::*;

    /// Only has clues.
    struct Clues(&'static [Clue]);

    impl Detector for Clues {
        fn id(&self) -> &'static str {
            "clues"
        }

        fn clues(&self) -> &'static [Clue] {
            self.0
        }

        fn inspect(&self, _directory: DirView<'_>) -> Option<Recognised> {
            None
        }
    }

    fn candidates(sample: &Sample, clues: &'static [Clue]) -> Vec<String> {
        let scan = sample.scan();
        let survey = Survey::new(&scan, &[&Clues(clues)]);
        let mut found: Vec<_> = survey
            .candidates
            .iter()
            .map(|&(id, _)| inside(sample, &scan, id))
            .collect();
        found.sort();
        found
    }

    fn inside(sample: &Sample, scan: &Scan, id: NodeId) -> String {
        let path = scan.tree.node(id).path();
        let path = path.strip_prefix(sample.path()).unwrap();
        path.to_str().unwrap().to_owned()
    }

    #[test]
    fn every_kind_of_clue_leads_to_a_directory() {
        let sample = Sample::new(&[
            ("web-app/target/marker", ""),
            ("ml-lab/target", "a file"),
            ("tools/versions/1.0/bin/run", ""),
            ("tools/versions/current", "a file"),
        ]);
        assert_eq!(
            candidates(&sample, &[Clue::Named("target")]),
            ["web-app/target"]
        );
        assert_eq!(
            candidates(&sample, &[Clue::Holds("marker")]),
            ["web-app/target"]
        );
        assert_eq!(
            candidates(&sample, &[Clue::Within("versions")]),
            ["tools/versions/1.0"]
        );
        // The same directory by two clues of one detector.
        let both = &[Clue::Named("target"), Clue::Holds("marker")];
        assert_eq!(candidates(&sample, both), ["web-app/target"]);
    }

    #[test]
    fn repositories_and_manifests_are_found_and_the_trash_is_left_alone() {
        let sample = Sample::new(&[
            ("web-app/.git/HEAD", ""),
            ("web-app/package.json", ""),
            ("web-app/tool/.git", "gitdir: ../.git/modules/tool"),
            ("web-app/tool/Cargo.toml", ""),
            ("Trash/files/old/.git/HEAD", ""),
            ("Trash/files/old/package.json", ""),
            ("Trash/info/old.trashinfo", ""),
            (".Trash-1000/files/older/package.json", ""),
            ("photos/Trash/package.json", ""),
        ]);
        let scan = sample.scan();
        let survey = Survey::new(&scan, &[]);
        let paths = |ids: Vec<NodeId>| {
            let mut paths: Vec<_> = ids.iter().map(|&id| inside(&sample, &scan, id)).collect();
            paths.sort();
            paths
        };
        assert_eq!(paths(survey.repositories), ["web-app", "web-app/tool"]);
        assert_eq!(paths(survey.trash), [".Trash-1000", "Trash"]);
        let manifests = survey.manifests.iter().map(|manifest| manifest.directory);
        assert_eq!(
            paths(manifests.collect()),
            ["photos/Trash", "web-app", "web-app/tool"]
        );
    }

    #[test]
    fn an_empty_git_file_is_a_repository_except_in_the_cache_of_uv() {
        let sample = Sample::new(&[
            ("uv/sdists-v10/.git", ""),
            ("uv/sdists-v11/.git", "gitdir: ../elsewhere"),
            ("sdists-vault/.git", ""),
            ("web-app/.git", ""),
        ]);
        let scan = sample.scan();
        let survey = Survey::new(&scan, &[]);
        let found = survey.repositories.iter();
        let mut found: Vec<_> = found.map(|&id| inside(&sample, &scan, id)).collect();
        found.sort();
        assert_eq!(found, ["sdists-vault", "uv/sdists-v11", "web-app"]);
    }

    #[test]
    fn system_directories_belong_to_the_system() {
        for path in ["/usr", "/usr/lib/node_modules", "/var/lib/docker", "/etc"] {
            assert!(is_system(OsStr::new(path)), "{path}");
        }
        for path in ["/", "/home", "/var", "/data/usr", "/usrdata"] {
            assert!(!is_system(OsStr::new(path)), "{path}");
        }
    }
}
