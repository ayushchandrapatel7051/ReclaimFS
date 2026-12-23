//! The `duplicates` command: files below a directory that have the same content, and what keeping one
//! of each would free.

use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Args;
use reclaimfs_core::detect::{AnalysisOptions, Places, Reclaimable, analyse};
use reclaimfs_core::duplicates::{
    self, DuplicateFile, DuplicateGroup, DuplicateReport, Listed, Protection, SMALLEST_LIMIT,
    SearchError, SearchOptions, SearchProgress, SearchStep,
};
use reclaimfs_core::scan::{CancelToken, Scan, ScanReport};
use reclaimfs_core::settings::Settings;
use serde_json::{Value, json};

use crate::format::{iec, printable};
use crate::scan::{self, Stdout, Target, now};
use crate::snapshots::open_store;
use crate::summary::{counted, grouped};
use crate::{CliError, EXIT_CODES, size, with_causes};

/// The most files of a group that the text lists. JSON has all of them.
const FILES_SHOWN: usize = 10;
/// The most other names of a file that the text mentions.
const NAMES_SHOWN: usize = 2;

/// Why a file has to stay, in a few words for its line.
fn short_reason(protection: Protection) -> &'static str {
    match protection {
        Protection::Kept => "kept",
        Protection::OtherUser => "another owner",
    }
}

#[derive(Debug, Args)]
#[command(after_help = EXIT_CODES)]
pub(crate) struct DuplicatesArgs {
    #[command(flatten)]
    target: Target,
    /// Compare only files that are at least SIZE long, such as 500K or 10M
    ///
    /// The smallest possible SIZE is 64K. SIZE is a whole number of bytes, or a number with a unit.
    /// K, M, G, T and KiB, MiB, GiB, TiB are powers of 1024. KB, MB, GB, TB are powers of 1000.
    #[arg(
        long,
        value_name = "SIZE",
        default_value = "1M",
        value_parser = min_size,
        // So that `-1M` is refused as a size and not taken for an unknown option.
        allow_hyphen_values = true
    )]
    min_size: u64,
    /// How many groups of equal files to list, those that free the most first, 0 for only the total
    #[arg(long, value_name = "N", default_value_t = 20)]
    top: usize,
    /// Print JSON with exact byte counts instead of text
    #[arg(long)]
    json: bool,
}

fn min_size(text: &str) -> Result<u64, String> {
    let bytes = size::parse(text).map_err(|error| error.to_string())?;
    // Not raised without a word: the result would not be what was asked for.
    if bytes < SMALLEST_LIMIT {
        return Err(format!(
            "the smallest size that can be compared is {}, use 64K or more",
            iec(SMALLEST_LIMIT)
        ));
    }
    Ok(bytes)
}

pub(crate) fn run(args: &DuplicatesArgs) -> Result<ExitCode, CliError> {
    let search = |scan: &Scan, settings: &Settings, cancel: &CancelToken| {
        search(args, scan, settings, cancel)
    };
    let print = |out: &mut Stdout, _: &Scan, scanned: &ScanReport, found: DuplicateReport| {
        if args.json {
            write_json(out, scanned, &found)
        } else {
            write_text(out, scanned.complete, args.top, &found)
        }
    };
    scan::run_and_print(&args.target, 0, args.json, false, search, print)
}

/// Compares the files of the scan. `None` if it was cancelled.
fn search(
    args: &DuplicatesArgs,
    scan: &Scan,
    settings: &Settings,
    cancel: &CancelToken,
) -> Result<Option<DuplicateReport>, CliError> {
    let now = now();
    let analysis_options = AnalysisOptions {
        places: Places::current(),
        keep: settings.kept_folders(),
        now,
    };
    let analysis = scan::with_status("Looking for folders of programs…", || {
        analyse(scan, &analysis_options, cancel)
    });
    let Ok(analysis) = analysis else {
        return Ok(None);
    };

    let (mut store, no_store) = match open_store() {
        Ok(store) => (Some(store), None),
        Err(error) => {
            let problem = with_causes(&error);
            warn_about_store(&problem);
            (None, Some(problem))
        }
    };
    let options = SearchOptions {
        min_bytes: args.min_size,
        threads: None,
        now,
    };
    let found = duplicates::find(
        scan,
        &analysis.managed,
        &options,
        store.as_mut(),
        cancel,
        |progress| scan::show_status(&progress_line(&progress)),
    );
    scan::show_status("");
    let found = match found {
        Err(SearchError::Cancelled) => return Ok(None),
        found => found?,
    };

    let listed = Listed {
        offset: 0,
        groups: args.top,
        files: usize::MAX,
    };
    let mut report = found.report(scan, &analysis_options.keep, listed);
    if let Some(problem) = &report.store_problem {
        warn_about_store(problem);
    }
    report.store_problem = report.store_problem.or(no_store);
    Ok(Some(report))
}

/// The search works without the database, so this is no error.
pub(crate) fn warn_about_store(problem: &str) {
    // Nothing useful is left to do when stderr is gone.
    let _ = writeln!(
        io::stderr(),
        "reclaimfs: the next search has to read the same files again: {}",
        printable(problem.as_ref()),
    );
}

/// Has no path in it, like the line of the scan.
pub(crate) fn progress_line(progress: &SearchProgress) -> String {
    match progress.step {
        SearchStep::Comparing => format!(
            "Comparing files: {} of {}",
            grouped(progress.done_files),
            grouped(progress.total_files),
        ),
        SearchStep::Reading => format!(
            "Reading files: {} of {}",
            iec(progress.done_bytes),
            iec(progress.total_bytes),
        ),
    }
}

/// The report of the core, with what the scan could not see. The identifiers of the core are left
/// out: they mean nothing outside this process.
fn write_json(
    out: &mut impl Write,
    scanned: &ScanReport,
    found: &DuplicateReport,
) -> io::Result<()> {
    let mut value = serde_json::to_value(found)?;
    let files = value["groups"]
        .as_array_mut()
        .into_iter()
        .flatten()
        .filter_map(|group| group["files"].as_array_mut())
        .flatten()
        .filter_map(Value::as_object_mut);
    for file in files {
        file.remove("id");
        file.remove("directory");
    }
    if let Some(object) = value.as_object_mut() {
        object.insert("root".to_owned(), json!(scanned.root.to_string_lossy()));
        object.insert("complete".to_owned(), json!(scanned.complete));
        object.insert(
            "unreadableDirectoryCount".to_owned(),
            json!(scanned.unreadable_count),
        );
        object.insert("excludedCount".to_owned(), json!(scanned.excluded_count));
    }
    serde_json::to_writer_pretty(&mut *out, &value)?;
    writeln!(out)
}

/// Writes the result in a sentence, then the groups, then what was left aside. `complete` says
/// whether the scan could read every directory.
fn write_text(
    out: &mut impl Write,
    complete: bool,
    top: usize,
    found: &DuplicateReport,
) -> io::Result<()> {
    // What could not be read can hold more copies.
    let partial = !complete || found.unreadable_count > 0;
    write_result(out, partial, found)?;
    for group in &found.groups {
        writeln!(out)?;
        write_group(out, group)?;
    }
    let more = found.group_count.saturating_sub(found.groups.len());
    if top > 0 && more > 0 {
        let groups = counted(more as u64, "more group is", "more groups are");
        writeln!(
            out,
            "\n{groups} not shown. --top {} shows all of them.",
            found.group_count,
        )?;
    }

    writeln!(out)?;
    if found.left_out_bytes > 0 {
        writeln!(
            out,
            "{} in folders of programs was left out.",
            iec(found.left_out_bytes)
        )?;
    }
    if found.unreadable_count > 0 {
        let files = counted(found.unreadable_count, "file", "files");
        writeln!(
            out,
            "{files} could not be read. Copies of them can be missing here."
        )?;
    }
    if found.changed_count > 0 {
        let files = counted(
            found.changed_count,
            "file changed meanwhile and was",
            "files changed meanwhile and were",
        );
        writeln!(out, "{files} not compared.")?;
    }
    writeln!(
        out,
        "Nothing was removed or changed. reclaimfs clean --copy can move an extra copy to the trash."
    )
}

/// The one or two sentences at the top.
fn write_result(out: &mut impl Write, partial: bool, found: &DuplicateReport) -> io::Result<()> {
    if found.group_count == 0 {
        let read = if partial || found.changed_count > 0 {
            " that could be compared"
        } else {
            ""
        };
        return writeln!(
            out,
            "No two files of {} or more{read} have the same content.",
            iec(found.min_bytes)
        );
    }

    let at_least = if partial { "At least " } else { "" };
    let files = counted(found.file_count as u64, "file", "files");
    if found.group_count == 1 {
        write!(out, "{at_least}{files} have the same content. ")?;
    } else {
        let groups = grouped(found.group_count as u64);
        write!(
            out,
            "{at_least}{groups} groups with {files} have the same content. "
        )?;
    }
    let stays = if found.group_count == 1 {
        "if one of them stays"
    } else {
        "if one file of each group stays"
    };
    match found.reclaimable {
        Reclaimable::Exact(0) if !partial => {
            writeln!(out, "Removing the extra ones would free nothing.")
        }
        Reclaimable::Exact(bytes) if !partial => {
            writeln!(out, "{} comes back {stays}.", iec(bytes))
        }
        Reclaimable::Exact(bytes) | Reclaimable::AtLeast(bytes) if bytes > 0 => {
            writeln!(out, "At least {} comes back {stays}.", iec(bytes))
        }
        _ => writeln!(out, "How much comes back {stays} is unknown."),
    }
}

/// What the group frees, and its files.
fn write_group(out: &mut impl Write, group: &DuplicateGroup) -> io::Result<()> {
    let frees = match group.reclaimable {
        Reclaimable::Exact(0) => "nothing".to_owned(),
        Reclaimable::Exact(bytes) => iec(bytes),
        Reclaimable::AtLeast(bytes) => format!("at least {}", iec(bytes)),
        Reclaimable::AtMost(bytes) => format!("up to {}", iec(bytes)),
        Reclaimable::Unknown => "an unknown amount".to_owned(),
    };
    writeln!(
        out,
        "Frees {frees}: {} of {} each",
        counted(group.file_count as u64, "file", "files"),
        iec(group.apparent_bytes),
    )?;
    // Said once for the group, not behind every path.
    let for_all = reason_for_all(&group.files);
    if let Some(sentence) = for_all {
        writeln!(out, "{sentence}")?;
    } else if group.reclaimable == Reclaimable::Exact(0) {
        writeln!(out, "{}", why_nothing(&group.files))?;
    }

    // One file more takes no more room than the line that would stand for it.
    let shown = if group.files.len() <= FILES_SHOWN + 1 {
        group.files.len()
    } else {
        FILES_SHOWN
    };
    for file in group.files.iter().take(shown) {
        let notes = notes(file, for_all.is_none());
        let notes = if notes.is_empty() {
            notes
        } else {
            format!("  ({notes})")
        };
        writeln!(out, "  {}{notes}", printable(file.path.as_os_str()))?;
    }
    let more = group.file_count.saturating_sub(shown);
    if more > 0 {
        let files = counted(more as u64, "more file", "more files");
        writeln!(out, "  and {files}, --json lists them all")?;
    }
    Ok(())
}

/// Why every one of these files has to stay, as a sentence, if it is the same reason for all.
fn reason_for_all(files: &[DuplicateFile]) -> Option<&'static str> {
    let first = files.first()?.protected?;
    let same = files.iter().all(|file| file.protected == Some(first));
    same.then_some(match first {
        Protection::Kept => "All of them are in folders that you chose to keep.",
        Protection::OtherUser => "All of them belong to another user.",
    })
}

/// Why removing all files of a group but one frees no space.
fn why_nothing(files: &[DuplicateFile]) -> &'static str {
    if files.iter().all(|file| file.protected.is_some()) {
        "All of them have to stay."
    } else if files.iter().any(|file| file.outside_name_count > 0) {
        "Names outside of the scanned folder keep the space in use."
    } else if files.iter().any(|file| file.shares_space) {
        "They share their disk space."
    } else {
        "Removing them would free no space."
    }
}

/// What to know about one file before it is removed, in few words.
fn notes(file: &DuplicateFile, with_reason: bool) -> String {
    let mut notes = Vec::new();
    if let Some(protection) = file.protected.filter(|_| with_reason) {
        notes.push(short_reason(protection).to_owned());
    }
    if file.other_name_count > 0 {
        let named: Vec<PathBuf> = file.other_names.iter().take(NAMES_SHOWN).cloned().collect();
        let more = file.other_name_count.saturating_sub(named.len());
        let mut text = format!(
            "also named {}",
            named
                .iter()
                .map(|name| printable(name.as_os_str()))
                .collect::<Vec<_>>()
                .join(", ")
        );
        if more > 0 {
            text = format!("{text} and {} more", grouped(more as u64));
        }
        notes.push(text);
    }
    if file.outside_name_count > 0 {
        notes.push(format!(
            "{} outside of the scanned folder",
            counted(file.outside_name_count, "name", "names")
        ));
    }
    if file.shares_space {
        notes.push("shares disk space".to_owned());
    }
    notes.join("; ")
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    use reclaimfs_core::duplicates::USUAL_LIMIT;

    use super::*;

    const MIB: u64 = 1024 * 1024;

    fn file(path: impl Into<PathBuf>) -> DuplicateFile {
        DuplicateFile {
            id: serde_json::from_value(json!(1)).unwrap(),
            directory: serde_json::from_value(json!(0)).unwrap(),
            path: path.into(),
            allocated_bytes: MIB,
            modified: 0,
            other_names: Vec::new(),
            other_name_count: 0,
            outside_name_count: 0,
            shares_space: false,
            protected: None,
        }
    }

    fn group(reclaimable: Reclaimable, files: Vec<DuplicateFile>) -> DuplicateGroup {
        DuplicateGroup {
            apparent_bytes: MIB,
            reclaimable,
            file_count: files.len(),
            files,
        }
    }

    fn pair(reclaimable: Reclaimable) -> DuplicateGroup {
        group(reclaimable, vec![file("/data/a"), file("/data/b")])
    }

    fn report(reclaimable: Reclaimable, groups: Vec<DuplicateGroup>) -> DuplicateReport {
        DuplicateReport {
            min_bytes: MIB,
            group_count: groups.len(),
            file_count: groups.iter().map(|group| group.file_count).sum(),
            reclaimable,
            groups,
            left_out_bytes: 0,
            unreadable_count: 0,
            changed_count: 0,
            read_bytes: 0,
            elapsed_ms: 0,
            store_problem: None,
        }
    }

    fn render(complete: bool, top: usize, found: &DuplicateReport) -> String {
        let mut out = Vec::new();
        write_text(&mut out, complete, top, found).unwrap();
        String::from_utf8(out).unwrap()
    }

    fn first_line(complete: bool, found: &DuplicateReport) -> String {
        let text = render(complete, 20, found);
        text.lines().next().unwrap().to_owned()
    }

    #[test]
    fn the_default_size_is_the_usual_limit_of_a_search() {
        assert_eq!(min_size("1M"), Ok(USUAL_LIMIT));
        assert_eq!(min_size("64K"), Ok(SMALLEST_LIMIT));
    }

    #[test]
    fn the_first_line_never_claims_more_than_is_known() {
        let one = |amount| report(amount, vec![pair(amount)]);
        let cases = [
            (
                true,
                Reclaimable::Exact(MIB),
                "2 files have the same content. 1.0 MiB comes back if one of them stays.",
            ),
            (
                true,
                Reclaimable::AtLeast(MIB),
                "2 files have the same content. At least 1.0 MiB comes back if one of them stays.",
            ),
            (
                true,
                Reclaimable::Unknown,
                "2 files have the same content. How much comes back if one of them stays is unknown.",
            ),
            (
                true,
                Reclaimable::Exact(0),
                "2 files have the same content. Removing the extra ones would free nothing.",
            ),
            (
                false,
                Reclaimable::Exact(MIB),
                "At least 2 files have the same content. At least 1.0 MiB comes back if one of them \
                 stays.",
            ),
            (
                false,
                Reclaimable::Exact(0),
                "At least 2 files have the same content. How much comes back if one of them stays \
                 is unknown.",
            ),
        ];
        for (complete, amount, expected) in cases {
            assert_eq!(first_line(complete, &one(amount)), expected);
        }

        let groups = vec![pair(Reclaimable::Exact(MIB)), pair(Reclaimable::Exact(MIB))];
        assert_eq!(
            first_line(true, &report(Reclaimable::Exact(2 * MIB), groups)),
            "2 groups with 4 files have the same content. 2.0 MiB comes back if one file of each \
             group stays."
        );
    }

    #[test]
    fn nothing_found_says_what_was_searched_and_what_was_missed() {
        let mut found = report(Reclaimable::Exact(0), Vec::new());
        assert_eq!(
            render(true, 20, &found),
            "No two files of 1.0 MiB or more have the same content.\n\n\
             Nothing was removed or changed. reclaimfs clean --copy can move an extra copy to the trash.\n"
        );
        found.unreadable_count = 1;
        found.changed_count = 2;
        found.left_out_bytes = 3 * MIB;
        assert_eq!(
            render(true, 20, &found),
            "No two files of 1.0 MiB or more that could be compared have the same content.\n\n\
             3.0 MiB in folders of programs was left out.\n\
             1 file could not be read. Copies of them can be missing here.\n\
             2 files changed meanwhile and were not compared.\n\
             Nothing was removed or changed. reclaimfs clean --copy can move an extra copy to the trash.\n"
        );
    }

    #[test]
    fn a_group_that_frees_nothing_says_why() {
        let with = |change: fn(&mut DuplicateFile)| {
            let mut files = vec![file("/data/a"), file("/data/b")];
            files.iter_mut().for_each(change);
            why_nothing(&files)
        };
        assert_eq!(
            with(|file| file.protected = Some(Protection::OtherUser)),
            "All of them have to stay."
        );
        assert_eq!(
            with(|file| file.outside_name_count = 1),
            "Names outside of the scanned folder keep the space in use."
        );
        assert_eq!(
            with(|file| file.shares_space = true),
            "They share their disk space."
        );
        let text = render(
            true,
            20,
            &report(Reclaimable::Exact(0), vec![pair(Reclaimable::Exact(0))]),
        );
        assert!(
            text.contains("\nFrees nothing: 2 files of 1.0 MiB each\nRemoving them would"),
            "{text}"
        );
    }

    #[test]
    fn a_reason_that_all_files_share_is_said_once() {
        let mut files = vec![file("/data/a"), file("/data/b")];
        for file in &mut files {
            file.protected = Some(Protection::OtherUser);
        }
        let groups = vec![group(Reclaimable::Exact(0), files)];
        let text = render(true, 20, &report(Reclaimable::Exact(0), groups));
        assert!(
            text.contains("each\nAll of them belong to another user.\n  /data/a\n  /data/b\n"),
            "{text}"
        );
    }

    #[test]
    fn notes_follow_the_path_they_are_about() {
        let mut kept = file("/data/a");
        kept.protected = Some(Protection::Kept);
        let mut linked = file("/data/b");
        linked.other_names = vec!["/data/c".into(), "/data/d".into(), "/data/e".into()];
        linked.other_name_count = 3;
        linked.outside_name_count = 2;
        linked.shares_space = true;
        let mut other = file("/data/f");
        other.protected = Some(Protection::OtherUser);
        let groups = vec![group(Reclaimable::Unknown, vec![kept, linked, other])];
        let text = render(true, 20, &report(Reclaimable::Unknown, groups));
        assert!(
            text.contains(
                "Frees an unknown amount: 3 files of 1.0 MiB each\n  \
                 /data/a  (kept)\n  \
                 /data/b  (also named /data/c, /data/d and 1 more; 2 names outside of the scanned \
                 folder; shares disk space)\n  \
                 /data/f  (another owner)\n"
            ),
            "{text}"
        );
    }

    #[test]
    fn long_lists_are_cut_and_say_how_much_is_missing() {
        let files: Vec<_> = (0..25).map(|n| file(format!("/data/{n:02}"))).collect();
        let mut found = report(
            Reclaimable::AtLeast(MIB),
            vec![group(Reclaimable::AtLeast(MIB), files)],
        );
        found.group_count = 1_201;
        let text = render(true, 1, &found);
        assert!(
            text.contains("\nFrees at least 1.0 MiB: 25 files"),
            "{text}"
        );
        assert!(
            text.contains("  /data/09\n  and 15 more files, --json lists them all\n"),
            "{text}"
        );
        assert!(
            text.contains("\n1,200 more groups are not shown. --top 1201 shows all of them.\n"),
            "{text}"
        );
        found.groups.clear();
        let total = render(true, 0, &found);
        assert_eq!(total.lines().count(), 3, "{total}");
    }

    #[test]
    fn paths_cannot_break_the_line_or_control_the_terminal() {
        let path = OsString::from_vec(b"/data/a\nb\x1b[2J\xff".to_vec());
        let mut linked = file(path.clone());
        linked.other_names = vec![path.into()];
        linked.other_name_count = 1;
        let groups = vec![group(Reclaimable::Exact(MIB), vec![linked])];
        let text = render(true, 20, &report(Reclaimable::Exact(MIB), groups));
        let safe = "/data/a\\nb\\u{1b}[2J\u{fffd}";
        assert!(
            text.contains(&format!("\n  {safe}  (also named {safe})\n")),
            "{text}"
        );
    }

    #[test]
    fn the_status_line_counts_files_first_and_then_bytes() {
        let mut progress = SearchProgress {
            step: SearchStep::Comparing,
            done_files: 1_234,
            total_files: 5_678,
            done_bytes: 12 * 1024 * MIB,
            total_bytes: 45 * 1024 * MIB,
        };
        assert_eq!(progress_line(&progress), "Comparing files: 1,234 of 5,678");
        progress.step = SearchStep::Reading;
        assert_eq!(
            progress_line(&progress),
            "Reading files: 12.0 GiB of 45.0 GiB"
        );
    }
}
