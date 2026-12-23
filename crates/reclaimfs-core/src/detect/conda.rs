//! Recognises environments and packages of Conda.

use std::collections::BTreeSet;
use std::path::Path;

use serde::Deserialize;

use super::finding::{Ecosystem, Group, Issue, IssueKind, Recognised, Restoration, is_plain_word};
use super::python::{foreign_packages, installed, local_issue, local_packages};
use super::strangers::{also_holds, is_one_of, strangers};
use super::view::DirView;
use super::{Clue, Detector};
use crate::tree::{Kind, NodeRef};

pub(super) const DETECTORS: &[&dyn Detector] = &[&Environment, &Packages];

/// Whether this is where Conda itself is installed.
fn is_installation(directory: DirView<'_>) -> bool {
    directory.directory("condabin").is_some()
        || directory
            .directory("bin")
            .is_some_and(|bin| bin.has_file("conda"))
}

/// An environment other than the one that Conda itself lives in.
struct Environment;

impl Detector for Environment {
    fn id(&self) -> &'static str {
        "conda-environment"
    }

    fn clues(&self) -> &'static [Clue] {
        &[Clue::Holds("conda-meta")]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        let history = directory.directory("conda-meta")?.read_text("history")?;
        // Its other environments and its packages would count as a part of it.
        if is_installation(directory) {
            return None;
        }
        // The `envs` of an installation, or the one that Conda keeps in the home directory.
        let is_named = directory.parent().is_some_and(|envs| {
            envs.name() == "envs"
                && envs
                    .parent()
                    .is_some_and(|base| base.name() == ".conda" || is_installation(base))
        });
        let group = if is_named || directory.is_in_hidden() {
            Group::Toolchain
        } else {
            Group::Dependencies
        };
        let mut found = Recognised::new("Conda environment", group, Ecosystem::Python);
        found.evidence = vec!["It holds conda-meta/history, which Conda writes.".into()];
        let requested = requested(&history);
        if !requested.is_empty() {
            let first = requested[..requested.len().min(5)].join(", ");
            let more = if requested.len() > 5 { " and more" } else { "" };
            found
                .evidence
                .push(format!("These packages were asked for: {first}{more}."));
        }
        found.installed = installed(directory);

        let project = directory.parent();
        let manifest = project.and_then(|project| {
            ["environment.yml", "environment.yaml"]
                .into_iter()
                .find(|name| project.has_file(name))
        });
        match manifest {
            Some(name) => {
                found.evidence.push(format!("{name} is next to it."));
                found.restoration = Restoration {
                    command: Some(format!("conda env create --file {name}")),
                    downloads: true,
                };
            }
            None => found.issues.push(Issue::new(
                IssueKind::NoManifest,
                "Nothing next to it says which packages belong in it.",
            )),
        }
        if !project.is_some_and(|project| project.has_file("conda-lock.yml")) {
            let detail = "No file fixes the versions, so a new install can bring others.";
            found.issues.push(Issue::new(IssueKind::NoLockfile, detail));
        }
        // pip can install into it as well.
        let root = project.map(|project| project.node().path());
        let local = local_packages(directory, |path: &Path, editable| {
            editable && root.as_ref().is_some_and(|root| path.starts_with(root))
        });
        found.issues.extend(local_issue(&local));
        // Packages add folders of any name, but no loose files.
        let mut files: Vec<_> = directory
            .node()
            .children()
            .filter(|entry| entry.kind() == Kind::File)
            .map(|entry| entry.name().display().to_string())
            .filter(|name| !name.starts_with('.'))
            .collect();
        files.sort_unstable();
        found.review.extend(also_holds(&files, "Conda"));
        // Only then can it be of low risk, and reading what each package holds takes a while.
        if manifest.is_some() && project.is_some_and(|project| project.has_file("conda-lock.yml")) {
            found
                .review
                .extend(foreign_packages(directory, &files_of_conda(directory)));
        }
        let name = directory.name();
        if is_named && is_plain_word(name) {
            found.cleanup = Some(format!("conda env remove --name {name}"));
        }
        Some(found)
    }
}

/// The files that Conda put into an environment, as it notes them for each package.
fn files_of_conda(environment: DirView<'_>) -> BTreeSet<String> {
    #[derive(Deserialize)]
    struct Package {
        files: Vec<String>,
    }
    let Some(meta) = environment.directory("conda-meta") else {
        return BTreeSet::new();
    };
    meta.node()
        .children()
        .filter_map(|entry| entry.name().to_str())
        .filter(|name| Path::new(name).extension().is_some_and(|end| end == "json"))
        .filter_map(|name| serde_json::from_slice::<Package>(&meta.read(name)?).ok())
        .flat_map(|package| package.files)
        .collect()
}

/// The names of the packages that the user asked for, as the history tells it.
fn requested(history: &str) -> Vec<&str> {
    let mut requested = Vec::new();
    for line in history.lines() {
        let Some((action, specs)) = line
            .strip_prefix("# ")
            .and_then(|line| line.split_once(" specs: "))
        else {
            continue;
        };
        // For example `['numpy', "python[version='>=3.11']"]`.
        for spec in specs.split(['\'', '"']).skip(1) {
            let name = spec.rsplit("::").next().unwrap_or_default();
            let name = name
                .split(['=', '<', '>', '!', '[', ' ', '~'])
                .next()
                .unwrap_or_default();
            // What is between the quotes of two entries starts with a comma or bracket.
            if !name.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_') {
                continue;
            }
            requested.retain(|&known| known != name);
            if matches!(action, "update" | "install" | "create") {
                requested.push(name);
            }
        }
    }
    requested
}

/// The packages that an installation has downloaded.
struct Packages;

impl Detector for Packages {
    fn id(&self) -> &'static str {
        "conda-packages"
    }

    fn clues(&self) -> &'static [Clue] {
        &[Clue::Named("pkgs")]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        let base = directory.parent()?;
        if directory.name() != "pkgs"
            || !(base.name() == ".conda" || is_installation(base))
            || !(directory.has_file("urls.txt") || directory.directory("cache").is_some())
        {
            return None;
        }
        let mut found = Recognised::new("Conda packages", Group::Cache, Ecosystem::Python);
        found.evidence = vec!["It is the pkgs folder of Conda, with its list of downloads.".into()];
        found.restoration.downloads = true;
        found.cleanup = Some("conda clean --packages --tarballs".into());
        let own = ["urls", "urls.txt", "*.partial", ".cph_*"];
        // Downloads are called `name-version-build`.
        let is_download = |entry: NodeRef<'_>| {
            is_one_of(entry, &["*.conda", "*.tar.bz2"])
                && entry.name().to_string_lossy().matches('-').count() >= 2
        };
        found.review = strangers(directory, "Conda", |entry| {
            is_one_of(entry, &own)
                || is_download(entry)
                // The index of the channels, and the packages, which all hold `info/index.json`.
                || entry.kind() == Kind::Directory
                    && entry.name().to_str().is_some_and(|name| {
                        name == "cache"
                            || name == ".trash"
                            || name.starts_with(".cph_")
                            || entry.children().next().is_none()
                            || entry
                                .child("info".as_ref())
                                .is_some_and(|info| info.child("index.json".as_ref()).is_some())
                    })
        })
        .into_iter()
        .collect();
        Some(found)
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::Sample;
    use super::*;

    const HISTORY: &str = "==> 2024-05-01 10:00:00 <==\n\
        # cmd: conda create -n ml-lab python=3.12 numpy scipy\n\
        +defaults/linux-64::numpy-2.0.0-0\n\
        # update specs: ['numpy', 'scipy', \"python[version='>=3.12']\"]\n\
        ==> 2024-05-02 10:00:00 <==\n\
        # remove specs: ['scipy']\n";

    #[test]
    fn the_history_names_what_was_asked_for() {
        assert_eq!(requested(HISTORY), ["numpy", "python"]);
    }

    #[test]
    fn environments_and_packages_of_an_installation_are_found_but_not_the_installation() {
        let sample = Sample::new(&[
            ("conda/condabin/conda", ""),
            ("conda/conda-meta/history", HISTORY),
            ("conda/envs/ml-lab/conda-meta/history", HISTORY),
            ("conda/pkgs/urls.txt", ""),
            ("web-app/environment.yml", ""),
            ("web-app/conda-lock.yml", ""),
            ("web-app/env/conda-meta/history", HISTORY),
            // Near misses.
            ("notes/env/conda-meta/readme", ""),
            ("game/pkgs/cache/", ""),
            ("game/pkgs/urls.txt", ""),
        ]);
        let found = sample.recognise(DETECTORS);
        let paths: Vec<_> = found.keys().map(String::as_str).collect();
        assert_eq!(paths, ["conda/envs/ml-lab", "conda/pkgs", "web-app/env"]);

        let named = &found["conda/envs/ml-lab"];
        assert_eq!(named.group, Group::Toolchain);
        assert_eq!(named.issues[0].kind, IssueKind::NoManifest);
        assert_eq!(
            named.cleanup.as_deref(),
            Some("conda env remove --name ml-lab")
        );
        assert_eq!(found["conda/pkgs"].group, Group::Cache);
        let local = &found["web-app/env"];
        assert_eq!(local.group, Group::Dependencies);
        assert_eq!((local.issues.len(), local.review.len()), (0, 0));
        assert_eq!(local.cleanup, None);
    }

    #[test]
    fn what_neither_conda_nor_pip_put_into_an_environment_is_said() {
        let sample = Sample::new(&[
            ("web-app/environment.yml", ""),
            ("web-app/conda-lock.yml", ""),
            ("web-app/env/conda-meta/history", HISTORY),
            (
                "web-app/env/conda-meta/a-1.0-0.json",
                r#"{"files": ["bin/a", "lib/python3.12/site-packages/a.py"]}"#,
            ),
            ("web-app/env/bin/a", ""),
            ("web-app/env/lib/python3.12/site-packages/a.py", ""),
        ]);
        let said = |sample: &Sample| sample.recognise(DETECTORS)["web-app/env"].review.clone();
        assert_eq!(said(&sample), [""; 0]);
        sample.add("web-app/env/bin/backup.sh", "");
        assert_eq!(
            said(&sample),
            ["It also holds bin/backup.sh, which Python did not put there."]
        );
    }

    #[test]
    fn what_does_not_fit_the_packages_of_conda_is_said() {
        let sample = Sample::new(&[
            ("conda/condabin/conda", ""),
            ("conda/pkgs/urls.txt", ""),
            ("conda/pkgs/cache/a.json", ""),
            ("conda/pkgs/a-1.0-0/info/index.json", ""),
            ("conda/pkgs/a-1.0-0.conda", ""),
            ("conda/pkgs/thesis/chapter.txt", ""),
        ]);
        assert_eq!(
            sample.recognise(DETECTORS)["conda/pkgs"].review,
            ["It also holds thesis, which Conda did not put there."]
        );
    }

    #[test]
    fn a_loose_file_and_a_missing_manifest_need_a_look() {
        let sample = Sample::new(&[
            ("ml-lab/env/conda-meta/history", HISTORY),
            ("ml-lab/env/results.csv", "1"),
        ]);
        let found = sample.recognise(DETECTORS);
        let environment = &found["ml-lab/env"];
        assert_eq!(environment.issues.len(), 2);
        assert_eq!(
            environment.review,
            ["It also holds results.csv, which Conda did not put there."]
        );
    }
}
