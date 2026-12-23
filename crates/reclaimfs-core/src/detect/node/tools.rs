//! Node.js as version managers install it, and browsers that test tools downloaded.

use super::super::finding::{Ecosystem, Group, Installed, Recognised, Restoration};
use super::super::view::DirView;
use super::super::{Clue, Detector};

fn tool(title: &'static str, evidence: &str) -> Recognised {
    let mut found = Recognised::new(title, Group::Toolchain, Ecosystem::Node);
    found.evidence = vec![evidence.into()];
    found.restoration = Restoration {
        command: None,
        downloads: true,
    };
    found
}

/// The version in a name such as `v22.1.0` or `22.1.0`.
fn version(name: &str) -> Option<&str> {
    let version = name.strip_prefix('v').unwrap_or(name);
    version
        .starts_with(|first: char| first.is_ascii_digit())
        .then_some(version)
}

/// The names of the directories around this one, the nearest first.
fn around(directory: DirView<'_>) -> [&str; 3] {
    let mut names = directory.ancestors().map(DirView::name);
    std::array::from_fn(|_| names.next().unwrap_or_default())
}

pub(super) struct NodeJs;

impl Detector for NodeJs {
    fn id(&self) -> &'static str {
        "node-version"
    }

    fn clues(&self) -> &'static [Clue] {
        &[
            Clue::Within("node"),
            Clue::Within("nodejs"),
            Clue::Named("installation"),
        ]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        let [first, second, third] = around(directory);
        // Where each manager puts its versions.
        let (number, command) = if directory.name() == "installation" && second == "node-versions" {
            (version(first)?, Some("fnm uninstall "))
        } else {
            let command = match (first, second, third) {
                ("node", "versions", _) => Some("nvm uninstall "),
                // Volta has no command that removes a version of Node.js.
                ("node", "image", "tools") => None,
                ("nodejs", "installs", _) => Some("asdf uninstall nodejs "),
                ("node", "installs", _) => Some("mise uninstall node@"),
                _ => return None,
            };
            (version(directory.name())?, command)
        };
        if !directory.directory("bin")?.has_file("node")
            || !directory
                .directory("include")?
                .directory("node")?
                .has_file("node_version.h")
        {
            return None;
        }
        let mut found = tool(
            "Node.js",
            "It holds the node program and its headers, where a version manager puts them.",
        );
        found.review.extend(global_packages(directory));
        found.cleanup = command.map(|command| format!("{command}{number}"));
        found.installed = vec![Installed {
            name: "Node.js",
            version: number.into(),
        }];
        Some(found)
    }
}

/// Says what was installed for all projects, which goes with the version. npm and corepack come
/// with it.
fn global_packages(version: DirView<'_>) -> Option<String> {
    let modules = version.directory("lib")?.directory("node_modules")?;
    let mut names = Vec::new();
    for entry in modules.node().children() {
        let name = entry.name().to_string_lossy();
        if name.starts_with('.') || matches!(name.as_ref(), "npm" | "corepack") {
            continue;
        }
        if name.starts_with('@') {
            names.extend(
                entry
                    .children()
                    .map(|inner| format!("{name}/{}", inner.name().to_string_lossy())),
            );
        } else {
            names.push(name.into_owned());
        }
    }
    names.sort_unstable();
    let (first, others) = names.split_first()?;
    Some(match others.len() {
        0 => format!("{first} is installed in it for all projects and would go too."),
        count => {
            format!(
                "{first} and {count} more are installed in it for all projects and would go too."
            )
        }
    })
}

pub(super) struct Playwright;

impl Detector for Playwright {
    fn id(&self) -> &'static str {
        "playwright-browser"
    }

    fn clues(&self) -> &'static [Clue] {
        &[Clue::Holds("INSTALLATION_COMPLETE")]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        let (browser, build) = directory.name().rsplit_once('-')?;
        let is_browser = ["chromium", "firefox", "webkit", "ffmpeg"]
            .iter()
            .any(|known| browser.starts_with(known));
        if !is_browser || build.parse::<u32>().is_err() {
            return None;
        }
        let evidence = "It holds INSTALLATION_COMPLETE, which Playwright writes.";
        Some(tool("Playwright browser", evidence))
    }
}

pub(super) struct Puppeteer;

impl Detector for Puppeteer {
    fn id(&self) -> &'static str {
        "puppeteer-browser"
    }

    fn clues(&self) -> &'static [Clue] {
        &[
            Clue::Within("chrome"),
            Clue::Within("chrome-headless-shell"),
            Clue::Within("firefox"),
        ]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        let [browser, cache, _] = around(directory);
        if !directory.name().starts_with("linux") || cache != "puppeteer" {
            return None;
        }
        let program = match browser {
            "chrome" => directory.directory("chrome-linux64"),
            "chrome-headless-shell" => directory.directory("chrome-headless-shell-linux64"),
            "firefox" => directory.directory("firefox"),
            _ => None,
        }?;
        if !program.has_file(browser) {
            return None;
        }
        let evidence = "It holds a browser where Puppeteer puts its downloads.";
        Some(tool("Puppeteer browser", evidence))
    }
}

pub(super) struct Cypress;

impl Detector for Cypress {
    fn id(&self) -> &'static str {
        "cypress-binary"
    }

    fn clues(&self) -> &'static [Clue] {
        &[Clue::Holds("binary_state.json")]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        version(directory.name())?;
        directory.directory("Cypress")?;
        if !directory.has_file("binary_state.json") {
            return None;
        }
        let evidence = "It holds binary_state.json and Cypress, as Cypress installs itself.";
        Some(tool("Cypress app", evidence))
    }
}
