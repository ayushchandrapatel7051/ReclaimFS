//! What lies in a directory of a tool although the tool did not put it there.
//!
//! People keep results, notes and settings in build folders and next to packages. Nothing brings those
//! back, so a directory that holds something its tool does not write is not of low risk. Only a list of
//! what the tool does write can tell, because the names of the rest can be anything.

use std::ffi::OsStr;
use std::path::Path;

use super::view::DirView;
use crate::tree::{Kind, NodeRef};

/// Names what lies directly in a directory and is not the tool's, as a sentence. `None` if there is
/// nothing.
pub(super) fn strangers<'a>(
    directory: DirView<'a>,
    tool: &str,
    is_own: impl Fn(NodeRef<'a>) -> bool,
) -> Option<String> {
    let mut names: Vec<String> = directory
        .node()
        .children()
        .filter(|entry| !is_own(*entry))
        .map(|entry| entry.name().display().to_string())
        .collect();
    names.sort_unstable();
    also_holds(&names, tool)
}

/// What a layout says about one entry.
#[derive(Debug, Clone, Copy)]
pub(super) enum Verdict<C> {
    /// The tool writes it. What is in it is not looked at.
    Own,
    /// A directory that the tool writes, of which it is known what belongs into it.
    Look(C),
    /// The tool does not write it.
    Foreign,
}

/// Names everything below a directory that does not fit the layout of its tool, by the path from the
/// directory. `judge` gets every entry with what its directory is. A directory without any file in it
/// is not named, and neither is a link: there is no content in them to lose.
pub(super) fn foreign_below<'a, C: Copy>(
    directory: DirView<'a>,
    context: C,
    mut judge: impl FnMut(C, NodeRef<'a>) -> Verdict<C>,
) -> Vec<String> {
    let root = directory.node();
    let mut names = Vec::new();
    let mut open = vec![(root, context)];
    while let Some((folder, context)) = open.pop() {
        for entry in folder.children() {
            let is_directory = entry.kind() == Kind::Directory;
            match judge(context, entry) {
                Verdict::Look(context) if is_directory => open.push((entry, context)),
                Verdict::Own | Verdict::Look(_) => {}
                Verdict::Foreign if is_directory && entry.file_count() == 0 => {}
                Verdict::Foreign if matches!(entry.kind(), Kind::Symlink | Kind::Other) => {}
                Verdict::Foreign => names.push(path_from(root, entry)),
            }
        }
    }
    names.sort_unstable();
    names
}

/// The path of an entry from a directory that holds it, for a sentence.
pub(super) fn path_from(directory: NodeRef<'_>, entry: NodeRef<'_>) -> String {
    let mut steps: Vec<_> = std::iter::once(entry)
        .chain(entry.ancestors())
        .take_while(|step| step.id() != directory.id())
        .map(|step| step.name().display().to_string())
        .collect();
    steps.reverse();
    steps.join("/")
}

/// The name of an entry as text. Empty if it is not, since no tool uses such a name.
pub(super) fn text(entry: NodeRef<'_>) -> &str {
    entry.name().to_str().unwrap_or_default()
}

/// The ending of a name in small letters, empty if it has none.
pub(super) fn ending(name: &str) -> String {
    Path::new(name)
        .extension()
        .and_then(OsStr::to_str)
        .map_or_else(String::new, str::to_ascii_lowercase)
}

/// Whether a name is made of hexadecimal digits, at least this many.
pub(super) fn is_hex(name: &str, at_least: usize) -> bool {
    name.len() >= at_least && name.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// Whether a name is one of these words with a number after a dash or directly, such as `jars-9`.
pub(super) fn is_numbered(name: &str, words: &[&str]) -> bool {
    words.iter().any(|word| {
        name.strip_prefix(word).is_some_and(|rest| {
            let number = rest.strip_prefix('-').unwrap_or(rest);
            !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
        })
    })
}

/// Whether a name is a version, such as `9.2.0` or `8.0-rc-1`.
pub(super) fn is_version(name: &str) -> bool {
    let number = name.split('-').next().unwrap_or_default();
    number.contains('.')
        && number
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
}

/// Says which entries a tool did not put somewhere.
pub(super) fn also_holds(names: &[String], tool: &str) -> Option<String> {
    let (first, others) = names.split_first()?;
    Some(match others.len() {
        0 => format!("It also holds {first}, which {tool} did not put there."),
        count => format!("It also holds {first} and {count} more, which {tool} did not put there."),
    })
}

/// Whether an entry is one of these. A pattern is a name in which one `*` can stand for any text, also
/// none. With a `/` at its end it is for directories, and without one for everything else.
pub(super) fn is_one_of(entry: NodeRef<'_>, patterns: &[&str]) -> bool {
    // No tool uses a name that is not text.
    let Some(name) = entry.name().to_str() else {
        return false;
    };
    let is_directory = entry.kind() == Kind::Directory;
    patterns.iter().any(|pattern| {
        let (pattern, of_directory) = pattern
            .strip_suffix('/')
            .map_or((*pattern, false), |pattern| (pattern, true));
        of_directory == is_directory
            && pattern
                .split_once('*')
                .map_or(name == pattern, |(start, end)| {
                    name.len() >= start.len() + end.len()
                        && name.starts_with(start)
                        && name.ends_with(end)
                })
    })
}

#[cfg(test)]
mod tests {
    use super::super::testing::Sample;
    use super::*;

    #[test]
    fn what_is_not_on_the_list_is_named_once_and_the_rest_is_counted() {
        let sample = Sample::new(&[
            ("target/debug/tool", ""),
            ("target/x86_64-unknown-linux-gnu/debug/tool", ""),
            ("target/.rustc_info.json", "{}"),
        ]);
        let own = ["debug/", "*-linux-gnu/", ".rustc_info.json"];
        let said = |sample: &Sample| {
            let scan = sample.scan();
            let target = DirView::new(scan.tree.root()).directory("target").unwrap();
            strangers(target, "Cargo", |entry| is_one_of(entry, &own))
        };
        assert_eq!(said(&sample), None);

        sample.add("target/results.csv", "1");
        let one = "It also holds results.csv, which Cargo did not put there.";
        assert_eq!(said(&sample).as_deref(), Some(one));

        // A file is not taken for the directory of that name, and the reverse.
        sample.add("target/a/debug", "");
        sample.add("target/release", "");
        let more = "It also holds a and 2 more, which Cargo did not put there.";
        assert_eq!(said(&sample).as_deref(), Some(more));
    }

    #[test]
    fn a_star_does_not_count_the_same_letters_twice() {
        let sample = Sample::new(&[("ab", ""), ("abba", "")]);
        let scan = sample.scan();
        let root = DirView::new(scan.tree.root());
        assert!(!is_one_of(root.child("ab").unwrap(), &["ab*ba"]));
        assert!(is_one_of(root.child("abba").unwrap(), &["ab*ba"]));
    }
}
