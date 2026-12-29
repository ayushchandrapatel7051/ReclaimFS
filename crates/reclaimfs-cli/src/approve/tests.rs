use std::io::Cursor;
use std::path::PathBuf;

use reclaimfs_cleanup::ItemResult;
use reclaimfs_core::detect::Risk;
use reclaimfs_core::plan::LeftOut;
use reclaimfs_core::store::journal::ItemId;

use super::*;

const MIB: u64 = 1024 * 1024;

#[test]
fn only_a_whole_line_counts_as_typed() {
    let cases = [
        ("abcde\n", Some("abcde")),
        ("  abcde \n", Some("abcde")),
        ("\n", Some("")),
        // Ctrl-D, at once and after some letters.
        ("", None),
        ("abcde", None),
    ];
    for (typed, expected) in cases {
        let line = read_line(move || Cursor::new(typed), &CancelToken::default());
        assert_eq!(line.as_deref(), expected, "{typed:?}");
    }
}

#[test]
fn a_cancelled_prompt_reads_nothing() {
    let cancel = CancelToken::default();
    cancel.cancel();
    assert_eq!(read_line(|| Cursor::new("abcde\n"), &cancel), None);
}

fn item(path: &str) -> PreviewItem {
    PreviewItem {
        item: None,
        path: path.into(),
        what: "npm packages".to_owned(),
        goes_to: Some("/data/.Trash-1000".into()),
        stays: None,
        allocated_bytes: 2 * MIB,
        reclaimable: Reclaimable::AtLeast(MIB),
        risk: Risk::Review,
        reasons: vec!["It has no lockfile.".to_owned()],
        evidence: vec!["It holds a list of packages.".to_owned()],
        restoration: Restoration {
            command: Some("npm install".to_owned()),
            downloads: true,
        },
    }
}

fn preview(action: Action, items: Vec<PreviewItem>) -> CleanupPreview {
    CleanupPreview {
        action,
        code: "abcde".to_owned(),
        items,
        left_out: vec![LeftOut {
            path: "/data/ml-lab/.venv".into(),
            allocated_bytes: MIB,
            reasons: vec!["It has uncommitted changes.".to_owned()],
        }],
        freed_now: Reclaimable::Exact(0),
        freed_after_emptying: Reclaimable::Unknown,
        expires_at: 0,
    }
}

fn shown(preview: &CleanupPreview) -> String {
    let mut out = Vec::new();
    write_preview(&mut out, preview).unwrap();
    String::from_utf8(out).unwrap()
}

#[test]
fn the_preview_says_everything_about_every_item_and_what_stays() {
    let mut unknown = item("/data/cli-tool/node_modules");
    unknown.reclaimable = Reclaimable::Unknown;
    let text = shown(&preview(
        Action::Trash,
        vec![item("/data/web-app/node_modules"), unknown],
    ));
    let expected = "2 folders to move to the trash:

/data/web-app/node_modules
  npm packages, 2.0 MiB on disk, frees at least 1.0 MiB
  Risk: review
  Look first: It has no lockfile.
  Known by: It holds a list of packages.
  To get it back: run npm install (downloads)
  Goes to: /data/.Trash-1000

/data/cli-tool/node_modules
  npm packages, 2.0 MiB on disk, how much it frees is unknown
";
    assert!(text.starts_with(expected), "{text}");
    let end = "
Left out, these stay:

/data/ml-lab/.venv  (1.0 MiB)
  It has uncommitted changes.

Freed now: 0 B. Moving to the trash frees nothing.
Freed after emptying the trash: unknown
Only your own programs can be checked for whether they use one of these.
";
    assert!(text.ends_with(end), "{text}");
}

#[test]
fn an_upper_limit_is_explained() {
    let mut given = preview(Action::Trash, vec![item("/data/web-app/node_modules")]);
    given.freed_after_emptying = Reclaimable::AtMost(3 * MIB);
    let text = shown(&given);
    let expected = "Freed after emptying the trash: up to 3.0 MiB
This filesystem can compress files and let them share disk space, so less may come back.
";
    assert!(text.contains(expected), "{text}");
}

#[test]
fn names_cannot_control_the_terminal() {
    let mut odd = item("/data/a\nb\x1b[2J");
    odd.what = "\x1b]0;x".to_owned();
    odd.reasons = vec!["\r".to_owned()];
    odd.evidence = vec!["\x1b[1A".to_owned()];
    odd.stays = Some(PathBuf::from("/data/\x1b"));
    odd.goes_to = Some(PathBuf::from("/data/\x07"));
    let mut given = preview(Action::Trash, vec![odd]);
    given.left_out[0].path = "/data/\x1b".into();
    given.left_out[0].reasons = vec!["\x1b".to_owned()];
    let text = shown(&given);
    assert!(
        !text.chars().any(|c| c.is_control() && c != '\n'),
        "{text:?}"
    );

    let report = RunReport {
        action: Action::Trash,
        items: vec![ItemResult {
            item: ItemId(1),
            path: "/data/\x1b".into(),
            what: String::new(),
            allocated_bytes: 0,
            state: ItemState::Failed,
            detail: Some("\x1b".to_owned()),
        }],
        stopped: Some("\x1b".to_owned()),
        expected: Reclaimable::Exact(0),
        measured_bytes: None,
    };
    let mut out = Vec::new();
    write_report(&mut out, &report, &given).unwrap();
    assert!(!out.contains(&0x1b), "{}", String::from_utf8_lossy(&out));
}

#[test]
fn the_question_says_what_happens() {
    let mut copy = item("/data/b");
    copy.stays = Some("/data/a".into());
    let cases = [
        (
            preview(Action::Trash, vec![item("/a"), item("/b"), item("/c")]),
            "Type abcde to move 3 folders to the trash:",
        ),
        (
            preview(Action::Restore, vec![copy.clone()]),
            "Type abcde to put 1 file back:",
        ),
        (
            preview(Action::Purge, vec![item("/a"), copy]),
            "This cannot be undone. Type abcde to remove 2 items for good:",
        ),
    ];
    for (given, expected) in cases {
        assert_eq!(question(&given), expected);
    }
}

#[test]
fn a_purge_says_when_less_came_back() {
    let mut report = RunReport {
        action: Action::Purge,
        items: Vec::new(),
        stopped: None,
        expected: Reclaimable::Exact(2 * MIB),
        measured_bytes: Some(MIB),
    };
    let written = |report: &RunReport| {
        let mut out = Vec::new();
        write_freed(&mut out, report).unwrap();
        String::from_utf8(out).unwrap()
    };
    let text = written(&report);
    assert!(text.contains("has grown by: 1.0 MiB"), "{text}");
    assert!(text.contains("Less can come back"), "{text}");
    report.measured_bytes = None;
    let text = written(&report);
    assert!(text.contains("has grown by: unknown"), "{text}");
    assert!(!text.contains("Less can come back"), "{text}");
}

/// Without this, the second Ctrl-C of an impatient person would end the process in the middle of a
/// step. It would take this test with it.
#[test]
fn during_a_run_a_second_ctrl_c_does_not_end_the_process() {
    let interrupt = Interrupt::listen().unwrap();
    interrupt.only_stop_between_items().unwrap();
    for _ in 0..2 {
        signal_hook::low_level::raise(SIGINT).unwrap();
    }
    assert!(interrupt.token().is_cancelled());
}
