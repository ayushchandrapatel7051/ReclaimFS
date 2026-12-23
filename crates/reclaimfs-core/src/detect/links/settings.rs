//! Settings of tools that make environments out of links into a cache.
//!
//! The environments can be anywhere, also on a disk that was not scanned, so the links themselves are
//! not always there to be found. The settings of the user say whether there can be any. Those of a
//! single project are not looked for: what they lead to is found if the project was scanned.

use std::fs;
use std::path::Path;

use toml_edit::DocumentMut;

use super::super::places::Places;

/// A sentence if environments are links into the cache that this detector recognises.
pub(super) fn say_that_links_are_made(detector: &str, places: &Places) -> Option<&'static str> {
    match detector {
        "uv-cache" => {
            let file = places.config.as_ref()?.join("uv/uv.toml");
            uv_links(&read(&file)?)
                .then_some("Your settings for uv make environments out of links into it.")
        }
        "conda-packages" => {
            let home = places.home.as_ref()?;
            [".condarc", ".conda/.condarc", ".config/conda/.condarc"]
                .iter()
                .filter_map(|file| read(&home.join(file)))
                .any(|text| conda_links(&text))
                .then_some("Your settings for Conda make environments out of links into it.")
        }
        _ => None,
    }
}

fn read(file: &Path) -> Option<String> {
    // Never a pipe, which would block.
    file.is_file()
        .then(|| fs::read_to_string(file).ok())
        .flatten()
}

fn uv_links(text: &str) -> bool {
    text.parse::<DocumentMut>().is_ok_and(|document| {
        document
            .get("link-mode")
            .and_then(|mode| mode.as_str())
            .is_some_and(|mode| mode == "symlink")
    })
}

/// The file is YAML. This is one plain setting at its top level, so no parser is needed for it.
fn conda_links(text: &str) -> bool {
    text.lines().any(|line| {
        let line = line.split('#').next().unwrap_or(line);
        line.split_once(':').is_some_and(|(key, value)| {
            let value = value.trim().trim_matches(['"', '\'']).to_ascii_lowercase();
            key == "always_softlink" && ["true", "yes", "on", "y", "1"].contains(&value.as_str())
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uv_links_only_if_it_is_told_to() {
        for (text, expected) in [
            ("link-mode = \"symlink\"\n", true),
            ("offline = true\nlink-mode = 'symlink'", true),
            ("link-mode = \"hardlink\"", false),
            ("# link-mode = \"symlink\"", false),
            ("[pip]\nlink-mode = \"symlink\"", false),
            ("", false),
            ("link-mode = ", false),
        ] {
            assert_eq!(uv_links(text), expected, "{text}");
        }
    }

    #[test]
    fn conda_links_only_if_it_is_told_to() {
        for (text, expected) in [
            ("always_softlink: true\n", true),
            ("channels:\n  - a\nalways_softlink: Yes  # why", true),
            ("always_softlink: false", false),
            ("#always_softlink: true", false),
            ("  always_softlink: true", false),
            ("allow_softlinks: true", false),
            ("", false),
        ] {
            assert_eq!(conda_links(text), expected, "{text}");
        }
    }
}
