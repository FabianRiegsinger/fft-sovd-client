//! `fft-sovd completions` and `fft-sovd man`: shell completions and manual
//! pages generated from the same definitions as `--help`, so they never
//! drift from the real options.

use std::io::Write;
use std::path::Path;

use clap::CommandFactory;
use clap_complete::Shell;

use crate::{Cli, CliError};

/// Prints the completion script for `shell`.
pub fn completions(shell: Shell, out: &mut impl Write) -> Result<(), CliError> {
    let mut cmd = Cli::command();
    // Into a buffer first: clap_complete panics on a closed pipe.
    let mut buf = Vec::new();
    clap_complete::generate(shell, &mut cmd, "fft-sovd", &mut buf);
    out.write_all(&buf)?;
    Ok(())
}

/// Without `dir`: prints the main page (`fft-sovd.1`) to `out`. With `dir`:
/// writes one page per command (`fft-sovd.1`, `fft-sovd-flash.1`,
/// `fft-sovd-log-show.1`, ...) into it and lists them.
pub fn man(dir: Option<&Path>, out: &mut impl Write) -> Result<(), CliError> {
    let mut cmd = Cli::command();
    cmd.build();
    let Some(dir) = dir else {
        clap_mangen::Man::new(cmd).render(out)?;
        return Ok(());
    };
    std::fs::create_dir_all(dir)?;
    let mut pages = Vec::new();
    collect(&cmd, "fft-sovd", &mut pages);
    for (name, page) in pages {
        let path = dir.join(format!("{name}.1"));
        let mut buf = Vec::new();
        clap_mangen::Man::new(page)
            .title(name.clone())
            .render(&mut buf)?;
        std::fs::write(&path, buf)?;
        writeln!(out, "{}", path.display())?;
    }
    Ok(())
}

/// The command and every subcommand below it, named like `git` names its
/// pages (`fft-sovd-log-show`). `help` is skipped.
fn collect(cmd: &clap::Command, name: &str, pages: &mut Vec<(String, clap::Command)>) {
    pages.push((name.to_owned(), cmd.clone().name(name.to_owned())));
    for sub in cmd.get_subcommands().filter(|s| s.get_name() != "help") {
        collect(sub, &format!("{name}-{}", sub.get_name()), pages);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completions_name_the_commands() {
        let mut out = Vec::new();
        completions(Shell::Bash, &mut out).unwrap_or_default();
        let script = String::from_utf8_lossy(&out);
        assert!(script.contains("fft-sovd"));
        assert!(script.contains("flash"));
        assert!(script.contains("operations"));
    }

    #[test]
    fn man_pages_cover_every_command() {
        let dir = std::env::temp_dir().join(format!("fft-sovd-man-{}", std::process::id()));
        let mut out = Vec::new();
        man(Some(&dir), &mut out).unwrap_or_default();
        for page in [
            "fft-sovd.1",
            "fft-sovd-flash.1",
            "fft-sovd-log-show.1",
            "fft-sovd-faults-clear.1",
        ] {
            let text = std::fs::read_to_string(dir.join(page)).unwrap_or_default();
            assert!(text.contains(".TH"), "{page} missing or empty");
        }
        let main = std::fs::read_to_string(dir.join("fft-sovd.1")).unwrap_or_default();
        assert!(
            main.contains("ISO 17978"),
            "long description is in the page"
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
