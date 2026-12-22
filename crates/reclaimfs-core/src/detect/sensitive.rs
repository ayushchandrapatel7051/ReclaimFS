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
