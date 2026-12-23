//! Carries out what the user has approved: moves things to the trash, puts them back, or removes them
//! from the trash for good.
//!
//! `docs/SAFETY.md` is the specification of this crate. It is the only one that may change a file of the
//! user, and it does not decide what is safe: `reclaimfs-core` does that, and this crate repeats every
//! check and can only refuse. Every call that changes something is in the module `act`.
//!
//! The way of an item is always the same. A [`Preview`] records exactly what is there. The user approves
//! that preview, once. Then every item is checked again, entered in the journal, moved, and checked
//! once more.

#![warn(missing_docs)]

mod act;
mod checks;
mod compare;
mod fingerprint;
mod handles;
mod history;
mod lock;
mod preview;
mod purge;
mod recover;
mod restore;
mod run;
mod trash;

use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use reclaimfs_core::detect::{AnalysisOptions, Places};
use reclaimfs_core::plan::{Plan, RecheckError};
use reclaimfs_core::scan::CancelToken;
use reclaimfs_core::settings::{SettingsError, SettingsFile};
use reclaimfs_core::store::journal::{Action, ItemId};
use reclaimfs_core::store::{Store, StoreError};
use thiserror::Error;

pub use history::{CleanedItem, CleanupHistory, Whereabouts};
pub use preview::{ApprovalError, Approved, CleanupPreview, Preview, PreviewItem};
pub use run::{ItemResult, RunProgress, RunReport};

/// Why something could not be started. Nothing was changed then.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum CleanupError {
    /// The process runs as root.
    #[error("ReclaimFS does not clean up as root. Start it as your own user")]
    Root,
    /// Another window or command is cleaning up.
    #[error("another cleanup is running. Wait until it is done")]
    Busy,
    /// The lock that keeps two of them apart could not be taken.
    #[error("could not make sure that no other cleanup is running")]
    Lock(#[source] io::Error),
    /// The journal cannot be used, and nothing is touched without it.
    #[error("the journal of the cleanup cannot be used")]
    Journal(#[from] StoreError),
    /// The settings say what to keep, so nothing is touched without them.
    #[error("the settings cannot be read")]
    Settings(#[from] SettingsError),
    /// The folder could not be examined again.
    #[error("the folder could not be checked again")]
    Recheck(#[source] RecheckError),
    /// What is mounted could not be found out.
    #[error("could not find out what is mounted")]
    Mounts(#[source] io::Error),
    /// It was cancelled before anything was touched.
    #[error("the cleanup was cancelled")]
    Cancelled,
    /// There is no home directory.
    #[error("could not find the home directory")]
    NoHome,
}

/// Said of an item that another computer or user cleaned up, see [`Item::is_from_elsewhere`].
///
/// [`Item::is_from_elsewhere`]: reclaimfs_core::store::journal::Item::is_from_elsewhere
const ELSEWHERE: &str = "It was cleaned up on another computer or by another user. Nothing can be told \
                         about it here.";

/// Whether to go on, and with what. A refusal is a sentence for the user.
pub(crate) type Checked<T> = Result<T, String>;

/// Where things are for the user who runs this.
#[derive(Debug, Clone)]
pub struct Cleaner {
    settings: Option<SettingsFile>,
    places: Places,
    /// The database with the journal.
    database: PathBuf,
    /// Where the trash of the home directory is: `Trash` in `$XDG_DATA_HOME`.
    data_home: PathBuf,
}

impl Cleaner {
    /// For the user who runs this process.
    ///
    /// # Errors
    ///
    /// Returns an error for root, and if there is no home directory.
    pub fn of_current_user() -> Result<Self, CleanupError> {
        refuse_root()?;
        let settings = match SettingsFile::of_current_user() {
            Ok(settings) => settings,
            Err(SettingsError::NoHome) => return Err(CleanupError::NoHome),
            Err(error) => return Err(error.into()),
        };
        let places = Places::current();
        let data_home = places.data.clone().ok_or(CleanupError::NoHome)?;
        let database = Store::path_of_current_user()?;
        Ok(Self::new(Some(settings), places, database, data_home))
    }

    /// With everything given, for tests. `data_home` stands for `$XDG_DATA_HOME`.
    #[must_use]
    pub fn new(
        settings: Option<SettingsFile>,
        places: Places,
        database: PathBuf,
        data_home: PathBuf,
    ) -> Self {
        Self {
            settings,
            places,
            database,
            data_home,
        }
    }

    /// Records exactly what is there of each item of a plan, and where it would go. Changes nothing.
    ///
    /// # Errors
    ///
    /// Returns an error if nothing can be cleaned up at all. What speaks against a single item is in the
    /// preview.
    pub fn preview(&self, plan: Plan, cancel: &CancelToken) -> Result<Preview, CleanupError> {
        refuse_root()?;
        preview::of_plan(self, plan, cancel)
    }

    /// The same for putting items back. With `beside`, those whose old name is taken get a free name next
    /// to it; otherwise they are left out. With `create_folders`, a folder around them that is gone is
    /// created again.
    ///
    /// # Errors
    ///
    /// Returns an error if the journal cannot be read.
    pub fn preview_restore(
        &self,
        items: &[ItemId],
        beside: bool,
        create_folders: bool,
    ) -> Result<Preview, CleanupError> {
        refuse_root()?;
        restore::preview(self, items, beside, create_folders)
    }

    /// The same for removing items from the trash for good. Only those that `ReclaimFS` moved there.
    ///
    /// # Errors
    ///
    /// Returns an error if the journal cannot be read.
    pub fn preview_purge(&self, items: &[ItemId]) -> Result<Preview, CleanupError> {
        refuse_root()?;
        purge::preview(self, items)
    }

    /// Carries out what was approved. `on_progress` is called before each item and at the end.
    ///
    /// Cancelling stops before the next item. What could not be done to a single item is in the report.
    ///
    /// # Errors
    ///
    /// Returns an error if nothing was touched.
    pub fn run(
        &self,
        approved: Approved,
        cancel: &CancelToken,
        on_progress: impl FnMut(RunProgress),
    ) -> Result<RunReport, CleanupError> {
        refuse_root()?;
        run::run(self, approved, cancel, on_progress)
    }

    /// Everything that `ReclaimFS` has moved, the last first, and where it is now.
    ///
    /// # Errors
    ///
    /// Returns an error if the journal cannot be read.
    pub fn history(&self) -> Result<CleanupHistory, CleanupError> {
        history::read(self)
    }

    /// Finds out what became of items that were under way when an earlier run was interrupted, and
    /// writes that into the journal. Returns how many it could close. Items on a volume that is not
    /// there now stay open. Moves nothing.
    ///
    /// # Errors
    ///
    /// Returns an error if the journal cannot be used, or if another cleanup is running.
    pub fn recover(&self) -> Result<usize, CleanupError> {
        refuse_root()?;
        let _lock = lock::take(&self.database)?;
        recover::recover(self)
    }

    /// The options for examining the folder again, with the settings as they are now.
    fn options(
        &self,
    ) -> Result<(reclaimfs_core::scan::ScanOptions, AnalysisOptions), CleanupError> {
        let settings = match &self.settings {
            Some(file) => file.load()?,
            None => reclaimfs_core::settings::Settings::default(),
        };
        let analysis = AnalysisOptions {
            places: self.places.clone(),
            keep: settings.kept_folders(),
            now: unix_seconds(SystemTime::now()),
        };
        Ok((settings.scan_options(), analysis))
    }

    fn journal(&self) -> Result<Store, CleanupError> {
        Ok(Store::open(&self.database)?)
    }
}

/// S10: as root, a mistake could hit files that nobody meant.
fn refuse_root() -> Result<(), CleanupError> {
    check_user(rustix::process::geteuid().is_root())
}

fn check_user(is_root: bool) -> Result<(), CleanupError> {
    if is_root {
        Err(CleanupError::Root)
    } else {
        Ok(())
    }
}

/// Seconds since 1970.
fn unix_seconds(time: SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs().cast_signed())
}

/// The name and the directory of an absolute path.
fn split(path: &Path) -> Checked<(&Path, &std::ffi::OsStr)> {
    path.parent()
        .zip(path.file_name())
        .ok_or_else(|| "It has no name.".to_owned())
}

/// What the action is called in the journal's own words, for messages.
fn verb(action: Action) -> &'static str {
    match action {
        Action::Trash => "move it to the trash",
        Action::Purge => "remove it",
        Action::Restore => "put it back",
    }
}

#[cfg(test)]
mod testing;
#[cfg(test)]
mod tests;
