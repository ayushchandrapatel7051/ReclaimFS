//! The Git repositories of a scan: what they track, and whether they have uncommitted changes.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use super::Draft;
use super::finding::Confidence;
use super::git::{self, Status};
use super::places::Places;
use super::projects::GitState;
use super::survey::Survey;
use crate::scan::{CancelToken, Scan};
use crate::tree::{NodeId, NodeRef};

mod inside;

/// Files with which Cargo and uv mark the clones in their caches as complete. They are no work of the
/// user.
const MARKS: [&str; 2] = [".cargo-ok", ".ok"];

/// One working tree.
#[derive(Debug)]
struct Repository {
    /// `None` for the repository that the scanned directory lies in.
    node: Option<NodeId>,
    path: PathBuf,
    /// What Git says, or a sentence that says why it could not be asked.
    status: Result<Status, String>,
    /// What follows from it. Known once the drafts are.
    state: GitState,
    /// Whether it starts at the home directory or around it. Then its changes say nothing about what is
    /// below, and only the files that it tracks count.
    is_too_wide: bool,
}

/// All working trees that were found.
#[derive(Debug, Default)]
pub(super) struct Repositories {
    list: Vec<Repository>,
    positions: HashMap<NodeId, usize>,
    /// The one that the scanned directory lies in.
    around_root: Option<usize>,
    /// What speaks against removing an item because of a history in it. Known once the drafts are.
    history: Vec<(NodeId, String)>,
    /// What needs a look in an item, because nobody can ask.
    doubts: Vec<(NodeId, String)>,
    cancel: CancelToken,
}

impl Repositories {
    /// Asks Git about every repository in the scan, and about the one around it.
    pub(super) fn inspect(
        scan: &Scan,
        survey: &Survey,
        places: &Places,
        cancel: &CancelToken,
    ) -> Self {
        let root = scan.tree.root().path();
        let mut found: Vec<(Option<NodeId>, PathBuf)> = survey
            .repositories
            .iter()
            .map(|&id| (Some(id), scan.tree.node(id).path()))
            .collect();
        let outer = root
            .ancestors()
            .skip(1)
            .find(|path| path.is_absolute() && git::is_root(path));
        let around_root = outer.map(|path| {
            found.push((None, path.to_path_buf()));
            found.len() - 1
        });
        let paths: Vec<_> = found.iter().map(|(_, path)| path.clone()).collect();
        let mut all = Self::new(found, git::inspect(&paths, cancel), around_root, places);
        all.cancel = cancel.clone();
        all
    }

    pub(super) fn new(
        found: Vec<(Option<NodeId>, PathBuf)>,
        statuses: Vec<Result<Status, String>>,
        around_root: Option<usize>,
        places: &Places,
    ) -> Self {
        let list: Vec<_> = found
            .into_iter()
            .zip(statuses)
            .map(|((node, path), status)| Repository {
                node,
                is_too_wide: places.is_too_wide(&path),
                path,
                status,
                state: GitState::Clean,
            })
            .collect();
        let positions = (0..)
            .zip(&list)
            .filter_map(|(position, repository)| Some((repository.node?, position)))
            .collect();
        Self {
            list,
            positions,
            around_root,
            ..Self::default()
        }
    }

    /// The nearest repository that this entry lies in, however wide. A repository does not lie in itself.
    fn nearest(&self, node: NodeRef<'_>) -> Option<&Repository> {
        let position = node
            .ancestors()
            .find_map(|above| self.positions.get(&above.id()).copied())
            .or(self.around_root)?;
        self.list.get(position)
    }

    /// The repository that this entry is a part of.
    fn around(&self, node: NodeRef<'_>) -> Option<&Repository> {
        self.nearest(node)
            .filter(|repository| !repository.is_too_wide)
    }

    /// Whether this entry lies in a repository.
    pub(super) fn is_around(&self, node: NodeRef<'_>) -> bool {
        self.around(node).is_some()
    }

    /// Whether Git tracks a file in this directory, at any depth.
    pub(super) fn tracks(&self, directory: NodeRef<'_>) -> bool {
        self.nearest(directory).is_some_and(|repository| {
            let path = directory.path();
            repository.status.as_ref().is_ok_and(|status| {
                path.strip_prefix(&repository.path)
                    .is_ok_and(|inside| status.tracked.contains(inside))
            })
        })
    }

    /// Works out the state of every repository. A directory that a tool made is no work of the user, so
    /// it does not count as a change if Git neither tracks nor ignores it.
    pub(super) fn settle(&mut self, scan: &Scan, drafts: &[Draft]) {
        let made_by_tools: HashSet<PathBuf> = drafts
            .iter()
            .filter(|draft| draft.recognised.confidence == Confidence::Confirmed)
            .map(|draft| scan.tree.node(draft.id).path())
            .collect();
        for repository in &mut self.list {
            repository.state = state(&repository.path, &repository.status, &made_by_tools);
        }
        self.settle_submodules();
        self.look_inside(scan, drafts);
    }

    /// Asks about the histories that would go with a draft. Those around the drafts stay.
    fn look_inside(&mut self, scan: &Scan, drafts: &[Draft]) {
        let mut held = Vec::new();
        for draft in drafts {
            let item = scan.tree.node(draft.id);
            // A history that was recognised as such is never removed.
            if item.name() == ".git" {
                continue;
            }
            let item_path = item.path();
            let walked = inside::walk(item);
            let working_trees = self
                .list
                .iter()
                // With changes or without an answer, it is protected already.
                .filter(|it| it.node.is_some() && it.state == GitState::Clean)
                .filter(|it| it.path.starts_with(&item_path))
                .map(|it| it.path.clone());
            held.extend(working_trees.chain(walked.bare).map(|root| inside::Held {
                item: draft.id,
                item_path: item_path.clone(),
                root,
            }));
            self.doubts
                .extend(walked.doubts.into_iter().map(|doubt| (draft.id, doubt)));
        }
        self.history = inside::objections(&held, &self.cancel);
    }

    /// A change in a submodule is a change in the repository around it.
    fn settle_submodules(&mut self) {
        // The deepest first, so that a change gets from a submodule in a submodule to the outermost one.
        let mut order: Vec<_> = (0..self.list.len()).collect();
        order.sort_unstable_by_key(|&position| {
            std::cmp::Reverse(self.list[position].path.components().count())
        });
        for position in order {
            let count = match self.list[position].state {
                GitState::Clean => continue,
                GitState::Changed { count } => count,
                GitState::Unknown { .. } => 1,
            };
            let Some(outer) = self.superproject_of(&self.list[position].path) else {
                continue;
            };
            match &mut self.list[outer].state {
                state @ GitState::Clean => *state = GitState::Changed { count },
                GitState::Changed { count: all } => *all += count,
                GitState::Unknown { .. } => {}
            }
        }
    }

    /// The repository that has the one at this path as a submodule.
    fn superproject_of(&self, path: &Path) -> Option<usize> {
        self.list.iter().position(|repository| {
            repository.status.as_ref().is_ok_and(|status| {
                path.strip_prefix(&repository.path)
                    .is_ok_and(|inside| status.submodules.contains(inside))
            })
        })
    }

    /// The state of the repository whose working tree starts at this directory, or of the nearest one
    /// around it.
    pub(super) fn state_of(&self, directory: NodeRef<'_>) -> Option<&GitState> {
        self.of(directory).map(|repository| &repository.state)
    }

    /// When the last commit was made in the repository that [`Self::state_of`] is about.
    pub(super) fn last_commit(&self, directory: NodeRef<'_>) -> Option<i64> {
        self.of(directory)?.status.as_ref().ok()?.last_commit
    }

    fn of(&self, directory: NodeRef<'_>) -> Option<&Repository> {
        let at = self.positions.get(&directory.id());
        at.and_then(|&position| self.list.get(position))
            .or_else(|| self.around(directory))
    }

    /// Why nothing in the repository around this entry may be removed, if that is so.
    pub(super) fn objection_around(&self, node: NodeRef<'_>) -> Option<String> {
        self.nearest(node)
            // If Git cannot be asked, nobody knows which files such a repository tracks.
            .filter(|it| !it.is_too_wide || matches!(it.state, GitState::Unknown { .. }))
            .and_then(|repository| objection(&repository.state, "The repository around it"))
    }

    /// The repositories in the scan that nothing around them may be removed with, and why. An entry is
    /// a repository or the item that holds it.
    pub(super) fn objections_inside(&self) -> impl Iterator<Item = (NodeId, String)> {
        let changed = self.list.iter().filter_map(|repository| {
            let reason = objection(&repository.state, "A repository in it")?;
            Some((repository.node?, reason))
        });
        changed.chain(self.history.iter().cloned())
    }

    /// What needs a look before an item is removed, by item.
    pub(super) fn doubts_inside(&self) -> &[(NodeId, String)] {
        &self.doubts
    }
}

/// What Git's answer about the working tree at `root` means. A directory that a tool made is no work
/// of the user.
fn state(
    root: &Path,
    status: &Result<Status, String>,
    made_by_tools: &HashSet<PathBuf>,
) -> GitState {
    match status {
        Err(reason) => GitState::Unknown {
            reason: reason.clone(),
        },
        Ok(status) => {
            let untracked = status
                .untracked
                .iter()
                .filter(|path| !MARKS.iter().any(|mark| path.as_os_str() == *mark))
                .filter(|path| !made_by_tools.contains(&root.join(path)))
                .count();
            match status.changed + untracked as u64 {
                0 => GitState::Clean,
                count => GitState::Changed { count },
            }
        }
    }
}

/// What Git says about one working tree at this moment, for a check right before a removal.
#[derive(Debug)]
pub(crate) struct RepositoryNow {
    root: PathBuf,
    state: GitState,
    /// See [`Repository::is_too_wide`].
    is_too_wide: bool,
    /// Directories with something that Git tracks, relative to the working tree.
    directories: HashSet<PathBuf>,
    /// The tracked files. Only asked for when a single file is looked at.
    files: OnceLock<Result<HashSet<PathBuf>, String>>,
}

impl RepositoryNow {
    /// Asks Git about the working tree at `root` and about its submodules.
    pub(crate) fn ask(root: &Path, places: &Places, made_by_tools: &HashSet<PathBuf>) -> Self {
        let cancel = CancelToken::default();
        let status = git::inspect(&[root.to_path_buf()], &cancel)
            .pop()
            .unwrap_or_else(|| Err("it was not inspected".into()));
        let mut state = state(root, &status, made_by_tools);
        let status = status.unwrap_or_default();
        // A change in a submodule is a change in the repository around it.
        for submodule in &status.submodules {
            let path = root.join(submodule);
            if !git::is_root(&path) {
                continue;
            }
            let inner = Self::ask(&path, places, made_by_tools).state;
            match (&mut state, inner) {
                (_, GitState::Clean) | (GitState::Unknown { .. }, _) => {}
                (_, unknown @ GitState::Unknown { .. }) => state = unknown,
                (GitState::Clean, changed) => state = changed,
                (GitState::Changed { count: all }, GitState::Changed { count }) => *all += count,
            }
        }
        Self {
            root: root.to_path_buf(),
            state,
            is_too_wide: places.is_too_wide(root),
            directories: status.tracked,
            files: OnceLock::new(),
        }
    }

    /// Why `path`, which lies in this working tree, may not be removed.
    pub(crate) fn objection_around(&self, path: &Path, is_file: bool) -> Option<String> {
        let counts = !self.is_too_wide || matches!(self.state, GitState::Unknown { .. });
        if counts && let Some(reason) = objection(&self.state, "The repository around it") {
            return Some(reason);
        }
        let Ok(inside) = path.strip_prefix(&self.root) else {
            return Some("The repository around it could not be checked.".into());
        };
        if !is_file {
            return self
                .directories
                .contains(inside)
                .then(|| "Git tracks files in it.".into());
        }
        let files = self
            .files
            .get_or_init(|| git::tracked_files(&self.root, &CancelToken::default()));
        match files {
            Ok(files) => files.contains(inside).then(|| "Git tracks it.".into()),
            Err(reason) => Some(format!(
                "Git may track it, because Git could not be asked: {reason}."
            )),
        }
    }

    /// Why something that holds this working tree may not be removed.
    pub(crate) fn objection_inside(&self) -> Option<String> {
        objection(&self.state, "A repository in it")
    }
}

/// An unknown state counts as uncommitted changes.
fn objection(state: &GitState, which: &str) -> Option<String> {
    match state {
        GitState::Clean => None,
        GitState::Changed { count: 1 } => Some(format!("{which} has an uncommitted change.")),
        GitState::Changed { count } => Some(format!("{which} has {count} uncommitted changes.")),
        GitState::Unknown { reason } => Some(format!(
            "{which} may have uncommitted changes, because Git could not be asked: {reason}."
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::super::finding::{Ecosystem, Group, Recognised};
    use super::super::testing::Sample;
    use super::*;

    fn status(changed: u64, untracked: &[&str], tracked: &[&str]) -> Status {
        Status {
            changed,
            untracked: untracked.iter().map(PathBuf::from).collect(),
            tracked: tracked.iter().map(PathBuf::from).collect(),
            last_commit: Some(1_700_000_000),
            ..Status::default()
        }
    }

    /// The repositories at these paths of a sample, with what Git would say about them.
    fn repositories<const N: usize>(
        sample: &Sample,
        scan: &Scan,
        list: [(&str, Result<Status, String>); N],
    ) -> Repositories {
        at_home(sample, scan, list, &Places::default())
    }

    fn at_home<const N: usize>(
        sample: &Sample,
        scan: &Scan,
        list: [(&str, Result<Status, String>); N],
        places: &Places,
    ) -> Repositories {
        let (paths, statuses): (Vec<_>, Vec<_>) = list.into_iter().unzip();
        let found = paths.iter().map(|path| {
            let path = sample.path().join(path);
            (scan.tree.find(&path).map(NodeRef::id), path)
        });
        Repositories::new(found.collect(), statuses, None, places)
    }

    fn at<'a>(scan: &'a Scan, sample: &Sample, path: &str) -> NodeRef<'a> {
        scan.tree.find(&sample.path().join(path)).unwrap()
    }

    fn sample() -> Sample {
        Sample::new(&[
            ("web-app/node_modules/a/index.js", ""),
            ("web-app/build/icon.png", ""),
            ("web-app/tools/cli/target/out", ""),
            ("notes/build/", ""),
        ])
    }

    #[test]
    fn what_git_tracks_belongs_to_the_nearest_repository() {
        let sample = sample();
        let scan = sample.scan();
        let tracked = ["", "build", "tools"];
        let repositories = repositories(
            &sample,
            &scan,
            [
                ("web-app", Ok(status(0, &[], &tracked))),
                ("web-app/tools", Ok(status(0, &[], &["", "cli"]))),
            ],
        );
        let tracks = |path| repositories.tracks(at(&scan, &sample, path));
        assert!(tracks("web-app/build") && tracks("web-app/tools/cli"));
        assert!(!tracks("web-app/node_modules") && !tracks("web-app/tools/cli/target"));
        assert!(!tracks("notes/build"));
        // A repository does not lie in itself, but the one below lies in it.
        assert!(!tracks("web-app") && tracks("web-app/tools"));
        assert!(!repositories.is_around(at(&scan, &sample, "notes/build")));
    }

    #[test]
    fn a_repository_of_the_home_directory_counts_only_for_what_it_tracks() {
        let sample = sample();
        let scan = sample.scan();
        let places = Places {
            home: Some(sample.path().join("web-app")),
            ..Places::default()
        };
        let answer = |status| {
            let list = [("web-app", status)];
            let mut repositories = at_home(&sample, &scan, list, &places);
            repositories.settle(&scan, &[]);
            repositories
        };
        let modules = at(&scan, &sample, "web-app/node_modules");
        let changed = answer(Ok(status(3, &["notes"], &["", "build"])));
        assert!(changed.tracks(at(&scan, &sample, "web-app/build")));
        assert!(!changed.tracks(modules) && !changed.is_around(modules));
        assert_eq!(changed.objection_around(modules), None);
        assert_eq!(changed.state_of(modules), None);
        assert_eq!(changed.last_commit(modules), None);

        // Then it could track anything.
        let unknown = answer(Err("Git took too long".into()));
        assert!(unknown.objection_around(modules).is_some());
    }

    #[test]
    fn what_a_tool_made_is_no_change_of_the_user() {
        let sample = sample();
        let scan = sample.scan();
        let modules = Draft {
            id: at(&scan, &sample, "web-app/node_modules").id(),
            detector: "node-modules",
            recognised: Recognised::new("npm packages", Group::Dependencies, Ecosystem::Node),
        };
        let state = |untracked: &[&str], drafts: &[Draft]| {
            let list = [("web-app", Ok(status(0, untracked, &[""])))];
            let mut repositories = repositories(&sample, &scan, list);
            repositories.settle(&scan, drafts);
            repositories
                .state_of(at(&scan, &sample, "web-app"))
                .cloned()
        };
        let drafts = [modules.clone()];
        assert_eq!(state(&["node_modules"], &drafts), Some(GitState::Clean));
        assert_eq!(state(&[".cargo-ok"], &drafts), Some(GitState::Clean));
        let both = state(&["node_modules", "draft.md"], &drafts);
        assert_eq!(both, Some(GitState::Changed { count: 1 }));
        assert_eq!(state(&["node_modules"], &[]), both);

        // Whether it is packages is only a guess.
        let mut guess = modules;
        guess.recognised.confidence = Confidence::Inferred;
        assert_eq!(state(&["node_modules"], &[guess]), both);
    }

    #[test]
    fn a_change_in_a_submodule_is_a_change_in_every_repository_around_it() {
        let sample = Sample::new(&[
            ("web-app/engine/core/", ""),
            ("web-app/copy/", ""),
            ("notes/", ""),
        ]);
        let scan = sample.scan();
        let with_submodule = |path: &str| {
            let status = Status {
                submodules: [PathBuf::from(path)].into(),
                ..Status::default()
            };
            Ok(status)
        };
        let mut repositories = repositories(
            &sample,
            &scan,
            [
                ("web-app", with_submodule("engine")),
                ("web-app/engine", with_submodule("core")),
                ("web-app/engine/core", Ok(status(2, &[], &[""]))),
                // Not a submodule, only a repository that lies there.
                ("web-app/copy", Ok(status(5, &[], &[""]))),
                ("notes", Ok(status(0, &[], &[""]))),
            ],
        );
        repositories.settle(&scan, &[]);
        let state = |path| repositories.state_of(at(&scan, &sample, path)).unwrap();
        assert_eq!(*state("web-app/engine"), GitState::Changed { count: 2 });
        assert_eq!(*state("web-app"), GitState::Changed { count: 2 });
        assert_eq!(*state("notes"), GitState::Clean);
    }

    #[test]
    fn a_change_or_an_unknown_state_speaks_against_removing_anything_around_or_in_it() {
        let sample = sample();
        let scan = sample.scan();
        let mut repositories = repositories(
            &sample,
            &scan,
            [
                ("web-app", Ok(status(1, &["a", "b"], &[""]))),
                ("web-app/tools", Err("it belongs to another user".into())),
                ("notes", Ok(status(0, &[], &[""]))),
            ],
        );
        repositories.settle(&scan, &[]);
        let around = |path| repositories.objection_around(at(&scan, &sample, path));
        assert_eq!(
            around("web-app/node_modules").unwrap(),
            "The repository around it has 3 uncommitted changes."
        );
        assert_eq!(
            around("web-app/tools/cli").unwrap(),
            "The repository around it may have uncommitted changes, because Git could not be \
             asked: it belongs to another user."
        );
        assert_eq!(around("notes/build"), None);
        let inside: Vec<_> = repositories.objections_inside().map(|(id, _)| id).collect();
        let expected = ["web-app", "web-app/tools"].map(|path| at(&scan, &sample, path).id());
        assert_eq!(inside, expected);
        assert_eq!(
            repositories.last_commit(at(&scan, &sample, "notes/build")),
            Some(1_700_000_000)
        );
    }
}
