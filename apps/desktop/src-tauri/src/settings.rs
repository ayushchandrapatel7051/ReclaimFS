//! The settings, as the UI shows and changes them.

use std::path::{Path, PathBuf};

use reclaimfs_core::portable::PortableError;
use reclaimfs_core::settings::{Settings, SettingsError, SettingsFile};
use serde::Serialize;

/// What the user chose.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub(crate) struct SettingsReport {
    /// The file they are in, for display only. Empty if there is none, for lack of a home directory.
    pub(crate) file: String,
    /// The folder `reclaimfs-data` next to the program that holds everything, for display only.
    /// `None` if the app is not portable.
    pub(crate) portable_folder: Option<String>,
    /// What scans leave out: an absolute path, or a name in which `*` and `?` stand for other characters.
    pub(crate) exclude: Vec<String>,
    /// Folders in which nothing is suggested for removal. Scans still measure them.
    pub(crate) keep: Vec<String>,
    /// Whether every finished scan is saved as a snapshot.
    pub(crate) snapshots: bool,
}

/// Where the settings of the user are. Without a home directory there are none: then the defaults
/// apply, and nothing can be changed.
#[derive(Debug, Clone, Default)]
pub(crate) struct UserSettings {
    file: Option<SettingsFile>,
    /// The portable folder that holds the file.
    portable: Option<PathBuf>,
    /// Why the portable folder must not be used. Nothing is read or changed then.
    refused: Option<PortableError>,
}

impl UserSettings {
    #[cfg(test)]
    pub(crate) fn new(file: SettingsFile) -> Self {
        Self {
            file: Some(file),
            ..Self::default()
        }
    }

    /// `portable` is what [`portable::folder`](reclaimfs_core::portable::folder) found.
    pub(crate) fn of_current_user(portable: Result<Option<PathBuf>, PortableError>) -> Self {
        match portable {
            Ok(portable) => Self {
                // Otherwise the only error is that there is no home directory.
                file: SettingsFile::of_current_user().ok(),
                portable,
                refused: None,
            },
            Err(error) => Self {
                refused: Some(error),
                ..Self::default()
            },
        }
    }

    fn check(&self) -> Result<(), SettingsError> {
        self.refused
            .clone()
            .map_or(Ok(()), |error| Err(error.into()))
    }

    /// Reads them anew, so that a change by hand counts. This can block.
    pub(crate) fn load(&self) -> Result<Settings, SettingsError> {
        self.check()?;
        self.file
            .as_ref()
            .map_or_else(|| Ok(Settings::default()), SettingsFile::load)
    }

    pub(crate) fn report(&self) -> Result<SettingsReport, SettingsError> {
        let settings = self.load()?;
        Ok(self.describe(&settings))
    }

    /// Changes them and returns what they are now.
    pub(crate) fn change(
        &self,
        action: impl FnOnce(&SettingsFile) -> Result<Settings, SettingsError>,
    ) -> Result<SettingsReport, SettingsError> {
        self.check()?;
        let file = self.file.as_ref().ok_or(SettingsError::NoHome)?;
        let settings = action(file)?;
        Ok(self.describe(&settings))
    }

    fn describe(&self, settings: &Settings) -> SettingsReport {
        let shown = |path: &Path| path.to_string_lossy().into_owned();
        SettingsReport {
            file: self
                .file
                .as_ref()
                .map_or_else(String::new, |file| shown(file.path())),
            portable_folder: self.portable.as_deref().map(shown),
            exclude: settings.exclude().to_vec(),
            keep: settings.keep().to_vec(),
            snapshots: settings.saves_snapshots(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File};
    use std::io::Write;

    use serde_json::json;

    use super::*;
    use crate::error::{CommandError, ErrorCode};
    use crate::scans::tests::Fixture;

    /// Settings in a directory of the test.
    fn in_fixture(fixture: &Fixture) -> UserSettings {
        UserSettings::new(SettingsFile::new(&fixture.0, None))
    }

    fn code(result: Result<SettingsReport, SettingsError>) -> ErrorCode {
        CommandError::from(result.unwrap_err()).code
    }

    #[test]
    fn every_change_returns_what_is_in_the_file() {
        let fixture = Fixture::new("settings-changes");
        let settings = in_fixture(&fixture);
        let path = fixture.0.join("reclaimfs/config.toml");
        let report = |exclude: &[&str], keep: &[&str]| SettingsReport {
            file: path.to_str().unwrap().to_owned(),
            portable_folder: None,
            exclude: exclude.iter().map(|&entry| entry.to_owned()).collect(),
            keep: keep.iter().map(|&entry| entry.to_owned()).collect(),
            snapshots: true,
        };
        assert_eq!(settings.report().unwrap(), report(&[], &[]));

        let after = settings.change(|file| file.exclude_name("*.iso")).unwrap();
        assert_eq!(after, report(&["*.iso"], &[]));
        settings
            .change(|file| file.exclude_path(Path::new("/data/backups")))
            .unwrap();
        settings
            .change(|file| file.keep(Path::new("/data/web-app")))
            .unwrap();
        let both = report(&["*.iso", "/data/backups"], &["/data/web-app"]);
        assert_eq!(settings.report().unwrap(), both);

        settings
            .change(|file| file.stop_excluding("*.iso"))
            .unwrap();
        let after = settings
            .change(|file| file.stop_keeping("/data/web-app"))
            .unwrap();
        assert_eq!(after, report(&["/data/backups"], &[]));
        assert_eq!(settings.report().unwrap(), after);
    }

    #[test]
    fn saving_scans_can_be_turned_off_and_on() {
        let fixture = Fixture::new("settings-snapshots");
        let settings = in_fixture(&fixture);
        for enabled in [false, true] {
            let report = settings
                .change(|file| file.save_snapshots(enabled))
                .unwrap();
            assert_eq!(report.snapshots, enabled);
            assert_eq!(settings.report().unwrap(), report);
        }
    }

    #[test]
    fn a_broken_file_is_reported_and_not_overwritten() {
        let fixture = Fixture::new("settings-broken");
        let path = fixture.0.join("reclaimfs/config.toml");
        fs::create_dir(fixture.0.join("reclaimfs")).unwrap();
        File::create_new(&path)
            .unwrap()
            .write_all(b"exclude = 1\n")
            .unwrap();
        let settings = in_fixture(&fixture);

        assert_eq!(code(settings.report()), ErrorCode::SettingsUnreadable);
        let changed = settings.change(|file| file.exclude_name("*.iso"));
        assert_eq!(code(changed), ErrorCode::SettingsUnreadable);
        assert_eq!(fs::read_to_string(&path).unwrap(), "exclude = 1\n");
    }

    #[test]
    fn a_portable_folder_that_must_not_be_used_is_said_and_nothing_is_read() {
        let refused = PortableError::NotYours {
            path: "/data/reclaimfs-data".into(),
        };
        let settings = UserSettings::of_current_user(Err(refused));
        assert_eq!(code(settings.report()), ErrorCode::SettingsUnreadable);
        let changed = settings.change(|file| file.exclude_name("*.iso"));
        assert_eq!(code(changed), ErrorCode::SettingsUnreadable);
    }

    #[test]
    fn a_name_that_is_a_path_is_no_entry() {
        let fixture = Fixture::new("settings-entry");
        let changed = in_fixture(&fixture).change(|file| file.exclude_name("a/b"));
        assert_eq!(code(changed), ErrorCode::InvalidEntry);
    }

    #[test]
    fn without_a_home_directory_the_defaults_apply_and_nothing_can_be_changed() {
        let settings = UserSettings::default();
        assert_eq!(settings.load().unwrap(), Settings::default());
        let report = settings.report().unwrap();
        assert_eq!(report, settings.describe(&Settings::default()));
        assert_eq!(report.file, "");
        let changed = settings.change(|file| file.exclude_name("*.iso"));
        assert_eq!(code(changed), ErrorCode::SettingsNotSaved);
    }

    #[test]
    fn a_report_serializes_to_the_documented_json() {
        let report = SettingsReport {
            file: "/home/user/.config/reclaimfs/config.toml".into(),
            portable_folder: Some("/data/reclaimfs-data".into()),
            exclude: vec!["*.iso".into()],
            keep: vec!["/data/web-app".into()],
            snapshots: true,
        };
        assert_eq!(
            serde_json::to_value(report).unwrap(),
            json!({
                "file": "/home/user/.config/reclaimfs/config.toml",
                "portableFolder": "/data/reclaimfs-data",
                "exclude": ["*.iso"],
                "keep": ["/data/web-app"],
                "snapshots": true,
            }),
        );
    }
}
