//! Patterns for the names of files and directories.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::str::FromStr;

use thiserror::Error;

/// A pattern for a single name. `*` stands for any characters, also for none, and `?` for exactly one.
/// Upper and lower case differ, as they do in names.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NamePattern(String);

/// Why a text cannot be used as a [`NamePattern`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum PatternError {
    /// There is nothing in it.
    #[error("the name is empty")]
    Empty,
    /// It has a slash, which no name can have.
    #[error("a name cannot contain a slash")]
    Slash,
    /// It would leave nothing to scan.
    #[error("it matches every name")]
    MatchesEverything,
}

impl NamePattern {
    /// Whether the whole name fits the pattern.
    #[must_use]
    pub fn matches(&self, name: &OsStr) -> bool {
        let (mut pattern, mut name) = (self.0.as_bytes(), name.as_bytes());
        // Where to go on if what follows the last star does not fit: the star then takes one more
        // character.
        let mut last_star: Option<(&[u8], &[u8])> = None;
        loop {
            match pattern.split_first() {
                Some((b'*', rest)) => {
                    last_star = Some((rest, name));
                    pattern = rest;
                    continue;
                }
                Some((b'?', rest)) if !name.is_empty() => {
                    pattern = rest;
                    name = after_character(name);
                    continue;
                }
                Some((byte, rest)) if name.first() == Some(byte) => {
                    pattern = rest;
                    name = &name[1..];
                    continue;
                }
                None if name.is_empty() => return true,
                _ => {}
            }
            let Some((after_star, taken_from)) = last_star else {
                return false;
            };
            if taken_from.is_empty() {
                return false;
            }
            name = after_character(taken_from);
            last_star = Some((after_star, name));
            pattern = after_star;
        }
    }

    /// The pattern as it was written.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The rest of a name after its first character. A byte that is not valid UTF-8 counts as one.
fn after_character(name: &[u8]) -> &[u8] {
    let continues = |byte: &&u8| matches!(byte, 0x80..=0xBF);
    let length = match name.first() {
        Some(0xC0..) => 1 + name[1..].iter().take(3).take_while(continues).count(),
        _ => 1,
    };
    name.get(length..).unwrap_or_default()
}

impl FromStr for NamePattern {
    type Err = PatternError;

    fn from_str(text: &str) -> Result<Self, PatternError> {
        if text.is_empty() {
            Err(PatternError::Empty)
        } else if text.contains('/') {
            Err(PatternError::Slash)
        } else if text.contains('*') && text.chars().all(|c| matches!(c, '*' | '?')) {
            Err(PatternError::MatchesEverything)
        } else {
            Ok(Self(text.to_owned()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matches(pattern: &str, name: &str) -> bool {
        pattern
            .parse::<NamePattern>()
            .unwrap()
            .matches(OsStr::new(name))
    }

    #[test]
    fn without_a_star_the_whole_name_has_to_be_the_same() {
        assert!(matches("backups", "backups"));
        for other in ["backup", "backups2", "old-backups", "Backups", ""] {
            assert!(!matches("backups", other), "{other}");
        }
    }

    #[test]
    fn a_star_stands_for_any_characters_and_for_none() {
        for name in ["a.iso", ".iso", "a.iso.iso", "Übersicht.iso"] {
            assert!(matches("*.iso", name), "{name}");
        }
        for name in ["a.iso.gz", "iso", "a.ISO"] {
            assert!(!matches("*.iso", name), "{name}");
        }
        assert!(matches("log*2026*gz", "log-2025-2026-01.2026.gz"));
        assert!(!matches("log*2026*gz", "log-2025.gz"));
        assert!(matches("a**b", "ab"));
        assert!(matches("*a*a*a*b", &format!("{}b", "a".repeat(200))));
        assert!(!matches("*a*a*a*b", &"a".repeat(200)));
    }

    #[test]
    fn a_question_mark_stands_for_one_character_of_any_script() {
        assert!(matches("img-?.png", "img-1.png"));
        assert!(matches("img-?.png", "img-写.png"));
        assert!(!matches("img-?.png", "img-.png"));
        assert!(!matches("img-?.png", "img-12.png"));
        assert!(matches("a*??", "a写真"));
        assert!(!matches("a*??", "a写"));
        // A byte that is no character of its own.
        let pattern: NamePattern = "a?c".parse().unwrap();
        assert!(pattern.matches(OsStr::from_bytes(b"a\xFFc")));
        assert!(!pattern.matches(OsStr::from_bytes(b"a\xFF\xFFc")));
    }

    #[test]
    fn what_could_never_match_or_would_match_everything_is_refused() {
        let error = |text: &str| text.parse::<NamePattern>().unwrap_err();
        assert_eq!(error(""), PatternError::Empty);
        assert_eq!(error("cache/tmp"), PatternError::Slash);
        for text in ["*", "**", "?*", "*??"] {
            assert_eq!(error(text), PatternError::MatchesEverything, "{text}");
        }
    }
}
