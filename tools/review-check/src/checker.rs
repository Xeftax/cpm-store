//! Engine of the checker: git, diff, TOML config, rule execution, modes.
//! All orchestration logic lives here; the rules live in `rules/`.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::process::Command;

use crate::rules::{self, Candidate};

// ==== Configuration and result types ====

#[derive(serde::Deserialize)]
pub struct Config {
    pub pattern: Vec<Pattern>,
}

#[derive(serde::Deserialize)]
pub struct Pattern {
    pub id: String,
    pub scope: String,
    #[serde(default)]
    pub severity: String,
    #[serde(default)]
    pub exclude_files: Vec<String>,
    #[serde(default)]
    pub message: String,
    // doc fields (rule, applies_to, when_not_applicable, bad_example, good_example,
    // occurrences): ignored by the checker, read by humans/LLMs.
}

#[derive(PartialEq)]
pub enum Mode {
    Diff,
    All,
    Audit(String),
    Watch, // infinite loop: re-lint when a .rs file changes (mtime polling)
}

pub struct Finding {
    pub rule_id: String,
    pub path: String,
    pub line: usize,
    pub violation: bool,
    pub snippet: String,
    pub message: String,
    pub severity: String,
}

// The one process this tool spawns. Panic contract: `git()` panics when `git`
// cannot be spawned at all (not installed, `root` not a directory) - that is
// `.expect("git failed")` on `Command::output`, deliberate and outside the
// contract of the call sites, which all run inside a git worktree. A failed git
// *command* (unknown ref, no such path) does not panic: it only yields empty
// output, which the callers read as "nothing to report".
// ==== Git plumbing ====

/// Runs `git <args>` in `root` and returns its stdout (lossy UTF-8).
/// Not total: panics when `git` cannot be spawned, i.e. outside a real worktree.
/// A failing git command yields empty output instead. Total on any `args` in a worktree.
pub fn git(root: &str, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .expect("git failed");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

pub fn git_root() -> String {
    git(".", &["rev-parse", "--show-toplevel"])
        .trim()
        .to_string()
}

/// Added lines of the diff base...ref, per .rs file: {path: {line numbers}}.
fn added_lines(root: &str, base: &str, refr: &str) -> HashMap<String, HashSet<usize>> {
    let diff = git(root, &["diff", &format!("{base}...{refr}"), "--", "*.rs"]);
    let mut map: HashMap<String, HashSet<usize>> = HashMap::new();
    let mut cur: Option<String> = None;
    let mut lineno = 0usize;
    for line in diff.lines() {
        if let Some(p) = line.strip_prefix("+++ b/") {
            cur = Some(p.to_string());
            map.insert(p.to_string(), HashSet::new());
        } else if line.starts_with("@@") {
            lineno = line
                .split('+')
                .nth(1)
                .and_then(|s: &str| s.split(',').next())
                .and_then(|n: &str| n.parse().ok())
                .unwrap_or(0);
        } else if let Some(c) = &cur {
            if line.starts_with('+') && !line.starts_with("+++") {
                if let Some(set) = map.get_mut(c) {
                    set.insert(lineno);
                }
                lineno += 1;
            } else if !line.starts_with('-') {
                lineno += 1;
            }
        }
    }
    map
}

// ==== Scope matching ====

/// True when `path` (a repo-relative `.rs` path) is in the `scope` glob of a
/// pattern (`crates/**/*.rs`, `**/main.rs`, `**/*.rs`).
///
/// Total on any input: an empty `scope`, a `scope` without `*`, a trailing slash
/// or an empty `path` all return a bool, never a panic. Domain of the stronger
/// guarantee: the three glob shapes used by `known-patterns.toml`. Anything else
/// is matched as a literal prefix + `.rs`, which is the documented fallback.
pub fn scope_match(scope: &str, path: &str) -> bool {
    //  "**/main.rs" -> suffix; "**/*.rs" -> wildcard '*' + extension
    if let Some(suffix) = scope.strip_prefix("**/") {
        if let Some(ext) = suffix.strip_prefix('*') {
            return path.ends_with(ext);
        }
        return path.ends_with(suffix);
    }
    let prefix = scope
        .trim_end_matches("**/*.rs")
        .trim_end_matches("**/*")
        .trim_end_matches('*');
    path.starts_with(prefix) && path.ends_with(".rs")
}

// ==== Configuration loading ====

/// Loads `<root>/.vibe/review/known-patterns.toml`.
///
/// Domain: the contract is the one of the repository, so this is NOT total. It
/// panics on a missing or unreadable file (`.expect("known-patterns.toml")`) and
/// on invalid TOML or a missing required field
/// (`.expect("parse known-patterns.toml")`). Both panics are intentional: the
/// rule table is a reviewed repository asset, and every entry point of the tool
/// (`main`, `watch`) calls this once at start-up, where a broken table must stop
/// the tool rather than silently lint nothing. On the domain "a worktree of this
/// repository with a valid `known-patterns.toml`", the function is total and the
/// returned `Config` is never partial.
pub fn load_config(root: &str) -> Config {
    let path = Path::new(root).join(".vibe/review/known-patterns.toml");
    toml::from_str(&std::fs::read_to_string(path).expect("known-patterns.toml"))
        .expect("parse known-patterns.toml")
}

// ==== Rule execution ====

/// Runs all rules on the relevant files. Returns all findings.
// rules::all() yields Box<dyn Rule>, so find() borrows a &Box<dyn Rule>: the explicit
// closure type trips clippy::borrowed_box, but dereferencing to &dyn Rule in the
// signature would not match find's bound.
#[allow(clippy::borrowed_box)]
pub fn run(root: &str, cfg: &Config, base: &str, refr: &str, mode: &Mode) -> (Vec<Finding>, usize) {
    let added = added_lines(root, base, refr);
    let files: Vec<String> = match mode {
        Mode::All | Mode::Audit(_) => {
            let mut v: Vec<String> = git(root, &["ls-files", "*.rs"])
                .lines()
                .map(String::from)
                .collect();
            v.sort();
            v
        }
        _ => {
            let mut v: Vec<String> = added.keys().cloned().collect();
            v.sort();
            v
        }
    };

    let mut findings = Vec::new();
    for path in &files {
        for p in &cfg.pattern {
            if !scope_match(&p.scope, path) || p.exclude_files.iter().any(|e: &String| e == path) {
                continue;
            }
            if let Mode::Audit(id) = mode {
                if id != &p.id {
                    continue;
                }
            }
            let src = match mode {
                // All/Audit read the working tree; only the Diff mode reads the git ref
                Mode::All | Mode::Audit(_) | Mode::Watch => {
                    std::fs::read_to_string(Path::new(root).join(path)).unwrap_or_default()
                }
                Mode::Diff => git(root, &["show", &format!("{refr}:{path}")]),
            };
            let ast = match syn::parse_file(&src) {
                Ok(a) => a,
                Err(_) => continue,
            };
            let rule = rules::all()
                .into_iter()
                .find(|r: &Box<dyn rules::Rule>| r.id() == p.id);
            let Some(rule) = rule else { continue };
            for Candidate { line, violation } in rule.candidates(&ast, &src) {
                let in_diff = match mode {
                    Mode::All | Mode::Audit(_) | Mode::Watch => true,
                    Mode::Diff => added
                        .get(path)
                        .map(|s: &HashSet<usize>| s.contains(&line))
                        .unwrap_or(false),
                };
                let emit_violation = violation && in_diff;
                let emit = match mode {
                    Mode::Diff => emit_violation,
                    Mode::All | Mode::Watch => violation,
                    Mode::Audit(_) => true,
                };
                // per-line escape hatch: `// review: ignore <rule-id>` on the finding
                // line or the one just above it (see review-memory-owner)
                let marker = format!("review: ignore {}", p.id);
                let ignored = violation
                    && (line.saturating_sub(2)..line).any(|idx: usize| {
                        src.lines()
                            .nth(idx)
                            .map(|l: &str| l.contains(&marker))
                            .unwrap_or(false)
                    });
                if emit && !ignored {
                    findings.push(Finding {
                        rule_id: p.id.clone(),
                        path: path.clone(),
                        line,
                        violation,
                        snippet: src.lines().nth(line - 1).unwrap_or("").trim().to_string(),
                        message: p.message.clone(),
                        severity: p.severity.clone(),
                    });
                }
            }
        }
    }
    (findings, files.len())
}
