//! Recognises caches that say so with a `CACHEDIR.TAG` file, and the caches of ccache, sccache, Bazel
//! and tools that check Python code.

use super::finding::{Confidence, Ecosystem, Group, Recognised};
use super::strangers::{Verdict, also_holds, foreign_below, is_one_of, is_version, text};
use super::survey::is_manifest;
use super::view::DirView;
use super::{Clue, Detector};
use crate::tree::Kind;

/// The tag comes last, so that a cache of a known tool is called by its name.
pub(super) const DETECTORS: &[&dyn Detector] = &[&Ccache, &Sccache, &Bazel, &PythonTools, &Tagged];

/// What the file has to start with, see <https://bford.info/cachedir/>.
const SIGNATURE: &str = "Signature: 8a477f597d28d172789f06886806bc55";

/// The contents of the tag, if the directory has a valid one.
fn read_tag(directory: DirView<'_>) -> Option<String> {
    let tag = directory.read_text("CACHEDIR.TAG")?;
    tag.starts_with(SIGNATURE).then_some(tag)
}

fn is_hex(name: &str, length: usize) -> bool {
    name.len() == length && name.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// The compiled results that ccache keeps.
struct Ccache;

impl Detector for Ccache {
    fn id(&self) -> &'static str {
        "ccache"
    }

    fn clues(&self) -> &'static [Clue] {
        &[Clue::Named("ccache"), Clue::Named(".ccache")]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        // Sixteen directories from 0 to f, each with its counters.
        if !directory
            .directories()
            .any(|entry| is_hex(entry.name(), 1) && entry.has_file("stats"))
        {
            return None;
        }
        let mut found = Recognised::new("ccache cache", Group::Cache, Ecosystem::Cpp);
        found.evidence = vec!["It holds numbered folders with the counters of ccache.".into()];
        found.cleanup = Some("ccache --clear".into());
        if directory.has_file("ccache.conf") {
            let reason = "It holds ccache.conf, the settings of ccache.";
            found.review.push(reason.into());
        }
        let has_other = directory.node().children().any(|entry| {
            let name = entry.name().to_str().unwrap_or_default();
            !is_hex(name, 1) && !["ccache.conf", "tmp", "lock", "CACHEDIR.TAG"].contains(&name)
        });
        if has_other {
            let reason = "It also holds files that ccache does not usually write.";
            found.review.push(reason.into());
        }
        Some(found)
    }
}

/// The compiled results that sccache keeps.
struct Sccache;

impl Detector for Sccache {
    fn id(&self) -> &'static str {
        "sccache"
    }

    fn clues(&self) -> &'static [Clue] {
        &[Clue::Named("sccache")]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        let only_its_own = directory.node().children().all(|entry| {
            let name = entry.name().to_str().unwrap_or_default();
            is_hex(name, 1)
                || name == "preprocessor"
                || name == "CACHEDIR.TAG"
                || name.starts_with(".sccachetmp")
        });
        // A result is stored as `a/b/ab…`, named by its hash.
        let holds_result = directory.directories().any(|first| {
            first.directories().any(|second| {
                let start = [first.name(), second.name()].concat();
                second.node().children().any(|file| {
                    let name = file.name().to_str().unwrap_or_default();
                    file.kind() == Kind::File && is_hex(name, 64) && name.starts_with(&start)
                })
            })
        });
        if !only_its_own || !holds_result {
            return None;
        }
        let mut found = Recognised::new("sccache cache", Group::Cache, Ecosystem::Other);
        found.evidence =
            vec!["It holds results named by their hash, as sccache stores them.".into()];
        Some(found)
    }
}

/// What Bazel built and downloaded for one workspace.
struct Bazel;

impl Detector for Bazel {
    fn id(&self) -> &'static str {
        "bazel-output-base"
    }

    fn clues(&self) -> &'static [Clue] {
        &[Clue::Holds("execroot")]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        // `_bazel_<user>/<MD5 of the path of the workspace>`.
        if !directory.parent()?.name().starts_with("_bazel_") || !is_hex(directory.name(), 32) {
            return None;
        }
        directory.directory("execroot")?;
        directory.directory("action_cache")?;
        let mut found = Recognised::new("Bazel build output", Group::Cache, Ecosystem::Other);
        found.evidence =
            vec!["It holds execroot and action_cache, in the folders where Bazel builds.".into()];
        found.cleanup = Some("bazel clean --expunge".into());
        found.restoration.downloads = true;
        found
            .review
            .extend(also_holds(&not_in_output_base(directory), "Bazel"));
        Some(found)
    }
}

/// The names that mypy, pytest and Ruff give the cache in a project.
const PYTHON_TOOLS: [(&str, &str); 3] = [
    (".mypy_cache", "mypy cache"),
    (".pytest_cache", "pytest cache"),
    (".ruff_cache", "Ruff cache"),
];

/// What tools that check Python code remember between two runs.
struct PythonTools;

impl Detector for PythonTools {
    fn id(&self) -> &'static str {
        "python-tool-cache"
    }

    fn clues(&self) -> &'static [Clue] {
        &[
            Clue::Named(".mypy_cache"),
            Clue::Named(".pytest_cache"),
            Clue::Named(".ruff_cache"),
        ]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        let (name, title) = PYTHON_TOOLS
            .into_iter()
            .find(|(name, _)| directory.name() == *name)?;
        read_tag(directory)?;
        let mut found = Recognised::new(title, Group::Cache, Ecosystem::Python);
        found.evidence = vec![format!("It is called {name} and tagged as a cache.")];
        let tool = title.strip_suffix(" cache").unwrap_or(title);
        found
            .review
            .extend(also_holds(&not_in_tool_cache(directory, name), tool));
        Some(found)
    }
}

/// What does not belong into the top of the cache of mypy, pytest or Ruff.
fn not_in_tool_cache(cache: DirView<'_>, tool: &str) -> Vec<String> {
    foreign_below(cache, (), |(), entry| {
        let is_version_directory = entry.kind() == Kind::Directory && is_version(text(entry));
        let own: &[&str] = match tool {
            ".pytest_cache" => &["README.md", "v/"],
            ".mypy_cache" => &[
                "cache.db*",
                "cache*.db",
                "missing_stubs",
                "@plugins_snapshot.json",
            ],
            _ => &["content/"],
        };
        if is_one_of(entry, &["CACHEDIR.TAG", ".gitignore"])
            || is_one_of(entry, own)
            || tool != ".pytest_cache" && is_version_directory
        {
            Verdict::Own
        } else {
            Verdict::Foreign
        }
    })
}

/// What does not belong into an output base of Bazel.
fn not_in_output_base(base: DirView<'_>) -> Vec<String> {
    const OWN: [&str; 19] = [
        "execroot/",
        "action_cache/",
        "external/",
        "server/",
        "sandbox/",
        "bazel-workers/",
        "outputservice/",
        "javatmp/",
        "_tmp/",
        "install",
        "lock",
        "DO_NOT_BUILD_HERE",
        "README",
        "command*.log",
        "command*.gz",
        "java.log*",
        "java.log",
        "rule_classes",
        "makeprof",
    ];
    foreign_below(base, (), |(), entry| {
        if is_one_of(entry, &OWN) {
            Verdict::Own
        } else {
            Verdict::Foreign
        }
    })
}

/// A directory that is tagged as a cache.
///
/// Anyone can put the tag into a directory, for example to keep their own data out of backups. So it
/// is never of low risk, and counts as work of the user in a repository.
struct Tagged;

impl Detector for Tagged {
    fn id(&self) -> &'static str {
        "tagged-cache"
    }

    fn clues(&self) -> &'static [Clue] {
        &[Clue::Holds("CACHEDIR.TAG")]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        let tag = read_tag(directory)?;
        // The folder of all caches holds those that are known better. A project is not a cache, and
        // neither is what has a repository in it.
        let node = directory.node();
        if directory.name() == ".cache"
            || node.children().any(|entry| is_manifest(entry.name()))
            || node.descendants().any(|entry| entry.name() == ".git")
        {
            return None;
        }
        let mut found = Recognised::new("Cache", Group::Cache, Ecosystem::Other);
        found.confidence = Confidence::Inferred;
        found.owns_contents = false;
        found.evidence = vec!["It holds CACHEDIR.TAG, which marks a cache.".into()];
        found.evidence.extend(creator(&tag));
        let reason = "Anyone can add this tag, also to keep their own files out of backups.";
        found.review = vec![reason.into()];
        Some(found)
    }

    fn is_weak(&self) -> bool {
        true
    }
}

/// The comment in which many tools name themselves, if it is one short line of plain text.
fn creator(tag: &str) -> Option<String> {
    let line = tag
        .lines()
        .filter_map(|line| line.strip_prefix('#'))
        .find(|line| line.contains("created by"))?
        .trim()
        .trim_end_matches('.');
    let is_plain = line.len() <= 100 && line.chars().all(|c| c == ' ' || c.is_ascii_graphic());
    is_plain.then(|| format!("The tag says: {line}."))
}

#[cfg(test)]
mod tests {
    use super::super::testing::Sample;
    use super::super::{AnalysisOptions, Places};
    use super::*;

    #[test]
    fn a_tag_gives_way_to_what_is_known_better() {
        let sample = Sample::new(&[
            ("tools/CACHEDIR.TAG", SIGNATURE),
            ("tools/ccache/0/stats", ""),
            ("tools/thumbnails/CACHEDIR.TAG", SIGNATURE),
            ("tools/thumbnails/small/CACHEDIR.TAG", SIGNATURE),
            ("tools/notes.txt", ""),
        ]);
        let found = sample.recognise(DETECTORS);
        let paths: Vec<_> = found.keys().collect();
        assert_eq!(paths, ["tools/ccache", "tools/thumbnails"]);
    }

    #[test]
    fn a_tag_does_not_make_a_cache_of_where_the_user_keeps_things() {
        let sample = Sample::new(&[
            ("disk/CACHEDIR.TAG", SIGNATURE),
            ("disk/Downloads/CACHEDIR.TAG", SIGNATURE),
            ("disk/Downloads/thumbnails/CACHEDIR.TAG", SIGNATURE),
        ]);
        let places = Places {
            downloads: Some(sample.path().join("disk/Downloads")),
            ..Places::default()
        };
        let options = AnalysisOptions {
            places,
            ..AnalysisOptions::default()
        };
        let found = sample.analyse(&options).findings;
        let paths: Vec<_> = found.into_iter().map(|finding| finding.path).collect();
        assert_eq!(paths, [sample.path().join("disk/Downloads/thumbnails")]);
    }

    #[test]
    fn a_tag_makes_a_cache_that_needs_a_look() {
        let tag = format!("{SIGNATURE}\n# This file is a cache directory tag created by tool.\n");
        let wrong = "Signature: 0\n";
        let sample = Sample::new(&[
            ("data/a/CACHEDIR.TAG", &tag),
            ("data/bare/CACHEDIR.TAG", SIGNATURE),
            ("data/wrong/CACHEDIR.TAG", wrong),
            ("web-app/CACHEDIR.TAG", &tag),
            ("web-app/package.json", "{}"),
            ("work/CACHEDIR.TAG", &tag),
            ("work/old/.git/HEAD", ""),
            (".cache/CACHEDIR.TAG", &tag),
            ("data/linked/", ""),
        ]);
        std::os::unix::fs::symlink(
            "../a/CACHEDIR.TAG",
            sample.path().join("data/linked/CACHEDIR.TAG"),
        )
        .unwrap();
        let found = sample.recognise(DETECTORS);
        assert_eq!(found.keys().collect::<Vec<_>>(), ["data/a", "data/bare"]);
        let cache = &found["data/a"];
        assert_eq!(cache.confidence, Confidence::Inferred);
        assert_eq!(cache.review.len(), 1);
        assert!(!cache.owns_contents);
        assert_eq!(
            cache.evidence[1],
            "The tag says: This file is a cache directory tag created by tool."
        );
        assert_eq!(found["data/bare"].evidence.len(), 1);
    }

    #[test]
    fn caches_of_known_tools_are_recognised_by_their_layout() {
        let hash = format!("ab{}", "0".repeat(62));
        let base = "0123456789abcdef0123456789abcdef";
        let sample = Sample::new(&[
            ("ccache/0/stats", ""),
            ("sccache/a/b/", ""),
            (&format!("sccache/a/b/{hash}"), ""),
            (&format!("_bazel_user/{base}/execroot/"), ""),
            (&format!("_bazel_user/{base}/action_cache/"), ""),
            ("ml-lab/.pytest_cache/CACHEDIR.TAG", SIGNATURE),
            ("ml-lab/.ruff_cache/CACHEDIR.TAG", SIGNATURE),
            // Near misses.
            ("ml-lab/.mypy_cache/notes.md", ""),
            ("config/ccache/ccache.conf", ""),
            ("notes/sccache/a/b/todo.txt", ""),
            (&format!("project/{base}/execroot/"), ""),
            (&format!("project/{base}/action_cache/"), ""),
            // Found, but to be looked at.
            ("own/.ccache/0/stats", ""),
            ("own/.ccache/ccache.conf", "max_size = 5G\n"),
        ]);
        let found = sample.recognise(DETECTORS);
        let titles: Vec<_> = found
            .iter()
            .map(|(path, c)| (path.as_str(), c.title))
            .collect();
        assert_eq!(
            titles,
            [
                (&*format!("_bazel_user/{base}"), "Bazel build output"),
                ("ccache", "ccache cache"),
                ("ml-lab/.pytest_cache", "pytest cache"),
                ("ml-lab/.ruff_cache", "Ruff cache"),
                ("own/.ccache", "ccache cache"),
                ("sccache", "sccache cache"),
            ]
        );
        assert_eq!(found["ccache"].review.len(), 0);
        assert_eq!(found["own/.ccache"].review.len(), 1);
    }
}
