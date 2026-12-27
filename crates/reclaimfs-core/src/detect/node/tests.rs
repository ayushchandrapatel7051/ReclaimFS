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

/// Why the only `node_modules` of these files needs a look.
fn reasons(sample: &Sample) -> Vec<String> {
    let mut found = sample.recognise(DETECTORS);
    found.remove("web-app/node_modules").unwrap().review
}

fn not_put_there(name: &str) -> String {
    format!("It also holds {name}, which the package manager did not put there.")
}

/// npm's list of one package and one in a scope.
const NPM_LIST: (&str, &str) = (
    "web-app/node_modules/.package-lock.json",
    r#"{"packages":{"node_modules/react":{},"node_modules/@types/node":{},
        "node_modules/react/node_modules/inner":{},"packages/ui":{}}}"#,
);
const TYPES: (&str, &str) = ("web-app/node_modules/@types/node/package.json", "{}");

#[test]
fn recovery_explains_what_an_install_cannot_restore() {
    let sample = Sample::new(&[
        MANIFEST,
        NPM_LIST,
        REACT,
        ("web-app/node_modules/notes.txt", "mine"),
    ]);
    for command in ["npm install", "npm ci"] {
        let found = sample.recognise(DETECTORS);
        let modules = &found["web-app/node_modules"];
        assert_eq!(modules.restoration.command.as_deref(), Some(command));
        assert!(
            modules
                .evidence
                .iter()
                .any(|line| line.contains("cannot restore files you added"))
        );
        if command == "npm install" {
            sample.add("web-app/package-lock.json", "{}");
        }
    }
}

#[test]
fn what_no_list_names_is_said_and_what_tools_write_is_not() {
    let sample = Sample::new(&[
        MANIFEST,
        NPM_LIST,
        REACT,
        TYPES,
        ("web-app/node_modules/.bin/", ""),
        ("web-app/node_modules/.cache/babel/a", ""),
        ("web-app/node_modules/.vite-e2e/a", ""),
        ("web-app/node_modules/.react-Ab12Cd34/package.json", "{}"),
        ("web-app/node_modules/@empty/", ""),
    ]);
    symlink(
        "../react/tsc.js",
        sample.path().join("web-app/node_modules/.bin/tsc"),
    )
    .unwrap();
    symlink(
        "../../ui",
        sample.path().join("web-app/node_modules/linked"),
    )
    .unwrap();
    assert_eq!(reasons(&sample), [""; 0]);

    // A package by hand in a scope, one inside of a package only, a hidden folder and a file.
    for (path, name) in [
        ("@types/mine/package.json", "@types/mine"),
        ("inner/package.json", "inner"),
        (".notes/todo.txt", ".notes"),
        ("@types/todo.txt", "@types/todo.txt"),
        (".env", ".env"),
    ] {
        let sample = Sample::new(&[MANIFEST, NPM_LIST, REACT, TYPES]);
        sample.add(&format!("web-app/node_modules/{path}"), "mine");
        assert_eq!(reasons(&sample), [not_put_there(name)]);
    }
}

#[test]
fn a_list_that_cannot_be_read_is_no_list() {
    let sample = Sample::new(&[
        MANIFEST,
        ("web-app/node_modules/.package-lock.json", "{"),
        REACT,
    ]);
    assert_eq!(
        reasons(&sample),
        [
            "The list of what was installed in it cannot be read, so what you added cannot be told \
          apart."
        ]
    );
}

#[test]
fn every_lockfile_names_what_may_be_there() {
    for (mark, lockfile, text) in [
        (
            ".yarn-integrity",
            "yarn.lock",
            "# yarn lockfile v1\n\n\"react@^19\", react@^18:\n  version \"19.1.0\"\n\n\
             \"@types/node@*\":\n  version \"22.0.0\"\n",
        ),
        (
            ".yarn-state.yml",
            "yarn.lock",
            "__metadata:\n  version: 8\n",
        ),
        (
            ".modules.yaml",
            "pnpm-lock.yaml",
            "packages:\n\n  '@types/node@22.0.0':\n    a: 1\n\n  react@19.1.0:\n    a: 1\n",
        ),
        (
            ".bun/",
            "bun.lock",
            "{\n  \"packages\": {\n    \"react\": [\"react@19.1.0\", \"\", {}],\n    \
             \"@types/node\": [\"@types/node@22.0.0\", \"\", {}],\n  }\n}\n",
        ),
        (
            ".deno/",
            "package-lock.json",
            r#"{"dependencies":{"react":{"dependencies":{"@types/node":{}}}}}"#,
        ),
    ] {
        let mark = format!("web-app/node_modules/{mark}");
        let lock = format!("web-app/{lockfile}");
        // Yarn 2 and newer say in their own state where each package is.
        let state = "\"react@npm:19.1.0\":\n  locations:\n    - \"node_modules/react\"\n\
             \"@types/node@npm:22.0.0\":\n  locations:\n    - \"node_modules/@types/node\"\n";
        let state = if mark.contains(".yarn-state") {
            state
        } else {
            ""
        };
        let sample = Sample::new(&[MANIFEST, REACT, TYPES, (&mark, state), (&lock, text)]);
        if mark.contains(".deno") {
            // Deno does not install from the file of npm.
            continue;
        }
        assert_eq!(reasons(&sample), [""; 0], "{lockfile} {mark}");
        sample.add("web-app/node_modules/mine/index.js", "0");
        assert_eq!(reasons(&sample), [not_put_there("mine")], "{lockfile}");
    }
}

#[test]
fn a_member_of_a_workspace_is_listed_at_the_root() {
    let list = r#"{"packages":{"packages/ui/node_modules/react":{}}}"#;
    let sample = Sample::new(&[
        ("web-app/package-lock.json", "{}"),
        ("web-app/node_modules/.package-lock.json", list),
        ("web-app/packages/ui/package.json", "{}"),
        ("web-app/packages/ui/node_modules/react/package.json", "{}"),
    ]);
    let found = |sample: &Sample| {
        let mut found = sample.recognise(DETECTORS);
        let member = found.remove("web-app/packages/ui/node_modules");
        member.unwrap().review
    };
    assert_eq!(found(&sample), [""; 0]);
    sample.add("web-app/packages/ui/node_modules/mine/index.js", "0");
    assert_eq!(found(&sample), [not_put_there("mine")]);
}

/// Adds a file of `node_modules` that was written an hour after everything else.
fn add_later(sample: &Sample, path: &str, contents: &str) {
    add_after(sample, 3600, path, contents);
}

#[expect(
    clippy::disallowed_methods,
    reason = "dates a file that this test made"
)]
fn add_after(sample: &Sample, seconds: u64, path: &str, contents: &str) {
    let path = format!("web-app/node_modules/{path}");
    sample.add(&path, contents);
    let then = std::time::SystemTime::now() + std::time::Duration::from_secs(seconds);
    let file = std::fs::File::open(sample.path().join(path)).unwrap();
    file.set_modified(then).unwrap();
}

#[test]
fn a_file_of_a_package_that_was_changed_after_the_install_is_named() {
    let sample = Sample::new(&[MANIFEST, NPM_LIST, TYPES]);
    for later in [
        ".cache/a",
        ".vite/deps/a.js",
        "react/.cache/a",
        "react/build/Release/a.node",
    ] {
        add_later(&sample, later, "0");
    }
    sample.add("web-app/node_modules/react/binding.gyp", "");
    assert_eq!(reasons(&sample), [""; 0]);
    add_later(&sample, "react/index.js", "patched by hand");
    assert_eq!(
        reasons(&sample),
        ["react/index.js was changed after its package was installed."]
    );
}

#[test]
fn what_patch_package_brings_back_is_not_named() {
    let manifest = (
        "web-app/package.json",
        r#"{"devDependencies":{"patch-package":"8"}}"#,
    );
    let list = (
        "web-app/node_modules/.package-lock.json",
        r#"{"packages":{"node_modules/react":{}}}"#,
    );
    let patch = (
        "web-app/patches/react+19.1.0.patch",
        "--- a/node_modules/react/index.js\n+++ b/node_modules/react/index.js\n",
    );
    let sample = Sample::new(&[manifest, list, patch]);
    add_later(&sample, "react/index.js", "patched");
    assert_eq!(reasons(&sample), [""; 0]);
    add_later(&sample, "react/by-hand.js", "not saved yet");
    assert_eq!(
        reasons(&sample),
        ["react/by-hand.js was changed after its package was installed."]
    );
}

#[test]
fn what_does_not_fit_a_cache_is_said() {
    let sample = Sample::new(&[
        ("npm/_cacache/content-v2/a", ""),
        ("npm/_cacache/index-v5/a", ""),
        ("npm/_cacache/tmp/a", ""),
        ("npm/_npx/0123456789abcdef/package.json", "{}"),
        (
            "npm/_npx/0123456789abcdef/node_modules/.package-lock.json",
            "{}",
        ),
        ("npm/_npx/0123456789abcdef/results.csv", "1"),
        ("pnpm/store/v10/files/0a/1b", ""),
        ("pnpm/store/v10/index/0a/1b", ""),
        ("pnpm/store/v10/notes.txt", ""),
        (
            "cache/yarn/v6/npm-a-1.0.0-0a-integrity/node_modules/a/i.js",
            "",
        ),
        ("cache/yarn/v6/npm-notes/todo.txt", ""),
        ("cache/yarn/v6/.tmp/a", ""),
        ("cache/yarn/v6/thesis/chapter", ""),
        ("yarn/berry/cache/a-npm-1.0.0-0a1b2c3d4e-10c0.zip", ""),
        ("yarn/berry/cache/photos.zip", ""),
        ("bun/install/cache/a@1.0.0@@@1/package.json", ""),
        ("bun/install/cache/0123456789abcdef.npm", ""),
        ("bun/install/cache/@t@/0a.pile", ""),
        ("bun/install/cache/@scope/b@1.0.0@@@1/package.json", ""),
        ("bun/install/cache/thesis/chapter", ""),
        ("cache/deno/npm/a", ""),
        ("cache/deno/dep_analysis_cache_v2-wal", ""),
        ("cache/deno/results.csv", ""),
        ("cache/node-gyp/22.0.0/installVersion", ""),
        ("cache/node-gyp/22.0.0/include/a", ""),
        ("cache/node-gyp/22.0.0/results.csv", ""),
    ]);
    symlink(
        "../a@1.0.0@@@1",
        sample.path().join("bun/install/cache/@scope/link"),
    )
    .unwrap();
    let found = sample.recognise(DETECTORS);
    let said = |path: &str| found[path].review.join(" ");
    for (path, name, tool) in [
        ("npm/_npx", "0123456789abcdef/results.csv", "npx"),
        ("pnpm/store/v10", "notes.txt", "pnpm"),
        ("cache/yarn/v6", "npm-notes and 1 more", "Yarn"),
        ("yarn/berry/cache", "photos.zip", "Yarn"),
        ("cache/deno", "results.csv", "Deno"),
        ("cache/node-gyp", "22.0.0/results.csv", "node-gyp"),
    ] {
        let expected = format!("It also holds {name}, which {tool} did not put there.");
        assert_eq!(said(path), expected);
    }
    assert_eq!(said("npm/_cacache"), "");
    // The scope holds a link that is no package.
    assert_eq!(
        said("bun/install/cache"),
        "It also holds @scope and 1 more, which Bun did not put there."
    );
}

#[test]
fn packages_installed_for_all_projects_are_named() {
    let sample = Sample::new(&[
        ("nvm/versions/node/v22.1.0/bin/node", ""),
        ("nvm/versions/node/v22.1.0/include/node/node_version.h", ""),
        ("nvm/versions/node/v22.1.0/lib/node_modules/npm/a", ""),
        ("nvm/versions/node/v22.1.0/lib/node_modules/pnpm/a", ""),
    ]);
    assert_eq!(
        sample.recognise(DETECTORS)["nvm/versions/node/v22.1.0"].review,
        ["pnpm is installed in it for all projects and would go too."]
    );
}

#[test]
fn an_edit_is_seen_also_after_a_later_install() {
    let list = r#"{"packages":{"node_modules/b":{},"node_modules/@s/c":{},
        "node_modules/b/node_modules/d":{}}}"#;
    for edited in [
        "b/package.json",
        "b/lib/deep.js",
        "@s/c/index.js",
        "b/node_modules/d/index.js",
    ] {
        let sample = Sample::new(&[MANIFEST]);
        for file in [
            "b/package.json",
            "b/lib/deep.js",
            "b/node_modules/d/package.json",
            "b/node_modules/d/index.js",
            "@s/c/package.json",
            "@s/c/index.js",
        ] {
            // The edited one is written an hour after the others, and the list after all of them.
            let path = format!("web-app/node_modules/{file}");
            if file == edited {
                add_later(&sample, file, "by hand");
            } else {
                sample.add(&path, "0");
            }
        }
        add_later(&sample, ".package-lock.json", list);
        let expected = format!("{edited} was changed after its package was installed.");
        assert_eq!(reasons(&sample), [expected]);
    }
}

#[test]
fn a_package_that_took_minutes_to_download_was_not_changed() {
    let sample = Sample::new(&[MANIFEST, REACT]);
    add_after(&sample, 300, "react/dist/large.wasm", "0");
    let list = r#"{"packages":{"node_modules/react":{}}}"#;
    add_after(&sample, 400, ".package-lock.json", list);
    assert_eq!(reasons(&sample), [""; 0]);
}

#[test]
fn the_folders_of_tools_hold_only_what_the_tools_write_there() {
    let sample = Sample::new(&[MANIFEST, NPM_LIST, REACT, TYPES]);
    for file in [
        ".tmp/tsconfig.app.tsbuildinfo",
        ".bin/tsc",
        ".bin/tsc.cmd",
        ".bin/tsc.ps1",
    ] {
        sample.add(&format!("web-app/node_modules/{file}"), "0");
    }
    assert_eq!(reasons(&sample), [""; 0]);
    for (file, said) in [
        (".tmp/results.csv", ".tmp/results.csv"),
        (".bin/deploy.sh", ".bin/deploy.sh"),
        (".temp/draft.txt", ".temp"),
    ] {
        let sample = Sample::new(&[MANIFEST, NPM_LIST, REACT, TYPES]);
        sample.add(&format!("web-app/node_modules/{file}"), "mine");
        assert_eq!(reasons(&sample), [not_put_there(said)]);
    }
}
