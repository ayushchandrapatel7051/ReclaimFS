//! Decides what removing a finding could cost, by the rules in `docs/SAFETY.md`.

use super::finding::{Confidence, Group, Recognised, Risk};

/// What is known about a finding from what is around it and in it.
#[derive(Debug, Default)]
pub(super) struct Surroundings {
    /// Why nothing here may be removed, as sentences.
    pub(super) protected: Vec<String>,
    /// Why a person has to look first, as sentences.
    pub(super) review: Vec<String>,
}

/// The risk, and the reasons why it is not low.
pub(super) fn assess(recognised: &Recognised, around: Surroundings) -> (Risk, Vec<String>) {
    let Surroundings {
        mut protected,
        mut review,
    } = around;
    if recognised.group == Group::History {
        protected.insert(
            0,
            "ReclaimFS never removes the history of a repository.".into(),
        );
    }
    if !protected.is_empty() {
        return (Risk::Protected, protected);
    }
    if recognised.confidence != Confidence::Confirmed {
        review.push("Nothing in it proves what it is.".into());
    }
    if recognised.group == Group::Toolchain {
        review.push("It is an installed tool. Projects can depend on it.".into());
    }
    review.extend(
        recognised
            .issues
            .iter()
            .filter(|issue| issue.kind.prevents_restoring())
            .map(|issue| issue.detail.clone()),
    );
    review.extend(recognised.review.iter().cloned());
    if review.is_empty() {
        (Risk::Low, review)
    } else {
        (Risk::Review, review)
    }
}

#[cfg(test)]
mod tests {
    use super::super::finding::{Ecosystem, Issue, IssueKind};
    use super::*;

    fn packages() -> Recognised {
        Recognised::new("npm packages", Group::Dependencies, Ecosystem::Node)
    }

    fn risk(recognised: &Recognised) -> Risk {
        assess(recognised, Surroundings::default()).0
    }

    #[test]
    fn low_means_that_nothing_speaks_against_it() {
        let (risk, reasons) = assess(&packages(), Surroundings::default());
        assert_eq!((risk, reasons.len()), (Risk::Low, 0));
    }

    #[test]
    fn what_cannot_be_restored_or_is_only_inferred_needs_a_look() {
        let mut inferred = packages();
        inferred.confidence = Confidence::Inferred;
        assert_eq!(risk(&inferred), Risk::Review);

        for (kind, expected) in [
            (IssueKind::NoManifest, Risk::Review),
            (IssueKind::NoLockfile, Risk::Review),
            (IssueKind::LocalPackages, Risk::Review),
            (IssueKind::Broken, Risk::Low),
            (IssueKind::Incomplete, Risk::Low),
        ] {
            let mut found = packages();
            found.issues = vec![Issue::new(kind, "Something is missing.")];
            assert_eq!(risk(&found), expected, "{kind:?}");
        }
    }

    #[test]
    fn a_protection_wins_and_only_its_reasons_are_given() {
        let mut found = packages();
        found.review = vec!["Look at this.".into()];
        let around = Surroundings {
            protected: vec!["Somebody else owns it.".into()],
            review: vec!["And at this.".into()],
        };
        let (risk, reasons) = assess(&found, around);
        assert_eq!(risk, Risk::Protected);
        assert_eq!(reasons, ["Somebody else owns it."]);
    }

    #[test]
    fn history_is_always_protected_and_a_tool_always_needs_a_look() {
        let history = Recognised::new("Git history", Group::History, Ecosystem::Git);
        assert_eq!(risk(&history), Risk::Protected);
        let tool = Recognised::new("Rust toolchain", Group::Toolchain, Ecosystem::Rust);
        assert_eq!(risk(&tool), Risk::Review);
    }
}
