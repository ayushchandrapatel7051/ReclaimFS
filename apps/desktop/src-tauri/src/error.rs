//! The one form in which every command reports an error.

use std::error::Error;

use reclaimfs_core::duplicates::SearchError;
use reclaimfs_core::scan::ScanError;
use reclaimfs_core::settings::SettingsError;
use reclaimfs_core::snapshots::SnapshotError;
use reclaimfs_core::store::StoreError;
use reclaimfs_core::volumes::VolumeError;
use serde::Serialize;

/// What went wrong. The UI reacts to these and never to the message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub(crate) enum ErrorCode {
    VolumesUnreadable,
    UnknownRoot,
    RootUnavailable,
    ScanAlreadyRunning,
    ScanFailed,
    /// The result was replaced by that of a newer scan.
    UnknownScan,
    UnknownDirectory,
    /// The snapshot was removed, or it cannot be compared with this scan.
    UnknownSnapshot,
    /// The database with the snapshots cannot be used.
    HistoryUnavailable,
    /// The settings cannot be read or are not valid. Nothing is scanned or analysed then, because the
    /// user relies on what is in them.
    SettingsUnreadable,
    /// The settings are as they were before.
    SettingsNotSaved,
    /// The path or name cannot be entered in the settings.
    InvalidEntry,
}

/// An error as the UI receives it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct CommandError {
    pub(crate) code: ErrorCode,
    /// For display only.
    pub(crate) message: String,
}

impl CommandError {
    pub(crate) fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl From<VolumeError> for CommandError {
    fn from(error: VolumeError) -> Self {
        Self::new(ErrorCode::VolumesUnreadable, describe(&error))
    }
}

impl From<ScanError> for CommandError {
    fn from(error: ScanError) -> Self {
        let code = match error {
            ScanError::Root { .. } | ScanError::NotADirectory { .. } => ErrorCode::RootUnavailable,
            _ => ErrorCode::ScanFailed,
        };
        Self::new(code, describe(&error))
    }
}

impl From<SearchError> for CommandError {
    fn from(error: SearchError) -> Self {
        // A cancelled search is no error for the UI, so only failures get here.
        Self::new(ErrorCode::ScanFailed, describe(&error))
    }
}

impl From<SnapshotError> for CommandError {
    fn from(error: SnapshotError) -> Self {
        let code = match error {
            SnapshotError::Store(_) => ErrorCode::HistoryUnavailable,
            _ => ErrorCode::UnknownSnapshot,
        };
        Self::new(code, describe(&error))
    }
}

impl From<StoreError> for CommandError {
    fn from(error: StoreError) -> Self {
        Self::new(ErrorCode::HistoryUnavailable, describe(&error))
    }
}

impl From<SettingsError> for CommandError {
    fn from(error: SettingsError) -> Self {
        let code = match error {
            // Without a home directory only a change fails.
            SettingsError::Save { .. } | SettingsError::NoHome => ErrorCode::SettingsNotSaved,
            SettingsError::NotUnicode | SettingsError::Pattern(_) => ErrorCode::InvalidEntry,
            _ => ErrorCode::SettingsUnreadable,
        };
        Self::new(code, describe(&error))
    }
}

/// Joins an error and everything that caused it, for display.
pub(crate) fn describe(error: &dyn Error) -> String {
    let mut message = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        message.push_str(": ");
        message.push_str(&cause.to_string());
        source = cause.source();
    }
    message
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::path::PathBuf;

    use reclaimfs_core::scan::PatternError;
    use serde_json::json;

    use super::*;

    #[test]
    fn an_error_serializes_to_a_code_and_a_message_with_its_causes() {
        let error = CommandError::from(ScanError::Root {
            path: "/data".into(),
            source: io::Error::other("gone"),
        });
        assert_eq!(
            serde_json::to_value(&error).unwrap(),
            json!({ "code": "root_unavailable", "message": "could not open /data: gone" }),
        );
    }

    #[test]
    fn every_code_has_its_documented_name() {
        let codes = [
            ErrorCode::VolumesUnreadable,
            ErrorCode::UnknownRoot,
            ErrorCode::RootUnavailable,
            ErrorCode::ScanAlreadyRunning,
            ErrorCode::ScanFailed,
            ErrorCode::UnknownScan,
            ErrorCode::UnknownDirectory,
            ErrorCode::UnknownSnapshot,
            ErrorCode::HistoryUnavailable,
            ErrorCode::SettingsUnreadable,
            ErrorCode::SettingsNotSaved,
            ErrorCode::InvalidEntry,
        ];
        assert_eq!(
            serde_json::to_value(codes).unwrap(),
            json!([
                "volumes_unreadable",
                "unknown_root",
                "root_unavailable",
                "scan_already_running",
                "scan_failed",
                "unknown_scan",
                "unknown_directory",
                "unknown_snapshot",
                "history_unavailable",
                "settings_unreadable",
                "settings_not_saved",
                "invalid_entry",
            ]),
        );
    }

    #[test]
    fn every_error_of_the_settings_has_a_code() {
        let path = || PathBuf::from("/data/config.toml");
        let source = || io::Error::other("gone");
        let errors = [
            (SettingsError::NoHome, ErrorCode::SettingsNotSaved),
            (
                SettingsError::Read {
                    path: path(),
                    source: source(),
                },
                ErrorCode::SettingsUnreadable,
            ),
            (
                SettingsError::Invalid {
                    path: path(),
                    reason: "line 1".into(),
                },
                ErrorCode::SettingsUnreadable,
            ),
            (
                SettingsError::Save {
                    path: path(),
                    source: source(),
                },
                ErrorCode::SettingsNotSaved,
            ),
            (SettingsError::NotUnicode, ErrorCode::InvalidEntry),
            (
                SettingsError::Pattern(PatternError::Slash),
                ErrorCode::InvalidEntry,
            ),
        ];
        for (error, code) in errors {
            let shown = error.to_string();
            assert_eq!(CommandError::from(error).code, code, "{shown}");
        }
    }

    #[test]
    fn only_a_missing_or_wrong_root_is_unavailable() {
        let not_a_directory = ScanError::NotADirectory {
            path: "/data".into(),
        };
        assert_eq!(
            CommandError::from(not_a_directory).code,
            ErrorCode::RootUnavailable
        );
        assert_eq!(
            CommandError::from(ScanError::TooManyEntries).code,
            ErrorCode::ScanFailed
        );
    }
}
