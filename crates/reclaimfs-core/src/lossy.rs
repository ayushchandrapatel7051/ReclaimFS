//! Serialization of names and paths for display.

use std::ffi::OsStr;

use serde::Serializer;

/// Serializes a path or name for display. Bytes that are not valid UTF-8 are replaced, so the result
/// must never be turned back into a path.
pub(crate) fn serialize<T, S>(value: &T, serializer: S) -> Result<S::Ok, S::Error>
where
    T: AsRef<OsStr>,
    S: Serializer,
{
    serializer.serialize_str(&value.as_ref().to_string_lossy())
}

/// The same for a list.
pub(crate) fn serialize_all<T, S>(values: &[T], serializer: S) -> Result<S::Ok, S::Error>
where
    T: AsRef<OsStr>,
    S: Serializer,
{
    serializer.collect_seq(values.iter().map(|value| value.as_ref().to_string_lossy()))
}

/// The same for a path that may be missing.
#[expect(clippy::ref_option, reason = "serde passes a field by reference")]
pub(crate) fn serialize_optional<T, S>(value: &Option<T>, serializer: S) -> Result<S::Ok, S::Error>
where
    T: AsRef<OsStr>,
    S: Serializer,
{
    match value {
        Some(value) => serialize(value, serializer),
        None => serializer.serialize_none(),
    }
}
