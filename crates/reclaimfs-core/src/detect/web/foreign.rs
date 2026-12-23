//! What lies in the output of a build for websites although no build put it there.
//!
//! Outputs such as `dist` have names that the project chooses, so they go by kind: what a bundler
//! writes, what it gives a hash in the name, and what it copied from the project. Directories of
//! frameworks also have a fixed top level.

use super::super::sensitive::{self, is_document};
use super::super::strangers::{Verdict, ending, foreign_below, is_hex, is_one_of, text};
use super::super::view::DirView;
use super::copies::{Copies, MEDIA};
use crate::tree::{Kind, NodeRef};

/// Code and what belongs to it, fonts included: nobody keeps the results of their work in one. Source
/// such as `.ts` or `.vue` is not here: a build turns it into something else.
const CODE: [&str; 13] = [
    "woff", "woff2", "ttf", "otf", "eot", "ico", "js", "mjs", "cjs", "css", "html", "htm", "wasm",
];
/// Endings that only mean code when another one comes before them.
const CODE_ENDS: [&str; 13] = [
    ".d.ts",
    ".d.mts",
    ".d.cts",
    ".js.map",
    ".mjs.map",
    ".cjs.map",
    ".css.map",
    ".ts.map",
    ".mts.map",
    ".cts.map",
    ".js.license.txt",
    ".tsbuildinfo",
    ".webmanifest",
];
/// Lists that bundlers and frameworks write. Data can be called `cargo-manifest.json`, so the first part
/// has to be one of theirs.
const MANIFESTS: [&str; 18] = [
    "manifest.json",
    "app-build-manifest.json",
    "asset-manifest.json",
    "assets-manifest.json",
    "build-manifest.json",
    "client-manifest.json",
    "mf-manifest.json",
    "mix-manifest.json",
    "pages-manifest.json",
    "prerender-manifest.json",
    "react-loadable-manifest.json",
    "rev-manifest.json",
    "routes-manifest.json",
    "server-manifest.json",
    "ssr-manifest.json",
    "vue-ssr-client-manifest.json",
    "vue-ssr-server-manifest.json",
    "webpack-manifest.json",
];
/// What Storybook writes at the top. Further down, anything can have such a name.
const AT_TOP: [&str; 2] = ["index.json", "project.json"];
/// Archives, which a build of a website copies at most.
const ARCHIVES: [&str; 8] = ["zip", "tar", "gz", "tgz", "bz2", "xz", "7z", "rar"];
/// Where projects keep what is copied as it is.
pub(super) const PUBLIC: &[&str] = &["public", "static", "src", "app", "assets"];

/// How the files of one output are judged.
pub(super) struct Output<'a> {
    root: NodeRef<'a>,
    copies: Copies<'a>,
}

impl<'a> Output<'a> {
    pub(super) fn of(directory: DirView<'a>) -> Self {
        Self {
            root: directory.node(),
            copies: Copies::of(directory, Some(PUBLIC)),
        }
    }

    /// What no build writes into `dist`, `build`, `out` or `lib`.
    pub(super) fn foreign(&self) -> Vec<String> {
        foreign_below(DirView::new(self.root), true, |is_top, entry| {
            if entry.kind() == Kind::Directory {
                Verdict::Look(false)
            } else {
                own(entry.kind() != Kind::File
                    || is_top && AT_TOP.contains(&text(entry))
                    || self.is_built(entry))
            }
        })
    }

    fn is_built(&self, entry: NodeRef<'_>) -> bool {
        let name = text(entry);
        !name.is_empty() && (Self::is_code(entry) || is_asset(name) || self.is_copy(entry))
    }

    fn is_copy(&self, entry: NodeRef<'_>) -> bool {
        self.copies
            .explain(entry, without_suffix(text(entry)).as_deref())
    }

    fn is_code(entry: NodeRef<'_>) -> bool {
        let lower = text(entry).to_ascii_lowercase();
        // A compressed copy that a plugin puts next to a file.
        if let Some(plain) = [".gz", ".br", ".zst"]
            .iter()
            .find_map(|end| text(entry).strip_suffix(end))
        {
            return entry
                .parent()
                .is_some_and(|folder| folder.child(plain.as_ref()).is_some());
        }
        CODE.contains(&ending(&lower).as_str())
            || CODE_ENDS.iter().any(|end| lower.ends_with(end))
            || MANIFESTS.contains(&lower.as_str())
            || [
                "package.json",
                "robots.txt",
                "sitemap.xml",
                "sitemap-0.xml",
                "browserconfig.xml",
                "_redirects",
                "_headers",
                ".nojekyll",
                ".gitkeep",
                "cname",
            ]
            .contains(&lower.as_str())
    }

    /// What no build writes into the directory of a framework: at the top what is not on its list,
    /// and further down documents, tables and notes. Caches and installed packages are not looked
    /// into.
    pub(super) fn foreign_to_framework(&self, top: &[&str]) -> Vec<String> {
        foreign_below(DirView::new(self.root), true, |is_top, entry| {
            if is_top && !is_one_of(entry, top) {
                return Verdict::Foreign;
            }
            let name = text(entry);
            let around = entry.parent().map_or("", text);
            if around == "logs" && ending(name) != "log" && entry.kind() == Kind::File
                || around == "analyze" && !["html", "json", "data"].contains(&ending(name).as_str())
            {
                return Verdict::Foreign;
            }
            if entry.kind() == Kind::Directory {
                if matches!(name, "cache" | "node_modules" | "standalone") {
                    Verdict::Own
                } else {
                    Verdict::Look(false)
                }
            } else {
                let ending = ending(name);
                let is_note = is_document(name)
                    || ending == "txt" && !Self::is_code(entry)
                    || ARCHIVES.contains(&ending.as_str()) && !Self::is_code(entry);
                own(!is_note || self.is_copy(entry))
            }
        })
    }

    /// What from the protected list is in the output, without the models and documents that the
    /// build copied from the project.
    pub(super) fn protected(&self) -> Vec<String> {
        sensitive::look_for_but_copies(self.root, |entry| self.is_copy(entry))
    }
}

fn own<C>(is_own: bool) -> Verdict<C> {
    if is_own {
        Verdict::Own
    } else {
        Verdict::Foreign
    }
}

/// A picture or a medium with a hash in its name, and the icons that plugins make from one.
fn is_asset(name: &str) -> bool {
    MEDIA.contains(&ending(name).as_str()) && (without_hash(name).is_some() || is_icon(name))
}

/// `favicon.svg`, or an icon named by its size, such as `pwa-192x192.png`.
fn is_icon(name: &str) -> bool {
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    [
        "favicon",
        "apple-touch-icon",
        "maskable-icon",
        "pwa",
        "icon",
        "android-chrome",
        "mstile",
    ]
    .iter()
    .filter_map(|start| stem.strip_prefix(start))
    .any(|size| {
        size.bytes()
            .all(|b| b.is_ascii_digit() || b == b'-' || b == b'x')
    })
}

/// The name without what can be the hash of a bundler. Only good to look for the file of the project:
/// whether there is one decides, so a word that is taken for a hash does no harm.
fn without_suffix(name: &str) -> Option<String> {
    if let Some(plain) = without_hash(name) {
        return Some(plain);
    }
    let (stem, ending) = name.rsplit_once('.')?;
    let at = stem.len().checked_sub(9)?;
    stem.get(at..)?.strip_prefix('-')?;
    Some(format!("{}.{ending}", &stem[..at]))
}

/// The name without the hash before its ending, as in `logo.4f9a1c2b.png` or `report-Bx3k9_aQ.pdf`.
/// `None` if it has none. A date, a word and a word with a number are no hashes.
fn without_hash(name: &str) -> Option<String> {
    let (stem, ending) = name.rsplit_once('.')?;
    let has = |part: &str, is: fn(&u8) -> bool| part.bytes().any(|b| is(&b));
    // Hexadecimal digits, as webpack makes them.
    if let Some(at) = stem.rfind(['.', '-', '_']) {
        let part = &stem[at + 1..];
        if is_hex(part, 8) && has(part, u8::is_ascii_digit) && has(part, u8::is_ascii_alphabetic) {
            return Some(format!("{}.{ending}", &stem[..at]));
        }
    }
    // Eight characters after a dash, as Vite and esbuild make them.
    let at = stem.len().checked_sub(9)?;
    let hash = stem.get(at..)?.strip_prefix('-')?;
    let is_base64 = hash
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        && has(hash, u8::is_ascii_digit)
        && has(hash, u8::is_ascii_uppercase);
    // Random characters change their sort often. `Chapter1` does so twice.
    let sort = |b: u8| {
        (
            b.is_ascii_digit(),
            b.is_ascii_uppercase(),
            b.is_ascii_lowercase(),
        )
    };
    let changes = hash
        .as_bytes()
        .windows(2)
        .filter(|pair| sort(pair[0]) != sort(pair[1]))
        .count();
    (is_base64 && changes >= 4).then(|| format!("{}.{ending}", &stem[..at]))
}

/// What Next.js writes at the top of `.next`.
pub(super) const NEXT: &[&str] = &[
    "BUILD_ID",
    "*-manifest.json",
    "*.nft.json",
    "export-marker.json",
    "export-detail.json",
    "package.json",
    "required-server-files.json",
    "required-server-files.js",
    "trace",
    "trace-build",
    "turbopack",
    // What `next` still has to send about its own use.
    "_events*.json",
    "lock",
    "cache/",
    "server/",
    "static/",
    "standalone/",
    "types/",
    "diagnostics/",
    "dev/",
    "build/",
    "chunks/",
    "logs/",
    "analyze/",
    "node_modules/",
];
/// What Nuxt writes into `.nuxt`. Modules add directories of their own.
pub(super) const NUXT: &[&str] = &[
    "*.ts",
    "*.mts",
    "*.mjs",
    "*.cjs",
    "*.js",
    "tsconfig*.json",
    "package.json",
    "nuxt.json",
    "nitro.json",
    "*manifest.json",
    "*.vue",
    "*.css",
    "*.map",
    "dist/",
    "types/",
    "schema/",
    "manifest/",
    "dev/",
    "cache/",
    "analyze/",
    "content/",
    "components/",
    "eslint/",
    "test/",
    "nuxt-*/",
    "module/",
    "ui/",
    "i18n*/",
    "tailwind*/",
];
pub(super) const NITRO: &[&str] = &["nitro.json", "server/", "public/"];
pub(super) const SVELTE_KIT: &[&str] = &[
    "ambient.d.ts",
    "non-ambient.d.ts",
    "env.d.ts",
    "tsconfig.json",
    "generated/",
    "types/",
    "output/",
    "runtime/",
    "adapter-*/",
    "vercel/",
    "vercel-tmp/",
    "netlify/",
    "netlify-tmp/",
    "cloudflare/",
    "cloudflare-tmp/",
    "__package__/",
];
pub(super) const ASTRO: &[&str] = &[
    "types.d.ts",
    "content.d.ts",
    "env.d.ts",
    "icon.d.ts",
    "data-store.json",
    "settings.json",
    "content-assets.mjs",
    "content-modules.mjs",
    "content.json",
    "collections/",
    "content/",
    "astro/",
    "fonts/",
    "integrations/",
];
/// What Parcel keeps in its cache, apart from files named by a hash.
pub(super) const PARCEL: &[&str] = &["data.mdb", "lock.mdb", "snapshot-*.txt"];
pub(super) const TURBO: &[&str] = &[
    "cache/",
    "daemon/",
    "cookies/",
    "preferences/",
    "runs/",
    "config.json",
    "turbo-*.log",
];

/// What does not belong into the cache of Parcel.
pub(super) fn in_parcel_cache(cache: DirView<'_>) -> Vec<String> {
    foreign_below(cache, (), |(), entry| {
        let first = text(entry).split(['.', '-']).next().unwrap_or_default();
        own(is_hex(first, 16) || is_one_of(entry, PARCEL))
    })
}

#[cfg(test)]
mod tests {
    use super::super::super::testing::Sample;
    use super::super::DETECTORS;
    use super::*;

    const PAGE: &str = r#"<script src="/assets/index-Bx3k9_aQ.js"></script>"#;
    const MANIFEST: &str = r#"{"scripts":{"build":"make"},"devDependencies":{"vite":"^7.0.0"}}"#;

    fn said(files: &[(&str, &str)], finding: &str) -> Vec<String> {
        let sample = Sample::new(&[
            ("web-app/package.json", MANIFEST),
            ("web-app/package-lock.json", "{}"),
        ]);
        for (path, contents) in files {
            sample.add(&format!("web-app/{path}"), contents);
        }
        let found = sample.recognise(DETECTORS);
        found[&format!("web-app/{finding}")].review.clone()
    }

    #[test]
    fn what_a_bundler_writes_and_what_it_copied_is_not_named() {
        let files = [
            ("public/data/prices.csv", "1,2"),
            ("public/photo.jpg", "a picture"),
            ("public/terms.pdf", "terms"),
            ("dist/index.html", PAGE),
            ("dist/assets/index-Bx3k9_aQ.js", ""),
            ("dist/assets/index-Bx3k9_aQ.js.map", ""),
            ("dist/assets/index-Bx3k9_aQ.js.gz", ""),
            ("src/hero.png", "pixels"),
            ("dist/assets/hero-Bx3k9_aQ.png", "pixels"),
            ("dist/pwa-192x192.png", ""),
            ("src/team.jpg", "faces"),
            // A hash without a digit looks like a word, but the original is there.
            ("dist/assets/team-QkRtWxYz.jpg", "faces"),
            ("src/docs/report.pdf", "report"),
            ("dist/assets/report-Qx7mK2pd.pdf", "report"),
            ("dist/fonts/a.woff2", ""),
            ("dist/favicon.ico", ""),
            ("dist/robots.txt", ""),
            ("dist/manifest.webmanifest", "{}"),
            ("dist/.vite/manifest.json", "{}"),
            ("dist/asset-manifest.json", "{}"),
            ("dist/data/prices.csv", "1,2"),
            ("dist/photo.jpg", "a picture"),
            ("dist/terms.pdf", "terms"),
        ];
        assert_eq!(said(&files, "dist"), [""; 0]);
    }

    #[test]
    fn what_no_bundler_writes_is_named() {
        for added in [
            "dist/results.csv",
            "dist/scrape/page.json",
            "dist/scrape/index.json",
            "dist/scrape/project.json",
            "dist/cargo-manifest.json",
            "dist/IMG_20240101.jpg",
            "dist/notes",
            "dist/assets/model.pt",
            "dist/assets/photo.jpg",
            "dist/assets/thesis-Chapter1.png",
            "dist/logo-draft.png",
            "dist/backup.zip",
            "dist/backup.tar.gz",
            "dist/run.ts",
            "dist/world.map",
            // Not the content of the file of the project, although as long.
            "dist/settings.cfg",
            // As long as the file of the project, but not at its place.
            "dist/terms-signed.pdf",
        ] {
            let files = [
                ("public/terms.pdf", "terms"),
                ("public/settings.cfg", "seeds"),
                ("dist/index.html", PAGE),
                ("dist/assets/index-Bx3k9_aQ.js", ""),
                (added, "terms"),
            ];
            let said = said(&files, "dist");
            let name = added.strip_prefix("dist/").unwrap();
            assert!(
                said.iter()
                    .any(|reason| reason.contains(name.rsplit('/').next().unwrap())),
                "{added}: {said:?}"
            );
        }
    }

    #[test]
    fn a_framework_has_a_fixed_top_and_keeps_no_documents() {
        let own = [
            (".next/BUILD_ID", "x"),
            (".next/routes-manifest.json", "{}"),
            (".next/next-server.js.nft.json", "{}"),
            (".next/server/app/index.rsc", ""),
            (".next/cache/fetch-cache/0a", ""),
            ("src/terms.pdf", "terms"),
            (".next/static/media/terms.4f9a1c2b.pdf", "terms"),
        ];
        assert_eq!(said(&own, ".next"), [""; 0]);
        let mut files = own.to_vec();
        files.push((".next/server/results.csv", "1"));
        files.push((".next/saved/a.json", "{}"));
        assert_eq!(
            said(&files, ".next")[0],
            "It also holds saved and 1 more, which Next.js did not put there."
        );
    }

    #[test]
    fn a_date_or_a_word_is_no_hash() {
        for (name, plain) in [
            ("a.4f9a1c2b.png", "a.png"),
            ("index-Bx3k9_aQ.js", "index.js"),
        ] {
            assert_eq!(without_hash(name).as_deref(), Some(plain), "{name}");
        }
        for name in [
            "IMG_20240101.jpg",
            "report-20240101.csv",
            "data-ForNovak.csv",
            "thesis-Chapter1.pdf",
            "notes-Version2.docx",
            "plot-Figure12.png",
            "a.png",
        ] {
            assert_eq!(without_hash(name), None, "{name}");
        }
    }
}
