//! The completions and the man page name every command that there is.

#![expect(
    clippy::unwrap_used,
    reason = "clippy.toml exempts test functions, but not the helpers they call"
)]

use std::process::Command;

/// None of these commands reads or writes a file. The environment is empty, so that they could not
/// find those of the person who runs the tests.
fn output(arguments: &[&str]) -> String {
    let done = Command::new(env!("CARGO_BIN_EXE_reclaimfs"))
        .args(arguments)
        .env_clear()
        .output()
        .unwrap();
    assert!(done.status.success(), "{arguments:?}: {done:?}");
    String::from_utf8(done.stdout).unwrap()
}

/// The names under "Commands:" in the help of a command, without `help` itself.
fn commands(of: &[&str]) -> Vec<String> {
    let help = output(&[of, &["--help"]].concat());
    help.lines()
        .skip_while(|line| *line != "Commands:")
        .skip(1)
        .take_while(|line| !line.is_empty())
        .filter_map(|line| {
            // Lines that continue a description are indented further.
            let line = line.strip_prefix("  ")?;
            line.split_whitespace()
                .next()
                .filter(|_| !line.starts_with(' '))
        })
        .filter(|name| *name != "help")
        .map(str::to_owned)
        .collect()
}

#[test]
fn the_man_page_describes_the_commands_that_exist_and_no_others() {
    let page = output(&["man"]);
    let mut expected = Vec::new();
    for name in commands(&[]) {
        expected.push(format!("reclaimfs {name}"));
        for sub in commands(&[&name]) {
            expected.push(format!("reclaimfs {name} {sub}"));
        }
    }
    let described: Vec<String> = page
        .lines()
        .filter_map(|line| line.strip_prefix(".SS "))
        .map(|name| name.trim_matches('"').to_owned())
        .collect();
    assert!(expected.len() > 10, "{expected:?}");
    assert_eq!(described, expected);
}

#[test]
fn the_completions_of_every_shell_offer_every_command() {
    let commands = commands(&[]);
    for shell in ["bash", "zsh", "fish"] {
        let script = output(&["completions", shell]);
        for name in &commands {
            assert!(script.contains(name.as_str()), "{shell}: {name}");
        }
        assert!(script.contains("reclaimfs"), "{shell}");
    }
}
