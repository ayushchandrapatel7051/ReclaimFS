use std::fs::{self, File, Permissions};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::sync::atomic::{AtomicU32, Ordering};

use super::*;

/// A directory of its own for one test, removed when the test ends.
struct Directory(PathBuf);

impl Directory {
    fn new() -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = format!("reclaimfs-portable-{}-{number}", std::process::id());
        let path = env::temp_dir().join(name);
        fs::create_dir(&path).unwrap();
        let path = fs::canonicalize(path).unwrap();
        set_mode(&path, 0o755);
        Self(path)
    }

    fn folder(&self, name: &str, mode: u32) -> PathBuf {
        let path = self.0.join(name);
        fs::create_dir_all(&path).unwrap();
        set_mode(&path, mode);
        path
    }
}

impl Drop for Directory {
    #[expect(
        clippy::disallowed_methods,
        reason = "removes the directory of this test"
    )]
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[expect(clippy::disallowed_methods, reason = "changes what this test created")]
fn set_mode(path: &Path, mode: u32) {
    fs::set_permissions(path, Permissions::from_mode(mode)).unwrap();
}

fn user() -> u32 {
    rustix::process::geteuid().as_raw()
}

/// What a program in this folder finds, without an `AppImage` around it.
fn beside(folder: &Path) -> Result<Option<PathBuf>, PortableError> {
    find(None, None, &folder.join("reclaimfs"), user())
}

#[test]
fn the_folder_counts_if_it_is_next_to_the_program() {
    let directory = Directory::new();
    let program = directory.folder("tool", 0o755);
    assert_eq!(beside(&program), Ok(None));
    let data = directory.folder("tool/reclaimfs-data", 0o700);
    assert_eq!(beside(&program), Ok(Some(data)));
    assert_eq!(beside(&directory.0), Ok(None));
}

#[test]
fn a_link_or_a_file_of_that_name_is_an_error() {
    let directory = Directory::new();
    let elsewhere = directory.folder("elsewhere", 0o700);
    let linked = directory.folder("linked", 0o755);
    symlink(&elsewhere, linked.join(FOLDER)).unwrap();
    let file = directory.folder("file", 0o755);
    File::create_new(file.join(FOLDER)).unwrap();
    let gone = directory.folder("gone", 0o755);
    symlink(directory.0.join("nothing"), gone.join(FOLDER)).unwrap();
    for program in [linked, file, gone] {
        let path = program.join(FOLDER);
        assert_eq!(beside(&program), Err(PortableError::NotAFolder { path }));
    }
}

#[test]
fn a_folder_of_another_user_is_an_error() {
    let directory = Directory::new();
    let data = directory.folder(FOLDER, 0o700);
    let program = directory.0.join("reclaimfs");
    let found = find(None, None, &program, user() + 1);
    assert_eq!(found, Err(PortableError::NotYours { path: data }));
}

#[test]
fn nobody_else_may_write_to_it_or_around_it() {
    let directory = Directory::new();
    for (around, inside, is_inside) in [
        (0o755, 0o702, true),
        (0o757, 0o700, false),
        // The sticky bit does not stop anybody from making the folder first.
        (0o1777, 0o700, false),
    ] {
        let program = directory.folder("tool", around);
        let data = directory.folder("tool/reclaimfs-data", inside);
        let path = if is_inside { data } else { program.clone() };
        assert_eq!(beside(&program), Err(PortableError::Shared { path }));
    }
}

#[test]
fn a_group_may_write_only_if_it_is_the_users_own() {
    let users = "user:x:1000:1000::/home/user:/bin/sh\nother:x:1001:100::/:/bin/sh\n";
    let groups = "user:x:1000:\nstaff:x:50:user,other\nusers:x:100:\n";
    assert!(is_own_group(1000, 1000, users, groups));
    // Not the primary group, somebody else's primary group, and groups that are not listed.
    assert!(!is_own_group(50, 1000, users, groups));
    assert!(!is_own_group(
        100,
        1001,
        users,
        &format!("{groups}users:x:100:user\n")
    ));
    assert!(!is_own_group(1000, 1000, users, ""));
    assert!(!is_own_group(1000, 1000, "", groups));
    let shared = format!("{users}more:x:1002:1000::/:/bin/sh\n");
    assert!(!is_own_group(1000, 1000, &shared, groups));
}

#[test]
fn an_appimage_has_its_folder_next_to_its_file() {
    let directory = Directory::new();
    let apps = directory.folder("apps", 0o755);
    let data = directory.folder("apps/reclaimfs-data", 0o700);
    let appimage = apps.join("ReclaimFS.AppImage");
    File::create_new(&appimage).unwrap();
    let mounted = directory.folder("mounted", 0o755);
    let program = mounted.join("usr/bin/reclaimfs-desktop");
    let found = |appimage: &Path, appdir: &Path| {
        let (appimage, appdir) = (appimage.as_os_str(), appdir.as_os_str());
        find(Some(appimage), Some(appdir), &program, user())
    };
    assert_eq!(found(&appimage, &mounted), Ok(Some(data.clone())));
    // Through a link, it is the folder of the file itself.
    let link = directory.0.join("link");
    symlink(&appimage, &link).unwrap();
    assert_eq!(found(&link, &mounted), Ok(Some(data)));
}

#[test]
fn an_inherited_appimage_does_not_count() {
    let directory = Directory::new();
    let editor = directory.folder("editor", 0o755);
    directory.folder("editor/reclaimfs-data", 0o700);
    let appimage = editor.join("Editor.AppImage");
    let mounted = directory.folder("mounted-editor", 0o755);
    let installed = directory.folder("installed", 0o755);
    let program = installed.join("reclaimfs");
    let appimage = Some(appimage.as_os_str());
    for appdir in [Some(mounted.as_os_str()), Some(OsStr::new("/")), None] {
        assert_eq!(
            find(appimage, appdir, &program, user()),
            Ok(None),
            "{appdir:?}"
        );
    }
    let own = directory.folder("installed/reclaimfs-data", 0o700);
    let found = find(appimage, Some(mounted.as_os_str()), &program, user());
    assert_eq!(found, Ok(Some(own)));
}

#[test]
fn the_web_view_gets_a_folder_only_where_it_can_write() {
    let directory = Directory::new();
    let data = directory.folder(FOLDER, 0o700);
    assert_eq!(web_folder(&data), Some(data.join("web")));
    assert_eq!(web_folder(&data), Some(data.join("web")));
    // Root writes everywhere.
    if user() != 0 {
        set_mode(&data.join("web"), 0o500);
        assert_eq!(web_folder(&data), None);
        set_mode(&data.join("web"), 0o700);
    }
}

#[test]
fn the_mark_is_of_the_computer_and_of_the_user() {
    assert_eq!(mark(b"abc\n", 1000), mark(b"abc", 1000));
    assert_ne!(mark(b"abc", 1000), mark(b"abd", 1000));
    assert_ne!(mark(b"abc", 1000), mark(b"abc", 1001));
}
