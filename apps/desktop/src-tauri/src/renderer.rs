//! Choose process defaults before glibc starts allocating scan buffers and before
//! `WebKit` creates the window. Changing acceleration later can break wheel input.

use std::env;
use std::ffi::OsString;
use std::io::{self, Write};
use std::os::unix::process::CommandExt;
use std::process::Command;

const RENDERER: &str = "WEBKIT_DISABLE_DMABUF_RENDERER";
const MMAP_THRESHOLD: &str = "MALLOC_MMAP_THRESHOLD_";

fn defaults(get: impl Fn(&str) -> Option<OsString>) -> Vec<(&'static str, &'static str)> {
    let mut missing = Vec::new();
    if get(RENDERER).is_none() {
        missing.push((RENDERER, "1"));
    }
    // Keep large vectors eligible for separate mappings after repeated scans.
    // With glibc's adaptive threshold their pages can stay on the heap after drop.
    if cfg!(target_env = "gnu")
        && get(MMAP_THRESHOLD).is_none()
        && !get("GLIBC_TUNABLES").is_some_and(|s| s.to_string_lossy().contains("glibc.malloc."))
    {
        missing.push((MMAP_THRESHOLD, "131072"));
    }
    missing
}

pub(super) fn prepare() {
    let missing = defaults(|key| env::var_os(key));
    if missing.is_empty() {
        // Linux would otherwise show the name "exe" in system monitors after exec.
        let _ = rustix::thread::set_name(c"reclaimfs-desktop");
        return;
    }

    // Replace this process once, before opening any files or starting any threads.
    // Set both defaults in one exec and preserve the executable even across an update.
    let mut args = env::args_os();
    let mut program = Command::new("/proc/self/exe");
    if let Some(name) = args.next() {
        program.arg0(name);
    }
    let error = program.args(args).envs(missing).exec();
    let _ = writeln!(
        io::stderr(),
        "reclaimfs-desktop: could not apply startup defaults: {error}"
    );
}

#[cfg(all(test, target_env = "gnu"))]
mod tests {
    use super::*;

    #[test]
    fn one_launch_applies_both_defaults_and_respects_the_launcher() {
        let settings = defaults(|_| None);
        assert_eq!(settings, [(RENDERER, "1"), (MMAP_THRESHOLD, "131072")]);
        let ready = defaults(|key| {
            settings
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| OsString::from(v))
        });
        assert_eq!(ready, Vec::new());
        assert_eq!(
            defaults(|key| (key == RENDERER).then(|| "0".into())),
            [(MMAP_THRESHOLD, "131072")]
        );
    }

    #[test]
    fn explicit_allocator_settings_win() {
        for (key, value) in [
            (MMAP_THRESHOLD, "262144"),
            ("GLIBC_TUNABLES", "glibc.malloc.mmap_threshold=262144"),
        ] {
            assert_eq!(
                defaults(|k| (k == key).then(|| value.into())),
                [(RENDERER, "1")]
            );
        }
    }
}
