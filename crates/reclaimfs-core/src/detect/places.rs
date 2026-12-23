//! Where the user keeps things.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

/// The user directories: their name in the settings, their English default and what they hold.
const USER_DIRECTORIES: [(&str, &str, Holds); 8] = [
    ("XDG_DOWNLOAD_DIR", "Downloads", Holds::Downloads),
    ("XDG_DOCUMENTS_DIR", "Documents", Holds::Documents),
    ("XDG_DESKTOP_DIR", "Desktop", Holds::Documents),
    ("XDG_TEMPLATES_DIR", "Templates", Holds::Documents),
    ("XDG_PUBLICSHARE_DIR", "Public", Holds::Documents),
    ("XDG_PICTURES_DIR", "Pictures", Holds::Media),
    ("XDG_MUSIC_DIR", "Music", Holds::Media),
    ("XDG_VIDEOS_DIR", "Videos", Holds::Media),
];

#[derive(Debug, Clone, Copy)]
enum Holds {
    Downloads,
    Documents,
    Media,
}

/// The directories that the system sets aside for one kind of thing each. `None` if there is none.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Places {
    /// The home directory.
    pub home: Option<PathBuf>,
    /// Data that programs can create again, usually `~/.cache`.
    pub cache: Option<PathBuf>,
    /// Settings of programs, usually `~/.config`.
    pub config: Option<PathBuf>,
    /// Data that programs keep, usually `~/.local/share`.
    pub data: Option<PathBuf>,
    /// Downloaded files.
    pub downloads: Option<PathBuf>,
    /// Documents, and other directories for things that the user wrote.
    pub documents: Vec<PathBuf>,
    /// Pictures, music and videos.
    pub media: Vec<PathBuf>,
}

impl Places {
    /// Whether a directory is the home directory, one around it, or `/`. Some people keep their settings
    /// in a repository there. That says nothing about what else is below it, and neither does a stray
    /// manifest.
    pub(crate) fn is_too_wide(&self, directory: &Path) -> bool {
        directory == Path::new("/")
            || self
                .home
                .as_ref()
                .is_some_and(|home| home.starts_with(directory))
    }

    /// Whether a directory is one of these places, or holds one.
    pub(crate) fn are_in(&self, directory: &Path) -> bool {
        [&self.home, &self.cache, &self.data, &self.downloads]
            .into_iter()
            .flatten()
            .chain(&self.documents)
            .chain(&self.media)
            .any(|place| place.starts_with(directory))
    }

    /// Reads them from the environment and from the settings of the desktop.
    #[must_use]
    pub fn current() -> Self {
        Self::from_environment(|name| std::env::var_os(name))
    }

    fn from_environment(variable: impl Fn(&str) -> Option<OsString>) -> Self {
        let absolute = |name| {
            variable(name)
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
        };
        let home = absolute("HOME");
        let base = |name, default: &str| {
            absolute(name).or_else(|| home.as_ref().map(|home| home.join(default)))
        };
        let config = base("XDG_CONFIG_HOME", ".config");
        let settings = config
            .as_ref()
            .map(|config| config.join("user-dirs.dirs"))
            .filter(|file| file.is_file())
            .and_then(|file| fs::read(file).ok());
        // Scans report resolved paths.
        let resolve = |path: PathBuf| fs::canonicalize(&path).unwrap_or(path);
        let mut places = Self {
            cache: base("XDG_CACHE_HOME", ".cache").map(resolve),
            config: config.clone().map(resolve),
            data: base("XDG_DATA_HOME", ".local/share").map(resolve),
            home: home.clone().map(resolve),
            ..Self::default()
        };
        let configured = settings.map(|settings| parse(&settings, home.as_deref()));
        for (key, default, holds) in USER_DIRECTORIES {
            let directory = match &configured {
                Some(configured) => configured.get(key).cloned(),
                None => home
                    .as_ref()
                    .map(|home| home.join(default))
                    .filter(|directory| directory.is_dir()),
            };
            let Some(directory) = directory.map(resolve) else {
                continue;
            };
            // The home directory, or one around it, means that there is no such directory.
            if places
                .home
                .as_ref()
                .is_some_and(|home| home.starts_with(&directory))
            {
                continue;
            }
            match holds {
                Holds::Downloads => places.downloads = Some(directory),
                Holds::Documents => places.documents.push(directory),
                Holds::Media => places.media.push(directory),
            }
        }
        places
    }
}

/// Reads `user-dirs.dirs`: lines such as `XDG_MUSIC_DIR="$HOME/Music"`, in a restricted shell syntax
/// that no shell has to see. The last line for a name wins.
fn parse(settings: &[u8], home: Option<&Path>) -> HashMap<String, PathBuf> {
    let mut directories = HashMap::new();
    for line in settings.split(|&byte| byte == b'\n') {
        let mut parts = line.splitn(2, |&byte| byte == b'=');
        let (Some(name), Some(value)) = (parts.next(), parts.next()) else {
            continue;
        };
        let Ok(name) = std::str::from_utf8(name.trim_ascii()) else {
            continue;
        };
        let Some(quoted) = value.trim_ascii().strip_prefix(b"\"") else {
            continue;
        };
        let (from_home, quoted) = match quoted.strip_prefix(b"$HOME") {
            Some(rest) if rest.starts_with(b"/") || rest.starts_with(b"\"") => (true, rest),
            _ => (false, quoted),
        };
        let Some(text) = unquote(quoted) else {
            continue;
        };
        let directory = if from_home {
            let inside = text.iter().position(|&byte| byte != b'/');
            // Joining nothing would leave a slash at the end.
            home.map(|home| match inside {
                Some(start) => home.join(OsStr::from_bytes(&text[start..])),
                None => home.to_path_buf(),
            })
        } else {
            Some(PathBuf::from(OsString::from_vec(text))).filter(|path| path.is_absolute())
        };
        if let Some(directory) = directory {
            directories.insert(name.to_owned(), directory);
        }
    }
    directories
}

/// The text up to the closing quote, without the backslashes that escape. `None` if it never closes.
fn unquote(quoted: &[u8]) -> Option<Vec<u8>> {
    let mut text = Vec::new();
    let mut bytes = quoted.iter();
    while let Some(&byte) = bytes.next() {
        match byte {
            b'"' => return Some(text),
            b'\\' => text.push(*bytes.next()?),
            _ => text.push(byte),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::super::testing::Sample;
    use super::*;

    #[test]
    fn the_settings_are_read_without_a_shell() {
        let cases: [(&str, Option<&[u8]>); 10] = [
            (r#"X="$HOME/Music""#, Some(b"/home/user/Music")),
            (r#"  X = "/data/music"  "#, Some(b"/data/music")),
            (
                r#"X="$HOME/My \"best\" \$of""#,
                Some(b"/home/user/My \"best\" $of"),
            ),
            (r#"X="$HOME/""#, Some(b"/home/user")),
            (r#"X="$HOME""#, Some(b"/home/user")),
            (r#"X="$HOMEMADE/a""#, None),
            (r#"X="music""#, None),
            (r#"X="/data/open"#, None),
            (r"X=/data/bare", None),
            (r#"# X="/data/comment""#, None),
        ];
        for (line, expected) in cases {
            let parsed = parse(line.as_bytes(), Some(Path::new("/home/user")));
            let found = parsed.get("X").map(|path| path.as_os_str().as_bytes());
            assert_eq!(found, expected, "{line}");
        }
        let later = parse(b"X=\"/a\"\nX=\"/b/\xff\"\n", None);
        assert_eq!(later["X"].as_os_str().as_bytes(), b"/b/\xff");
        assert!(parse(b"X=\"$HOME/a\"", None).is_empty());
    }

    fn places(sample: &Sample, variables: &[(&str, &str)]) -> Places {
        Places::from_environment(|name| {
            if name == "HOME" {
                return Some(sample.path().join("home").into_os_string());
            }
            let value = variables.iter().find(|(wanted, _)| *wanted == name)?.1;
            Some(value.into())
        })
    }

    #[test]
    fn without_settings_the_english_names_that_exist_are_used() {
        let sample = Sample::new(&[
            ("home/Downloads/", ""),
            ("home/Desktop/", ""),
            ("home/Music", "a file"),
        ]);
        let home = sample.path().join("home");
        let found = places(&sample, &[("XDG_CACHE_HOME", "relative")]);
        assert_eq!(
            found,
            Places {
                home: Some(home.clone()),
                cache: Some(home.join(".cache")),
                config: Some(home.join(".config")),
                data: Some(home.join(".local/share")),
                downloads: Some(home.join("Downloads")),
                documents: vec![home.join("Desktop")],
                media: Vec::new(),
            }
        );
    }

    #[test]
    fn settings_switch_directories_off_and_links_are_resolved() {
        let settings = "XDG_DOWNLOAD_DIR=\"$HOME/incoming\"\n\
                        XDG_DOCUMENTS_DIR=\"$HOME/\"\n\
                        XDG_PICTURES_DIR=\"/\"\n\
                        XDG_MUSIC_DIR=\"$HOME/tunes\"\n";
        let sample = Sample::new(&[
            ("home/.config/user-dirs.dirs", settings),
            ("home/Videos/", ""),
            ("disk/incoming/", ""),
        ]);
        std::os::unix::fs::symlink(
            sample.path().join("disk/incoming"),
            sample.path().join("home/incoming"),
        )
        .unwrap();
        let found = places(&sample, &[("XDG_DATA_HOME", "/data/share")]);
        assert_eq!(found.downloads, Some(sample.path().join("disk/incoming")));
        assert_eq!(found.documents, Vec::<PathBuf>::new());
        assert_eq!(found.media, [sample.path().join("home/tunes")]);
        assert_eq!(found.data, Some("/data/share".into()));
    }
}
