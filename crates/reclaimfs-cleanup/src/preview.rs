//! What the user sees before anything happens, and the approval of exactly that.

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use reclaimfs_core::detect::{Reclaimable, Restoration, Risk};
use reclaimfs_core::plan::{Contents, LeftOut, Plan, PlanItem, Subject};
use reclaimfs_core::scan::CancelToken;
use reclaimfs_core::store::journal::{Action, ItemId, NewItem};
use serde::Serialize;
use thiserror::Error;

use crate::checks::hold;
use crate::fingerprint::{Digest, Fingerprint};
use crate::handles::{Identity, Mounts, volume_key};
use crate::trash::{self, Place};
use crate::{Checked, Cleaner, CleanupError, unix_seconds};

/// How long an approval can be given after the preview was made (S2).
const VALID_FOR: Duration = Duration::from_mins(15);

/// Letters and digits that nobody mixes up.
const CODE_ALPHABET: &[u8; 32] = b"abcdefghjkmnpqrstuvwxyz234567899";

/// What would happen, with a record of exactly what is there. It can be approved once.
#[derive(Debug)]
pub struct Preview {
    pub(crate) action: Action,
    pub(crate) made_at: SystemTime,
    /// The same by a clock that nobody can set back.
    pub(crate) made: Instant,
    pub(crate) items: Vec<Prepared>,
    pub(crate) left_out: Vec<LeftOut>,
    /// What the filesystem gets back once all of it is gone for good.
    pub(crate) reclaimable: Reclaimable,
    /// For moving to the trash: the plan, to check everything around the items again.
    pub(crate) plan: Option<Plan>,
}

/// One item with what is known about it.
#[derive(Debug, Clone)]
pub(crate) struct Prepared {
    pub(crate) shown: PreviewItem,
    /// What the journal says about it.
    pub(crate) entry: NewItem,
    /// Where it is now: `entry.path`, or for a purge and a restore the place in the trash.
    pub(crate) source: PathBuf,
    pub(crate) identity: Identity,
    pub(crate) fingerprint: Fingerprint,
    pub(crate) way: Way,
}

/// What is needed to carry out the action.
#[derive(Debug, Clone)]
pub(crate) enum Way {
    /// Into this trash.
    Trash { item: Box<PlanItem>, place: Place },
    /// Out of the trash for good.
    Purge,
    /// To this name in the directory `entry.path` lies in.
    Restore {
        name: OsString,
        create_folders: bool,
    },
}

/// A preview in a form that can be shown, printed or sent to the user interface.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CleanupPreview {
    /// What would be done.
    pub action: Action,
    /// Stands for exactly this preview. Approving needs it back.
    pub code: String,
    /// The items, those that free the most first.
    pub items: Vec<PreviewItem>,
    /// What was picked but stays, and why.
    pub left_out: Vec<LeftOut>,
    /// What the filesystem gets back at once. Moving to the trash frees nothing.
    pub freed_now: Reclaimable,
    /// What it gets back once the items are removed from the trash as well.
    pub freed_after_emptying: Reclaimable,
    /// When it can no longer be approved, in Unix seconds.
    pub expires_at: i64,
}

/// One item of a [`CleanupPreview`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PreviewItem {
    /// For a purge or a restore: the row of the journal.
    pub item: Option<ItemId>,
    /// Where it is, or for a purge or a restore where it was. For display only.
    #[serde(serialize_with = "crate::preview::lossy")]
    #[cfg_attr(feature = "typescript", ts(type = "string"))]
    pub path: PathBuf,
    /// What it is, for example `npm packages`.
    pub what: String,
    /// Where it would be afterwards. `None` for a purge. For display only.
    #[serde(serialize_with = "crate::preview::lossy_optional")]
    #[cfg_attr(feature = "typescript", ts(type = "string | null"))]
    pub goes_to: Option<PathBuf>,
    /// For a duplicate: the copy that stays. For display only.
    #[serde(serialize_with = "crate::preview::lossy_optional")]
    #[cfg_attr(feature = "typescript", ts(type = "string | null"))]
    pub stays: Option<PathBuf>,
    /// Disk space in use.
    pub allocated_bytes: u64,
    /// What the filesystem gets back if only this is gone for good.
    pub reclaimable: Reclaimable,
    /// What removing it could cost.
    pub risk: Risk,
    /// Why the risk is not low, as sentences.
    pub reasons: Vec<String>,
    /// How it is known what it is, as sentences.
    pub evidence: Vec<String>,
    /// What brings it back once it is gone for good.
    pub restoration: Restoration,
}

/// A preview that the user has agreed to. Running it uses it up.
#[derive(Debug)]
pub struct Approved(pub(crate) Preview, pub(crate) Digest);

/// Why a preview cannot be approved. It is gone then, and a new one is needed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum ApprovalError {
    /// The code belongs to another preview.
    #[error("this is not the code of this preview")]
    OtherPreview,
    /// It is too old.
    #[error("this preview is older than 15 minutes. Make a new one")]
    Expired,
    /// There is nothing in it.
    #[error("there is nothing to do")]
    Empty,
}

impl Preview {
    /// Agrees to exactly this preview. `code` is [`CleanupPreview::code`], as proof that this is the one
    /// that was shown.
    ///
    /// # Errors
    ///
    /// Returns an error if the code is another one, or if the preview is too old.
    pub fn approve(self, code: &str) -> Result<Approved, ApprovalError> {
        self.approve_at(code, SystemTime::now())
    }

    pub(crate) fn approve_at(self, code: &str, now: SystemTime) -> Result<Approved, ApprovalError> {
        let digest = self.digest();
        if code_of(&digest) != code {
            return Err(ApprovalError::OtherPreview);
        }
        // A clock that was set back says nothing about the age.
        if now
            .duration_since(self.made_at)
            .map_or(true, |age| age > VALID_FOR)
            || self.made.elapsed() > VALID_FOR
        {
            return Err(ApprovalError::Expired);
        }
        if self.items.is_empty() {
            return Err(ApprovalError::Empty);
        }
        Ok(Approved(self, digest))
    }

    /// Everything about it that can be shown.
    #[must_use]
    pub fn describe(&self) -> CleanupPreview {
        let nothing = Reclaimable::Exact(0);
        CleanupPreview {
            action: self.action,
            code: code_of(&self.digest()),
            items: self.items.iter().map(|item| item.shown.clone()).collect(),
            left_out: self.left_out.clone(),
            freed_now: if self.action == Action::Purge {
                self.reclaimable
            } else {
                nothing
            },
            freed_after_emptying: if self.action == Action::Restore {
                nothing
            } else {
                self.reclaimable
            },
            expires_at: unix_seconds(self.made_at + VALID_FOR),
        }
    }

    /// Stands for the action and for every item exactly as it is on the disk.
    fn digest(&self) -> Digest {
        let mut hasher = blake3::Hasher::new();
        let mut add = |bytes: &[u8]| {
            hasher.update(&(bytes.len() as u64).to_le_bytes());
            hasher.update(bytes);
        };
        add(b"reclaimfs plan 1");
        add(format!("{:?} {:?}", self.action, self.made_at).as_bytes());
        for item in &self.items {
            // Every field, whatever is added later.
            add(format!("{item:?}").as_bytes());
        }
        *hasher.finalize().as_bytes()
    }
}

/// Five characters, 25 bits: enough to tell two previews apart, and short enough to type.
fn code_of(digest: &Digest) -> String {
    let letters = digest.iter().take(5);
    letters
        .map(|&byte| char::from(CODE_ALPHABET[usize::from(byte % 32)]))
        .collect()
}

/// The preview for moving the items of a plan to the trash.
pub(crate) fn of_plan(
    cleaner: &Cleaner,
    plan: Plan,
    cancel: &CancelToken,
) -> Result<Preview, CleanupError> {
    let mounts = Mounts::read()?;
    let mut items = Vec::new();
    let mut left_out = plan.left_out().to_vec();
    for item in plan.items() {
        if cancel.is_cancelled() {
            return Err(CleanupError::Cancelled);
        }
        let prepare = || -> Checked<Prepared> {
            let held = hold(&mounts, &item.path, cancel)?;
            check_contents(item.contents, held.contents)?;
            let place = trash::choose(&mounts, &cleaner.data_home, &item.path)?;
            let stays = match &item.subject {
                Subject::Copy { stays } => Some(stays.clone()),
                Subject::Finding { .. } => None,
            };
            Ok(Prepared {
                shown: PreviewItem {
                    item: None,
                    path: item.path.clone(),
                    what: item.subject.title().to_owned(),
                    goes_to: Some(place.directory.clone()),
                    stays: stays.clone(),
                    allocated_bytes: item.allocated_bytes,
                    reclaimable: item.reclaimable,
                    risk: item.risk,
                    reasons: item.reasons.clone(),
                    evidence: item.evidence.clone(),
                    restoration: item.restoration.clone(),
                },
                entry: NewItem {
                    origin: None,
                    what: item.subject.title().to_owned(),
                    path: item.path.clone(),
                    stays,
                    volume_key: volume_key(&item.path)?,
                    inode: held.identity.inode,
                    fingerprint: held.fingerprint.lasting,
                    allocated_bytes: item.allocated_bytes,
                },
                source: item.path.clone(),
                identity: held.identity,
                fingerprint: held.fingerprint,
                way: Way::Trash {
                    item: Box::new(item.clone()),
                    place,
                },
            })
        };
        match prepare() {
            Ok(prepared) => items.push(prepared),
            Err(reason) => left_out.push(LeftOut {
                path: item.path.clone(),
                allocated_bytes: item.allocated_bytes,
                reasons: vec![reason],
            }),
        }
    }
    keep_names_together(&mut items, &mut left_out);
    let bytes = |item: &Prepared| item.shown.reclaimable.bytes();
    items.sort_by_key(|item| std::cmp::Reverse(bytes(item)));
    // What was refused here does not come back. The plan only knows the total of all its items.
    let reclaimable = if items.len() == plan.items().len() {
        plan.reclaimable()
    } else {
        total_of_rest(&items.iter().collect::<Vec<_>>())
    };
    Ok(Preview {
        action: Action::Trash,
        made_at: SystemTime::now(),
        made: Instant::now(),
        items,
        left_out,
        reclaimable,
        plan: Some(plan),
    })
}

/// The size, the risk and the reasons in a preview are those of the scan, which can be hours old. So what
/// is there now has to be what the scan saw.
fn check_contents(seen: Option<Contents>, found: Contents) -> Checked<()> {
    match seen {
        None => Err("The scan could not read all of it, so it is not known what would go.".into()),
        Some(seen) if seen != found => {
            Err("It has changed since the scan. Scan again to see what is in it now.".into())
        }
        Some(_) => Ok(()),
    }
}

/// Leaves out the names of a file that still has another one. Moving them would free nothing.
fn keep_names_together(items: &mut Vec<Prepared>, left_out: &mut Vec<LeftOut>) {
    let file = |item: &Prepared| (item.identity.device, item.identity.inode);
    let mut names: HashMap<_, u32> = HashMap::new();
    for item in items.iter() {
        *names.entry(file(item)).or_default() += 1;
    }
    let is_apart = |item: &mut Prepared| {
        item.entry.stays.is_some() && names[&file(item)] < item.identity.names
    };
    left_out.extend(items.extract_if(.., is_apart).map(|item| LeftOut {
        path: item.source,
        allocated_bytes: item.shown.allocated_bytes,
        reasons: vec![
            "The same file has another name that stays, so moving this one would free nothing."
                .to_owned(),
        ],
    }));
}

/// What comes back for a part of a plan, of which only the amount of each item is known.
pub(crate) fn total_of_rest(items: &[&Prepared]) -> Reclaimable {
    let amounts = || items.iter().map(|item| item.shown.reclaimable);
    match Reclaimable::total(amounts()) {
        // Files that have a name in two of the items come back as well, and no item counts them.
        Reclaimable::Exact(_) if items.len() > 1 => {
            Reclaimable::total(amounts().chain([Reclaimable::Unknown]))
        }
        Reclaimable::AtMost(_) => {
            let sizes = items.iter().map(|item| item.shown.allocated_bytes);
            Reclaimable::AtMost(sizes.fold(0, u64::saturating_add))
        }
        other => other,
    }
}

/// A path for display. It must never be turned back into a path.
pub(crate) fn lossy<S: serde::Serializer>(path: &Path, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&path.to_string_lossy())
}

/// The same for a path that may be missing.
#[expect(clippy::ref_option, reason = "serde passes a field by reference")]
pub(crate) fn lossy_optional<S: serde::Serializer>(
    path: &Option<PathBuf>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match path {
        Some(path) => lossy(path, serializer),
        None => serializer.serialize_none(),
    }
}
