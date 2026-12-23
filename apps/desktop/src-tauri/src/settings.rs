//! The settings, as the UI shows and changes them.

use std::path::Path;

use reclaimfs_core::settings::{Settings, SettingsError, SettingsFile};
use serde::Serialize;

/// What the user chose.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub(crate) struct SettingsReport {
    /// The file they are in, for display only. Empty if there is none, for lack of a home directory.
    pub(crate) file: String,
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
pub(crate) struct UserSettings(Option<SettingsFile>);

impl UserSettings {
    #[cfg(test)]
    pub(crate) fn new(file: SettingsFile) -> Self {
        Self(Some(file))
    }

    pub(crate) fn of_current_user() -> Self {
        // The only error is that there is no home directory.
        Self(SettingsFile::of_current_user().ok())
    }

    /// Reads them anew, so that a change by hand counts. This can block.
    pub(crate) fn load(&self) -> Result<Settings, SettingsError> {
        self.0
            .as_ref()
            .map_or_else(|| Ok(Settings::default()), SettingsFile::load)
    }

    pub(crate) fn report(&self) -> Result<SettingsReport, SettingsError> {
        let settings = self.load()?;
        Ok(describe(self.0.as_ref().map(SettingsFile::path), &settings))
    }

    /// Changes them and returns what they are now.
    pub(crate) fn change(
        &self,
        action: impl FnOnce(&SettingsFile) -> Result<Settings, SettingsError>,
    ) -> Result<SettingsReport, SettingsError> {
        let file = self.0.as_ref().ok_or(SettingsError::NoHome)?;
        let settings = action(file)?;
        Ok(describe(Some(file.path()), &settings))
    }
}

fn describe(file: Option<&Path>, settings: &Settings) -> SettingsReport {
    SettingsReport {
        file: file.map_or_else(String::new, |file| file.to_string_lossy().into_owned()),
        exclude: settings.exclude().to_vec(),
        keep: settings.keep().to_vec(),
        snapshots: settings.saves_snapshots(),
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
        assert_eq!(report, describe(None, &Settings::default()));
        let changed = settings.change(|file| file.exclude_name("*.iso"));
        assert_eq!(code(changed), ErrorCode::SettingsNotSaved);
    }

    #[test]
    fn a_report_serializes_to_the_documented_json() {
        let report = SettingsReport {
            file: "/home/user/.config/reclaimfs/config.toml".into(),
            exclude: vec!["*.iso".into()],
            keep: vec!["/data/web-app".into()],
            snapshots: true,
        };
        assert_eq!(
            serde_json::to_value(report).unwrap(),
            json!({
                "file": "/home/user/.config/reclaimfs/config.toml",
                "exclude": ["*.iso"],
                "keep": ["/data/web-app"],
                "snapshots": true,
            }),
        );
    }
}
