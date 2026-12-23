//! Folders that are known by their name or their place. Both the categories and the folders that belong
//! to programs go by them.

/// Where the system keeps itself and installed programs.
pub(super) const PROGRAMS: [&str; 13] = [
    "/bin",
    "/boot",
    "/etc",
    "/lib",
    "/lib32",
    "/lib64",
    "/libx32",
    "/opt",
    "/sbin",
    "/snap",
    "/usr",
    "/var/lib/flatpak",
    "/var/lib/snapd",
];

/// The same in the home directory: apps, and the extensions of code editors.
pub(super) const PROGRAMS_AT_HOME: [&str; 8] = [
    "snap",
    ".var/app",
    ".vscode/extensions",
    ".vscode-insiders/extensions",
    ".vscode-oss/extensions",
    ".vscode-server/extensions",
    ".cursor/extensions",
    ".windsurf/extensions",
];

/// The same in the data directory of the user.
pub(super) const PROGRAMS_IN_DATA: [&str; 2] = ["flatpak", "zed/extensions"];

/// Where the system keeps containers and their images.
pub(super) const CONTAINERS: [&str; 3] = [
    "/var/lib/docker",
    "/var/lib/containerd",
    "/var/lib/containers",
];

/// The same in the data directory of the user.
pub(super) const CONTAINERS_IN_DATA: [&str; 2] = ["containers", "docker"];

/// Directories of installed packages. A model in them is a part of a package.
pub(super) const PACKAGES: [&[u8]; 3] = [b"node_modules", b"site-packages", b"dist-packages"];

/// Folders in which tools keep models, by the name of the folder around them and their own.
pub(super) const MODEL_FOLDERS: [(&[u8], &[u8]); 5] = [
    (b"huggingface", b"hub"),
    (b"torch", b"hub"),
    (b".ollama", b"models"),
    (b".lmstudio", b"models"),
    (b"lm-studio", b"models"),
];
