//! The one form in which every command reports an error.

use std::error::Error;

use reclaimfs_core::scan::ScanError;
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

/// Joins an error and everything that caused it, for display.
fn describe(error: &dyn Error) -> String {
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
            ]),
        );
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
