//! A directory of a scan as a detector sees it: names from the scan, contents from the disk.

use std::ffi::OsStr;
use std::fs::{self, OpenOptions};
use std::io::{self, Read};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use rustix::fs::OFlags;
use toml_edit::DocumentMut;

use crate::tree::{Kind, NodeRef};

/// The longest file that is read. Files that describe a project are far shorter.
const LONGEST_FILE: u64 = 4 * 1024 * 1024;

/// A directory that a detector looks at.
#[derive(Debug, Clone, Copy)]
pub(super) struct DirView<'a>(NodeRef<'a>);

impl<'a> DirView<'a> {
    pub(super) fn new(directory: NodeRef<'a>) -> Self {
        Self(directory)
    }

    pub(super) fn node(self) -> NodeRef<'a> {
        self.0
    }

    /// Its name. Empty if that is not valid UTF-8, since no tool uses such a name.
    pub(super) fn name(self) -> &'a str {
        // The name of the scanned directory is its whole path.
        let name = Path::new(self.0.name()).file_name().unwrap_or_default();
        name.to_str().unwrap_or_default()
    }

    /// The directory that holds it. `None` for the scanned one, since nothing is known about what is
    /// around it.
    pub(super) fn parent(self) -> Option<Self> {
        self.0.parent().map(Self)
    }

    /// The directories around it, from the one that holds it to the scanned one.
    pub(super) fn ancestors(self) -> impl Iterator<Item = Self> {
        self.0.ancestors().map(Self)
    }

    /// Whether a directory around it has a name that starts with a dot. Its own name does not count, as
    /// in `.venv`, nor does that of the scanned directory, because the user chose it.
    pub(super) fn is_in_hidden(self) -> bool {
        self.ancestors()
            .any(|directory| directory.0.parent().is_some() && directory.name().starts_with('.'))
    }

    /// Whether it lies in the packages that npm or pip installed. What is in there is a part of a
    /// package, whatever it is called.
    pub(super) fn is_in_package(self) -> bool {
        self.ancestors().any(|directory| {
            matches!(
                directory.name(),
                "node_modules" | "site-packages" | "dist-packages"
            )
        })
    }

    /// The entry with this name directly in it.
    pub(super) fn child(self, name: &str) -> Option<NodeRef<'a>> {
        self.0.child(OsStr::new(name))
    }

    /// Whether it holds a file with this name. A symlink counts as well: where it leads is not known,
    /// but somebody put it there in place of the file.
    pub(super) fn has_file(self, name: &str) -> bool {
        self.child(name)
            .is_some_and(|entry| matches!(entry.kind(), Kind::File | Kind::Symlink))
    }

    /// The directory with this name directly in it.
    pub(super) fn directory(self, name: &str) -> Option<Self> {
        self.child(name)
            .filter(|entry| entry.kind() == Kind::Directory)
            .map(Self)
    }

    /// The nearest directory that holds one of these files, starting with this one, and the first of the
    /// names that it has. It does not look outside of the repository that this directory lies in, so
    /// that a stray file further up does not count.
    pub(super) fn nearest_with(self, names: &[&'static str]) -> Option<(Self, &'static str)> {
        let mut done = false;
        std::iter::once(self)
            .chain(self.ancestors())
            .take_while(|directory| {
                !std::mem::replace(&mut done, directory.child(".git").is_some())
            })
            .find_map(|directory| {
                let name = names.iter().find(|name| directory.has_file(name))?;
                Some((directory, *name))
            })
    }

    /// The directories directly in it, in no particular order.
    pub(super) fn directories(self) -> impl Iterator<Item = Self> {
        self.0
            .children()
            .filter(|entry| entry.kind() == Kind::Directory)
            .map(Self)
    }

    /// Reads a file directly in it. `None` if there is none, if it is too long, or if it cannot be
    /// read. The access time stays as it is, and a symlink is not followed.
    pub(super) fn read(self, name: &str) -> Option<Vec<u8>> {
        // Opens only what the scan saw as a file.
        self.child(name)
            .filter(|entry| entry.kind() == Kind::File)?;
        read(&self.0.path().join(name)).ok()
    }

    /// Where a symlink directly in it leads. A relative target starts at this directory, and `..` in it
    /// is not resolved.
    pub(super) fn link(self, name: &str) -> Option<PathBuf> {
        self.child(name)
            .filter(|entry| entry.kind() == Kind::Symlink)?;
        let directory = self.0.path();
        let target = fs::read_link(directory.join(name)).ok()?;
        Some(directory.join(target))
    }

    /// Reads a file as text. Bytes that are not valid UTF-8 are replaced.
    pub(super) fn read_text(self, name: &str) -> Option<String> {
        let bytes = self.read(name)?;
        Some(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// Reads a JSON file. `None` also if it is not valid.
    pub(super) fn read_json(self, name: &str) -> Option<serde_json::Value> {
        serde_json::from_slice(&self.read(name)?).ok()
    }

    /// Reads a TOML file. `None` also if it is not valid.
    pub(super) fn read_toml(self, name: &str) -> Option<DocumentMut> {
        self.read_text(name)?.parse().ok()
    }
}

fn read(path: &Path) -> io::Result<Vec<u8>> {
    let open = |flags: OFlags| {
        // Should a pipe have taken the place of the file, opening it must not wait for a writer.
        let flags = flags | OFlags::NOFOLLOW | OFlags::NONBLOCK;
        OpenOptions::new()
            .read(true)
            .custom_flags(flags.bits().cast_signed())
            .open(path)
    };
    // Linux allows it only for files of the user.
    let file = open(OFlags::NOATIME).or_else(|_| open(OFlags::empty()))?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("not a regular file"));
    }
    let mut bytes = Vec::new();
    file.take(LONGEST_FILE + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LONGEST_FILE {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::super::testing::Sample;
    use super::*;
    use crate::scan::Scan;

    fn view<'a>(scan: &'a Scan, sample: &Sample, path: &str) -> DirView<'a> {
        DirView::new(scan.tree.find(&sample.path().join(path)).unwrap())
    }

    #[test]
    fn files_are_read_only_where_the_scan_saw_a_file() {
        let sample = Sample::new(&[
            ("web-app/package.json", r#"{"name":"web-app"}"#),
            ("web-app/broken.json", "{"),
            ("web-app/settings.toml", "[tool]\nname = \"a\"\n"),
            ("web-app/src/", ""),
        ]);
        symlink("package.json", sample.path().join("web-app/link.json")).unwrap();
        let too_long = "x".repeat(usize::try_from(LONGEST_FILE).unwrap() + 1);
        sample.add("web-app/long.txt", &too_long);
        let scan = sample.scan();
        let app = view(&scan, &sample, "web-app");

        assert_eq!(app.read_json("package.json").unwrap()["name"], "web-app");
        assert_eq!(
            app.read_toml("settings.toml").unwrap()["tool"]["name"].as_str(),
            Some("a")
        );
        for unreadable in [
            "broken.json",
            "missing.json",
            "src",
            "link.json",
            "long.txt",
        ] {
            assert!(app.read_json(unreadable).is_none(), "{unreadable}");
        }
        assert!(app.has_file("package.json") && app.has_file("link.json"));
        assert!(!app.has_file("src") && app.directory("src").is_some());
        assert_eq!(
            app.directories().map(DirView::name).collect::<Vec<_>>(),
            ["src"]
        );
        assert_eq!(app.parent().unwrap().node().id(), scan.tree.root().id());
        assert!(app.parent().unwrap().parent().is_none());
    }

    #[test]
    fn a_lockfile_is_looked_for_up_to_the_root_of_the_repository() {
        let sample = Sample::new(&[
            ("yarn.lock", ""),
            ("shop/.git/HEAD", ""),
            ("shop/package-lock.json", ""),
            ("shop/packages/ui/package.json", ""),
            ("shop/packages/api/.git/HEAD", ""),
            ("loose/package.json", ""),
        ]);
        let scan = sample.scan();
        let nearest = |path| {
            let found =
                view(&scan, &sample, path).nearest_with(&["yarn.lock", "package-lock.json"]);
            found.map(|(directory, name)| (directory.name(), name))
        };
        assert_eq!(
            nearest("shop/packages/ui"),
            Some(("shop", "package-lock.json"))
        );
        assert_eq!(nearest("shop"), Some(("shop", "package-lock.json")));
        assert_eq!(nearest("shop/packages/api"), None);
        assert_eq!(nearest("loose").unwrap().1, "yarn.lock");
    }

    #[test]
    fn a_link_says_where_it_leads() {
        let sample = Sample::new(&[(".venv/bin/", ""), (".venv/pyvenv.cfg", "")]);
        let bin = sample.path().join(".venv/bin");
        symlink("/usr/bin/python3", bin.join("python")).unwrap();
        symlink("python", bin.join("python3")).unwrap();
        let scan = sample.scan();
        let view = view(&scan, &sample, ".venv/bin");
        assert_eq!(view.link("python"), Some("/usr/bin/python3".into()));
        assert_eq!(view.link("python3"), Some(bin.join("python")));
        assert_eq!(view.link("pip"), None);
        assert_eq!(view.parent().unwrap().link("pyvenv.cfg"), None);
    }

    #[test]
    fn a_dot_hides_everything_below_but_not_the_scanned_directory() {
        let sample = Sample::new(&[
            (".editor/extensions/lint/node_modules/a/dist/", ""),
            ("web-app/dist/", ""),
        ]);
        let scan = sample.scan();
        let is_in_hidden = |path| view(&scan, &sample, path).is_in_hidden();
        assert!(is_in_hidden(".editor/extensions") && is_in_hidden(".editor/extensions/lint"));
        assert!(!is_in_hidden(".editor") && !is_in_hidden("web-app/dist"));

        let scan = sample.scan_below(".editor");
        assert!(!view(&scan, &sample, ".editor/extensions/lint").is_in_hidden());
        let modules = view(&scan, &sample, ".editor/extensions/lint/node_modules");
        assert!(!modules.is_in_package());
        let inside = view(
            &scan,
            &sample,
            ".editor/extensions/lint/node_modules/a/dist",
        );
        assert!(inside.is_in_package());
    }
}
