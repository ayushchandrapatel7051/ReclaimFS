//! What each tool leaves on a disk, reduced to what identifies it.

use reclaimfs_core::detect::Risk;

/// One directory that a detector has to find.
pub(super) struct Sample {
    pub(super) detector: &'static str,
    /// What is found, below the directory of the tree.
    pub(super) path: &'static str,
    pub(super) risk: Risk,
    /// Their paths and contents. `{root}` stands for the directory of the tree.
    pub(super) files: &'static [(&'static str, &'static str)],
}

/// All of them together make one tree. Every detector has at least one, except for the one for Git,
/// because the tests make their repositories with Git itself.
pub(super) const SAMPLES: &[Sample] = &[
    Sample {
        detector: "node-modules",
        path: "web-app/node_modules",
        risk: Risk::Low,
        files: &[
            (
                "web-app/package.json",
                r#"{"scripts": {"build": "next build"}, "dependencies": {"next": "16.0.0"}}"#,
            ),
            ("web-app/package-lock.json", r#"{"lockfileVersion": 3}"#),
            (
                "web-app/node_modules/.package-lock.json",
                r#"{"packages": {"node_modules/next": {}}}"#,
            ),
            (
                "web-app/node_modules/next/package.json",
                r#"{"name": "next", "version": "16.0.0"}"#,
            ),
        ],
    },
    Sample {
        detector: "node-modules",
        path: "site/node_modules",
        risk: Risk::Low,
        files: &[
            ("site/package.json", r#"{"dependencies": {}}"#),
            ("site/pnpm-lock.yaml", "lockfileVersion: '9.0'\n"),
            ("site/node_modules/.modules.yaml", "layoutVersion: 5\n"),
            (
                "site/node_modules/.pnpm/lock.yaml",
                "lockfileVersion: '9.0'\n",
            ),
        ],
    },
    Sample {
        detector: "next-build",
        path: "web-app/.next",
        risk: Risk::Low,
        files: &[
            ("web-app/.next/BUILD_ID", "x1Y2z3"),
            ("web-app/.next/build-manifest.json", "{}"),
            ("web-app/.next/static/chunks/main.js", "0"),
        ],
    },
    Sample {
        detector: "react-build",
        path: "shop/build",
        risk: Risk::Low,
        files: &[
            (
                "shop/package.json",
                r#"{"scripts": {"build": "react-scripts build"}, "dependencies": {}}"#,
            ),
            ("shop/yarn.lock", "# yarn lockfile v1\n"),
            ("shop/build/asset-manifest.json", "{}"),
            ("shop/build/index.html", "<!doctype html>"),
            ("shop/build/static/js/main.0a1b2c3d.js", "0"),
        ],
    },
    Sample {
        detector: "python-environment",
        path: "ml-lab/.venv",
        risk: Risk::Low,
        files: &[
            ("ml-lab/pyproject.toml", "[project]\nname = \"ml-lab\"\n"),
            ("ml-lab/uv.lock", "version = 1\n"),
            ("ml-lab/.venv/pyvenv.cfg", "home = /usr/bin\n"),
            ("ml-lab/.venv/bin/activate", "# generated\n"),
            ("ml-lab/.venv/lib/python3.12/site-packages/six.py", "0\n"),
            (
                "ml-lab/.venv/lib/python3.12/site-packages/six-1.17.0.dist-info/RECORD",
                "six.py,,\n",
            ),
        ],
    },
    Sample {
        detector: "conda-environment",
        path: "conda/envs/ml",
        risk: Risk::Review,
        files: &[
            ("conda/condabin/conda", "#!/bin/sh\n"),
            ("conda/conda-meta/history", "==> 2026-01-01 00:00:00 <==\n"),
            (
                "conda/envs/ml/conda-meta/history",
                "==> 2026-01-02 00:00:00 <==\n",
            ),
            ("conda/envs/ml/bin/python3.12", "0"),
        ],
    },
    Sample {
        detector: "conda-packages",
        path: "conda/pkgs",
        risk: Risk::Low,
        files: &[
            ("conda/pkgs/urls.txt", "https://localhost/a-1.0-0.conda\n"),
            ("conda/pkgs/a-1.0-0/info/index.json", "{}"),
        ],
    },
    Sample {
        detector: "cargo-target",
        path: "cli-tool/target",
        risk: Risk::Low,
        files: &[
            ("cli-tool/Cargo.toml", "[package]\nname = \"cli-tool\"\n"),
            ("cli-tool/Cargo.lock", "version = 4\n"),
            ("cli-tool/target/.rustc_info.json", "{}"),
            ("cli-tool/target/debug/cli-tool", "0"),
        ],
    },
    Sample {
        detector: "cargo-registry",
        path: "home/.cargo/registry",
        risk: Risk::Low,
        files: &[
            (
                "home/.cargo/registry/index/localhost-0123456789abcdef/config.json",
                "{}",
            ),
            ("home/.cargo/registry/cache/a/b-1.0.0.crate", "0"),
            (
                "home/.cargo/registry/src/a/b-1.0.0/Cargo.toml",
                "[package]\n",
            ),
        ],
    },
    Sample {
        detector: "maven-target",
        path: "billing/target",
        risk: Risk::Low,
        files: &[
            (
                "billing/pom.xml",
                "<project><version>1.0</version></project>",
            ),
            ("billing/target/classes/App.class", "0"),
            (
                "billing/target/maven-archiver/pom.properties",
                "version=1.0\n",
            ),
            (
                "billing/target/maven-status/maven-compiler-plugin/x.lst",
                "\n",
            ),
        ],
    },
    Sample {
        detector: "gradle-build",
        path: "chat/build",
        risk: Risk::Low,
        files: &[
            ("chat/build.gradle.kts", "plugins { java }\n"),
            ("chat/build/classes/java/main/App.class", "0"),
            (
                "chat/build/tmp/compileJava/previous-compilation-data.bin",
                "0",
            ),
            ("chat/build/libs/chat.jar", "0"),
        ],
    },
    Sample {
        detector: "go-modules",
        path: "home/go/pkg/mod",
        risk: Risk::Low,
        files: &[
            (
                "home/go/pkg/mod/cache/download/a/@v/v1.0.0.mod",
                "module a\n",
            ),
            ("home/go/pkg/mod/a@v1.0.0/a.go", "package a\n"),
        ],
    },
    Sample {
        detector: "cmake-build",
        path: "game-engine/build",
        risk: Risk::Low,
        files: &[
            ("game-engine/CMakeLists.txt", "project(engine)\n"),
            ("game-engine/CMakePresets.json", r#"{"version": 6}"#),
            (
                "game-engine/build/CMakeCache.txt",
                "CMAKE_CACHEFILE_DIR:INTERNAL={root}/game-engine/build\n\
                 CMAKE_HOME_DIRECTORY:INTERNAL={root}/game-engine\n",
            ),
            (
                "game-engine/build/CMakeFiles/cmake.check_cache",
                "# generated\n",
            ),
        ],
    },
    Sample {
        detector: "flutter-build",
        path: "mobile-app/build",
        risk: Risk::Low,
        files: &[
            ("mobile-app/pubspec.yaml", "name: mobile_app\n"),
            ("mobile-app/pubspec.lock", "packages:\n"),
            ("mobile-app/build/.last_build_id", "0a1b2c"),
            (
                "mobile-app/build/app/outputs/flutter-apk/app-release.apk",
                "0",
            ),
        ],
    },
    Sample {
        detector: "dart-tool",
        path: "mobile-app/.dart_tool",
        risk: Risk::Low,
        files: &[("mobile-app/.dart_tool/package_config.json", "{}")],
    },
    Sample {
        detector: "android-emulator",
        path: "home/.android/avd/phone.avd",
        risk: Risk::Review,
        files: &[
            ("home/.android/avd/phone.ini", "target=android-35\n"),
            (
                "home/.android/avd/phone.avd/config.ini",
                "hw.ramSize=2048\n",
            ),
            ("home/.android/avd/phone.avd/userdata-qemu.img", "0"),
        ],
    },
    Sample {
        detector: "android-sdk-part",
        path: "home/Android/Sdk/platforms/android-35",
        risk: Risk::Review,
        files: &[
            (
                "home/Android/Sdk/platforms/android-35/source.properties",
                "Pkg.Desc=Android SDK Platform 15\nPkg.Revision=2\n",
            ),
            ("home/Android/Sdk/platforms/android-35/android.jar", "0"),
        ],
    },
    Sample {
        detector: "npm-cache",
        path: "home/.npm/_cacache",
        risk: Risk::Low,
        files: &[
            ("home/.npm/_cacache/content-v2/sha512/0a/1b/2c", "0"),
            ("home/.npm/_cacache/index-v5/0a/1b/2c", "0"),
        ],
    },
    Sample {
        detector: "npx-cache",
        path: "home/.npm/_npx",
        risk: Risk::Low,
        files: &[
            ("home/.npm/_npx/0123456789abcdef/package.json", "{}"),
            (
                "home/.npm/_npx/0123456789abcdef/node_modules/.package-lock.json",
                "{}",
            ),
        ],
    },
    Sample {
        detector: "pnpm-store",
        path: "home/.local/share/pnpm/store/v10",
        risk: Risk::Low,
        files: &[("home/.local/share/pnpm/store/v10/files/0a/1b2c3d", "0")],
    },
    Sample {
        detector: "yarn-cache",
        path: "home/.cache/yarn/v6",
        risk: Risk::Low,
        files: &[(
            "home/.cache/yarn/v6/npm-react-19.0.0-0a1b2c-integrity/node_modules/react/package.json",
            "{}",
        )],
    },
    Sample {
        detector: "yarn-berry-cache",
        path: "home/.yarn/berry/cache",
        risk: Risk::Low,
        files: &[(
            "home/.yarn/berry/cache/react-npm-19.0.0-0a1b2c3d4e-10c0.zip",
            "0",
        )],
    },
    Sample {
        detector: "bun-cache",
        path: "home/.bun/install/cache",
        risk: Risk::Low,
        files: &[(
            "home/.bun/install/cache/react@19.0.0@@@1/package.json",
            "{}",
        )],
    },
    Sample {
        detector: "deno-cache",
        path: "home/.cache/deno",
        risk: Risk::Low,
        files: &[
            ("home/.cache/deno/npm/localhost/a/1.0.0/a.js", "0"),
            ("home/.cache/deno/dep_analysis_cache_v2", "0"),
        ],
    },
    Sample {
        detector: "node-gyp-headers",
        path: "home/.cache/node-gyp",
        risk: Risk::Low,
        files: &[("home/.cache/node-gyp/22.22.2/installVersion", "11\n")],
    },
    Sample {
        detector: "node-version",
        path: "home/.nvm/versions/node/v22.22.2",
        risk: Risk::Review,
        files: &[
            ("home/.nvm/versions/node/v22.22.2/bin/node", "0"),
            (
                "home/.nvm/versions/node/v22.22.2/include/node/node_version.h",
                "0",
            ),
        ],
    },
    Sample {
        detector: "playwright-browser",
        path: "home/.cache/ms-playwright/chromium-1200",
        risk: Risk::Review,
        files: &[
            (
                "home/.cache/ms-playwright/chromium-1200/INSTALLATION_COMPLETE",
                "",
            ),
            (
                "home/.cache/ms-playwright/chromium-1200/chrome-linux64/chrome",
                "0",
            ),
        ],
    },
    Sample {
        detector: "puppeteer-browser",
        path: "home/.cache/puppeteer/chrome/linux-143.0.7499.42",
        risk: Risk::Review,
        files: &[(
            "home/.cache/puppeteer/chrome/linux-143.0.7499.42/chrome-linux64/chrome",
            "0",
        )],
    },
    Sample {
        detector: "cypress-binary",
        path: "home/.cache/Cypress/15.7.1",
        risk: Risk::Review,
        files: &[
            ("home/.cache/Cypress/15.7.1/binary_state.json", "{}"),
            ("home/.cache/Cypress/15.7.1/Cypress/Cypress", "0"),
        ],
    },
    Sample {
        detector: "nuxt-build",
        path: "blog/.nuxt",
        risk: Risk::Low,
        files: &[
            (
                "blog/package.json",
                r#"{"scripts": {"build": "nuxt build"}}"#,
            ),
            ("blog/package-lock.json", "{}"),
            ("blog/.nuxt/nuxt.d.ts", "// generated\n"),
        ],
    },
    Sample {
        detector: "nitro-output",
        path: "blog/.output",
        risk: Risk::Low,
        files: &[
            ("blog/.output/nitro.json", "{}"),
            ("blog/.output/server/index.mjs", "0"),
        ],
    },
    Sample {
        detector: "svelte-kit-build",
        path: "dashboard/.svelte-kit",
        risk: Risk::Low,
        files: &[
            (
                "dashboard/package.json",
                r#"{"scripts": {"build": "vite build"}}"#,
            ),
            ("dashboard/package-lock.json", "{}"),
            ("dashboard/.svelte-kit/ambient.d.ts", "// generated\n"),
        ],
    },
    Sample {
        detector: "astro-build",
        path: "manual/.astro",
        risk: Risk::Low,
        files: &[
            (
                "manual/package.json",
                r#"{"scripts": {"build": "astro build"}}"#,
            ),
            ("manual/package-lock.json", "{}"),
            ("manual/.astro/types.d.ts", "// generated\n"),
        ],
    },
    Sample {
        detector: "angular-cache",
        path: "admin/.angular",
        risk: Risk::Low,
        files: &[
            (
                "admin/package.json",
                r#"{"scripts": {"build": "ng build"}}"#,
            ),
            ("admin/package-lock.json", "{}"),
            ("admin/angular.json", "{}"),
            ("admin/.angular/cache/21.0.0/admin/a", "0"),
        ],
    },
    Sample {
        detector: "parcel-cache",
        path: "landing/.parcel-cache",
        risk: Risk::Low,
        files: &[
            (
                "landing/package.json",
                r#"{"scripts": {"build": "parcel build"}}"#,
            ),
            ("landing/package-lock.json", "{}"),
            ("landing/.parcel-cache/data.mdb", "0"),
        ],
    },
    Sample {
        detector: "turbo-cache",
        path: "landing/.turbo",
        risk: Risk::Low,
        files: &[("landing/.turbo/turbo-build.log", "done\n")],
    },
    Sample {
        detector: "storybook-build",
        path: "landing/storybook-static",
        risk: Risk::Low,
        files: &[("landing/storybook-static/iframe.html", "<!doctype html>")],
    },
    Sample {
        detector: "vite-build",
        path: "portal/dist",
        risk: Risk::Low,
        files: &[
            (
                "portal/package.json",
                r#"{"scripts": {"build": "vite build"}, "devDependencies": {"vite": "8.0.0"}}"#,
            ),
            ("portal/package-lock.json", "{}"),
            (
                "portal/dist/index.html",
                r#"<script type="module" src="/assets/index-Bx3k9_aQ.js"></script>"#,
            ),
            ("portal/dist/assets/index-Bx3k9_aQ.js", "0"),
        ],
    },
    Sample {
        detector: "tsc-output",
        path: "api-client/dist",
        risk: Risk::Low,
        files: &[
            (
                "api-client/package.json",
                r#"{"scripts": {"build": "tsc"}}"#,
            ),
            ("api-client/package-lock.json", "{}"),
            (
                "api-client/tsconfig.json",
                r#"{"compilerOptions": {"outDir": "./dist"}}"#,
            ),
            ("api-client/dist/index.js", "0"),
            ("api-client/dist/index.d.ts", "export {};\n"),
        ],
    },
    Sample {
        detector: "tox-environments",
        path: "parser/.tox",
        risk: Risk::Low,
        files: &[
            ("parser/uv.lock", "version = 1\n"),
            ("parser/tox.ini", "[tox]\n"),
            ("parser/.tox/py312/pyvenv.cfg", "home = /usr/bin\n"),
        ],
    },
    Sample {
        detector: "nox-environments",
        path: "parser/.nox",
        risk: Risk::Low,
        files: &[
            ("parser/noxfile.py", "import nox\n"),
            ("parser/.nox/tests/pyvenv.cfg", "home = /usr/bin\n"),
        ],
    },
    Sample {
        detector: "python-tool-cache",
        path: "parser/.pytest_cache",
        risk: Risk::Low,
        files: &[
            (
                "parser/.pytest_cache/CACHEDIR.TAG",
                "Signature: 8a477f597d28d172789f06886806bc55\n",
            ),
            ("parser/.pytest_cache/v/cache/lastfailed", "{}"),
        ],
    },
    Sample {
        detector: "pip-cache",
        path: "home/.cache/pip",
        risk: Risk::Low,
        files: &[
            ("home/.cache/pip/selfcheck/0a1b.json", "{}"),
            ("home/.cache/pip/http-v2/0/a/1b", "0"),
        ],
    },
    Sample {
        detector: "pipenv-cache",
        path: "home/.cache/pipenv",
        risk: Risk::Low,
        files: &[
            ("home/.cache/pipenv/http-v2/0/a/1b", "0"),
            ("home/.cache/pipenv/wheels/a.whl", "0"),
        ],
    },
    Sample {
        detector: "uv-cache",
        path: "home/.cache/uv",
        risk: Risk::Low,
        files: &[
            (
                "home/.cache/uv/CACHEDIR.TAG",
                "Signature: 8a477f597d28d172789f06886806bc55\n",
            ),
            ("home/.cache/uv/archive-v0/0a1b/a.py", "0"),
            // uv makes this empty file itself. It is no repository.
            ("home/.cache/uv/sdists-v10/.git", ""),
            ("home/.cache/uv/wheels-v5/a.msgpack", "0"),
        ],
    },
    Sample {
        detector: "poetry-cache",
        path: "home/.cache/pypoetry/artifacts",
        risk: Risk::Low,
        files: &[("home/.cache/pypoetry/artifacts/0a/1b/2c/a.whl", "0")],
    },
    Sample {
        detector: "pdm-cache",
        path: "home/.cache/pdm",
        risk: Risk::Low,
        files: &[
            ("home/.cache/pdm/metadata/a.json", "{}"),
            ("home/.cache/pdm/http/0/a", "0"),
        ],
    },
    Sample {
        detector: "uv-python",
        path: "home/.local/share/uv/python/cpython-3.12.4-linux-x86_64-gnu",
        risk: Risk::Review,
        files: &[
            (
                "home/.local/share/uv/python/cpython-3.12.4-linux-x86_64-gnu/bin/python3.12",
                "0",
            ),
            (
                "home/.local/share/uv/python/cpython-3.12.4-linux-x86_64-gnu/lib/python3.12/os.py",
                "0",
            ),
        ],
    },
    Sample {
        detector: "pyenv-python",
        path: "home/.pyenv/versions/3.12.4",
        risk: Risk::Review,
        files: &[
            ("home/.pyenv/shims/python", "#!/bin/sh\n"),
            ("home/.pyenv/versions/3.12.4/bin/python3.12", "0"),
            ("home/.pyenv/versions/3.12.4/lib/python3.12/os.py", "0"),
        ],
    },
    Sample {
        detector: "cargo-git",
        path: "home/.cargo/git",
        risk: Risk::Low,
        files: &[
            (
                "home/.cargo/git/db/tool-0123456789abcdef/HEAD",
                "ref: refs/heads/main\n",
            ),
            (
                "home/.cargo/git/checkouts/tool-0123456789abcdef/0a1b2c3/Cargo.toml",
                "[package]\n",
            ),
        ],
    },
    Sample {
        detector: "rust-toolchain",
        path: "home/.rustup/toolchains/stable-x86_64-unknown-linux-gnu",
        risk: Risk::Review,
        files: &[
            (
                "home/.rustup/toolchains/stable-x86_64-unknown-linux-gnu/bin/rustc",
                "0",
            ),
            (
                "home/.rustup/toolchains/stable-x86_64-unknown-linux-gnu/lib/rustlib/multirust-channel-manifest.toml",
                "\n[pkg.rustc]\nversion = \"1.90.0 (0a1b2c3d4 2026-01-01)\"\n",
            ),
        ],
    },
    Sample {
        detector: "gradle-project-cache",
        path: "chat/.gradle",
        risk: Risk::Low,
        files: &[("chat/.gradle/9.2.0/fileHashes/fileHashes.bin", "0")],
    },
    Sample {
        detector: "gradle-cache",
        path: "home/.gradle/caches",
        risk: Risk::Low,
        files: &[("home/.gradle/caches/modules-2/files-2.1/a/a-1.0.jar", "0")],
    },
    Sample {
        detector: "gradle-distribution",
        path: "home/.gradle/wrapper/dists/gradle-9.2.0-bin",
        risk: Risk::Review,
        files: &[
            (
                "home/.gradle/wrapper/dists/gradle-9.2.0-bin/0a1b2c/gradle-9.2.0-bin.zip.ok",
                "",
            ),
            (
                "home/.gradle/wrapper/dists/gradle-9.2.0-bin/0a1b2c/gradle-9.2.0/bin/gradle",
                "0",
            ),
        ],
    },
    Sample {
        detector: "maven-repository",
        path: "home/.m2/repository",
        risk: Risk::Review,
        files: &[
            (
                "home/.m2/repository/a/a/1.0/_remote.repositories",
                "a-1.0.pom>central=\n",
            ),
            ("home/.m2/repository/a/a/1.0/a-1.0.pom", "<project/>"),
        ],
    },
    Sample {
        detector: "jdk",
        path: "home/.sdkman/candidates/java/21.0.5-tem",
        risk: Risk::Review,
        files: &[
            (
                "home/.sdkman/candidates/java/21.0.5-tem/release",
                "JAVA_VERSION=\"21.0.5\"\n",
            ),
            ("home/.sdkman/candidates/java/21.0.5-tem/bin/java", "0"),
        ],
    },
    Sample {
        detector: "go-vendor",
        path: "gateway/vendor",
        risk: Risk::Low,
        files: &[
            ("gateway/go.mod", "module gateway\n"),
            ("gateway/go.sum", ""),
            (
                "gateway/vendor/modules.txt",
                "# localhost/a v1.0.0\n## explicit\nlocalhost/a\n",
            ),
            ("gateway/vendor/localhost/a/a.go", "package a\n"),
        ],
    },
    Sample {
        detector: "go-build-cache",
        path: "home/.cache/go-build",
        risk: Risk::Low,
        files: &[
            (
                "home/.cache/go-build/README",
                "This directory holds cached build artifacts from the Go build system.\n",
            ),
            ("home/.cache/go-build/0a/0a1b2c-d", "0"),
        ],
    },
    Sample {
        detector: "go-sdk",
        path: "home/sdk/go1.25.5",
        risk: Risk::Review,
        files: &[
            ("home/sdk/go1.25.5/VERSION", "go1.25.5\n"),
            ("home/sdk/go1.25.5/bin/go", "0"),
        ],
    },
    Sample {
        detector: "meson-build",
        path: "synth/builddir",
        risk: Risk::Review,
        files: &[
            ("synth/meson.build", "project('synth', 'c')\n"),
            ("synth/builddir/meson-private/coredata.dat", "0"),
            (
                "synth/builddir/meson-info/intro-buildsystem_files.json",
                r#"["{root}/synth/meson.build"]"#,
            ),
        ],
    },
    Sample {
        detector: "ccache",
        path: "home/.cache/ccache",
        risk: Risk::Low,
        files: &[
            ("home/.cache/ccache/0/stats", "0"),
            ("home/.cache/ccache/0/a/1b2c3d.result", "0"),
        ],
    },
    Sample {
        detector: "pub-cache",
        path: "home/.pub-cache",
        risk: Risk::Low,
        files: &[(
            "home/.pub-cache/hosted/pub.dev/a-1.0.0/pubspec.yaml",
            "name: a\n",
        )],
    },
    Sample {
        detector: "flutter-sdk",
        path: "tools/flutter",
        risk: Risk::Review,
        files: &[
            ("tools/flutter/bin/flutter", "#!/bin/sh\n"),
            (
                "tools/flutter/packages/flutter/pubspec.yaml",
                "name: flutter\n",
            ),
            ("tools/flutter/version", "3.38.5\n"),
        ],
    },
    Sample {
        detector: "sccache",
        path: "home/.cache/sccache",
        risk: Risk::Low,
        files: &[(
            "home/.cache/sccache/a/b/ab00000000000000000000000000000000000000000000000000000000000000",
            "0",
        )],
    },
    Sample {
        detector: "bazel-output-base",
        path: "home/.cache/bazel/_bazel_user/0123456789abcdef0123456789abcdef",
        risk: Risk::Low,
        files: &[
            (
                "home/.cache/bazel/_bazel_user/0123456789abcdef0123456789abcdef/execroot/_main/a",
                "0",
            ),
            (
                "home/.cache/bazel/_bazel_user/0123456789abcdef0123456789abcdef/action_cache/a",
                "0",
            ),
        ],
    },
    Sample {
        detector: "tagged-cache",
        path: "home/.cache/thumbnails",
        risk: Risk::Review,
        files: &[
            (
                "home/.cache/thumbnails/CACHEDIR.TAG",
                "Signature: 8a477f597d28d172789f06886806bc55\n",
            ),
            ("home/.cache/thumbnails/a.png", "0"),
        ],
    },
];
