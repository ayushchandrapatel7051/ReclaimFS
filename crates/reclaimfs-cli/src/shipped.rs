//! Shell completions and the man page, which the packages install. Both are made from the arguments
//! themselves, so that they cannot say anything else than the program does.

use std::io::{self, BufWriter, Write};

use clap::{Arg, ArgAction, Command, ValueEnum};
use clap_complete::Shell;
use clap_mangen::roff::{Inline, Roff, bold, italic, roman};

/// The shells that the packages install completions for.
#[derive(Debug, Clone, Copy, ValueEnum)]
pub(crate) enum CompletionShell {
    Bash,
    Zsh,
    Fish,
}

impl From<CompletionShell> for Shell {
    fn from(shell: CompletionShell) -> Self {
        match shell {
            CompletionShell::Bash => Self::Bash,
            CompletionShell::Zsh => Self::Zsh,
            CompletionShell::Fish => Self::Fish,
        }
    }
}

pub(crate) fn completions(mut command: Command, shell: CompletionShell) -> io::Result<()> {
    let name = command.get_name().to_owned();
    // Into memory first: the generator panics if it cannot write, as when the reader has gone.
    let mut script = Vec::new();
    clap_complete::generate(Shell::from(shell), &mut command, name, &mut script);
    io::stdout().lock().write_all(&script)
}

/// One page for all commands. `exit_codes` is the list that `--help` ends with.
pub(crate) fn man_page(mut command: Command, exit_codes: &str) -> io::Result<()> {
    // Gives each command its full name, as in `reclaimfs snapshots pin`.
    command.build();
    let name = command.get_name().to_owned();
    let version = command.get_version().unwrap_or_default();

    let mut page = Roff::new();
    page.control(
        "TH",
        [
            name.as_str(),
            "1",
            "",
            &format!("{name} {version}"),
            "User Commands",
        ],
    );
    section(&mut page, "NAME");
    page.text([roman(format!("{name} - {}", text_of(command.get_about())))]);
    section(&mut page, "SYNOPSIS");
    page.text([bold(name.as_str()), roman(" "), italic("COMMAND")]);
    section(&mut page, "DESCRIPTION");
    paragraphs(&mut page, &text_of(command.get_long_about()));
    section(&mut page, "COMMANDS");
    for sub in command.get_subcommands() {
        describe(&mut page, sub);
    }
    section(&mut page, "EXIT STATUS");
    for line in exit_codes.lines().skip(1) {
        if let Some((code, meaning)) = line.trim().split_once("  ") {
            page.control("TP", []);
            page.text([bold(code)]);
            page.text([roman(meaning.trim())]);
        }
    }

    let mut out = BufWriter::new(io::stdout().lock());
    page.to_writer(&mut out)?;
    out.flush()
}

fn describe(page: &mut Roff, command: &Command) {
    // `help` only repeats what is here.
    if command.is_hide_set() || command.get_name() == "help" {
        return;
    }
    let name = command.get_bin_name().unwrap_or(command.get_name());
    page.control("SS", [name]);
    let usage = command.clone().render_usage().to_string();
    page.text([bold(usage.trim_start_matches("Usage: "))]);
    page.control("PP", []);
    let about = command.get_long_about().or(command.get_about());
    paragraphs(page, &text_of(about));
    for arg in command.get_arguments() {
        if !arg.is_hide_set() && !matches!(arg.get_id().as_str(), "help" | "version") {
            option(page, arg);
        }
    }
    for sub in command.get_subcommands() {
        describe(page, sub);
    }
}

fn option(page: &mut Roff, arg: &Arg) {
    let values = arg
        .get_value_names()
        .map_or_default(|names| names.iter().map(ToString::to_string).collect::<Vec<_>>())
        .join(" ");
    let takes_value = matches!(arg.get_action(), ArgAction::Set | ArgAction::Append);
    let mut term: Vec<Inline> = Vec::new();
    if let Some(short) = arg.get_short() {
        term.push(bold(format!("-{short}")));
        if arg.get_long().is_some() {
            term.push(roman(", "));
        }
    }
    if let Some(long) = arg.get_long() {
        term.push(bold(format!("--{long}")));
    }
    if takes_value {
        if !term.is_empty() {
            term.push(roman(" "));
        }
        term.push(italic(values));
    }
    page.control("TP", []);
    page.text(term);
    let mut help = text_of(arg.get_long_help().or(arg.get_help()));
    let possible: Vec<String> = arg
        .get_possible_values()
        .iter()
        .filter(|value| takes_value && !value.is_hide_set())
        .map(|value| value.get_name().to_owned())
        .collect();
    if !possible.is_empty() {
        help = format!("{help} [possible values: {}]", possible.join(", "));
    }
    let defaults: Vec<_> = arg
        .get_default_values()
        .iter()
        .map(|value| value.to_string_lossy())
        .collect();
    if takes_value && !defaults.is_empty() {
        help = format!("{help} [default: {}]", defaults.join(" "));
    }
    page.text([roman(help)]);
}

fn section(page: &mut Roff, title: &str) {
    page.control("SH", [title]);
}

fn text_of(text: Option<&clap::builder::StyledStr>) -> String {
    text.map_or_default(ToString::to_string)
}

/// Blank lines separate paragraphs. The lines within one are filled by the reader.
fn paragraphs(page: &mut Roff, text: &str) {
    for (number, paragraph) in text.split("\n\n").enumerate() {
        if number > 0 {
            page.control("PP", []);
        }
        page.text([roman(paragraph.replace('\n', " "))]);
    }
}
