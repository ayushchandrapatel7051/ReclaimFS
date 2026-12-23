//! Files that do not belong into what a tool can build again.
//!
//! Names come from the scan, so they cost nothing. A file is only opened where a name cannot tell: for
//! a database of `SQLite` without a known ending, and for the README of a backup made with Borg.

use std::ffi::OsStr;
use std::io::{self, Read};
use std::os::unix::ffi::OsStrExt;

use super::strangers::text;
use crate::open::open;
use crate::tree::{Kind, NodeRef};

/// Files that belong to a database, by their whole name.
const DATABASE_FILES: &[&str] = &["PG_VERSION", "ibdata1", "WiredTiger", "dump.rdb"];
const DATABASE_EXTENSIONS: &[&str] = &["sqlite", "sqlite3", "db", "db3", "mdb", "kdbx"];
const KEY_EXTENSIONS: &[&str] = &["pem", "key", "p12", "pfx", "jks", "keystore"];
/// Endings of files that show how an `.env` file looks, without secrets.
const EXAMPLES: &[&str] = &[".example", ".sample", ".template", ".dist"];
/// Disks of virtual machines. An `.iso` is not one: nothing writes to it.
const MACHINE_DISKS: &[&str] = &["qcow2", "vdi", "vmdk", "vhd", "vhdx", "img"];
/// Keys that programs know by their whole name.
const KEY_FILES: &[&str] = &["id_rsa", "id_dsa", "id_ecdsa", "id_ed25519"];
/// Passwords and tokens that programs know by their whole name.
const SECRET_FILES: &[&str] = &[
    ".netrc",
    ".pgpass",
    ".git-credentials",
    ".pypirc",
    "credentials.json",
];
/// What SQLite puts next to a database while it is in use.
const BESIDE_DATABASES: [&str; 3] = ["-wal", "-shm", "-journal"];
/// Weights of models and what else comes out of training them.
const MODEL_EXTENSIONS: &[&str] = &[
    "safetensors",
    "gguf",
    "ggml",
    "ckpt",
    "pt",
    "pth",
    "onnx",
    "tflite",
    "mlmodel",
    "keras",
    "h5",
    "hdf5",
    "pkl",
    "pickle",
    "joblib",
    "npy",
    "npz",
];
/// Documents, tables and notebooks. People write them, or a program that people run.
const DOCUMENT_EXTENSIONS: &[&str] = &[
    "doc", "docx", "odt", "rtf", "xls", "xlsx", "xlsm", "ods", "ppt", "pptx", "odp", "pdf",
    "pages", "numbers", "csv", "tsv", "parquet", "feather", "ipynb",
];
/// Directories into which a build copies or downloads files of any kind, such as test data.
const HOLD_COPIES: &[&str] = &[
    "_deps",
    "node_modules",
    "classes",
    "test-classes",
    "resources",
    "processedResources",
    "intermediates",
    "flutter_assets",
    "unit_test_assets",
];
/// Endings that builds write by the thousand, and that no database has. Files with other endings or
/// with none are opened if their size fits.
const NO_DATABASE: &[&str] = &[
    "a",
    "bc",
    "c",
    "cc",
    "cjs",
    "class",
    "cpp",
    "crate",
    "css",
    "d",
    "dill",
    "gif",
    "h",
    "hpp",
    "html",
    "jar",
    "jpeg",
    "jpg",
    "js",
    "json",
    "lock",
    "map",
    "md",
    "mjs",
    "o",
    "obj",
    "png",
    "py",
    "pyc",
    "rlib",
    "rmeta",
    "rs",
    "so",
    "svg",
    "timestamp",
    "toml",
    "ttf",
    "txt",
    "wasm",
    "woff",
    "woff2",
];
const SQLITE_HEADER: &[u8] = b"SQLite format 3\0";
/// How the `README` in a repository of Borg starts.
const BORG_README: &[u8] = b"This is a Borg";
/// The smallest page of an `SQLite` database. Its size is a multiple of its page size.
const SMALLEST_PAGE: u64 = 512;

/// What a file is, from what is on the protected list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum What {
    Database,
    Secrets,
    Key,
    MachineDisk,
    Model,
    Document,
    Backup,
}

const KINDS: usize = 7;

impl What {
    fn sentence(self, name: &str) -> String {
        let what = match self {
            Self::Database => "looks like a database",
            Self::Secrets => "can hold secrets",
            Self::Key => "looks like a key",
            Self::MachineDisk => "looks like the disk of a virtual machine",
            Self::Model => "looks like a model",
            Self::Document => "is a document or a table",
            Self::Backup => "is part of a backup",
        };
        format!("It holds {name}, which {what}.")
    }
}

/// Says what from the protected list lies below a directory, as sentences. Each kind is mentioned once.
pub(super) fn look_for(directory: NodeRef<'_>) -> Vec<String> {
    look_for_but_copies(directory, |_| false)
}

/// As [`look_for`], but a model or a document does not count if `is_copy` says that the build copied
/// it from the project. Databases and secrets always count.
pub(super) fn look_for_but_copies(
    directory: NodeRef<'_>,
    is_copy: impl Fn(NodeRef<'_>) -> bool,
) -> Vec<String> {
    // The first name by the alphabet, so that two scans say the same.
    let mut found: [Option<&OsStr>; KINDS] = [None; KINDS];
    let mut unreadable: Option<&OsStr> = None;
    for entry in directory.descendants() {
        let name = entry.name();
        let what = match entry.kind() {
            Kind::Directory => is_restic(entry).then_some(What::Backup),
            Kind::File => match kind_of(name.as_bytes()) {
                Some(What::Model | What::Document)
                    if is_in_copies(directory, entry) || is_copy(entry) =>
                {
                    None
                }
                Some(what) => Some(what),
                None if name == "kopia.repository.f" => Some(What::Backup),
                None => by_contents(entry).unwrap_or_else(|_| {
                    unreadable = Some(unreadable.map_or(name, |first| first.min(name)));
                    None
                }),
            },
            Kind::Symlink | Kind::Other => None,
        };
        if let Some(what) = what {
            let slot = &mut found[what as usize];
            *slot = Some(slot.map_or(name, |first| first.min(name)));
        }
    }
    let order = [
        What::Database,
        What::Secrets,
        What::Key,
        What::MachineDisk,
        What::Model,
        What::Document,
        What::Backup,
    ];
    let mut sentences: Vec<_> = order
        .into_iter()
        .filter_map(|what| Some(what.sentence(&found[what as usize]?.display().to_string())))
        .collect();
    sentences.extend(unreadable.map(|name| {
        format!(
            "It holds {}, which could not be read to see whether it is a database.",
            name.display()
        )
    }));
    sentences
}

/// Why a program may look for a file by its path, as a sentence. A copy elsewhere is then no
/// replacement. `None` if its name does not say so.
pub(crate) fn found_by_path(name: &OsStr) -> Option<&'static str> {
    match kind_of(name.as_bytes())? {
        What::Database => {
            Some("It looks like a database, which a program may expect at this place.")
        }
        What::Secrets | What::Key => {
            Some("It looks like a key or secrets, which a program may expect at this place.")
        }
        What::MachineDisk => Some(
            "It looks like the disk of a virtual machine, which may be expected at this place.",
        ),
        What::Model | What::Document | What::Backup => None,
    }
}

/// What a name says. Capitals do not matter: refusing one too many costs little.
fn kind_of(name: &[u8]) -> Option<What> {
    let is = |known: &[&str], name: &[u8]| {
        known
            .iter()
            .any(|known| name.eq_ignore_ascii_case(known.as_bytes()))
    };
    let ends = |name: &[u8], end: &str| {
        name.len() >= end.len()
            && name[name.len() - end.len()..].eq_ignore_ascii_case(end.as_bytes())
    };
    let database = BESIDE_DATABASES
        .iter()
        .find(|end| ends(name, end))
        .map_or(name, |end| &name[..name.len() - end.len()]);
    if is(DATABASE_FILES, name) || is(DATABASE_EXTENSIONS, extension(database)) {
        return Some(What::Database);
    }
    let is_env = is(&[".env"], name) || name.len() > 5 && name[..5].eq_ignore_ascii_case(b".env.");
    let extension = extension(name);
    if is_env && !EXAMPLES.iter().any(|end| ends(name, end)) || is(SECRET_FILES, name) {
        Some(What::Secrets)
    } else if is(KEY_EXTENSIONS, extension) || is(KEY_FILES, name) {
        Some(What::Key)
    } else if is(MACHINE_DISKS, extension) {
        Some(What::MachineDisk)
    } else if is(MODEL_EXTENSIONS, extension) {
        Some(What::Model)
    } else if is(DOCUMENT_EXTENSIONS, extension) {
        Some(What::Document)
    } else {
        None
    }
}

/// The ending of a name, empty if it has none. A dot at the start does not count.
fn extension(name: &[u8]) -> &[u8] {
    match name.iter().rposition(|&byte| byte == b'.') {
        Some(at) if at > 0 => &name[at + 1..],
        _ => b"",
    }
}

/// Whether a name is that of a document, a table or a notebook.
pub(super) fn is_document(name: &str) -> bool {
    kind_of(name.as_bytes()) == Some(What::Document)
}

/// Whether a build put a file of any kind here, going by the directories around it.
fn is_in_copies(directory: NodeRef<'_>, file: NodeRef<'_>) -> bool {
    let name = text(file);
    let mut around = file
        .ancestors()
        .take_while(|folder| folder.id() != directory.id());
    // Reports of tools that measure tests and speed are tables.
    let is_report = name.starts_with("jacoco") && extension(name.as_bytes()) == b"csv";
    is_report
        || around.any(|folder| {
            HOLD_COPIES.contains(&text(folder)) || name == "raw.csv" && text(folder) == "criterion"
        })
}

/// Whether this is the last directory that makes its parent a repository of restic.
fn is_restic(directory: NodeRef<'_>) -> bool {
    directory.name() == "snapshots"
        && directory.parent().is_some_and(|repository| {
            ["config", "data", "index", "keys"]
                .iter()
                .all(|name| repository.child(OsStr::new(name)).is_some())
        })
}

/// What only the start of a file tells.
fn by_contents(file: NodeRef<'_>) -> io::Result<Option<What>> {
    let is_borg = file.name() == "README"
        && file.parent().is_some_and(|folder| {
            ["config", "data"]
                .iter()
                .all(|name| folder.child(OsStr::new(name)).is_some())
        });
    let ending = extension(file.name().as_bytes());
    let has_no_database = NO_DATABASE
        .iter()
        .any(|known| ending.eq_ignore_ascii_case(known.as_bytes()));
    // Opening a file of another user would change its access time, and the item is protected anyway.
    if !file.is_owned() || has_no_database && !is_borg {
        return Ok(None);
    }
    // A name of a file with several names may carry no size.
    let size = if file.is_hard_linked() {
        file.linked_file()
            .map_or(0, |linked| linked.allocated_bytes)
    } else {
        file.apparent_bytes()
    };
    let is_database_size =
        size >= SMALLEST_PAGE && (file.is_hard_linked() || size.is_multiple_of(SMALLEST_PAGE));
    let (start, what) = if is_borg {
        (BORG_README, What::Backup)
    } else if is_database_size {
        (SQLITE_HEADER, What::Database)
    } else {
        return Ok(None);
    };
    let mut read = Vec::with_capacity(start.len());
    match open(&file.path()) {
        Ok(opened) => opened.take(start.len() as u64).read_to_end(&mut read)?,
        // Gone since the scan.
        Err(error) if error.kind() == io::ErrorKind::NotFound => 0,
        Err(error) => return Err(error),
    };
    Ok((read == start).then_some(what))
}

#[cfg(test)]
mod tests {
    use super::super::testing::Sample;
    use super::*;

    fn said(sample: &Sample) -> Vec<String> {
        let scan = sample.scan();
        look_for(scan.tree.root())
    }

    /// A file as long as a small database.
    fn database() -> String {
        let mut contents = String::from("SQLite format 3\0");
        contents.push_str(&"x".repeat(4096 - contents.len()));
        contents
    }

    #[test]
    fn every_name_that_a_program_looks_for_is_found_below_a_directory() {
        for name in [
            "PG_VERSION",
            "ibdata1",
            "WiredTiger",
            "dump.rdb",
            "a.sqlite",
            "A.SQLITE3",
            "a.Db",
            "a.db-wal",
            "a.db-shm",
            "a.db-journal",
            "a.mdb",
            "a.kdbx",
            "a.pem",
            "a.KEY",
            "a.p12",
            "a.pfx",
            "a.jks",
            "a.keystore",
            "id_rsa",
            "id_dsa",
            "id_ecdsa",
            "id_ed25519",
            ".netrc",
            ".pgpass",
            ".env",
            ".ENV.local",
            "a.qcow2",
            "a.vdi",
            "a.vmdk",
            "a.vhd",
            "a.vhdx",
            "a.IMG",
        ] {
            assert!(found_by_path(OsStr::new(name)).is_some(), "{name}");
            let sample = Sample::new(&[(&format!("a/b/{name}"), "")]);
            let said = said(&sample);
            assert_eq!(said.len(), 1, "{name}: {said:?}");
            assert!(
                said[0].starts_with(&format!("It holds {name},")),
                "{said:?}"
            );
        }
    }

    #[test]
    fn models_and_documents_are_found_and_copies_of_a_build_are_not() {
        let sample = Sample::new(&[
            ("runs/last.SafeTensors", ""),
            ("results.xlsx", ""),
            ("notes.ipynb", ""),
        ]);
        assert_eq!(
            said(&sample),
            [
                "It holds last.SafeTensors, which looks like a model.",
                "It holds notes.ipynb, which is a document or a table.",
            ]
        );
        let sample = Sample::new(&[
            ("classes/fixtures/prices.csv", ""),
            ("_deps/lib-src/manual.pdf", ""),
            ("criterion/sum/new/raw.csv", ""),
            ("site/jacoco/jacoco.csv", ""),
            ("data/a.json", ""),
            (".env.example", ""),
        ]);
        assert_eq!(said(&sample), [""; 0]);
    }

    #[test]
    fn a_database_is_known_by_its_start_and_only_a_possible_one_is_opened() {
        let sample = Sample::new(&[
            ("state", &database()),
            // Not the start of a database, or not the size of one.
            ("program", &"x".repeat(4096)),
            ("notes", "SQLite format 3\0"),
        ]);
        assert_eq!(
            said(&sample),
            ["It holds state, which looks like a database."]
        );
        let sample = Sample::new(&[("cache.bin", &database())]);
        assert_eq!(said(&sample).len(), 1);
        // The ending says that a build wrote it.
        let sample = Sample::new(&[("unit.o", &database())]);
        assert_eq!(said(&sample), [""; 0]);
    }

    #[test]
    fn backups_are_known_by_their_structure() {
        let restic = Sample::new(&[
            ("copy/config", ""),
            ("copy/data/", ""),
            ("copy/index/", ""),
            ("copy/keys/", ""),
            ("copy/snapshots/", ""),
        ]);
        assert_eq!(
            said(&restic),
            ["It holds snapshots, which is part of a backup."]
        );
        let borg = Sample::new(&[
            ("copy/config", "[repository]"),
            ("copy/data/", ""),
            ("copy/README", "This is a Borg Backup repository.\n"),
        ]);
        assert_eq!(said(&borg), ["It holds README, which is part of a backup."]);
        let kopia = Sample::new(&[("copy/kopia.repository.f", "")]);
        assert_eq!(said(&kopia).len(), 1);
        let other = Sample::new(&[
            ("copy/config", ""),
            ("copy/data/", ""),
            ("copy/README", "How to configure this.\n"),
            ("site/snapshots/", ""),
        ]);
        assert_eq!(said(&other), [""; 0]);
    }
}
