//! Tools and frameworks that are installed more than once, in different versions.

use std::collections::BTreeMap;

use serde::Serialize;

use super::finding::Installed;
use crate::tree::NodeId;

/// A tool or framework that is installed in more than one version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ToolVersions {
    /// For example `Node.js` or `PyTorch`.
    pub name: &'static str,
    /// Every place where it is installed, by version, the newest first.
    pub installed: Vec<InstalledVersion>,
}

/// One place where a tool or framework is installed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct InstalledVersion {
    /// The version as the tool writes it, for example `22.4.1`.
    pub version: String,
    /// The finding that it is a part of.
    pub finding: NodeId,
}

/// Groups what the detectors found out by name. A tool that has the same version everywhere is left
/// out.
pub(super) fn compare(installed: &[(NodeId, Vec<Installed>)]) -> Vec<ToolVersions> {
    // The key sorts names without regard to case.
    let mut tools: BTreeMap<(String, &'static str), Vec<InstalledVersion>> = BTreeMap::new();
    for (finding, list) in installed {
        for Installed { name, version } in list {
            let key = (name.to_lowercase(), *name);
            tools.entry(key).or_default().push(InstalledVersion {
                version: version.clone(),
                finding: *finding,
            });
        }
    }
    tools
        .into_iter()
        .filter_map(|((_, name), mut installed)| {
            // Stable, so equal versions stay in the order of the findings.
            installed.sort_by_cached_key(|one| std::cmp::Reverse(Version::parse(&one.version)));
            installed.dedup();
            let newest = Version::parse(&installed.first()?.version);
            let oldest = Version::parse(&installed.last()?.version);
            (newest != oldest).then_some(ToolVersions { name, installed })
        })
        .collect()
}

/// A part of a version. Numbers compare by their value, however long they are.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Part {
    Word(String),
    /// The number of digits without leading zeros, then the digits.
    Number(usize, String),
}

impl Part {
    fn number(digits: &str) -> Self {
        let digits = digits.trim_start_matches('0');
        Self::Number(digits.len(), digits.to_owned())
    }
}

/// A version in the order in which its fields decide.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Version {
    release: Vec<Part>,
    stage: Stage,
    suffix: Vec<Part>,
    /// What follows a `+`.
    build: Vec<Part>,
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Stage {
    Before,
    Release,
    After,
}

impl Version {
    fn parse(text: &str) -> Self {
        let text = text.strip_prefix('v').unwrap_or(text);
        let (text, build) = text.split_once('+').unwrap_or((text, ""));
        let end = text
            .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '_'))
            .unwrap_or(text.len());
        let (release, suffix) = text.split_at(end);
        let mut release = parts(release);
        // `1.0` and `1.0.0` are the same version.
        while release.last() == Some(&Part::number("0")) {
            release.pop();
        }
        let suffix = parts(suffix);
        let stage = match suffix.first() {
            None => Stage::Release,
            Some(Part::Number(..)) => Stage::After,
            Some(Part::Word(word)) if word == "post" || word == "lts" => Stage::After,
            Some(Part::Word(_)) => Stage::Before,
        };
        Self {
            release,
            stage,
            suffix,
            build: parts(build),
        }
    }
}

/// The runs of digits and of letters. Everything else only separates them.
fn parts(text: &str) -> Vec<Part> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let is_digit = first.is_ascii_digit();
        let belongs = |c: char| {
            if is_digit {
                c.is_ascii_digit()
            } else {
                c.is_alphabetic()
            }
        };
        let end = rest.find(|c| !belongs(c)).unwrap_or(rest.len());
        if end == 0 {
            rest = &rest[first.len_utf8()..];
            continue;
        }
        let (run, after) = rest.split_at(end);
        found.push(if is_digit {
            Part::number(run)
        } else {
            Part::Word(run.to_ascii_lowercase())
        });
        rest = after;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::NodeId;

    #[test]
    fn versions_are_ordered_by_their_numbers() {
        let oldest_first = [
            "1.2",
            "1.9",
            "1.10.0-alpha",
            "1.10.0-beta.2",
            "1.10.0-beta.10",
            "1.10.0rc1",
            "1.10",
            "1.10.0+9",
            "1.10.0+10",
            "1.10.0.post1",
            "1.10.1",
            "v2.0.0",
            "17.0.9_8",
            "18446744073709551616",
        ];
        for pair in oldest_first.windows(2) {
            assert!(
                Version::parse(pair[0]) < Version::parse(pair[1]),
                "{pair:?}"
            );
        }
        assert_eq!(Version::parse("1.0"), Version::parse("v1.0.0"));
    }

    #[test]
    fn only_tools_in_several_versions_are_listed_newest_first() {
        let ids: [NodeId; 3] = serde_json::from_str("[1,2,3]").unwrap();
        let tool = |name, version: &str| Installed {
            name,
            version: version.into(),
        };
        let installed = [
            (
                ids[0],
                vec![tool("pnpm", "9.1.0"), tool("Node.js", "20.1.0")],
            ),
            (ids[1], vec![tool("Node.js", "22.4.1"), tool("Go", "1.22")]),
            (
                ids[2],
                vec![tool("Node.js", "20.1.0"), tool("pnpm", "8.0.0")],
            ),
            (ids[2], vec![tool("Go", "1.22.0")]),
        ];
        let found: Vec<_> = compare(&installed)
            .into_iter()
            .map(|tool| {
                let versions = tool.installed.into_iter().map(|one| one.version);
                (tool.name, versions.collect::<Vec<_>>())
            })
            .collect();
        assert_eq!(
            found,
            [
                (
                    "Node.js",
                    vec!["22.4.1".into(), "20.1.0".into(), "20.1.0".into()]
                ),
                ("pnpm", vec!["9.1.0".to_owned(), "8.0.0".into()]),
            ]
        );
    }
}
