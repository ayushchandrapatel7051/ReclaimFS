//! Files that a build copied from the project as they are, whatever they hold.

use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::io::Read;

use super::super::strangers::{ending, path_from, text};
use super::super::view::DirView;
use crate::open::open;
use crate::tree::{Kind, NodeRef};

/// Pictures and media are too many and too large to read. Path and size have to do for them.
pub(super) const MEDIA: [&str; 14] = [
    "png", "jpg", "jpeg", "gif", "svg", "webp", "avif", "bmp", "mp3", "mp4", "webm", "ogg", "wav",
    "m4a",
];
/// The longest file that is compared byte for byte.
const LONGEST: u64 = 4 * 1024 * 1024;
/// A project with more entries than this is hardly one. A build directory can lie in a home directory, and
/// then nothing is taken for a copy, which only asks for a look.
const MOST_ENTRIES: usize = if cfg!(test) { 1_000 } else { 200_000 };

/// The files of a project that a build can copy: those directly in it, and everything in some of its
/// directories. A copy has the same path from one of those, the same size and, unless it is a picture,
/// the same content. A copy with a hash in its name has the name without it.
pub(in super::super) struct Copies<'a> {
    project: Option<DirView<'a>>,
    /// `None` for all directories of the project.
    roots: Option<&'static [&'static str]>,
    output: NodeRef<'a>,
    /// Only collected if something has to be explained.
    files: OnceCell<Sources<'a>>,
}

#[derive(Default)]
struct Sources<'a> {
    by_path: HashMap<(String, u64), NodeRef<'a>>,
    by_name: HashMap<(String, u64), NodeRef<'a>>,
    names: HashSet<String>,
}

impl<'a> Copies<'a> {
    /// The copies of the project around `output`.
    pub(in super::super) fn of(
        output: DirView<'a>,
        roots: Option<&'static [&'static str]>,
    ) -> Self {
        Self {
            project: output.parent(),
            roots,
            output: output.node(),
            files: OnceCell::new(),
        }
    }

    /// Whether the project has a file of this name.
    pub(in super::super) fn has_name(&self, name: &str) -> bool {
        self.sources().names.contains(name)
    }

    /// Whether a file below the output is a copy of one of the project. `without_hash` is its name
    /// without the hash that a bundler added, if it has one.
    pub(in super::super) fn explain(&self, entry: NodeRef<'_>, without_hash: Option<&str>) -> bool {
        let sources = self.sources();
        if sources.by_path.is_empty() {
            return false;
        }
        // Frameworks copy into directories of their own, such as `public` in the output.
        let path = path_from(self.output, entry);
        let size = entry.apparent_bytes();
        std::iter::once(0)
            .chain(path.match_indices('/').map(|(at, _)| at + 1))
            .filter_map(|start| sources.by_path.get(&(path[start..].to_owned(), size)))
            .chain(without_hash.and_then(|name| sources.by_name.get(&(name.to_owned(), size))))
            .any(|&source| {
                MEDIA.contains(&ending(text(entry)).as_str()) || has_same_content(source, entry)
            })
    }

    fn sources(&self) -> &Sources<'a> {
        self.files.get_or_init(|| self.collect())
    }

    fn collect(&self) -> Sources<'a> {
        let mut sources = Sources::default();
        let Some(project) = self.project else {
            return sources;
        };
        let mut add = |directory: NodeRef<'a>, entry: NodeRef<'a>| {
            if entry.kind() == Kind::File {
                let size = entry.apparent_bytes();
                let name = text(entry).to_owned();
                sources.names.insert(name.clone());
                sources.by_name.insert((name, size), entry);
                sources
                    .by_path
                    .insert((path_from(directory, entry), size), entry);
            }
        };
        let project = project.node();
        let directories: Vec<_> = if let Some(roots) = self.roots {
            for entry in project.children() {
                add(project, entry);
            }
            roots
                .iter()
                .filter_map(|name| project.child(name.as_ref()))
                .collect()
        } else {
            vec![project]
        };
        let mut count = 0;
        for directory in directories {
            let mut below = directory.descendants();
            while let Some(entry) = below.next() {
                if entry.id() == self.output.id() {
                    below.skip_contents();
                } else {
                    add(directory, entry);
                }
                count += 1;
                if count > MOST_ENTRIES {
                    return Sources::default();
                }
            }
        }
        sources
    }
}

fn has_same_content(one: NodeRef<'_>, other: NodeRef<'_>) -> bool {
    let size = one.apparent_bytes();
    // Opening a file of another user would change its access time.
    if size > LONGEST || !one.is_owned() || !other.is_owned() {
        return false;
    }
    let read = |file: NodeRef<'_>| {
        let mut bytes = Vec::new();
        open(&file.path())
            .and_then(|opened| opened.take(size + 1).read_to_end(&mut bytes))
            .ok()?;
        Some(bytes)
    };
    read(one).is_some_and(|bytes| read(other) == Some(bytes))
}
