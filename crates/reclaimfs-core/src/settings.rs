//! What the user chose, kept in `config.toml`.
//!
//! ```toml
//! # What scans leave out: an absolute path, or a name in which * and ? stand for other characters.
//! exclude = ["/data/backups", "~/Videos", "*.iso"]
//!
//! # Folders in which nothing is suggested for removal. Scans still measure them.
//! keep = ["/data/web-app"]
//!
//! # Whether every finished scan is saved, to see later what has grown.
//! snapshots = false
//! ```

use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process;
use std::sync::{Mutex, PoisonError};

use thiserror::Error;
use toml_edit::{Array, DocumentMut, Item, Value};

use crate::portable::{self, PortableError};
use crate::scan::{NamePattern, PatternError, ScanOptions};

const EXCLUDE: &str = "exclude";
const KEEP: &str = "keep";
const SNAPSHOTS: &str = "snapshots";
/// The comment above each key that `ReclaimFS` writes for the first time.
const COMMENTS: [(&str, &str); 3] = [
    (
        EXCLUDE,
        "# What scans leave out: an absolute path, or a name in which * and ? stand for other characters.\n",
    ),
    (
        KEEP,
        "# Folders in which nothing is suggested for removal. Scans still measure them.\n",
    ),
    (
        SNAPSHOTS,
        "# Whether every finished scan is saved, to see later what has grown.\n",
    ),
];

/// What the user chose. Every entry is valid.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Settings {
    exclude: Vec<String>,
    keep: Vec<String>,
    forgets_scans: bool,
    excluded_paths: Vec<PathBuf>,
    excluded_names: Vec<NamePattern>,
    kept_folders: Vec<PathBuf>,
}

impl Settings {
    /// What scans leave out, each entry as it is in the file.
    #[must_use]
    pub fn exclude(&self) -> &[String] {
        &self.exclude
    }

    /// The folders in which nothing is suggested for removal, each as it is in the file.
    #[must_use]
    pub fn keep(&self) -> &[String] {
        &self.keep
    }

    /// Whether every finished scan is saved as a snapshot, to see later what has grown.
    #[must_use]
    pub fn saves_snapshots(&self) -> bool {
        !self.forgets_scans
    }

    /// Options for a scan that leaves out what the user does not want to see.
    #[must_use]
    pub fn scan_options(&self) -> ScanOptions {
        ScanOptions {
            excluded: self.excluded_paths.clone(),
            excluded_names: self.excluded_names.clone(),
            threads: None,
        }
    }

    /// The paths of the folders in which nothing is suggested for removal, as a scan reports them.
    #[must_use]
    pub fn kept_folders(&self) -> Vec<PathBuf> {
        self.kept_folders
            .iter()
            .map(|path| resolved(path))
            .collect()
    }

    /// Reads the text of the file. An entry that starts with `~/` lies in `home`. The error is a
    /// sentence without a full stop.
    fn parse(text: &str, home: Option<&Path>) -> Result<Self, String> {
        let document: DocumentMut = text.parse().map_err(|error: toml_edit::TomlError| {
            let line = |start| 1 + text[..start].matches('\n').count();
            let line = error.span().map_or(1, |span| line(span.start));
            let message = error.message().replace('\n', ", ");
            format!("line {line}: {message}")
        })?;
        let mut settings = Self::default();
        for (key, item) in document.iter() {
            match key {
                EXCLUDE => {
                    for entry in texts(key, item)? {
                        match Exclusion::parse(&entry, home)? {
                            Exclusion::Path(path) => settings.excluded_paths.push(path),
                            Exclusion::Name(pattern) => settings.excluded_names.push(pattern),
                        }
                        settings.exclude.push(entry);
                    }
                }
                KEEP => {
                    for entry in texts(key, item)? {
                        let path = absolute(&entry, home)
                            .ok_or_else(|| format!("\"{entry}\" is not an absolute path"))?;
                        settings.kept_folders.push(path);
                        settings.keep.push(entry);
                    }
                }
                SNAPSHOTS => {
                    let wrong = || format!("\"{key}\" has to be true or false");
                    settings.forgets_scans = !item.as_bool().ok_or_else(wrong)?;
                }
                // Not ignored: with a typing error in the name, nothing would be left out.
                _ => return Err(format!("\"{key}\" is no setting of ReclaimFS")),
            }
        }
        Ok(settings)
    }
}

/// What an entry of `exclude` means.
enum Exclusion {
    Path(PathBuf),
    Name(NamePattern),
}

impl Exclusion {
    fn parse(entry: &str, home: Option<&Path>) -> Result<Self, String> {
        if let Some(path) = absolute(entry, home) {
            return Ok(Self::Path(path));
        }
        entry.parse().map(Self::Name).map_err(|error| match error {
            PatternError::Slash => {
                format!("\"{entry}\" is neither an absolute path nor a name")
            }
            _ => format!("\"{entry}\" cannot be left out: {error}"),
        })
    }
}

/// The path that an entry stands for, or `None` if it is not one.
fn absolute(entry: &str, home: Option<&Path>) -> Option<PathBuf> {
    match entry.strip_prefix('~') {
        Some("") => home.map(Path::to_path_buf),
        Some(rest) => home.and_then(|home| Some(home.join(rest.strip_prefix('/')?))),
        None => entry.starts_with('/').then(|| PathBuf::from(entry)),
    }
}

/// The path without symlinks, if it exists.
fn resolved(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// The entries of a list of texts.
fn texts(key: &str, item: &Item) -> Result<Vec<String>, String> {
    let wrong = || format!("\"{key}\" has to be a list of texts");
    let list = item.as_array().ok_or_else(wrong)?;
    list.iter()
        .map(|value| value.as_str().map(str::to_owned).ok_or_else(wrong))
        .collect()
}

/// Why settings could not be read or changed.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum SettingsError {
    /// Neither `XDG_CONFIG_HOME` nor `HOME` says where they are, so there are none.
    #[error("could not find the home directory")]
    NoHome,
    /// There is a folder `reclaimfs-data` next to the program that must not be used.
    #[error(transparent)]
    Portable(#[from] PortableError),
    /// The file exists but cannot be read.
    #[error("could not read {}", path.display())]
    Read {
        /// The file.
        path: PathBuf,
        /// What the system reported.
        source: io::Error,
    },
    /// The file is not valid. It is never ignored, because the user relies on what is in it, and never
    /// overwritten.
    #[error("{} is not valid: {reason}", path.display())]
    Invalid {
        /// The file.
        path: PathBuf,
        /// What is wrong, on one line.
        reason: String,
    },
    /// The changed file could not be saved. The old one is still there.
    #[error("could not save {}", path.display())]
    Save {
        /// The file.
        path: PathBuf,
        /// What the system reported.
        source: io::Error,
    },
    /// The path cannot be written in a TOML file, which is always valid UTF-8.
    #[error("the name of this folder has characters that cannot be saved")]
    NotUnicode,
    /// The name cannot be used to leave something out.
    #[error("this name cannot be left out of scans: {0}")]
    Pattern(#[from] PatternError),
}

/// The file with the settings.
///
/// It is read again for every question, so that a change by hand counts at once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsFile {
    path: PathBuf,
    home: Option<PathBuf>,
}

impl SettingsFile {
    /// The file of the user who runs this process: `config.toml` in the
    /// [portable folder](crate::portable) if there is one. Otherwise `reclaimfs/config.toml` in
    /// `$XDG_CONFIG_HOME`, or in `~/.config` if that is not set to an absolute path.
    ///
    /// # Errors
    ///
    /// Returns [`SettingsError::NoHome`] if the environment does not say where it is, and
    /// [`SettingsError::Portable`] if the portable folder must not be used.
    pub fn of_current_user() -> Result<Self, SettingsError> {
        let absolute = |name| {
            env::var_os(name)
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
        };
        let home = absolute("HOME");
        if let Some(folder) = portable::folder()? {
            let path = folder.join("config.toml");
            return Ok(Self { path, home });
        }
        let configuration = absolute("XDG_CONFIG_HOME")
            .or_else(|| Some(home.as_ref()?.join(".config")))
            .ok_or(SettingsError::NoHome)?;
        Ok(Self::new(&configuration, home))
    }

    /// The file below a configuration directory such as `~/.config`. `home` is what `~` stands for in
    /// it.
    #[must_use]
    pub fn new(configuration: &Path, home: Option<PathBuf>) -> Self {
        Self {
            path: configuration.join("reclaimfs/config.toml"),
            home,
        }
    }

    /// Where it is, whether it exists or not.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Reads the settings. If there is no file, nothing has been chosen yet.
    ///
    /// # Errors
    ///
    /// Returns an error if the file cannot be read or is not valid.
    pub fn load(&self) -> Result<Settings, SettingsError> {
        self.parse(&self.read()?)
    }

    /// Leaves a file or folder out of scans from now on.
    ///
    /// # Errors
    ///
    /// Returns an error if the settings cannot be read or saved, or if the path is not valid UTF-8.
    pub fn exclude_path(&self, path: &Path) -> Result<Settings, SettingsError> {
        self.enter(EXCLUDE, path.to_str().ok_or(SettingsError::NotUnicode)?)
    }

    /// Leaves everything with a certain name out of scans from now on.
    ///
    /// # Errors
    ///
    /// Returns an error if the settings cannot be read or saved, or if this is no valid pattern.
    pub fn exclude_name(&self, pattern: &str) -> Result<Settings, SettingsError> {
        pattern.parse::<NamePattern>()?;
        self.enter(EXCLUDE, pattern)
    }

    /// Removes an entry from [`Settings::exclude`]. Does nothing if there is no such entry.
    ///
    /// # Errors
    ///
    /// Returns an error if the settings cannot be read or saved.
    pub fn stop_excluding(&self, entry: &str) -> Result<Settings, SettingsError> {
        self.remove(EXCLUDE, entry)
    }

    /// Never suggests anything in a folder for removal from now on.
    ///
    /// # Errors
    ///
    /// Returns an error if the settings cannot be read or saved, or if the path is not valid UTF-8.
    pub fn keep(&self, folder: &Path) -> Result<Settings, SettingsError> {
        self.enter(KEEP, folder.to_str().ok_or(SettingsError::NotUnicode)?)
    }

    /// Removes the entries from [`Settings::keep`] that stand for the same folder as this one. Does
    /// nothing if there are none.
    ///
    /// # Errors
    ///
    /// Returns an error if the settings cannot be read or saved.
    pub fn stop_keeping(&self, entry: &str) -> Result<Settings, SettingsError> {
        self.remove(KEEP, entry)
    }

    /// Saves every finished scan as a snapshot from now on, or no longer.
    ///
    /// # Errors
    ///
    /// Returns an error if the settings cannot be read or saved.
    pub fn save_snapshots(&self, enabled: bool) -> Result<Settings, SettingsError> {
        self.change(SNAPSHOTS, |document| {
            let old = document.get(SNAPSHOTS).and_then(Item::as_value);
            // Without the key scans are saved, so there is nothing to write then.
            if old.and_then(Value::as_bool).unwrap_or(true) == enabled {
                return false;
            }
            let mut new = Value::from(enabled);
            // A comment behind the old value stays.
            if let Some(old) = old {
                *new.decor_mut() = old.decor().clone();
            }
            document[SNAPSHOTS] = Item::Value(new);
            true
        })
    }

    fn read(&self) -> Result<String, SettingsError> {
        match fs::read_to_string(&self.path) {
            Ok(text) => Ok(text),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
            Err(source) => Err(SettingsError::Read {
                path: self.path.clone(),
                source,
            }),
        }
    }

    fn parse(&self, text: &str) -> Result<Settings, SettingsError> {
        Settings::parse(text, self.home.as_deref()).map_err(|reason| SettingsError::Invalid {
            path: self.path.clone(),
            reason,
        })
    }

    /// Whether two entries mean the same, for example `~/Videos` and its whole path.
    fn is_same(&self, a: &str, b: &str) -> bool {
        let meant = |entry| absolute(entry, self.home.as_deref()).map(|path| resolved(&path));
        a == b || meant(a).is_some_and(|path| Some(path) == meant(b))
    }

    fn enter(&self, list: &str, entry: &str) -> Result<Settings, SettingsError> {
        self.change_list(list, |entries| {
            let is_new = !entries
                .iter()
                .filter_map(|value| value.as_str())
                .any(|known| self.is_same(known, entry));
            if is_new {
                entries.push(entry);
            }
            is_new
        })
    }

    fn remove(&self, list: &str, entry: &str) -> Result<Settings, SettingsError> {
        self.change_list(list, |entries| {
            let count = entries.len();
            entries.retain(|value| {
                !value
                    .as_str()
                    .is_some_and(|known| self.is_same(known, entry))
            });
            entries.len() != count
        })
    }

    /// Changes one of the lists. `edit` returns whether there is anything to save.
    fn change_list(
        &self,
        list: &str,
        edit: impl FnOnce(&mut Array) -> bool,
    ) -> Result<Settings, SettingsError> {
        self.change(list, |document| {
            let entries = document
                .entry(list)
                .or_insert_with(|| toml_edit::value(Array::new()))
                .as_array_mut();
            entries.is_some_and(edit)
        })
    }

    /// Changes what is under one key and saves the file. `edit` returns whether there is anything to
    /// save. The rest of the file stays as it is, with its comments.
    fn change(
        &self,
        key: &str,
        edit: impl FnOnce(&mut DocumentMut) -> bool,
    ) -> Result<Settings, SettingsError> {
        /// Two changes at the same time would each start from the same file, and one would be lost.
        static CHANGING: Mutex<()> = Mutex::new(());
        let _guard = CHANGING.lock().unwrap_or_else(PoisonError::into_inner);

        let text = self.read()?;
        let settings = self.parse(&text)?;
        // It was valid a moment ago, so a second error cannot happen here.
        let mut document: DocumentMut = text.parse().unwrap_or_default();
        let is_first = !document.contains_key(key);
        if !edit(&mut document) {
            return Ok(settings);
        }
        if is_first
            && let Some((_, comment)) = COMMENTS.iter().find(|(name, _)| *name == key)
            && let Some(mut written) = document.key_mut(key)
        {
            let gap = if text.trim().is_empty() { "" } else { "\n" };
            written
                .leaf_decor_mut()
                .set_prefix(format!("{gap}{comment}"));
        }
        let text = document.to_string();
        let settings = self.parse(&text)?;
        self.save(&text).map_err(|source| SettingsError::Save {
            path: self.path.clone(),
            source,
        })?;
        Ok(settings)
    }

    /// Writes a new file next to the old one and lets it take the place of the old one, so that a crash
    /// never leaves half a file. If the settings are a symlink, as with many tools that manage such
    /// files, the file behind it changes.
    ///
    /// This is the only function that changes a file outside of the cleanup, and it always changes this
    /// one.
    #[expect(
        clippy::disallowed_methods,
        reason = "saves the settings of ReclaimFS, which are no data of the user"
    )]
    fn save(&self, text: &str) -> io::Result<()> {
        let old = resolved(&self.path);
        if let Some(directory) = old.parent() {
            // The mode that the XDG specification asks for.
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(directory)?;
        }
        let mode = fs::metadata(&old).map_or(0o644, |metadata| metadata.permissions().mode());
        let new = old.with_extension(format!("toml.{}.new", process::id()));
        let mut file: File = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode & 0o777)
            .open(&new)?;
        // A failed creation gives us no right to remove the name. Even after success,
        // check that it still names the file we have open.
        let ours = file.metadata()?;
        let still_ours = || {
            fs::symlink_metadata(&new)
                .is_ok_and(|now| (now.dev(), now.ino()) == (ours.dev(), ours.ino()))
        };
        let written = file
            .write_all(text.as_bytes())
            .and_then(|()| file.sync_all())
            .and_then(|()| {
                if !still_ours() {
                    return Err(io::Error::other("the temporary settings file changed"));
                }
                fs::rename(&new, &old)
            });
        if written.is_err() && still_ours() {
            // The first error is the one that matters.
            let _ = fs::remove_file(&new);
        }
        written
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::symlink;
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    /// A configuration directory of its own for one test, removed when the test ends.
    struct Directory(PathBuf);

    impl Directory {
        fn new() -> Self {
            static COUNT: AtomicU32 = AtomicU32::new(0);
            let number = COUNT.fetch_add(1, Ordering::Relaxed);
            let name = format!("reclaimfs-settings-{}-{number}", process::id());
            let path = env::temp_dir().join(name);
            fs::create_dir(&path).unwrap();
            Self(fs::canonicalize(path).unwrap())
        }

        fn file(&self) -> SettingsFile {
            SettingsFile::new(&self.0.join("config"), Some(self.0.clone()))
        }

        /// The settings file with this text, which only the user can read.
        #[expect(
            clippy::disallowed_methods,
            reason = "creates a file in the directory of this test"
        )]
        fn with(&self, text: &str) -> SettingsFile {
            let file = self.file();
            fs::create_dir_all(file.path().parent().unwrap()).unwrap();
            let mut options = OpenOptions::new();
            options.write(true).create_new(true).mode(0o600);
            let mut new = options.open(file.path()).unwrap();
            new.write_all(text.as_bytes()).unwrap();
            file
        }

        fn text(&self) -> String {
            fs::read_to_string(self.file().path()).unwrap()
        }
    }

    impl Drop for Directory {
        #[expect(
            clippy::disallowed_methods,
            reason = "removes the directory that this test created"
        )]
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn saving_leaves_an_existing_temporary_file_alone() {
        let directory = Directory::new();
        let file = directory.with("snapshots = true\n");
        let draft = file
            .path()
            .with_extension(format!("toml.{}.new", process::id()));
        File::create_new(&draft)
            .unwrap()
            .write_all(b"draft")
            .unwrap();
        let error = file.save("snapshots = false\n").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(draft).unwrap(), b"draft");
        assert_eq!(directory.text(), "snapshots = true\n");
    }

    fn parse(text: &str) -> Result<Settings, String> {
        Settings::parse(text, Some(Path::new("/home/user")))
    }

    #[test]
    fn paths_and_names_are_told_apart() {
        let settings = parse(
            "exclude = [\"/data/backups\", \"~/Videos\", \"*.iso\", \"lost+found\"]\n\
             keep = [\"/data/web-app\", \"~\"]\n",
        )
        .unwrap();
        let options = settings.scan_options();
        let paths = ["/data/backups", "/home/user/Videos"].map(PathBuf::from);
        assert_eq!(options.excluded, paths);
        let names: Vec<_> = options
            .excluded_names
            .iter()
            .map(NamePattern::as_str)
            .collect();
        assert_eq!(names, ["*.iso", "lost+found"]);
        assert_eq!(settings.exclude().len(), 4);
        assert_eq!(settings.exclude()[1], "~/Videos");
        assert_eq!(settings.kept_folders()[0], Path::new("/data/web-app"));
        assert_eq!(settings.keep(), ["/data/web-app", "~"]);
    }

    #[test]
    fn a_file_without_entries_is_like_no_file() {
        for text in ["", "# nothing yet\n", "exclude = []\nkeep = []\n"] {
            assert_eq!(parse(text), Ok(Settings::default()), "{text}");
        }
        assert_eq!(Directory::new().file().load().unwrap(), Settings::default());
    }

    #[test]
    fn what_is_wrong_is_said_and_never_ignored() {
        for (text, reason) in [
            ("exlude = []", "\"exlude\" is no setting of ReclaimFS"),
            (
                "exclude = \"/data\"",
                "\"exclude\" has to be a list of texts",
            ),
            ("keep = [1]", "\"keep\" has to be a list of texts"),
            (
                "snapshots = \"no\"",
                "\"snapshots\" has to be true or false",
            ),
            (
                "exclude = [\"backups/old\"]",
                "\"backups/old\" is neither an absolute path nor a name",
            ),
            (
                "exclude = [\"*\"]",
                "\"*\" cannot be left out: it matches every name",
            ),
            (
                "keep = [\"web-app\"]",
                "\"web-app\" is not an absolute path",
            ),
            (
                "keep = [\"~other/a\"]",
                "\"~other/a\" is not an absolute path",
            ),
        ] {
            assert_eq!(parse(text).unwrap_err(), reason, "{text}");
        }
        let error = parse("keep = []\nexclude = [\"/data\"\n").unwrap_err();
        assert!(error.starts_with("line "), "{error}");
        assert!(!error.contains('\n'), "{error}");
    }

    #[test]
    fn entries_are_added_once_and_removed_again() {
        let directory = Directory::new();
        let file = directory.file();
        file.exclude_path(Path::new("/data/backups")).unwrap();
        file.exclude_name("*.iso").unwrap();
        file.keep(Path::new("/data/web-app")).unwrap();
        let settings = file.exclude_name("*.iso").unwrap();
        assert_eq!(settings.exclude(), ["/data/backups", "*.iso"]);
        assert_eq!(settings.keep(), ["/data/web-app"]);
        assert_eq!(file.load().unwrap(), settings);
        assert_eq!(
            directory.text(),
            "# What scans leave out: an absolute path, or a name in which * and ? stand for other \
             characters.\nexclude = [\"/data/backups\", \"*.iso\"]\n\n# Folders in which nothing is \
             suggested for removal. Scans still measure them.\nkeep = [\"/data/web-app\"]\n"
        );

        file.stop_excluding("/data/backups").unwrap();
        file.stop_excluding("not there").unwrap();
        let settings = file.stop_keeping("/data/web-app").unwrap();
        assert_eq!(settings.exclude(), ["*.iso"]);
        assert_eq!(settings.keep(), [""; 0]);
        let names = fs::read_dir(directory.0.join("config/reclaimfs")).unwrap();
        assert_eq!(names.count(), 1, "a temporary file is left");
    }

    #[test]
    fn a_change_leaves_comments_and_the_mode_of_the_file_alone() {
        let directory = Directory::new();
        let text = "# mine\nexclude = [\n  \"*.iso\", # images\n]\n";
        let file = directory.with(text);
        file.keep(Path::new("/data/web-app")).unwrap();
        let saved = directory.text();
        assert!(saved.starts_with(text), "{saved}");
        assert!(saved.ends_with("keep = [\"/data/web-app\"]\n"), "{saved}");
        let settings = file.load().unwrap();
        assert_eq!((settings.exclude().len(), settings.keep().len()), (1, 1));
        let mode = fs::metadata(file.path()).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn saving_scans_is_on_unless_the_file_says_otherwise() {
        for (text, saves) in [
            ("", true),
            ("exclude = []\nkeep = []\n", true),
            ("snapshots = true\n", true),
            ("snapshots = false\n", false),
        ] {
            assert_eq!(parse(text).unwrap().saves_snapshots(), saves, "{text}");
        }
    }

    #[test]
    fn turning_saving_off_and_on_keeps_the_rest_of_the_file() {
        const COMMENT: &str =
            "# Whether every finished scan is saved, to see later what has grown.\n";
        for (before, enabled, after) in [
            ("", false, format!("{COMMENT}snapshots = false\n")),
            (
                "# mine\nexclude = [\"*.iso\"] # images\n",
                false,
                format!("# mine\nexclude = [\"*.iso\"] # images\n\n{COMMENT}snapshots = false\n"),
            ),
            (
                "# mine\nsnapshots = false # not here\nkeep = []\n",
                true,
                "# mine\nsnapshots = true # not here\nkeep = []\n".to_owned(),
            ),
            ("snapshots=true\n", false, "snapshots=false\n".to_owned()),
        ] {
            let directory = Directory::new();
            let file = directory.with(before);
            let settings = file.save_snapshots(enabled).unwrap();
            assert_eq!(directory.text(), after, "{before}");
            assert_eq!(settings.saves_snapshots(), enabled, "{before}");
            assert_eq!(file.load().unwrap(), settings, "{before}");
        }
    }

    #[test]
    fn nothing_is_written_if_saving_is_already_as_wanted() {
        let directory = Directory::new();
        let file = directory.file();
        assert!(file.save_snapshots(true).unwrap().saves_snapshots());
        assert!(!file.path().exists());

        file.save_snapshots(false).unwrap();
        let text = directory.text();
        file.save_snapshots(false).unwrap();
        assert_eq!(directory.text(), text);
    }

    #[test]
    fn entries_for_the_same_folder_are_one() {
        let directory = Directory::new();
        fs::create_dir(directory.0.join("web-app")).unwrap();
        symlink("web-app", directory.0.join("link")).unwrap();
        let file = directory.with("keep = [\"~/web-app\"]\n");
        let folder = directory.0.join("web-app");
        assert_eq!(file.keep(&folder).unwrap().keep(), ["~/web-app"]);
        assert_eq!(
            file.keep(&directory.0.join("link")).unwrap().keep().len(),
            1
        );
        assert_eq!(
            file.load().unwrap().kept_folders(),
            std::slice::from_ref(&folder)
        );
        let settings = file.stop_keeping(folder.to_str().unwrap()).unwrap();
        assert_eq!(settings.keep(), [""; 0]);
    }

    #[test]
    fn a_file_that_is_not_valid_is_never_overwritten() {
        let directory = Directory::new();
        let file = directory.with("exclude = [\"/data\"");
        let error = file.exclude_name("*.iso").unwrap_err();
        assert!(matches!(error, SettingsError::Invalid { .. }), "{error:?}");
        assert_eq!(directory.text(), "exclude = [\"/data\"");
    }

    #[test]
    fn a_symlink_stays_and_the_file_behind_it_changes() {
        let directory = Directory::new();
        let file = directory.with("");
        let elsewhere = directory.0.join("dotfiles.toml");
        fs::hard_link(file.path(), &elsewhere).unwrap();
        let linked = SettingsFile::new(&directory.0.join("linked"), None);
        fs::create_dir_all(linked.path().parent().unwrap()).unwrap();
        symlink(&elsewhere, linked.path()).unwrap();
        linked.exclude_name("*.iso").unwrap();
        assert!(linked.path().symlink_metadata().unwrap().is_symlink());
        assert!(fs::read_to_string(&elsewhere).unwrap().contains("*.iso"));
    }

    #[test]
    fn what_cannot_be_saved_is_refused() {
        let directory = Directory::new();
        let file = directory.file();
        let path = Path::new(OsStr::from_bytes(b"/data/caf\xE9"));
        for error in [file.keep(path), file.exclude_path(path)] {
            assert!(matches!(error, Err(SettingsError::NotUnicode)));
        }
        let error = file.exclude_name("a/b").unwrap_err();
        assert_eq!(
            error.to_string(),
            "this name cannot be left out of scans: a name cannot contain a slash"
        );
        assert!(!file.path().exists());

        // A file stands where the directory should be.
        File::create_new(directory.0.join("config")).unwrap();
        let error = file.exclude_name("*.iso").unwrap_err();
        assert!(matches!(
            error,
            SettingsError::Read { .. } | SettingsError::Save { .. }
        ));
    }
}
