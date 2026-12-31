//! Choose the renderer before `WebKit` creates the window. Turning off acceleration on an
//! existing view can leave it unable to receive mouse wheel events.

use std::env;
use std::io::{self, Write};
use std::os::unix::process::CommandExt;
use std::process::Command;

const RENDERER: &str = "WEBKIT_DISABLE_DMABUF_RENDERER";

pub(super) fn prepare() {
    // The launcher usually sets this. Respect a choice made in the terminal too.
    if env::var_os(RENDERER).is_some() {
        // Linux would otherwise show the name "exe" in system monitors after exec.
        let _ = rustix::thread::set_name(c"reclaimfs-desktop");
        return;
    }

    // Direct launch. Replace this process once, before opening any files or starting any
    // threads. This sets the environment safely and runs the same executable even if it
    // has been replaced on disk.
    let mut args = env::args_os();
    let mut program = Command::new("/proc/self/exe");
    if let Some(name) = args.next() {
        program.arg0(name);
    }
    let error = program.args(args).env(RENDERER, "1").exec();

    // If the system disallows exec, leave WebKit on its default renderer.
    let _ = writeln!(
        io::stderr(),
        "reclaimfs-desktop: using the default renderer: {error}"
    );
}
