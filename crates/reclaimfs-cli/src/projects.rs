//! The `projects` command: what developer tools have put below a directory, and what of it could be
//! freed.

use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;

use clap::Args;
use reclaimfs_core::detect::{
    Analysis, AnalysisOptions, Finding, GitState, Group, IssueKind, Places, Project, Reclaimable,
    Risk, ToolVersions, analyse,
};
use reclaimfs_core::scan::{CancelToken, Scan, ScanReport};
use reclaimfs_core::settings::Settings;
use serde_json::{Value, json};

use crate::format::{iec, printable};
use crate::scan::{self, Stdout, Target, now};
use crate::summary::counted;
use crate::{CliError, EXIT_CODES};

/// The narrowest that a column of sizes gets, so that the tables look alike.
const SIZE_WIDTH: usize = 9;
/// The width of the longest word for a risk.
const RISK_WIDTH: usize = 9;

#[derive(Debug, Args)]
#[command(after_help = EXIT_CODES)]
pub(crate) struct ProjectsArgs {
    #[command(flatten)]
    target: Target,
    /// How many projects the table lists, 0 for only the totals
    #[arg(long, value_name = "N", default_value_t = 20)]
    top: usize,
    /// Print everything that was found as JSON, with exact byte counts
    #[arg(long)]
    json: bool,
}

pub(crate) fn run(args: &ProjectsArgs) -> Result<ExitCode, CliError> {
    let examine = |scan: &Scan, settings: &Settings, cancel: &CancelToken| {
        let options = AnalysisOptions {
            places: Places::current(),
            keep: settings.kept_folders(),
            now: now(),
        };
        Ok(scan::with_status("Looking for projects…", || {
            analyse(scan, &options, cancel).ok()
        }))
    };
    let print = |out: &mut Stdout, _: &Scan, report: &ScanReport, analysis: Analysis| {
        if args.json {
            write_json(out, report, &analysis)
        } else {
            write_table(out, report, args.top, &analysis)
        }
    };
    scan::run_and_print(&args.target, 0, args.json, false, examine, print)
}

/// Everything, whatever `--top` says. The identifiers of the core are left out: they mean nothing
/// outside this process.
fn write_json(out: &mut impl Write, report: &ScanReport, analysis: &Analysis) -> io::Result<()> {
    let projects = analysis
        .projects
        .iter()
        .map(|project| {
            let findings = analysis
                .findings
                .iter()
                .filter(|finding| finding.project == Some(project.id))
                .map(finding_json)
                .collect::<serde_json::Result<Vec<_>>>()?;
            let mut value = serde_json::to_value(project)?;
            if let Some(object) = value.as_object_mut() {
                object.remove("id");
                object.insert("findings".to_owned(), findings.into());
            }
            Ok(value)
        })
        .collect::<serde_json::Result<Vec<_>>>()?;
    let findings = analysis
        .findings
        .iter()
        .filter(|finding| finding.project.is_none())
        .map(finding_json)
        .collect::<serde_json::Result<Vec<_>>>()?;
    let versions: Vec<_> = analysis
        .versions
        .iter()
        .map(|tool| versions_json(tool, &analysis.findings))
        .collect();
    let value = json!({
        "root": report.root.to_string_lossy(),
        "complete": report.complete,
        "unreadableCount": report.unreadable_count,
        "excludedCount": report.excluded_count,
        "projects": projects,
        "findings": findings,
        "categories": analysis.categories,
        "versions": versions,
        "lowRisk": analysis.low_risk,
        "reclaimable": analysis.reclaimable,
    });
    serde_json::to_writer_pretty(&mut *out, &value)?;
    writeln!(out)
}

fn finding_json(finding: &Finding) -> serde_json::Result<Value> {
    let mut value = serde_json::to_value(finding)?;
    if let Some(object) = value.as_object_mut() {
        object.remove("id");
        object.remove("project");
    }
    Ok(value)
}

/// Says where each version is by the path of the finding.
fn versions_json(tool: &ToolVersions, findings: &[Finding]) -> Value {
    let installed: Vec<_> = tool
        .installed
        .iter()
        .map(|installed| {
            let path = findings
                .iter()
                .find(|finding| finding.id == installed.finding)
                .map(|finding| finding.path.to_string_lossy());
            json!({ "version": installed.version, "path": path })
        })
        .collect();
    json!({ "name": tool.name, "installed": installed })
}

/// Writes the projects, what belongs to none, and the totals. The history of repositories is never
/// removed, so it is left out.
fn write_table(
    out: &mut impl Write,
    report: &ScanReport,
    top: usize,
    analysis: &Analysis,
) -> io::Result<()> {
    let listed: Vec<&Finding> = analysis
        .findings
        .iter()
        .filter(|finding| finding.group != Group::History)
        .collect();
    let loose: Vec<&Finding> = listed
        .iter()
        .copied()
        .filter(|finding| finding.project.is_none())
        .collect();
    if analysis.projects.is_empty() && loose.is_empty() {
        return if report.complete {
            writeln!(out, "No projects, caches or tools were found.")
        } else {
            writeln!(
                out,
                "No project, cache or tool was found in what could be read."
            )
        };
    }

    if top > 0 {
        write_projects(out, report, top, &analysis.projects, &listed)?;
        write_loose(out, &loose)?;
        write_versions(out, &analysis.versions)?;
    }

    // What could not be read can hold more.
    let total = |amount: Reclaimable| match amount {
        Reclaimable::Exact(bytes) if !report.complete => Reclaimable::AtLeast(bytes),
        Reclaimable::AtMost(_) if !report.complete => Reclaimable::Unknown,
        other => other,
    };
    let phrase = |total| match total {
        Reclaimable::Unknown => "an unknown amount".to_owned(),
        known => amount(known),
    };
    let low_risk = phrase(total(analysis.low_risk));
    let mut characters = low_risk.chars();
    let low_risk: String = characters
        .next()
        .map(|first| first.to_ascii_uppercase())
        .into_iter()
        .chain(characters)
        .collect();
    writeln!(
        out,
        "{low_risk} can be freed at low risk, {} including what needs a look first.",
        phrase(total(analysis.reclaimable)),
    )?;
    writeln!(
        out,
        "Nothing was changed. reclaimfs clean moves things to the trash and asks first. --json has the \
         reasons and the commands that bring things back."
    )
}

/// The first `top` projects, each with its findings, the largest first.
fn write_projects(
    out: &mut impl Write,
    report: &ScanReport,
    top: usize,
    projects: &[Project],
    findings: &[&Finding],
) -> io::Result<()> {
    if projects.is_empty() {
        return Ok(());
    }
    let rows: Vec<_> = projects
        .iter()
        .take(top)
        .map(|project| {
            let frees = amount(project.reclaimable);
            let size = size(project.allocated_bytes, project.complete);
            (frees, size, project)
        })
        .collect();
    let width = |texts: &mut dyn Iterator<Item = &String>| {
        texts.map(String::len).fold(SIZE_WIDTH, usize::max)
    };
    let frees_width = width(&mut rows.iter().map(|row| &row.0));
    let size_width = width(&mut rows.iter().map(|row| &row.1));
    // Findings start where the paths of the projects do.
    let indent = frees_width + size_width + 4;

    writeln!(
        out,
        "{:>frees_width$}  {:>size_width$}  PROJECT",
        "FREES", "SIZE"
    )?;
    for (frees, size_of_project, project) in &rows {
        writeln!(
            out,
            "{frees:>frees_width$}  {size_of_project:>size_width$}  {}{}",
            printable(project.path.as_os_str()),
            state(project),
        )?;
        let mut own: Vec<_> = findings
            .iter()
            .filter(|finding| finding.project == Some(project.id))
            .collect();
        own.sort_by(|a, b| (b.allocated_bytes, &a.path).cmp(&(a.allocated_bytes, &b.path)));
        for finding in own {
            let inside = finding
                .path
                .strip_prefix(&project.path)
                .ok()
                .filter(|path| !path.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            // The one size of this line is not what comes back if the two differ.
            let frees = if finding.reclaimable == Reclaimable::Exact(finding.allocated_bytes)
                || !finding.complete
            {
                String::new()
            } else {
                format!(" (frees {})", amount(finding.reclaimable))
            };
            writeln!(
                out,
                "{:indent$}{:>SIZE_WIDTH$}  {:<RISK_WIDTH$}  {}  {}{frees}",
                "",
                size(finding.allocated_bytes, finding.complete),
                risk(finding.risk),
                finding.title,
                printable(inside.as_os_str()),
            )?;
        }
    }
    let more = projects.len() - rows.len();
    if more > 0 {
        let at_least = if report.complete { "" } else { "at least " };
        let projects = counted(more as u64, "more project", "more projects");
        writeln!(out, "and {at_least}{projects}")?;
    }
    writeln!(out)
}

/// The findings that belong to no project.
fn write_loose(out: &mut impl Write, findings: &[&Finding]) -> io::Result<()> {
    if findings.is_empty() {
        return Ok(());
    }
    let rows: Vec<_> = findings
        .iter()
        .map(|finding| {
            let frees = amount(finding.reclaimable);
            let size = size(finding.allocated_bytes, finding.complete);
            (frees, size, finding)
        })
        .collect();
    let frees_width = rows
        .iter()
        .map(|row| row.0.len())
        .fold(SIZE_WIDTH, usize::max);
    let size_width = rows
        .iter()
        .map(|row| row.1.len())
        .fold(SIZE_WIDTH, usize::max);
    writeln!(
        out,
        "{:>frees_width$}  {:>size_width$}  CACHES AND TOOLS",
        "FREES", "SIZE"
    )?;
    for (frees, size, finding) in &rows {
        writeln!(
            out,
            "{frees:>frees_width$}  {size:>size_width$}  {:<RISK_WIDTH$}  {}  {}",
            risk(finding.risk),
            finding.title,
            printable(finding.path.as_os_str()),
        )?;
    }
    writeln!(out)
}

/// One line for each tool that is installed in several versions.
fn write_versions(out: &mut impl Write, tools: &[ToolVersions]) -> io::Result<()> {
    for tool in tools {
        let mut versions: Vec<_> = tool
            .installed
            .iter()
            .map(|installed| printable(installed.version.as_ref()))
            .collect();
        // The same version can be installed in several places. They are sorted by version.
        versions.dedup();
        writeln!(
            out,
            "{} is installed in {} versions: {}",
            printable(tool.name.as_ref()),
            versions.len(),
            versions.join(", "),
        )?;
    }
    if !tools.is_empty() {
        writeln!(out)?;
    }
    Ok(())
}

/// What to know about a project before anything in it is removed, to follow its path.
fn state(project: &Project) -> String {
    let mut states = Vec::new();
    match &project.git {
        Some(GitState::Changed { count }) => {
            states.push(counted(*count, "uncommitted change", "uncommitted changes"));
        }
        Some(GitState::Unknown { .. }) => states.push("Git state unknown".to_owned()),
        Some(GitState::Clean) | None => {}
    }
    if project
        .issues
        .iter()
        .any(|issue| issue.kind == IssueKind::Abandoned)
    {
        states.push("possibly abandoned".to_owned());
    }
    if project.kept_by.is_some() {
        states.push("kept".to_owned());
    }
    if states.is_empty() {
        String::new()
    } else {
        format!("  {}", states.join(", "))
    }
}

pub(crate) fn amount(amount: Reclaimable) -> String {
    match amount {
        Reclaimable::Exact(bytes) => iec(bytes),
        Reclaimable::AtLeast(bytes) => format!("at least {}", iec(bytes)),
        Reclaimable::AtMost(bytes) => format!("up to {}", iec(bytes)),
        Reclaimable::Unknown => "unknown".to_owned(),
    }
}

/// Space in use. What could not be read completely is larger, as in the table of `scan`.
fn size(bytes: u64, complete: bool) -> String {
    let limit = if complete { "" } else { ">" };
    format!("{limit}{}", iec(bytes))
}

pub(crate) fn risk(risk: Risk) -> &'static str {
    match risk {
        Risk::Low => "low",
        Risk::Review => "review",
        Risk::Protected => "protected",
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;
    use std::path::PathBuf;

    use reclaimfs_core::detect::{
        Category, CategoryTotal, Confidence, Ecosystem, InstalledVersion, Issue, Restoration,
    };
    use reclaimfs_core::tree::NodeId;

    use super::*;

    const MIB: u64 = 1024 * 1024;
    const GIB: u64 = 1024 * MIB;

    fn id(number: u32) -> NodeId {
        serde_json::from_value(json!(number)).unwrap()
    }

    fn project(number: u32, path: &str, allocated_bytes: u64, frees: u64) -> Project {
        Project {
            id: id(number),
            name: Path::new(path).file_name().unwrap().to_owned(),
            path: path.into(),
            ecosystems: vec![Ecosystem::Node],
            git: Some(GitState::Clean),
            allocated_bytes,
            source_bytes: allocated_bytes,
            history_bytes: 0,
            dependency_bytes: 0,
            build_bytes: 0,
            complete: true,
            reclaimable: Reclaimable::Exact(frees),
            last_change: None,
            last_commit: None,
            issues: Vec::new(),
            kept_by: None,
        }
    }

    fn finding(
        number: u32,
        project: Option<u32>,
        title: &'static str,
        path: impl Into<PathBuf>,
        allocated_bytes: u64,
        risk: Risk,
    ) -> Finding {
        Finding {
            id: id(number),
            path: path.into(),
            detector: "node-modules",
            title,
            group: Group::Dependencies,
            ecosystem: Ecosystem::Node,
            project: project.map(id),
            allocated_bytes,
            complete: true,
            modified: 0,
            reclaimable: Reclaimable::Exact(allocated_bytes),
            confidence: Confidence::Confirmed,
            risk,
            reasons: Vec::new(),
            evidence: Vec::new(),
            issues: Vec::new(),
            restoration: Restoration::default(),
            cleanup: None,
        }
    }

    fn analysis(projects: Vec<Project>, findings: Vec<Finding>) -> Analysis {
        Analysis {
            projects,
            findings,
            categories: vec![CategoryTotal {
                category: Category::Development,
                allocated_bytes: GIB,
                complete: true,
                reclaimable: Reclaimable::Unknown,
            }],
            versions: Vec::new(),
            low_risk: Reclaimable::Exact(9 * GIB),
            reclaimable: Reclaimable::AtLeast(12 * GIB),
            managed: Vec::new(),
        }
    }

    fn example() -> Analysis {
        let mut ml_lab = project(2, "/data/ml-lab", 7 * GIB, 0);
        ml_lab.git = Some(GitState::Changed { count: 3 });
        let mut history = finding(
            6,
            Some(1),
            "Git history",
            "/data/web-app/.git",
            GIB,
            Risk::Protected,
        );
        history.group = Group::History;
        analysis(
            vec![
                project(1, "/data/web-app", 5 * GIB, 4 * GIB + 800 * MIB),
                ml_lab,
            ],
            vec![
                finding(
                    3,
                    Some(2),
                    "Python environment",
                    "/data/ml-lab/.venv",
                    5 * GIB,
                    Risk::Protected,
                ),
                finding(
                    4,
                    None,
                    "Cargo packages",
                    "/home/user/.cargo/registry",
                    900 * MIB,
                    Risk::Low,
                ),
                finding(
                    5,
                    Some(1),
                    "Next.js build output",
                    "/data/web-app/.next",
                    700 * MIB,
                    Risk::Low,
                ),
                finding(
                    7,
                    Some(1),
                    "npm packages",
                    "/data/web-app/node_modules",
                    4 * GIB,
                    Risk::Review,
                ),
                history,
            ],
        )
    }

    fn report(complete: bool) -> ScanReport {
        ScanReport {
            root: "/data".into(),
            allocated_bytes: 0,
            apparent_bytes: 0,
            file_count: 0,
            directory_count: 1,
            complete,
            unreadable_count: usize::from(!complete),
            unreadable: Vec::new(),
            excluded_count: 0,
            volume: None,
            vanished_count: 0,
            largest: Vec::new(),
            elapsed_ms: 0,
        }
    }

    fn render(complete: bool, top: usize, analysis: &Analysis) -> String {
        let mut out = Vec::new();
        write_table(&mut out, &report(complete), top, analysis).unwrap();
        String::from_utf8(out).unwrap()
    }

    const CLOSING: &str = "\
9.0 GiB can be freed at low risk, at least 12.0 GiB including what needs a look first.
Nothing was changed. reclaimfs clean moves things to the trash and asks first. --json has the reasons and the commands that bring things back.
";

    #[test]
    fn table_lists_projects_with_their_findings_and_then_the_rest() {
        let expected = "    FREES       SIZE  PROJECT
  4.8 GiB    5.0 GiB  /data/web-app
                        4.0 GiB  review     npm packages  node_modules
                      700.0 MiB  low        Next.js build output  .next
      0 B    7.0 GiB  /data/ml-lab  3 uncommitted changes
                        5.0 GiB  protected  Python environment  .venv

    FREES       SIZE  CACHES AND TOOLS
900.0 MiB  900.0 MiB  low        Cargo packages  /home/user/.cargo/registry

";
        assert_eq!(render(true, 20, &example()), format!("{expected}{CLOSING}"));
    }

    #[test]
    fn top_limits_the_projects_and_0_leaves_only_the_totals() {
        let text = render(true, 1, &example());
        assert!(text.contains("\nand 1 more project\n"), "{text}");
        assert!(!text.contains("ml-lab"), "{text}");
        assert!(text.contains("CACHES AND TOOLS"), "{text}");
        assert_eq!(render(true, 0, &example()), CLOSING);
    }

    #[test]
    fn an_incomplete_scan_and_unknown_amounts_are_never_shown_as_exact() {
        let mut found = example();
        found.projects[0].complete = false;
        found.projects[0].reclaimable = Reclaimable::AtLeast(GIB);
        found.projects[1].reclaimable = Reclaimable::Unknown;
        found.findings[0].reclaimable = Reclaimable::Unknown;
        found.findings[1].reclaimable = Reclaimable::Unknown;
        found.low_risk = Reclaimable::Unknown;
        let text = render(false, 1, &found);
        assert!(
            text.contains("\nat least 1.0 GiB   >5.0 GiB  /data/web-app\n"),
            "{text}"
        );
        assert!(text.contains("\nand at least 1 more project\n"), "{text}");
        assert!(text.contains("\n  unknown  900.0 MiB  low  "), "{text}");
        assert!(
            text.contains("\nAn unknown amount can be freed at low risk, at least 12.0 GiB "),
            "{text}"
        );
        let text = render(true, 2, &found);
        assert!(
            text.contains("\n         unknown    7.0 GiB  /data/ml-lab"),
            "{text}"
        );
        assert!(text.contains("  .venv (frees unknown)\n"), "{text}");

        found.low_risk = Reclaimable::Exact(GIB);
        let text = render(false, 0, &found);
        assert!(text.starts_with("At least 1.0 GiB can be freed"), "{text}");
    }

    #[test]
    fn the_state_of_a_project_follows_its_path() {
        let mut abandoned = project(1, "/data/cli-tool", GIB, 0);
        abandoned.git = Some(GitState::Unknown {
            reason: "Git is not installed".into(),
        });
        abandoned.issues = vec![Issue {
            kind: IssueKind::Abandoned,
            detail: "Nothing changed for a long time.".into(),
        }];
        abandoned.kept_by = Some("/data".into());
        let text = render(true, 20, &analysis(vec![abandoned], Vec::new()));
        assert!(
            text.contains("  /data/cli-tool  Git state unknown, possibly abandoned, kept\n"),
            "{text}"
        );
    }

    fn two_versions() -> ToolVersions {
        let installed = |version: &str| InstalledVersion {
            version: version.to_owned(),
            finding: id(4),
        };
        ToolVersions {
            name: "Rust",
            installed: vec![
                installed("1.100.1"),
                installed("1.85.0"),
                installed("1.85.0"),
            ],
        }
    }

    #[test]
    fn a_tool_in_several_versions_gets_a_line() {
        let mut found = example();
        found.versions = vec![two_versions()];
        let text = render(true, 20, &found);
        assert!(
            text.contains("\n\nRust is installed in 2 versions: 1.100.1, 1.85.0\n\n9.0 GiB"),
            "{text}"
        );
    }

    #[test]
    fn nothing_found_is_one_sentence() {
        let mut history = finding(1, None, "Git history", "/data/a.git", GIB, Risk::Protected);
        history.group = Group::History;
        let found = analysis(Vec::new(), vec![history]);
        assert_eq!(
            render(true, 20, &found),
            "No projects, caches or tools were found.\n"
        );
        assert_eq!(
            render(false, 0, &found),
            "No project, cache or tool was found in what could be read.\n"
        );
    }

    #[test]
    fn names_cannot_break_the_line_or_control_the_terminal() {
        let path = OsString::from_vec(b"/data/a\nb\x1b[2J\xff".to_vec());
        let mut odd = project(1, "/data/x", GIB, 0);
        odd.path = path.clone().into();
        let mut inside = PathBuf::from(&path);
        inside.push("c\nd");
        let loose = finding(3, None, "Cargo packages", path, MIB, Risk::Low);
        let own = finding(2, Some(1), "npm packages", inside, MIB, Risk::Low);
        let mut found = analysis(vec![odd], vec![own, loose]);
        let mut versions = two_versions();
        versions.installed[0].version = "1\x1b".to_owned();
        found.versions = vec![versions];
        let text = render(true, 20, &found);
        assert!(!text.contains('\x1b'), "{text}");
        assert!(text.contains("  c\\nd\n"), "{text}");
        assert_eq!(text.matches("/data/a\\nb\\u{1b}[2J\u{fffd}").count(), 2);
    }

    #[test]
    fn json_has_the_documented_fields_and_no_identifiers() {
        let mut found = example();
        found.versions = vec![two_versions()];
        let mut out = Vec::new();
        write_json(&mut out, &report(true), &found).unwrap();
        let value: Value = serde_json::from_slice(&out).unwrap();
        let fields = |value: &Value| -> BTreeSet<String> {
            value.as_object().unwrap().keys().cloned().collect()
        };
        let named = |names: &str| -> BTreeSet<String> {
            names.split_whitespace().map(str::to_owned).collect()
        };
        let finding_fields = named(
            "path detector title group ecosystem allocatedBytes complete modified reclaimable \
             confidence risk reasons evidence issues restoration cleanup",
        );

        assert_eq!(
            fields(&value),
            named(
                "root complete unreadableCount excludedCount projects findings categories \
                 versions lowRisk reclaimable"
            )
        );
        let web_app = &value["projects"][0];
        assert_eq!(
            fields(web_app),
            named(
                "name path ecosystems git allocatedBytes sourceBytes historyBytes dependencyBytes \
                 buildBytes complete reclaimable lastChange lastCommit issues keptBy findings"
            )
        );
        // With the history, which only the table leaves out.
        assert_eq!(web_app["findings"].as_array().unwrap().len(), 3);
        assert_eq!(fields(&web_app["findings"][0]), finding_fields);
        assert_eq!(value["findings"].as_array().unwrap().len(), 1);
        assert_eq!(fields(&value["findings"][0]), finding_fields);
        assert_eq!(
            value["versions"][0]["installed"][0],
            json!({ "version": "1.100.1", "path": "/home/user/.cargo/registry" })
        );
        assert_eq!(
            value["lowRisk"],
            json!({ "type": "exact", "bytes": 9 * GIB })
        );
    }
}
