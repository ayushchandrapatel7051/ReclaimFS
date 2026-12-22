use std::os::unix::fs::symlink;

use super::super::testing::Sample;
use super::*;

const MANIFEST: (&str, &str) = (
    "web-app/package.json",
    r#"{"dependencies":{"react":"^19.0.0"}}"#,
);
const REACT: (&str, &str) = (
    "web-app/node_modules/react/package.json",
    r#"{"version":"19.1.0"}"#,
);

fn kinds(found: &Recognised) -> Vec<IssueKind> {
    found.issues.iter().map(|issue| issue.kind).collect()
}

#[test]
fn every_package_manager_is_known_by_its_mark() {
    for (mark, lockfile, title, command, shares) in [
        (
            ".package-lock.json",
            "package-lock.json",
            "npm packages",
            "npm ci",
            false,
        ),
        (
            ".modules.yaml",
            "pnpm-lock.yaml",
            "pnpm packages",
            "pnpm install --frozen-lockfile",
            true,
        ),
        (
            ".yarn-integrity",
            "yarn.lock",
            "Yarn packages",
            "yarn install --frozen-lockfile",
            true,
        ),
        (
            ".yarn-state.yml",
            "yarn.lock",
            "Yarn packages",
            "yarn install --immutable",
            true,
        ),
        (
            ".bun/",
            "bun.lock",
            "Bun packages",
            "bun install --frozen-lockfile",
            false,
        ),
        (
            ".deno/",
            "deno.lock",
            "Deno packages",
            "deno install --frozen",
            false,
        ),
    ] {
        let mark = format!("web-app/node_modules/{mark}");
        let lock = format!("web-app/{lockfile}");
        let sample = Sample::new(&[MANIFEST, REACT, (&mark, ""), (&lock, "")]);
        let found = sample.recognise(DETECTORS);
        let packages = &found["web-app/node_modules"];
        assert_eq!(packages.title, title);
        assert_eq!(packages.confidence, Confidence::Confirmed);
        assert_eq!(packages.issues, [], "{title}");
        assert_eq!(packages.restoration.command.as_deref(), Some(command));
        assert_eq!(packages.shares_blocks, shares, "{title}");
        assert_eq!(packages.installed[0].version, "19.1.0");
    }
}

#[test]
fn packages_without_a_mark_are_known_by_their_folders() {
    let confidence = |modules: &[(&str, &str)]| {
        let sample = Sample::new(&[&[MANIFEST, ("web-app/bun.lock", "")], modules].concat());
        let found = sample.recognise(DETECTORS);
        let packages = &found["web-app/node_modules"];
        assert_eq!(packages.title, "Bun packages");
        packages.confidence
    };
    let scoped = ("web-app/node_modules/@types/node/package.json", "{}");
    assert_eq!(confidence(&[REACT, scoped]), Confidence::Confirmed);
    // Somebody may have put the second folder there.
    let other = ("web-app/node_modules/notes/todo.txt", "");
    assert_eq!(confidence(&[REACT, other]), Confidence::Inferred);
    let empty = ("web-app/node_modules/", "");
    assert_eq!(confidence(&[empty]), Confidence::Inferred);
}

#[test]
fn a_folder_with_only_the_name_is_left_alone() {
    let sample = Sample::new(&[("notes/node_modules/todo.txt", "")]);
    assert_eq!(sample.recognise(DETECTORS).len(), 0);
}

#[test]
fn what_is_missing_around_packages_is_an_issue() {
    let sample = Sample::new(&[
        ("lone/node_modules/.package-lock.json", ""),
        (
            "web-app/package.json",
            r#"{"dependencies":{"react":"1","@scope/ui":"1","gone":"1","maybe":"1"},
                "optionalDependencies":{"maybe":"1"},"devDependencies":{"tool":"1"}}"#,
        ),
        ("web-app/node_modules/.package-lock.json", ""),
        ("web-app/node_modules/@scope/ui/", ""),
    ]);
    let found = sample.recognise(DETECTORS);
    assert_eq!(
        kinds(&found["lone/node_modules"]),
        [IssueKind::NoManifest, IssueKind::NoLockfile]
    );
    let packages = &found["web-app/node_modules"];
    assert_eq!(
        kinds(packages),
        [IssueKind::NoLockfile, IssueKind::Incomplete]
    );
    assert_eq!(
        packages.issues[1].detail,
        "2 of 3 packages in package.json are not installed."
    );
    assert_eq!(packages.restoration.command.as_deref(), Some("npm install"));
}

#[test]
fn a_workspace_shares_its_lockfile_and_packages() {
    let sample = Sample::new(&[
        ("shop/package-lock.json", ""),
        ("shop/node_modules/react/", ""),
        ("shop/packages/ui/package.json", MANIFEST.1),
        ("shop/packages/ui/node_modules/.package-lock.json", ""),
    ]);
    let found = sample.recognise(DETECTORS);
    assert_eq!(found["shop/packages/ui/node_modules"].issues, []);
}

#[test]
fn links_out_of_the_project_cannot_be_downloaded() {
    for (target, is_local) in [
        ("../packages/ui", false),
        (".pnpm/ui@1.0.0/node_modules/ui", false),
        ("/data/pnpm/store/v11/links/ui/1.0.0/node_modules/ui", false),
        ("../../cli-tool", true),
        ("/data/global/node_modules/ui", true),
    ] {
        for name in ["ui", "@scope/ui"] {
            let sample = Sample::new(&[
                ("web-app/.git/HEAD", ""),
                ("web-app/package.json", "{}"),
                ("web-app/package-lock.json", ""),
                ("web-app/node_modules/.package-lock.json", ""),
                ("web-app/node_modules/@scope/", ""),
            ]);
            // One level deeper, a relative target starts one level deeper as well.
            let target = if name.contains('/') && !target.starts_with('/') {
                format!("../{target}")
            } else {
                target.into()
            };
            symlink(
                target,
                sample.path().join("web-app/node_modules").join(name),
            )
            .unwrap();
            let found = sample.recognise(DETECTORS);
            let kinds = kinds(&found["web-app/node_modules"]);
            assert_eq!(kinds.contains(&IssueKind::LocalPackages), is_local);
        }
    }
}

#[test]
fn a_local_dependency_whose_source_is_gone_cannot_be_restored() {
    for (wanted, is_local) in [
        ("file:../cli-tool", false),
        ("file:../gone.tgz", true),
        ("portal:../gone", true),
        ("^1.0.0", false),
    ] {
        let manifest = format!(r#"{{"devDependencies":{{"tool":"{wanted}"}}}}"#);
        let sample = Sample::new(&[
            ("cli-tool/package.json", "{}"),
            ("web-app/package.json", &manifest),
            ("web-app/package-lock.json", ""),
            ("web-app/node_modules/.package-lock.json", ""),
        ]);
        let found = sample.recognise(DETECTORS);
        let kinds = kinds(&found["web-app/node_modules"]);
        assert_eq!(
            kinds.contains(&IssueKind::LocalPackages),
            is_local,
            "{wanted}"
        );
    }
}

#[test]
fn versions_of_linked_frameworks_come_from_the_link() {
    let sample = Sample::new(&[
        MANIFEST,
        ("web-app/node_modules/.modules.yaml", ""),
        ("web-app/node_modules/@angular/", ""),
    ]);
    let modules = sample.path().join("web-app/node_modules");
    symlink(
        ".pnpm/next@15.0.1_react@19.0.0/node_modules/next",
        modules.join("next"),
    )
    .unwrap();
    symlink(
        "../.pnpm/@angular+core@19.2.0/node_modules/@angular/core",
        modules.join("@angular/core"),
    )
    .unwrap();
    let found = sample.recognise(DETECTORS);
    let installed: Vec<_> = found["web-app/node_modules"]
        .installed
        .iter()
        .map(|one| (one.name, one.version.as_str()))
        .collect();
    assert_eq!(installed, [("Next.js", "15.0.1"), ("Angular", "19.2.0")]);
}

#[test]
fn caches_and_tools_are_known_by_their_parts() {
    let sample = Sample::new(&[
        ("npm/_cacache/content-v2/", ""),
        ("npm/_cacache/index-v5/", ""),
        ("npm/_npx/0a1b/package.json", "{}"),
        ("npm/_npx/0a1b/node_modules/.package-lock.json", ""),
        ("npm/_npx/2c3d/", ""),
        ("pnpm/store/v11/files/0a/", ""),
        ("cache/yarn/v6/npm-ui-1.0.0-abc-integrity/", ""),
        ("yarn/berry/cache/ui-npm-1.0.0-abc-def.zip", ""),
        ("web-app/.yarn/cache/ui-npm-1.0.0-abc-def.zip", ""),
        ("bun/install/cache/0123456789abcdef.npm", ""),
        ("cache/deno/remote/", ""),
        ("cache/deno/dep_analysis_cache_v2", ""),
        ("cache/node-gyp/22.1.0/installVersion", ""),
        ("nvm/versions/node/v22.1.0/bin/node", ""),
        ("nvm/versions/node/v22.1.0/include/node/node_version.h", ""),
        (
            "nvm/versions/node/v22.1.0/lib/node_modules/npm/package.json",
            "",
        ),
        ("fnm/node-versions/v20.0.0/installation/bin/node", ""),
        (
            "fnm/node-versions/v20.0.0/installation/include/node/node_version.h",
            "",
        ),
        ("ms-playwright/chromium-1200/INSTALLATION_COMPLETE", ""),
        ("puppeteer/chrome/linux-131.0.1/chrome-linux64/chrome", ""),
        ("Cypress/14.0.0/binary_state.json", "{}"),
        ("Cypress/14.0.0/Cypress/Cypress", ""),
    ]);
    let found = sample.recognise(DETECTORS);
    let titles: Vec<_> = found
        .iter()
        .map(|(path, one)| (path.as_str(), one.title))
        .collect();
    assert_eq!(
        titles,
        [
            ("Cypress/14.0.0", "Cypress app"),
            ("bun/install/cache", "Bun cache"),
            ("cache/deno", "Deno cache"),
            ("cache/node-gyp", "node-gyp headers"),
            ("cache/yarn/v6", "Yarn cache"),
            ("fnm/node-versions/v20.0.0/installation", "Node.js"),
            ("ms-playwright/chromium-1200", "Playwright browser"),
            ("npm/_cacache", "npm cache"),
            ("npm/_npx", "Programs that npx downloaded"),
            ("nvm/versions/node/v22.1.0", "Node.js"),
            ("pnpm/store/v11", "pnpm store"),
            ("puppeteer/chrome/linux-131.0.1", "Puppeteer browser"),
            ("web-app/.yarn/cache", "Yarn cache"),
            ("yarn/berry/cache", "Yarn cache"),
        ]
    );
    let node = &found["nvm/versions/node/v22.1.0"];
    assert_eq!(node.installed[0].version, "22.1.0");
    assert_eq!(node.cleanup.as_deref(), Some("nvm uninstall 22.1.0"));
    assert_eq!(node.group, Group::Toolchain);
    let cleanup = |path: &str| found[path].cleanup.as_deref();
    assert_eq!(cleanup("web-app/.yarn/cache"), Some("yarn cache clean"));
    assert_eq!(cleanup("yarn/berry/cache"), Some("yarn cache clean --all"));
}

#[test]
fn names_alone_make_neither_a_cache_nor_a_tool() {
    let sample = Sample::new(&[
        ("a/_cacache/content-v2/", ""),
        ("a/_npx/notes/todo.txt", ""),
        ("shop/store/v2/files/report.pdf", ""),
        ("b/yarn/v6/readme.txt", ""),
        ("b/berry/cache/photos.zip", ""),
        ("c/install/cache/setup.bin", ""),
        ("d/deno/npm/", ""),
        ("e/node-gyp/src/main.c", ""),
        // Unpacked by hand.
        ("f/node/v22.1.0/bin/node", ""),
        ("f/node/v22.1.0/include/node/node_version.h", ""),
        ("g/setup-1/INSTALLATION_COMPLETE", ""),
        ("h/chrome/linux-1/chrome-linux64/chrome", ""),
        ("i/1.0/binary_state.json", ""),
    ]);
    assert_eq!(sample.recognise(DETECTORS).len(), 0);
}

#[test]
fn a_deno_cache_with_stored_data_needs_a_look() {
    let sample = Sample::new(&[
        ("deno/npm/", ""),
        ("deno/node_analysis_cache_v2", ""),
        ("deno/location_data/", ""),
    ]);
    assert_eq!(sample.recognise(DETECTORS)["deno"].review.len(), 1);
}
