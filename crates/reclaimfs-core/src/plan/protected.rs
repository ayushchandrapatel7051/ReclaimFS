//! Places that nothing may be removed from, whatever a detector says.
//!
//! This looks at the path alone and does not know what the analysis found. It is a second net below it:
//! a mistake there must not reach these places.

use std::path::{Path, PathBuf};

use crate::detect::Places;
use crate::{portable, volumes};

/// Directories of the system.
const SYSTEM: [&str; 17] = [
    "/bin", "/boot", "/dev", "/etc", "/gnu", "/lib", "/lib32", "/lib64", "/nix", "/opt", "/proc",
    "/run", "/sbin", "/snap", "/sys", "/usr", "/var",
];

/// Where people keep their things although it lies in a directory of the system: removable disks, and
/// the home directories of some distributions.
const NOT_SYSTEM: [&str; 2] = ["/run/media", "/var/home"];

/// The directory that a protected path starts at.
#[derive(Debug, Clone, Copy)]
enum Base {
    Home,
    Config,
    Data,
}

const PASSWORDS: &str = "Saved passwords are kept there.";
const CLOUD: &str = "Keys for cloud services are kept there.";
const BROWSER: &str = "A web browser keeps your profile there.";
const TRASH: &str = "It is a trash folder, or lies in one. Manage it with your file manager.";

/// What is protected where the user keeps things. A path is refused if it is one of these, lies in one,
/// or holds one.
const KEPT: [(Base, &str, &str); 29] = [
    (Base::Home, ".ssh", "SSH keys are kept there."),
    (Base::Home, ".gnupg", "GnuPG keys are kept there."),
    (Base::Home, ".pki", "Keys and certificates are kept there."),
    (Base::Data, "keyrings", PASSWORDS),
    (Base::Data, "kwalletd", PASSWORDS),
    (Base::Home, ".password-store", PASSWORDS),
    (Base::Home, ".netrc", PASSWORDS),
    (Base::Home, ".aws", CLOUD),
    (Base::Config, "gcloud", CLOUD),
    (Base::Home, ".azure", CLOUD),
    (Base::Home, ".kube", CLOUD),
    (
        Base::Home,
        ".docker/config.json",
        "Your Docker logins are kept there.",
    ),
    (Base::Home, ".mozilla", BROWSER),
    (Base::Config, "mozilla", BROWSER),
    (Base::Config, "chromium", BROWSER),
    (Base::Config, "google-chrome", BROWSER),
    (Base::Config, "google-chrome-beta", BROWSER),
    (Base::Config, "google-chrome-unstable", BROWSER),
    (Base::Config, "BraveSoftware", BROWSER),
    (Base::Home, ".var/app/org.mozilla.firefox/.mozilla", BROWSER),
    (
        Base::Home,
        ".var/app/org.mozilla.firefox/config/mozilla",
        BROWSER,
    ),
    (
        Base::Home,
        ".var/app/org.chromium.Chromium/config/chromium",
        BROWSER,
    ),
    (
        Base::Home,
        ".var/app/com.google.Chrome/config/google-chrome",
        BROWSER,
    ),
    (
        Base::Home,
        ".var/app/com.brave.Browser/config/BraveSoftware",
        BROWSER,
    ),
    (Base::Home, "snap/firefox", BROWSER),
    (Base::Home, "snap/chromium", BROWSER),
    (Base::Home, "snap/brave", BROWSER),
    (Base::Data, "Trash", TRASH),
    (
        Base::Data,
        "reclaimfs",
        "ReclaimFS keeps its own data there.",
    ),
];

/// Why something at this path must never be removed, as a sentence. `None` if the place alone does not
/// speak against it.
///
/// The path has to be absolute and without symlinks, as a scan reports it.
#[must_use]
pub fn protection_of_place(path: &Path, places: &Places) -> Option<String> {
    // Asked both when proposing a plan and immediately before a move.
    let portable = match portable::folder() {
        Ok(folder) => folder,
        Err(error) => return Some(error.to_string()),
    };
    let Ok(mounts) = volumes::mount_points() else {
        return Some("The list of mounted volumes could not be read.".to_owned());
    };
    let mounts: Vec<_> = mounts.into_iter().map(|mount| mount.target).collect();
    protection(path, places, &mounts, portable.as_deref()).map(str::to_owned)
}

fn protection(
    path: &Path,
    places: &Places,
    mounts: &[PathBuf],
    portable: Option<&Path>,
) -> Option<&'static str> {
    if path.parent().is_none() || !path.is_absolute() {
        return Some("It is the whole disk.");
    }
    let is_below = |directory: &&str| path.starts_with(directory);
    if SYSTEM.iter().any(is_below) && !NOT_SYSTEM.iter().any(is_below) {
        return Some("It belongs to the system.");
    }
    let overlaps = |kept: &Path| path.starts_with(kept) || kept.starts_with(path);
    if portable.is_some_and(overlaps) {
        return Some("ReclaimFS keeps its portable settings and data there.");
    }
    // What is set in the environment and what programs use without it can differ, so both count.
    let bases = |base| {
        let home = places.home.as_ref();
        let (set, usual) = match base {
            Base::Home => (home, None),
            Base::Config => (places.config.as_ref(), Some(".config")),
            Base::Data => (places.data.as_ref(), Some(".local/share")),
        };
        let usual = usual.and_then(|usual| Some(home?.join(usual)));
        set.cloned().into_iter().chain(usual)
    };
    let holds_config = bases(Base::Config).any(|config| config.starts_with(path));
    if places.is_too_wide(path) || places.are_in(path) || holds_config {
        return Some("It is a folder in which you keep your things.");
    }
    if path.components().any(|part| part.as_os_str() == ".git") {
        return Some("It is part of a .git folder, where Git keeps the history of a project.");
    }
    let settings = (
        Base::Config,
        "reclaimfs",
        "ReclaimFS keeps its settings there.",
    );
    for &(base, inside, reason) in KEPT.iter().chain([&settings]) {
        if bases(base).any(|base| overlaps(&base.join(inside))) {
            return Some(reason);
        }
    }
    if mounts.iter().any(|mount| mount == path) {
        return Some("A volume is mounted there.");
    }
    let is_in_trash = |mount: &PathBuf| {
        let first = path.strip_prefix(mount).ok()?.components().next()?;
        let name = first.as_os_str().to_str()?;
        let of_user = name
            .strip_prefix(".Trash-")
            .is_some_and(|user| !user.is_empty() && user.bytes().all(|byte| byte.is_ascii_digit()));
        Some(name == ".Trash" || of_user)
    };
    if mounts.iter().any(|mount| is_in_trash(mount) == Some(true)) {
        return Some(TRASH);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn places() -> Places {
        Places {
            home: Some("/home/user".into()),
            cache: Some("/home/user/.cache".into()),
            config: Some("/data/settings".into()),
            data: Some("/home/user/.local/share".into()),
            downloads: Some("/home/user/Downloads".into()),
            documents: vec!["/home/user/Documents".into()],
            media: vec!["/data/music".into()],
        }
    }

    fn refused(path: &str) -> Option<&'static str> {
        let mounts = ["/", "/mnt/disk"].map(PathBuf::from);
        protection(Path::new(path), &places(), &mounts, None)
    }

    #[test]
    fn settings_and_data_are_protected_in_both_directions() {
        let portable = Path::new("/data/tool/reclaimfs-data");
        let places = places();
        let check = |path: &Path| protection(path, &places, &[], Some(portable));
        for folder in [
            portable,
            Path::new("/data/settings/reclaimfs"),
            Path::new("/home/user/.local/share/reclaimfs"),
        ] {
            assert!(check(folder).is_some());
            assert!(check(&folder.join("config.toml")).is_some());
            assert!(check(folder.parent().unwrap()).is_some());
            assert!(check(&folder.with_file_name("reclaimfs-data-backup")).is_none());
        }
    }

    #[test]
    fn what_holds_something_dear_is_refused() {
        for path in [
            "/",
            "relative/node_modules",
            "/usr/lib/node_modules",
            "/var/lib/docker",
            "/opt/web-app/node_modules",
            "/run/user/1000/a",
            "/nix/store/a",
            "/home",
            "/home/user",
            "/home/user/.config",
            "/home/user/.local",
            "/home/user/.local/share",
            "/home/user/.cache",
            "/home/user/Downloads",
            "/home/user/Documents",
            "/data",
            "/data/music",
            "/data/settings",
            "/data/web-app/.git",
            "/data/web-app/.git/objects",
            "/home/user/.ssh",
            "/home/user/.ssh/keys/node_modules",
            "/home/user/.gnupg",
            "/home/user/.pki",
            "/home/user/.local/share/keyrings",
            "/home/user/.password-store/a",
            "/home/user/.netrc",
            "/home/user/.aws/cli/cache",
            "/home/user/.config/gcloud",
            "/data/settings/gcloud",
            "/home/user/.azure",
            "/home/user/.kube/cache",
            "/home/user/.docker",
            "/home/user/.docker/config.json",
            "/home/user/.mozilla/firefox/a.default",
            "/home/user/.config/mozilla",
            "/home/user/.config/chromium/Default/Cache",
            "/home/user/.config/google-chrome",
            "/home/user/.config/BraveSoftware",
            "/home/user/.var",
            "/home/user/.var/app/org.mozilla.firefox/.mozilla",
            "/home/user/.var/app/com.google.Chrome/config/google-chrome",
            "/home/user/snap",
            "/home/user/snap/firefox/common/.mozilla",
            "/home/user/snap/chromium/common",
            "/home/user/.local/share/Trash/files/web-app/node_modules",
            "/.Trash/1000/files/a",
            "/.Trash-1000",
            "/mnt/disk/.Trash-1000/files/a",
            "/mnt/disk",
            "/home/user/.local/share/reclaimfs",
            "/data/settings/reclaimfs",
            "/home/user/.config/reclaimfs",
        ] {
            assert!(refused(path).is_some(), "{path}");
        }
    }

    #[test]
    fn names_are_whole_parts_of_a_path_from_the_right_place() {
        for path in [
            "/data/web-app/node_modules",
            "/data/.git-tools/node_modules",
            "/data/web-app.git/target",
            "/data/web-app/usr/node_modules",
            "/data/web-app/.ssh",
            "/data/web-app/chromium",
            "/data/Trash/web-app",
            "/data/.Trash-1000/a",
            "/mnt/disk/.Trash-old/a",
            "/mnt/disk/web-app/target",
            "/srv/web-app/node_modules",
            "/run/media/user/disk/web-app/target",
            "/var/home/user/web-app/target",
            "/home/user/.cache/pip",
            "/home/user/.cache/mozilla",
            "/home/user/.config/web-app/node_modules",
            "/home/user/.docker/buildx",
            "/home/user/.sshfs/target",
            "/home/user/.var/app/org.mozilla.firefox/cache",
            "/home/user/.local/share/pnpm/store/v10",
            "/home/user/.local/share/Trash-tool/target",
            "/home/user/Downloads/web-app/node_modules",
        ] {
            assert_eq!(refused(path), None, "{path}");
        }
    }

    #[test]
    fn the_real_mounts_are_asked() {
        let places = Places::default();
        assert_eq!(
            protection_of_place(Path::new("/data/web-app"), &places),
            None
        );
        assert!(protection_of_place(Path::new("/proc"), &places).is_some());
    }
}
