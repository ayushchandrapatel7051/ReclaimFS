//! Files that do not belong into what a tool can build again.

use std::ffi::OsStr;
use std::path::Path;

use crate::tree::{Kind, NodeRef};

/// Files that belong to a database, by their whole name.
const DATABASE_FILES: [&str; 4] = ["PG_VERSION", "ibdata1", "WiredTiger", "dump.rdb"];
const DATABASE_EXTENSIONS: [&str; 6] = ["sqlite", "sqlite3", "db", "db3", "mdb", "kdbx"];
const KEY_EXTENSIONS: [&str; 6] = ["pem", "key", "p12", "pfx", "jks", "keystore"];
/// Endings of files that show how an `.env` file looks, without secrets.
const EXAMPLES: [&str; 4] = [".example", ".sample", ".template", ".dist"];

/// Says which databases, keys and `.env` files lie below a directory, as sentences. Each kind is
/// mentioned once.
pub(super) fn look_for(directory: NodeRef<'_>) -> Vec<String> {
    let mut found: [Option<&OsStr>; 3] = [None; 3];
    for entry in directory.descendants() {
        if entry.kind() == Kind::File
            && let Some(kind) = kind_of(entry.name())
        {
            found[kind].get_or_insert(entry.name());
        }
    }
    let sentences = [
        "which looks like a database",
        "which can hold secrets",
        "which looks like a key",
    ];
    found
        .iter()
        .zip(sentences)
        .filter_map(|(name, what)| Some(format!("It holds {}, {what}.", name.as_ref()?.display())))
        .collect()
}

/// Disks of virtual machines. An `.iso` is not one: nothing writes to it.
const MACHINE_DISKS: [&str; 6] = ["qcow2", "vdi", "vmdk", "vhd", "vhdx", "img"];
/// Keys and credentials that programs know by their whole name.
const SECRET_FILES: [&str; 6] = [
    "id_rsa",
    "id_dsa",
    "id_ecdsa",
    "id_ed25519",
    ".netrc",
    ".pgpass",
];
/// What SQLite puts next to a database while it is in use.
const BESIDE_DATABASES: [&str; 3] = ["-wal", "-shm", "-journal"];

/// Why a program may look for a file by its path, as a sentence. A copy elsewhere is then no
/// replacement. `None` if its name does not say so.
pub(crate) fn found_by_path(name: &OsStr) -> Option<&'static str> {
    // Refusing one too many costs little, so capitals and odd bytes do not matter here.
    let lossy = name.to_string_lossy();
    let lower = lossy.to_ascii_lowercase();
    let database = BESIDE_DATABASES
        .iter()
        .find_map(|ending| lower.strip_suffix(ending))
        .unwrap_or(&lower);
    let extension = Path::new(&lower).extension().and_then(OsStr::to_str);
    let kind = kind_of(OsStr::new(&*lossy)).or_else(|| kind_of(OsStr::new(&lower)));
    if kind == Some(0) || kind_of(OsStr::new(database)) == Some(0) {
        Some("It looks like a database, which a program may expect at this place.")
    } else if kind.is_some() || SECRET_FILES.contains(&lower.as_str()) {
        Some("It looks like a key or secrets, which a program may expect at this place.")
    } else if extension.is_some_and(|extension| MACHINE_DISKS.contains(&extension)) {
        Some("It looks like the disk of a virtual machine, which may be expected at this place.")
    } else {
        None
    }
}

/// The position of the kind in the sentences above.
fn kind_of(name: &OsStr) -> Option<usize> {
    let text = name.to_str()?;
    let extension = Path::new(name).extension().and_then(OsStr::to_str);
    let has = |list: &[&str]| extension.is_some_and(|extension| list.contains(&extension));
    let is_example = EXAMPLES.iter().any(|ending| text.ends_with(ending));
    if DATABASE_FILES.contains(&text) || has(&DATABASE_EXTENSIONS) {
        Some(0)
    } else if (text == ".env" || text.starts_with(".env.")) && !is_example {
        Some(1)
    } else if has(&KEY_EXTENSIONS) {
        Some(2)
    } else {
        None
    }
}
