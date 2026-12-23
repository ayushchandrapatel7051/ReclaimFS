//! Which files and directories running programs use, as far as the user may know.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};

use crate::volumes::{self, Mount};

/// Something that a running program uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct InUse {
    pub(super) path: PathBuf,
    /// The name of the program, for example `node`.
    pub(super) program: String,
}

/// The working directories, programs, open files and mapped files of all running programs of the user,
/// as paths that mean the same to us. Those of other users cannot be seen.
pub(super) fn by_running_programs() -> Vec<InUse> {
    let own = std::process::id().to_string();
    let mut found = HashSet::new();
    let mut containers = Containers::new();
    let processes = fs::read_dir("/proc").into_iter().flatten().flatten();
    for process in processes {
        let name = process.file_name();
        let is_process = name.as_bytes().iter().all(u8::is_ascii_digit);
        if is_process && name != own.as_str() {
            of_process(&process.path(), &mut containers, &mut found);
        }
    }
    found
        .into_iter()
        .map(|(path, program)| InUse { path, program })
        .collect()
}

/// The programs that use something at or below `path`, each once. `None` if nobody can tell. Without root
/// only those of the current user can be seen.
#[must_use]
pub fn programs_using(path: &Path) -> Option<Vec<String>> {
    // Where this cannot be read, an empty answer would say nothing.
    fs::read_link("/proc/self/cwd").ok()?;
    volumes::mounts().ok()?;
    let programs: BTreeSet<String> = by_running_programs()
        .into_iter()
        .filter(|used| used.path.starts_with(path))
        .map(|used| used.program)
        .collect();
    Some(programs.into_iter().collect())
}

/// Programs in a container, a sandbox such as Flatpak or `bwrap`, or after `unshare` have a mount
/// table of their own. The same folder then has another path for them.
struct Containers {
    /// Our mount namespace.
    own: Option<PathBuf>,
    /// Our mount table.
    ours: Vec<Mount>,
    /// The mount tables of the others, by namespace. Many processes share one.
    theirs: HashMap<PathBuf, Vec<Mount>>,
}

impl Containers {
    fn new() -> Self {
        Self {
            own: fs::read_link("/proc/self/ns/mnt").ok(),
            ours: volumes::mounts().unwrap_or_default(),
            theirs: HashMap::new(),
        }
    }

    /// The mount namespace of this process, if it is not ours.
    fn namespace(&self, process: &Path) -> Option<PathBuf> {
        let namespace = fs::read_link(process.join("ns/mnt")).ok();
        namespace.filter(|it| Some(it) != self.own.as_ref())
    }

    /// What the paths of a process in `namespace` are for us.
    fn translate(
        &mut self,
        process: &Path,
        namespace: Option<PathBuf>,
        paths: Vec<PathBuf>,
    ) -> Vec<PathBuf> {
        let Some(namespace) = namespace else {
            return paths;
        };
        let theirs = self.theirs.entry(namespace).or_insert_with(|| {
            let table = fs::read(process.join("mountinfo")).unwrap_or_default();
            volumes::parse_mount_table(&table).unwrap_or_default()
        });
        paths
            .iter()
            .flat_map(|path| translated(path, theirs, &self.ours))
            .collect()
    }
}

/// Where a path of another mount table is in ours: the same part of the same filesystem, at every
/// place where we have it mounted. A path on an overlay is also in each folder that the overlay is made
/// of.
///
/// A path without such a place is left out. What it names is not visible to us, such as the `tmpfs` or
/// the image of a container, so it cannot be in anything that we would remove. Kept as it is, it could
/// look like a path of ours and name something else.
fn translated(path: &Path, theirs: &[Mount], ours: &[Mount]) -> Vec<PathBuf> {
    // Of several mounts at one place, the last one covers the others.
    let Some(mount) = theirs
        .iter()
        .filter(|mount| path.starts_with(&mount.target))
        .max_by_key(|mount| mount.target.as_os_str().len())
    else {
        return Vec::new();
    };
    let Ok(below) = path.strip_prefix(&mount.target) else {
        return Vec::new();
    };
    let in_filesystem = join(Path::new(&mount.root), below);
    let mut found: Vec<PathBuf> = ours
        .iter()
        .filter(|here| here.device_number == mount.device_number)
        .filter_map(|here| {
            let below = in_filesystem.strip_prefix(&here.root).ok()?;
            Some(join(&here.target, below))
        })
        .collect();
    if mount.file_system == "overlay" {
        let below = in_filesystem.strip_prefix("/").unwrap_or(&in_filesystem);
        found.extend(layers(mount).map(|folder| join(&folder, below)));
    }
    found
}

/// The folders that an overlay is made of, as the program that mounted it named them. `bwrap` sees our
/// files below `/oldroot` while it mounts. Relative names, as Podman uses, cannot be followed.
fn layers(overlay: &Mount) -> impl Iterator<Item = PathBuf> {
    overlay
        .super_options
        .as_bytes()
        .split(|&byte| byte == b',')
        .filter_map(|option| {
            let equals = option.iter().position(|&byte| byte == b'=')?;
            let name = &option[..equals];
            let names: [&[u8]; 4] = [b"lowerdir", b"lowerdir+", b"datadir+", b"upperdir"];
            names.contains(&name).then(|| &option[equals + 1..])
        })
        .flat_map(|folders| folders.split(|&byte| byte == b':'))
        .map(|folder| PathBuf::from(volumes::unescape_mount_field(folder)))
        .filter(|folder| folder.is_absolute())
        .map(|folder| match folder.strip_prefix("/oldroot") {
            Ok(ours) => Path::new("/").join(ours),
            Err(_) => folder,
        })
        .map(|folder| fs::canonicalize(&folder).unwrap_or(folder))
}

/// `join` of nothing would add a slash.
fn join(base: &Path, below: &Path) -> PathBuf {
    if below.as_os_str().is_empty() {
        base.to_path_buf()
    } else {
        base.join(below)
    }
}

/// Adds what one process uses. It can end at any moment, and most of it is closed to other users, so
/// whatever cannot be read is left out.
fn of_process(process: &Path, containers: &mut Containers, found: &mut HashSet<(PathBuf, String)>) {
    let cwd = fs::read_link(process.join("cwd")).ok();
    let mut paths: Vec<PathBuf> = fs::read_dir(process.join("fd"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|open| fs::read_link(open.path()).ok())
        .collect();
    paths.extend(fs::read_link(process.join("exe")).ok());
    if let Ok(maps) = fs::read(process.join("maps")) {
        paths.extend(mapped(&maps));
    }
    let namespace = containers.namespace(process);
    if let Ok(cmdline) = fs::read(process.join("cmdline")) {
        paths.extend(arguments(&cmdline, cwd.as_deref(), namespace.is_some()));
    }
    paths.extend(cwd);
    paths.retain(|path| is_file_path(path));
    if paths.is_empty() {
        return;
    }
    let paths = containers.translate(process, namespace, paths);
    let program = fs::read(process.join("comm")).unwrap_or_default();
    let program = String::from_utf8_lossy(program.trim_ascii_end()).into_owned();
    found.extend(paths.into_iter().map(|path| (path, program.clone())));
}

/// Pipes, sockets and the like have no absolute path. What is gone is no longer in the way.
fn is_file_path(path: &Path) -> bool {
    path.is_absolute() && !path.as_os_str().as_bytes().ends_with(b" (deleted)")
}

/// The files in `/proc/<pid>/maps`: the sixth field of a line, which can hold spaces.
fn mapped(maps: &[u8]) -> impl Iterator<Item = PathBuf> {
    maps.split(|&byte| byte == b'\n').filter_map(|line| {
        let mut rest = line;
        for _ in 0..5 {
            let end = rest.iter().position(|&byte| byte == b' ')?;
            rest = rest[end..].trim_ascii_start();
        }
        rest.starts_with(b"/").then(|| unescape(rest))
    })
}

/// `maps` writes a line break in a name as `\012`.
fn unescape(mut name: &[u8]) -> PathBuf {
    let mut bytes = Vec::with_capacity(name.len());
    while let Some((&first, rest)) = name.split_first() {
        if let Some(after) = name.strip_prefix(br"\012") {
            bytes.push(b'\n');
            name = after;
        } else {
            bytes.push(first);
            name = rest;
        }
    }
    OsStr::from_bytes(&bytes).into()
}

/// The arguments that are paths. A development server is often started as
/// `node node_modules/.bin/vite`, and then shows up nowhere else.
fn arguments(
    cmdline: &[u8],
    cwd: Option<&Path>,
    in_container: bool,
) -> impl Iterator<Item = PathBuf> {
    cmdline
        .split(|&byte| byte == 0)
        .filter(|argument| argument.contains(&b'/'))
        .filter_map(move |argument| {
            let path = Path::new(OsStr::from_bytes(argument));
            let path = if path.is_absolute() {
                path.to_path_buf()
            } else {
                cwd?.join(path)
            };
            // Only the filesystem knows where `..` leads, since what is before it can be a symlink.
            // In a container that filesystem is not the one that we see, so only the names are left.
            if !path.components().any(|part| part == Component::ParentDir) {
                Some(path)
            } else if in_container {
                Some(without_parents(&path))
            } else {
                fs::canonicalize(path).ok()
            }
        })
}

/// Takes each `..` out together with the name before it.
fn without_parents(path: &Path) -> PathBuf {
    let mut plain = PathBuf::new();
    for part in path.components() {
        if part == Component::ParentDir {
            plain.pop();
        } else {
            plain.push(part);
        }
    }
    plain
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::super::testing::Sample;
    use super::*;

    #[test]
    fn mapped_files_are_read_from_their_lines() {
        let maps = b"\
55d0-55d1 r-xp 00000000 08:01 1234    /data/web-app/node_modules/a/addon.node
7f00-7f01 r--p 00000000 08:01 1235    /data/ml lab/model  v2.bin
7f02-7f03 r--p 00000000 08:01 1236    /data/line\\012break
7f04-7f05 rw-p 00000000 00:00 0\x20
7f06-7f07 rw-p 00000000 00:00 0       [heap]
";
        let found: Vec<_> = mapped(maps).collect();
        let expected = [
            "/data/web-app/node_modules/a/addon.node",
            "/data/ml lab/model  v2.bin",
            "/data/line\nbreak",
        ];
        assert_eq!(found, expected.map(PathBuf::from));
    }

    #[test]
    fn arguments_with_a_slash_are_paths() {
        let cmdline = b"node\0node_modules/.bin/vite\0--port=5173\0/data/notes/a.md\0";
        let found = |cwd| arguments(cmdline, cwd, false).collect::<Vec<_>>();
        let expected = ["/data/web-app/node_modules/.bin/vite", "/data/notes/a.md"];
        assert_eq!(
            found(Some(Path::new("/data/web-app"))),
            expected.map(PathBuf::from)
        );
        assert_eq!(found(None), [PathBuf::from("/data/notes/a.md")]);
    }

    #[test]
    fn a_path_that_goes_up_is_resolved() {
        let sample = Sample::new(&[("web-app/src/", ""), ("cli-tool/run", "")]);
        let cwd = sample.path().join("web-app/src");
        let found: Vec<_> =
            arguments(b"../../cli-tool/run\0../gone/x\0", Some(&cwd), false).collect();
        assert_eq!(found, [sample.path().join("cli-tool/run")]);
    }

    #[test]
    fn only_files_that_are_still_there_count() {
        for path in [
            "pipe:[12]",
            "socket:[34]",
            "anon_inode:[eventfd]",
            "/memfd:a (deleted)",
        ] {
            assert!(!is_file_path(Path::new(path)), "{path}");
        }
        assert!(is_file_path(Path::new("/data/web-app")));
    }

    #[test]
    fn what_a_running_program_uses_is_found() {
        let sample = Sample::new(&[("web-app/", "")]);
        let directory = sample.path().join("web-app");
        let mut child = Command::new("sleep")
            .arg("60")
            .current_dir(&directory)
            .spawn()
            .unwrap();
        let found = by_running_programs();
        child.kill().unwrap();
        child.wait().unwrap();
        let expected = InUse {
            path: directory,
            program: "sleep".into(),
        };
        assert!(found.contains(&expected));
        assert!(found.iter().all(|used| used.path.is_absolute()));
    }

    fn mounts(table: &str) -> Vec<Mount> {
        volumes::parse_mount_table(table.as_bytes()).unwrap()
    }

    /// As `bwrap --bind /data/web-app /mnt` sees it.
    #[test]
    fn a_path_of_another_mount_table_is_translated() {
        let ours = mounts(
            "20 1 8:1 / / rw - ext4 /dev/sda1 rw\n\
             21 20 8:2 / /data rw - ext4 /dev/sda2 rw\n\
             22 20 8:2 /web-app /srv/site rw - ext4 /dev/sda2 rw\n",
        );
        let theirs = mounts(
            "30 1 8:1 / / ro - ext4 /dev/sda1 rw\n\
             31 30 8:2 /web-app /mnt rw - ext4 /dev/sda2 rw\n\
             32 30 0:50 / /tmp rw - tmpfs tmpfs rw\n\
             33 30 8:2 /ml-lab /opt rw - ext4 /dev/sda2 rw\n\
             34 30 8:2 /web-app /opt rw - ext4 /dev/sda2 rw\n",
        );
        let find = |path: &str| {
            let mut found = translated(Path::new(path), &theirs, &ours);
            found.sort();
            found
        };
        let both = |below: &str| {
            [format!("/data/web-app{below}"), format!("/srv/site{below}")].map(PathBuf::from)
        };
        assert_eq!(find("/mnt/node_modules"), both("/node_modules"));
        assert_eq!(find("/mnt"), both(""));
        // The later mount at `/opt` covers the earlier one.
        assert_eq!(find("/opt/a"), both("/a"));
        assert_eq!(find("/usr/bin/node"), [PathBuf::from("/usr/bin/node")]);
        // Memory of the container: we have no such place.
        assert_eq!(find("/tmp/build"), Vec::<PathBuf>::new());
        assert_eq!(
            translated(Path::new("/mnt"), &[], &ours),
            Vec::<PathBuf>::new()
        );
    }

    /// Needs `bwrap`.
    #[test]
    #[ignore = "needs bwrap"]
    fn a_program_that_has_the_folder_at_another_place_is_found() {
        let sample = Sample::new(&[("web-app/node_modules/", "")]);
        let modules = sample.path().join("web-app/node_modules");
        let mut child = Command::new("bwrap")
            .args(["--ro-bind", "/", "/", "--die-with-parent", "--bind"])
            .arg(sample.path().join("web-app"))
            .args(["/mnt", "--chdir", "/mnt/node_modules", "sleep", "60"])
            .spawn()
            .unwrap();
        std::thread::sleep(std::time::Duration::from_secs(1));
        assert!(child.try_wait().unwrap().is_none(), "bwrap does not work");
        let found = programs_using(&modules).unwrap();
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(found.contains(&"sleep".to_owned()), "{found:?}");
    }

    #[test]
    fn a_path_on_an_overlay_is_in_its_folders() {
        let theirs = mounts(
            "30 1 0:96 / /mnt rw - overlay overlay rw,lowerdir=/oldroot/data/web-app:/data/a\\040b,\
             upperdir=/data/up,workdir=/data/work\n\
             31 1 0:97 / /opt rw - overlay overlay rw,lowerdir=l/ABC\n",
        );
        let mut found = translated(Path::new("/mnt/src"), &theirs, &[]);
        found.sort();
        let expected = ["/data/a b/src", "/data/up/src", "/data/web-app/src"];
        assert_eq!(found, expected.map(PathBuf::from));
        assert_eq!(
            translated(Path::new("/opt"), &theirs, &[]),
            Vec::<PathBuf>::new()
        );
    }

    #[test]
    fn in_a_container_a_path_that_goes_up_is_followed_by_its_names() {
        let cwd = Path::new("/mnt/src");
        let found: Vec<_> = arguments(b"../node_modules/a.js\0", Some(cwd), true).collect();
        assert_eq!(found, [PathBuf::from("/mnt/node_modules/a.js")]);
    }

    /// Needs `bwrap`.
    #[test]
    #[ignore = "needs bwrap"]
    fn a_program_in_a_container_is_found_in_every_way_it_can_use_a_folder() {
        let sample = Sample::new(&[("web-app/node_modules/a.js", ""), ("web-app/src/", "")]);
        let app = sample.path().join("web-app").display().to_string();
        let overlay = [
            "--overlay-src",
            &app,
            "--tmp-overlay",
            "/mnt",
            "--chdir",
            "/mnt/node_modules",
            "sleep",
            "60",
        ];
        let goes_up = [
            "--bind",
            &app,
            "/mnt",
            "--chdir",
            "/mnt/src",
            "sh",
            "-c",
            "sleep 60; true",
            "../node_modules/a.js",
        ];
        let mut missed = Vec::new();
        for (name, arguments) in [("overlay", &overlay[..]), ("goes up", &goes_up[..])] {
            let mut child = Command::new("bwrap")
                .args(["--ro-bind", "/", "/", "--die-with-parent"])
                .args(arguments)
                .spawn()
                .unwrap();
            std::thread::sleep(std::time::Duration::from_secs(1));
            assert!(child.try_wait().unwrap().is_none(), "bwrap does not work");
            let found = programs_using(&sample.path().join("web-app/node_modules")).unwrap();
            child.kill().unwrap();
            child.wait().unwrap();
            if found.is_empty() {
                missed.push(name);
            }
        }
        assert_eq!(missed, [""; 0]);
    }
}
