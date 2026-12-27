use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::symlink;
use std::path::Path;

use super::super::testing::Sample;
use super::super::{Analysis, AnalysisOptions, Places, Risk, analyse};
use crate::scan::CancelToken;

/// Makes a link in the sample. `{root}` in the target stands for the directory of the sample.
fn link(sample: &Sample, at: impl AsRef<Path>, target: &[u8]) {
    let at = sample.path().join(at);
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    let target = match target.strip_prefix(b"{root}/") {
        Some(rest) => sample.path().join(OsStr::from_bytes(rest)),
        None => OsStr::from_bytes(target).into(),
    };
    symlink(target, at).unwrap();
}

/// Where the home directory is in the sample.
fn options(sample: &Sample) -> AnalysisOptions {
    AnalysisOptions {
        places: Places {
            home: Some(sample.path().join("home")),
            ..Places::default()
        },
        ..AnalysisOptions::default()
    }
}

/// The risk of a finding and the sentence about links into it.
fn about(sample: &Sample, analysis: &Analysis, path: &str) -> (Risk, Option<String>) {
    let finding = analysis
        .findings
        .iter()
        .find(|finding| finding.path == sample.path().join(path))
        .unwrap_or_else(|| panic!("{path} was not found"));
    let sentence = finding
        .reasons
        .iter()
        .find(|reason| reason.contains("elsewhere"));
    (finding.risk, sentence.cloned())
}

fn one_link(sample: &Sample, at: &str) -> String {
    let at = sample.path().join(at);
    format!(
        "A link elsewhere leads into it and would stop working: {}.",
        at.display()
    )
}

const BUILD_OUTPUT: [(&str, &str); 6] = [
    ("cli-tool/Cargo.toml", "[package]\nname = \"cli-tool\"\n"),
    ("cli-tool/Cargo.lock", "version = 4\n"),
    ("cli-tool/target/.rustc_info.json", "{}"),
    ("cli-tool/target/debug/cli-tool", "0"),
    ("cli-tool/target2/debug/cli-tool", "0"),
    ("cli-tool/notes", "0"),
];

#[test]
fn a_link_counts_if_the_way_to_its_target_goes_into_the_finding() {
    let cases: [(&[u8], bool); 14] = [
        (b"{root}/cli-tool/target/debug/cli-tool", true),
        (b"{root}/cli-tool/target", true),
        (b"../cli-tool/target/debug/cli-tool", true),
        (b"./../cli-tool/./target", true),
        // Not there, but it would be in the finding.
        (b"../cli-tool/target/gone", true),
        (b"../cli-tool/target2/../target/debug", true),
        // Without the folder that it passes through, the way is broken.
        (b"../cli-tool/target/../notes", true),
        (b"../cli-tool/target/\xff", true),
        (b"../cli-tool/target2/debug/cli-tool", false),
        (b"../cli-tool/notes", false),
        (b"../cli-tool/gone", false),
        (b"../cli-tool", false),
        (b"cli-tool/target", false),
        (b"elsewhere", false),
    ];
    for (target, counts) in cases {
        let sample = Sample::new(&BUILD_OUTPUT);
        link(&sample, "bin/tool", target);
        let analysis = sample.analyse(&options(&sample));
        let expected = if counts {
            (Risk::Review, Some(one_link(&sample, "bin/tool")))
        } else {
            (Risk::Low, None)
        };
        let target = String::from_utf8_lossy(target);
        assert_eq!(
            about(&sample, &analysis, "cli-tool/target"),
            expected,
            "{target}: {:?}",
            analysis.findings
        );
    }
}

#[test]
fn links_within_the_finding_do_not_count() {
    let sample = Sample::new(&BUILD_OUTPUT);
    link(&sample, "cli-tool/target/tool", b"debug/cli-tool");
    link(
        &sample,
        "cli-tool/target/debug/again",
        b"{root}/cli-tool/target/debug",
    );
    // It leaves and comes back.
    link(&sample, "cli-tool/target/back", b"../target/debug");
    let analysis = sample.analyse(&options(&sample));
    assert_eq!(
        about(&sample, &analysis, "cli-tool/target"),
        (Risk::Low, None)
    );
}

#[test]
fn links_are_counted_and_the_first_by_name_is_the_example() {
    let sample = Sample::new(&BUILD_OUTPUT);
    for name in ["bin/c", "bin/a", "bin/b"] {
        link(&sample, name, b"../cli-tool/target/debug/cli-tool");
    }
    let analysis = sample.analyse(&options(&sample));
    let expected = format!(
        "3 links elsewhere lead into it and would stop working, for example {}.",
        sample.path().join("bin/a").display()
    );
    assert_eq!(
        about(&sample, &analysis, "cli-tool/target").1,
        Some(expected)
    );
}

#[test]
fn names_that_are_not_utf_8_are_followed() {
    let sample = Sample::new(&[
        ("cli-tool/Cargo.toml", "[package]\n"),
        ("cli-tool/Cargo.lock", "version = 4\n"),
        ("cli-tool/target/.rustc_info.json", "{}"),
    ]);
    let folder = OsStr::from_bytes(b"f\xff");
    link(
        &sample,
        Path::new(folder).join(OsStr::from_bytes(b"l\xfe")),
        b"../cli-tool/target",
    );
    link(&sample, "farm/tool", b"../f\xff/l\xfe");
    let analysis = sample.analyse(&options(&sample));
    let sentence = about(&sample, &analysis, "cli-tool/target").1.unwrap();
    assert!(sentence.starts_with("2 links"), "{sentence}");
}

#[test]
fn links_on_the_way_are_followed_also_outside_of_the_scan() {
    let sample = Sample::new(&BUILD_OUTPUT);
    // A link to a link, and `..` behind a linked folder, which the text alone gets wrong.
    link(&sample, "cli-tool/latest", b"target/debug");
    link(&sample, "bin/tool", b"../cli-tool/latest/../debug");
    let analysis = sample.analyse(&options(&sample));
    let sentence = about(&sample, &analysis, "cli-tool/target").1.unwrap();
    assert!(sentence.starts_with("2 links"), "{sentence}");

    // Another way into the scanned folder, through a link next to it.
    let sample = Sample::new(&[
        ("data/cli-tool/Cargo.toml", "[package]\n"),
        ("data/cli-tool/Cargo.lock", "version = 4\n"),
        ("data/cli-tool/target/.rustc_info.json", "{}"),
    ]);
    link(&sample, "alias", b"data");
    link(&sample, "data/bin/tool", b"{root}/alias/cli-tool/target");
    let scan = sample.scan_below("data");
    let analysis = analyse(&scan, &options(&sample), &CancelToken::default()).unwrap();
    assert_eq!(
        about(&sample, &analysis, "data/cli-tool/target").1,
        Some(one_link(&sample, "data/bin/tool"))
    );
}

#[test]
fn links_that_go_in_circles_end() {
    let sample = Sample::new(&BUILD_OUTPUT);
    link(&sample, "bin/a", b"b");
    link(&sample, "bin/b", b"a");
    let analysis = sample.analyse(&options(&sample));
    assert_eq!(
        about(&sample, &analysis, "cli-tool/target"),
        (Risk::Low, None)
    );
}

#[test]
fn an_environment_that_links_into_the_cache_of_uv_is_noticed() {
    let sample = Sample::new(&[
        (
            "home/.cache/uv/CACHEDIR.TAG",
            "Signature: 8a477f597d28d172789f06886806bc55\n",
        ),
        ("home/.cache/uv/archive-v0/a1/six.py", "0"),
        ("home/.cache/uv/wheels-v5/a.msgpack", "0"),
        ("ml-lab/pyproject.toml", "[project]\nname = \"ml-lab\"\n"),
        ("ml-lab/uv.lock", "version = 1\n"),
        ("ml-lab/.venv/pyvenv.cfg", "home = /usr/bin\n"),
        ("ml-lab/.venv/lib/python3.12/site-packages/", ""),
    ]);
    let six = "ml-lab/.venv/lib/python3.12/site-packages/six.py";
    link(&sample, six, b"{root}/home/.cache/uv/archive-v0/a1/six.py");
    let analysis = sample.analyse(&options(&sample));
    assert_eq!(
        about(&sample, &analysis, "home/.cache/uv"),
        (Risk::Review, Some(one_link(&sample, six)))
    );
    assert_eq!(about(&sample, &analysis, "ml-lab/.venv"), (Risk::Low, None));
}

#[test]
fn an_environment_that_links_into_the_packages_of_conda_is_noticed() {
    let sample = Sample::new(&[
        ("conda/condabin/conda", ""),
        ("conda/pkgs/urls.txt", ""),
        ("conda/pkgs/a-1.0/lib/a.so", "0"),
        ("web-app/environment.yml", ""),
        ("web-app/conda-lock.yml", ""),
        ("web-app/env/conda-meta/history", ""),
        ("web-app/env/lib/", ""),
    ]);
    link(
        &sample,
        "web-app/env/lib/a.so",
        b"../../../conda/pkgs/a-1.0/lib/a.so",
    );
    let analysis = sample.analyse(&options(&sample));
    assert_eq!(
        about(&sample, &analysis, "conda/pkgs"),
        (
            Risk::Review,
            Some(one_link(&sample, "web-app/env/lib/a.so"))
        )
    );
}

/// A workspace of pnpm with build output, and a project that has nothing to do with it.
const WORKSPACE: [(&str, &str); 11] = [
    ("home/.local/share/pnpm/store/v10/files/0a/1b", "0"),
    ("shop/package.json", "{}"),
    ("shop/pnpm-lock.yaml", ""),
    ("shop/node_modules/.modules.yaml", ""),
    (
        "shop/node_modules/.pnpm/ui@1.0.0/node_modules/ui/package.json",
        "{}",
    ),
    (
        "shop/packages/web/package.json",
        r#"{"scripts": {"build": "next build"}}"#,
    ),
    ("shop/packages/web/node_modules/.modules.yaml", ""),
    ("shop/packages/web/.next/BUILD_ID", "x"),
    ("shop/packages/web/.next/build-manifest.json", "{}"),
    ("blog/package.json", "{}"),
    ("blog/package-lock.json", "{}"),
];

#[test]
fn links_inside_a_workspace_are_put_back_by_the_same_install() {
    let sample = Sample::new(&WORKSPACE);
    let package = "shop/node_modules/.pnpm/ui@1.0.0/node_modules/ui";
    // A member links into the packages of the workspace, its build output does so too, and the
    // workspace links back into the build output.
    for at in [
        "shop/packages/web/node_modules/ui",
        "shop/packages/web/.next/ui",
    ] {
        link(&sample, at, format!("{{root}}/{package}").as_bytes());
    }
    link(
        &sample,
        "shop/node_modules/.bin/web",
        b"../../packages/web/.next/BUILD_ID",
    );
    let analysis = sample.analyse(&options(&sample));
    for path in ["shop/node_modules", "shop/packages/web/.next"] {
        assert_eq!(about(&sample, &analysis, path), (Risk::Low, None), "{path}");
    }
}

#[test]
fn links_from_another_project_or_into_the_store_of_pnpm_count() {
    let sample = Sample::new(&WORKSPACE);
    sample.add("blog/node_modules/.package-lock.json", "{}");
    link(
        &sample,
        "blog/node_modules/ui",
        b"../../shop/node_modules/.pnpm/ui@1.0.0/node_modules/ui",
    );
    link(
        &sample,
        "shop/node_modules/left-pad",
        b"{root}/home/.local/share/pnpm/store/v10/files/0a",
    );
    let analysis = sample.analyse(&options(&sample));
    assert_eq!(
        about(&sample, &analysis, "shop/node_modules"),
        (
            Risk::Review,
            Some(one_link(&sample, "blog/node_modules/ui"))
        )
    );
    assert_eq!(
        about(&sample, &analysis, "home/.local/share/pnpm/store/v10"),
        (
            Risk::Review,
            Some(one_link(&sample, "shop/node_modules/left-pad"))
        )
    );
}

#[test]
fn a_folder_of_packages_at_home_does_not_make_all_projects_one() {
    let sample = Sample::new(&[
        ("home/package.json", "{}"),
        ("home/package-lock.json", "{}"),
        ("home/node_modules/.package-lock.json", "{}"),
        ("home/web-app/package.json", "{}"),
        ("home/web-app/package-lock.json", "{}"),
        ("home/web-app/node_modules/.package-lock.json", "{}"),
    ]);
    link(
        &sample,
        "home/web-app/node_modules/tool",
        b"../../node_modules",
    );
    let analysis = sample.analyse(&options(&sample));
    assert_eq!(
        about(&sample, &analysis, "home/node_modules").0,
        Risk::Review
    );
}

#[test]
fn a_farm_of_links_as_stow_makes_it_is_noticed() {
    let sample = Sample::new(&BUILD_OUTPUT);
    link(
        &sample,
        "home/.local/bin/cli-tool",
        b"../../../cli-tool/target/debug/cli-tool",
    );
    // Next to it, into a folder with the same beginning.
    link(
        &sample,
        "home/.local/bin/other",
        b"../../../cli-tool/target2/debug/cli-tool",
    );
    let analysis = sample.analyse(&options(&sample));
    assert_eq!(
        about(&sample, &analysis, "cli-tool/target"),
        (
            Risk::Review,
            Some(one_link(&sample, "home/.local/bin/cli-tool"))
        )
    );
}

#[test]
#[ignore = "measures the speed with 200,000 links"]
fn many_links_are_read_quickly() {
    let sample = Sample::new(&BUILD_OUTPUT);
    for folder in 0..200 {
        let folder = format!("farm/{folder}");
        std::fs::create_dir_all(sample.path().join(&folder)).unwrap();
        for file in 0..1000 {
            link(
                &sample,
                format!("{folder}/{file}"),
                b"../../cli-tool/target/debug/cli-tool",
            );
        }
    }
    let scan = sample.scan();
    let options = options(&sample);
    let started = std::time::Instant::now();
    let analysis = analyse(&scan, &options, &CancelToken::default()).unwrap();
    let took = started.elapsed();
    let sentence = about(&sample, &analysis, "cli-tool/target").1.unwrap();
    assert!(sentence.starts_with("200000 links"), "{sentence}");
    #[expect(clippy::print_stdout, reason = "the measurement is the point")]
    {
        println!("analysis of 200,000 links: {took:?}");
    }
}

#[test]
fn a_cache_that_a_tool_links_into_needs_a_look_although_no_link_was_scanned() {
    let sample = Sample::new(&[
        (
            "home/.cache/uv/CACHEDIR.TAG",
            "Signature: 8a477f597d28d172789f06886806bc55",
        ),
        ("home/.cache/uv/archive-v0/a/b.py", "0"),
        ("home/.cache/uv/wheels-v5/", ""),
        ("home/.config/uv/uv.toml", "link-mode = \"symlink\"\n"),
    ]);
    let about_cache = |config: &str| {
        let mut options = options(&sample);
        options.places.config = Some(sample.path().join(config));
        let analysis = analyse(&sample.scan(), &options, &CancelToken::default()).unwrap();
        let mut findings = analysis.findings.into_iter();
        let cache = findings
            .find(|finding| finding.path.ends_with("uv"))
            .unwrap();
        (cache.risk, cache.reasons)
    };

    let (risk, reasons) = about_cache("home/.config");
    assert_eq!(risk, Risk::Review);
    assert_eq!(
        reasons,
        ["Your settings for uv make environments out of links into it."]
    );
    assert_eq!(about_cache("elsewhere"), (Risk::Low, vec![]));
}
