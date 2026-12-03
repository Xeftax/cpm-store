//! Checker output: human format (default) or gcc (VS Code problemMatcher).

use crate::checker::{Finding, Mode};

// ==== Output format ====

/// How findings reach the terminal. A two-valued mode, not a `bool` flag: the
/// call sites read `OutputFormat::Gcc` instead of a bare `true`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OutputFormat {
    /// One block per violation: `warning[rule] path:line: snippet` + the message.
    Human,
    /// One line per violation: `path:line:1: severity: message (rule)`, the shape
    /// a VS Code `problemMatcher` parses.
    Gcc,
}

// ---- Format dispatch (one printer per format) ----

impl OutputFormat {
    /// Prints one finding in this format; `mode` refines the human output only.
    fn emit(self, f: &Finding, mode: &Mode) {
        match self {
            Self::Gcc => emit_gcc(f),
            Self::Human => emit_human(f, mode),
        }
    }
}

// ==== Emission per format ====

fn emit_gcc(f: &Finding) {
    if f.violation {
        println!(
            "{}:{}:1: {}: {} ({})",
            f.path, f.line, f.severity, f.message, f.rule_id
        );
    }
}

fn emit_human(f: &Finding, mode: &Mode) {
    if matches!(mode, Mode::Audit(_)) {
        let status = if f.violation { "VIOLATION" } else { "ok" };
        println!(
            "{status} [{}] {}:{}: {}",
            f.rule_id, f.path, f.line, f.snippet
        );
    } else if f.violation {
        println!(
            "warning[{}] {}:{}: {}",
            f.rule_id, f.path, f.line, f.snippet
        );
        println!("    -> {}", f.message);
    }
}

// ==== Entry point ====

/// Prints every finding in `format`, then the closing summary line (violation
/// count, scope description, file count).
///
/// Total on any input: an empty `findings` slice, an empty `scope_desc` and an
/// audit mode with no candidate all print instead of panicking (the tool exits 0
/// by design, ADR 0001 — blocking stays with compiler, tests and clippy). The
/// `--format=gcc` domain is claimed only for the line shape documented on
/// [`OutputFormat::Gcc`], which the VS Code problemMatcher parses.
pub fn print(
    findings: &[Finding],
    n_files: usize,
    mode: &Mode,
    format: OutputFormat,
    scope_desc: &str,
) {
    let violations = findings.iter().filter(|f: &&Finding| f.violation).count();
    for f in findings {
        format.emit(f, mode);
    }
    println!(
        "\n{violations} violation(s) — {scope_desc} ({n_files} .rs files) — exit 0 (warning only, ADR 0001)"
    );
}
