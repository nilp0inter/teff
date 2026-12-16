use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use teff_service::{CheckReport, DiagnosticView, FileCheckView, TeffService};

#[derive(Debug, Parser)]
#[command(name = "teff", version, about = "Read-only Teff review tooling")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Check Teff Markdown documents without modifying them.
    Check {
        /// Treat desynchronized targets as validation failures.
        #[arg(long)]
        strict: bool,
        /// Markdown files to check.
        #[arg(value_name = "PATH", required = true)]
        paths: Vec<PathBuf>,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match cli.command {
        Command::Check { strict, paths } => ExitCode::from(check(&paths, strict)),
    }
}

fn check(paths: &[PathBuf], strict: bool) -> u8 {
    match TeffService::check_paths(paths, strict) {
        Ok(report) => {
            if let Err(error) = print_report(&report) {
                eprintln!("error: failed to write report: {error}");
                return 2;
            }
            match report.code {
                0 => 0,
                1 => 1,
                _ => 2,
            }
        }
        Err(error) => {
            eprintln!("error: {error}");
            2
        }
    }
}

fn print_report(report: &CheckReport) -> io::Result<()> {
    let stdout = io::stdout();
    let mut output = stdout.lock();
    for file in &report.files {
        print_file(&mut output, file)?;
    }
    Ok(())
}

fn print_file(output: &mut impl Write, file: &FileCheckView) -> io::Result<()> {
    writeln!(output, "{}: {}", file.path, file.status)?;
    let mut diagnostics: Vec<&DiagnosticView> = file.diagnostics.iter().collect();
    diagnostics.sort_by(|left, right| diagnostic_key(left).cmp(&diagnostic_key(right)));
    for diagnostic in diagnostics {
        write!(output, "{}: ", file.path)?;
        if let Some(span) = &diagnostic.span {
            write!(output, "bytes {}..{}: ", span.start, span.end)?;
        }
        write!(
            output,
            "{} [{}]: {}",
            diagnostic.severity, diagnostic.kind, diagnostic.message
        )?;
        if let Some(discussion_id) = &diagnostic.discussion_id {
            write!(output, " (discussion {discussion_id})")?;
        }
        writeln!(output)?;
    }
    Ok(())
}

fn diagnostic_key(
    diagnostic: &DiagnosticView,
) -> (Option<usize>, Option<usize>, &str, &str, Option<&str>, &str) {
    (
        diagnostic.span.as_ref().map(|span| span.start),
        diagnostic.span.as_ref().map(|span| span.end),
        &diagnostic.kind,
        &diagnostic.severity,
        diagnostic.discussion_id.as_deref(),
        &diagnostic.message,
    )
}
