//! Recognises what frameworks for websites build.

use std::path::Path;

use super::finding::{Ecosystem, Group, Issue, IssueKind, Recognised, Restoration};
use super::node::{Manager, lockfile};
use super::strangers::also_holds;
use super::view::DirView;
use super::{Clue, Detector};
use crate::tree::{Kind, NodeRef};

pub(super) mod copies;
mod foreign;

use foreign::Output;

pub(super) const DETECTORS: &[&dyn Detector] = &[
    &Marked {
        id: "next-build",
        title: "Next.js build output",
        clues: &[Clue::Named(".next")],
        // The last one is what the development server of newer versions writes.
        marks: &["BUILD_ID", "build-manifest.json", "dev/build-manifest.json"],
    },
    &Marked {
        id: "nuxt-build",
        title: "Nuxt build output",
        clues: &[Clue::Named(".nuxt")],
        marks: &["nuxt.d.ts", "nuxt.json"],
    },
    &Marked {
        id: "nitro-output",
        title: "Nuxt server output",
        clues: &[Clue::Named(".output")],
        marks: &["nitro.json"],
    },
    &Marked {
        id: "svelte-kit-build",
        title: "SvelteKit build output",
        clues: &[Clue::Named(".svelte-kit")],
        marks: &["ambient.d.ts"],
    },
    &Marked {
        id: "astro-build",
        title: "Astro build cache",
        clues: &[Clue::Named(".astro")],
        marks: &["types.d.ts", "content.d.ts", "data-store.json"],
    },
    &Angular,
    &Marked {
        id: "parcel-cache",
        title: "Parcel cache",
        clues: &[Clue::Named(".parcel-cache")],
        marks: &["data.mdb"],
    },
    &Turbo,
    &Marked {
        id: "storybook-build",
        title: "Storybook build output",
        clues: &[Clue::Named("storybook-static")],
        marks: &["iframe.html"],
    },
    &ReactScripts,
    &Vite,
    &Tsc,
];

/// Adds what speaks against an output whose files can have any name.
fn of_open_output(mut found: Recognised, directory: DirView<'_>, tool: &str) -> Recognised {
    let out = Output::of(directory);
    found.review.extend(also_holds(&out.foreign(), tool));
    found.review.extend(out.protected());
    found.owns_contents = true;
    found
}

/// Output of the project around it, however it was recognised.
fn output(project: DirView<'_>, title: &'static str, evidence: String) -> Option<Recognised> {
    if !project.has_file("package.json") {
        return None;
    }
    let mut found = Recognised::new(title, Group::BuildOutput, Ecosystem::Node);
    found.evidence = vec![evidence, "package.json belongs to it.".into()];
    let locked = lockfile(project, None);
    if let Some((_, name, _)) = locked {
        found.evidence.push(format!("{name} records the versions."));
    } else {
        let detail = "There is no lockfile, so a new build can use other versions.";
        found.issues.push(Issue::new(IssueKind::NoLockfile, detail));
    }
    let manifest = project.read_json("package.json").unwrap_or_default();
    if manifest["scripts"]["build"].is_string() {
        let manager = locked.map_or(Manager::Npm, |(manager, ..)| manager);
        found.restoration.command = Some(manager.run_build().into());
    } else {
        let reason = "package.json has no build script, so it is not clear what builds it again.";
        found.review.push(reason.into());
        found.restoration = Restoration::default();
    }
    Some(found)
}

/// A directory with a name of its own, in which the framework leaves a certain file.
struct Marked {
    id: &'static str,
    title: &'static str,
    clues: &'static [Clue],
    /// Any of these, as paths in the directory.
    marks: &'static [&'static str],
}

impl Marked {
    /// What the framework is called in a sentence.
    fn tool(&self) -> &'static str {
        match self.id {
            "next-build" => "Next.js",
            "nuxt-build" => "Nuxt",
            "nitro-output" => "Nitro",
            "svelte-kit-build" => "SvelteKit",
            "astro-build" => "Astro",
            "parcel-cache" => "Parcel",
            _ => "Storybook",
        }
    }
}

/// The first of these files that is there.
fn mark<'a>(directory: DirView<'_>, marks: &[&'a str]) -> Option<&'a str> {
    marks
        .iter()
        .copied()
        .find(|mark| match mark.split_once('/') {
            Some((inside, name)) => directory
                .directory(inside)
                .is_some_and(|inside| inside.has_file(name)),
            None => directory.has_file(mark),
        })
}

impl Detector for Marked {
    fn id(&self) -> &'static str {
        self.id
    }

    fn clues(&self) -> &'static [Clue] {
        self.clues
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        let mark = mark(directory, self.marks)?;
        let evidence = format!("It holds {mark}, which the build writes.");
        let mut found = output(directory.parent()?, self.title, evidence)?;
        let out = Output::of(directory);
        let names = match self.id {
            "next-build" => out.foreign_to_framework(foreign::NEXT),
            "nuxt-build" => out.foreign_to_framework(foreign::NUXT),
            "nitro-output" => out.foreign_to_framework(foreign::NITRO),
            "svelte-kit-build" => out.foreign_to_framework(foreign::SVELTE_KIT),
            "astro-build" => out.foreign_to_framework(foreign::ASTRO),
            "parcel-cache" => foreign::in_parcel_cache(directory),
            _ => out.foreign(),
        };
        found.review.extend(also_holds(&names, self.tool()));
        // The database of Parcel is its own. The others are searched here, where it is known which
        // files the build copied from the project.
        if self.id != "parcel-cache" {
            found.review.extend(out.protected());
        }
        found.owns_contents = true;
        Some(found)
    }
}

/// `.angular`, which holds nothing but the cache. The cache itself lies in a hidden folder.
struct Angular;

impl Detector for Angular {
    fn id(&self) -> &'static str {
        "angular-cache"
    }

    fn clues(&self) -> &'static [Clue] {
        &[Clue::Named(".angular")]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        let project = directory.parent()?;
        directory.directory("cache")?;
        if directory.node().children().count() != 1 || !project.has_file("angular.json") {
            return None;
        }
        let evidence = "It holds only a cache, and angular.json is next to it.";
        output(project, "Angular cache", evidence.into())
    }
}

struct Turbo;

impl Detector for Turbo {
    fn id(&self) -> &'static str {
        "turbo-cache"
    }

    fn clues(&self) -> &'static [Clue] {
        &[Clue::Named(".turbo")]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        let ends = |directory: DirView<'_>, start: &str, end: &str| {
            directory.node().children().any(|entry| {
                let name = entry.name().to_str();
                name.is_some_and(|name| name.starts_with(start) && name.ends_with(end))
            })
        };
        let has_log = ends(directory, "turbo-", ".log");
        let has_cache = directory
            .directory("cache")
            .is_some_and(|cache| ends(cache, "", ".tar.zst"));
        if !has_log && !has_cache {
            return None;
        }
        let evidence = "It holds logs or archives that Turborepo writes.";
        let mut found = output(directory.parent()?, "Turborepo cache", evidence.into())?;
        let names = Output::of(directory).foreign_to_framework(foreign::TURBO);
        found.review.extend(also_holds(&names, "Turborepo"));
        Some(found)
    }
}

/// The `build` folder of Create React App.
struct ReactScripts;

impl Detector for ReactScripts {
    fn id(&self) -> &'static str {
        "react-build"
    }

    fn clues(&self) -> &'static [Clue] {
        &[Clue::Named("build")]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        directory.directory("static")?;
        if !directory.has_file("asset-manifest.json") {
            return None;
        }
        let evidence = "It holds asset-manifest.json and static, as Create React App builds them.";
        let found = output(directory.parent()?, "React build output", evidence.into())?;
        Some(of_open_output(found, directory, "the build"))
    }
}

/// Whether a name is like `index-Bx3k9_aQ.js`. A word such as `home-settings.js` is not.
fn is_hashed(name: &str) -> bool {
    let stem = name
        .strip_suffix(".js")
        .or_else(|| name.strip_suffix(".css"));
    let Some(stem) = stem.map(str::as_bytes) else {
        return false;
    };
    let Some(start) = stem.len().checked_sub(8).filter(|&start| start > 1) else {
        return false;
    };
    let hash = &stem[start..];
    stem[start - 1] == b'-'
        && hash
            .iter()
            .all(|&b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        && hash
            .iter()
            .any(|&b| b.is_ascii_digit() || b.is_ascii_uppercase())
}

struct Vite;

impl Detector for Vite {
    fn id(&self) -> &'static str {
        "vite-build"
    }

    fn clues(&self) -> &'static [Clue] {
        &[
            Clue::Named("dist"),
            Clue::Named("build"),
            Clue::Named("out"),
        ]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        let project = directory.parent()?;
        let assets = directory.directory("assets")?;
        let manifest = project.read_json("package.json")?;
        let uses_vite = ["dependencies", "devDependencies"]
            .iter()
            .any(|section| manifest[*section]["vite"].is_string());
        if !uses_vite {
            return None;
        }
        // The page has to load one of the hashed files, which a page written by hand would not.
        let page = directory.read_text("index.html")?;
        let loads_hashed = assets.node().children().any(|entry| {
            let name = entry.name().to_str();
            name.is_some_and(|name| is_hashed(name) && page.contains(name))
        });
        if !loads_hashed {
            return None;
        }
        let evidence = "index.html loads files with a hash in their name, as Vite builds them.";
        let found = output(project, "Vite build output", evidence.into())?;
        Some(of_open_output(found, directory, "Vite"))
    }
}

/// Takes comments and trailing commas out of JSON, as TypeScript allows them.
fn plain_json(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut rest = text.chars().peekable();
    let mut in_string = false;
    while let Some(next) = rest.next() {
        if in_string {
            plain.push(next);
            match next {
                '\\' => plain.extend(rest.next()),
                '"' => in_string = false,
                _ => {}
            }
            continue;
        }
        match (next, rest.peek()) {
            ('/', Some('/')) => while rest.next_if(|&c| c != '\n').is_some() {},
            ('/', Some('*')) => {
                rest.next();
                let mut star = false;
                for c in rest.by_ref() {
                    if star && c == '/' {
                        break;
                    }
                    star = c == '*';
                }
            }
            ('}' | ']', _) => {
                let end = plain.trim_end().len();
                if plain[..end].ends_with(',') {
                    plain.remove(end - 1);
                }
                plain.push(next);
            }
            _ => {
                in_string = next == '"';
                plain.push(next);
            }
        }
    }
    plain
}

/// What the TypeScript compiler wrote into the `outDir` of the project.
struct Tsc;

impl Detector for Tsc {
    fn id(&self) -> &'static str {
        "tsc-output"
    }

    fn clues(&self) -> &'static [Clue] {
        &[
            Clue::Named("dist"),
            Clue::Named("build"),
            Clue::Named("out"),
            Clue::Named("lib"),
        ]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        let project = directory.parent()?;
        let config = project.read_text("tsconfig.json")?;
        let config: serde_json::Value = serde_json::from_str(&plain_json(&config)).ok()?;
        let out_dir = config["compilerOptions"]["outDir"].as_str()?;
        // Comparing paths ignores `./` and a slash at the end.
        let out_dir = Path::new(out_dir.strip_prefix("./").unwrap_or(out_dir));
        if out_dir != Path::new(directory.name()) {
            return None;
        }
        let is_file = |entry: &NodeRef<'_>, endings: &[&str]| {
            let name = entry.name().to_str();
            entry.kind() == Kind::File
                && name.is_some_and(|name| endings.iter().any(|ending| name.ends_with(ending)))
        };
        let mut compiled = false;
        for entry in directory.node().descendants() {
            // Source that somebody wrote does not belong into output.
            if is_file(&entry, &[".ts", ".tsx"]) && !is_file(&entry, &[".d.ts"]) {
                return None;
            }
            compiled |= is_file(&entry, &[".d.ts", ".js.map"]);
        }
        if !compiled {
            return None;
        }
        let evidence = "tsconfig.json names it as outDir, and it holds compiled files.";
        let found = output(project, "TypeScript build output", evidence.into())?;
        Some(of_open_output(found, directory, "TypeScript"))
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::Sample;
    use super::*;

    const MANIFEST: &str = r#"{"scripts":{"build":"make"},"devDependencies":{"vite":"^7.0.0"}}"#;
    const PAGE: &str = r#"<script src="/assets/index-Bx3k9_aQ.js"></script>"#;

    /// A project with a lockfile and these files.
    fn project(files: &[(&str, &str)]) -> Sample {
        let sample = Sample::new(&[
            ("web-app/package.json", MANIFEST),
            ("web-app/pnpm-lock.yaml", ""),
        ]);
        for (path, contents) in files {
            sample.add(&format!("web-app/{path}"), contents);
        }
        sample
    }

    #[test]
    fn every_kind_of_output_is_known_by_what_is_in_it() {
        let tsconfig = "{\n // Output\n \"compilerOptions\": {\"outDir\": \"./lib/\",},\n}";
        for (id, path, files) in [
            ("next-build", ".next", &[(".next/BUILD_ID", "")][..]),
            (
                "next-build",
                ".next",
                &[(".next/dev/build-manifest.json", "")],
            ),
            ("nuxt-build", ".nuxt", &[(".nuxt/nuxt.d.ts", "")]),
            ("nitro-output", ".output", &[(".output/nitro.json", "")]),
            (
                "svelte-kit-build",
                ".svelte-kit",
                &[(".svelte-kit/ambient.d.ts", "")],
            ),
            ("astro-build", ".astro", &[(".astro/types.d.ts", "")]),
            (
                "angular-cache",
                ".angular",
                &[(".angular/cache/a", ""), ("angular.json", "{}")],
            ),
            (
                "parcel-cache",
                ".parcel-cache",
                &[(".parcel-cache/data.mdb", "")],
            ),
            ("turbo-cache", ".turbo", &[(".turbo/turbo-build.log", "")]),
            ("turbo-cache", ".turbo", &[(".turbo/cache/0a.tar.zst", "")]),
            (
                "storybook-build",
                "storybook-static",
                &[("storybook-static/iframe.html", "")],
            ),
            (
                "react-build",
                "build",
                &[("build/asset-manifest.json", ""), ("build/static/", "")],
            ),
            (
                "vite-build",
                "dist",
                &[
                    ("dist/index.html", PAGE),
                    ("dist/assets/index-Bx3k9_aQ.js", ""),
                ],
            ),
            (
                "tsc-output",
                "lib",
                &[("lib/index.d.ts", ""), ("tsconfig.json", tsconfig)],
            ),
        ] {
            let sample = project(files);
            let scan = sample.scan();
            let directory = scan.tree.find(&sample.path().join("web-app").join(path));
            let directory = DirView::new(directory.unwrap());
            let found: Vec<_> = DETECTORS
                .iter()
                .filter_map(|detector| Some((detector.id(), detector.inspect(directory)?)))
                .collect();
            let [(by, found)] = &found[..] else {
                panic!("{id}: {found:?}");
            };
            assert_eq!(*by, id);
            assert_eq!(found.issues, [], "{id}");
            assert_eq!(found.review.len(), 0, "{id}");
            let command = found.restoration.command.as_deref();
            assert_eq!(command, Some("pnpm run build"));
        }
    }

    #[test]
    fn a_folder_that_somebody_wrote_is_never_found() {
        let sample = project(&[
            (
                "dist/index.html",
                "<script src=\"assets/home-settings.js\"></script>",
            ),
            ("dist/assets/home-settings.js", ""),
            // Hashed, but the page does not load it.
            ("build/index.html", "<p>Hello</p>"),
            ("build/assets/index-Bx3k9_aQ.js", ""),
            ("out/notes.txt", ""),
            // The compiler writes elsewhere.
            ("lib/index.d.ts", ""),
            (
                "tsconfig.json",
                r#"{"compilerOptions":{"outDir":"compiled"}}"#,
            ),
            (".next/todo.txt", ""),
            ("storybook-static/readme.md", ""),
        ]);
        assert_eq!(sample.recognise(DETECTORS).len(), 0);
    }

    #[test]
    fn output_needs_its_manifest() {
        let sample = Sample::new(&[("old/.next/BUILD_ID", "")]);
        assert_eq!(sample.recognise(DETECTORS).len(), 0);
    }

    #[test]
    fn without_a_lockfile_or_a_build_script_it_needs_a_look() {
        let sample = Sample::new(&[
            ("web-app/package.json", "{}"),
            ("web-app/.next/BUILD_ID", ""),
        ]);
        let found = sample.recognise(DETECTORS);
        let next = &found["web-app/.next"];
        assert_eq!(next.issues[0].kind, IssueKind::NoLockfile);
        assert_eq!(next.review.len(), 1);
        assert_eq!(next.restoration.command, None);
    }

    #[test]
    fn comments_and_trailing_commas_are_taken_out_of_json() {
        let text = "{/* a */ \"b//c\": [1, 2, ], // d\n \"e\\\"/*\": {}, }";
        let value: serde_json::Value = serde_json::from_str(&plain_json(text)).unwrap();
        assert_eq!(value["b//c"][1], 2);
        assert!(value["e\"/*"].is_object());
    }
}
