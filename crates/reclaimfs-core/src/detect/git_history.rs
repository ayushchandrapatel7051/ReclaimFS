//! Recognises the histories of Git repositories.

use super::finding::{Ecosystem, Group, Recognised};
use super::view::DirView;
use super::{Clue, Detector};
use crate::tree::{Kind, NodeRef};

pub(super) const DETECTORS: &[&dyn Detector] = &[&History];

/// The number of loose objects above which `git gc` packs them by default.
const MANY_LOOSE_OBJECTS: usize = 6700;

/// The `.git` directory of a repository.
struct History;

impl Detector for History {
    fn id(&self) -> &'static str {
        "git-history"
    }

    fn clues(&self) -> &'static [Clue] {
        &[Clue::Named(".git")]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        if directory.name() != ".git" || !directory.has_file("HEAD") {
            return None;
        }
        let objects = directory.directory("objects")?;
        directory.directory("refs")?;

        let mut found = Recognised::new("Git history", Group::History, Ecosystem::Git);
        found.owns_contents = true;
        found.evidence = vec!["It holds HEAD, objects and refs, which Git writes.".into()];

        // A loose object is a file in a directory named after the first two digits of its hash.
        let loose: usize = objects
            .directories()
            .filter(|part| {
                let name = part.name();
                name.len() == 2 && name.bytes().all(|byte| byte.is_ascii_hexdigit())
            })
            .map(|part| files(part).count())
            .sum();
        if loose > MANY_LOOSE_OBJECTS {
            found.evidence.push(format!(
                "It holds {loose} loose objects, more than the {MANY_LOOSE_OBJECTS} at which git gc \
                 packs them."
            ));
        }
        if directory
            .directory("lfs")
            .is_some_and(|lfs| lfs.directory("objects").is_some())
        {
            let evidence = "Git LFS keeps copies of large files in it.";
            found.evidence.push(evidence.into());
        }
        let unfinished = objects.directory("pack").map_or(0, |pack| {
            files(pack)
                .filter(|name| name.as_encoded_bytes().starts_with(b"tmp_"))
                .count()
        });
        match unfinished {
            0 => {}
            1 => found.evidence.push("It holds an unfinished pack.".into()),
            _ => found
                .evidence
                .push(format!("It holds {unfinished} unfinished packs.")),
        }
        if loose > MANY_LOOSE_OBJECTS || unfinished > 0 {
            found.cleanup = Some("git gc".into());
        }
        Some(found)
    }
}

/// The names of the files directly in a directory.
fn files(directory: DirView<'_>) -> impl Iterator<Item = &std::ffi::OsStr> {
    directory
        .node()
        .children()
        .filter(|entry| entry.kind() == Kind::File)
        .map(NodeRef::name)
}

#[cfg(test)]
mod tests {
    use super::super::testing::Sample;
    use super::*;

    const REPOSITORY: [(&str, &str); 3] = [
        ("web-app/.git/HEAD", "ref: refs/heads/main\n"),
        ("web-app/.git/objects/ab/cdef", "x"),
        ("web-app/.git/refs/", ""),
    ];

    #[test]
    fn a_history_is_recognised_and_needs_no_cleanup() {
        let found = Sample::new(&REPOSITORY).recognise(DETECTORS);
        let history = &found["web-app/.git"];
        assert_eq!(history.title, "Git history");
        assert_eq!(history.group, Group::History);
        assert_eq!(history.evidence.len(), 1);
        assert_eq!(history.cleanup, None);
    }

    #[test]
    fn what_is_no_repository_is_left_alone() {
        let sample = Sample::new(&[
            // A file, as in a linked working tree.
            ("copy/.git", "gitdir: ../web-app/.git/worktrees/copy"),
            // Without refs, without objects and without HEAD.
            ("a/.git/HEAD", ""),
            ("a/.git/objects/", ""),
            ("b/.git/HEAD", ""),
            ("b/.git/refs/", ""),
            ("c/.git/objects/", ""),
            ("c/.git/refs/", ""),
            // A bare repository, which has no such name.
            ("d.git/HEAD", ""),
            ("d.git/objects/", ""),
            ("d.git/refs/", ""),
        ]);
        assert_eq!(sample.recognise(DETECTORS).len(), 0);
    }

    #[test]
    fn what_git_gc_can_do_something_about_is_told() {
        let sample = Sample::new(&REPOSITORY);
        sample.add("web-app/.git/objects/pack/tmp_pack_a1", "x");
        sample.add("web-app/.git/lfs/objects/ab/cd/abcd", "large");
        let history = &sample.recognise(DETECTORS)["web-app/.git"];
        assert_eq!(history.cleanup.as_deref(), Some("git gc"));
        assert_eq!(
            history.evidence[1],
            "Git LFS keeps copies of large files in it."
        );
        assert_eq!(history.evidence[2], "It holds an unfinished pack.");

        let sample = Sample::new(&REPOSITORY);
        // One is there already.
        for number in 0..MANY_LOOSE_OBJECTS {
            sample.add(&format!("web-app/.git/objects/cd/{number}"), "");
        }
        let history = &sample.recognise(DETECTORS)["web-app/.git"];
        assert_eq!(
            history.evidence[1],
            "It holds 6701 loose objects, more than the 6700 at which git gc packs them."
        );
        assert_eq!(history.cleanup.as_deref(), Some("git gc"));
    }
}
