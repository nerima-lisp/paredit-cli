use super::*;

/// Reports every inline `; paredit:ignore` directive that silences no finding
/// (a stale ignore or a typo'd rule name). Detection runs against *all* rules —
/// independent of `--rule`/`--exclude` — so an ignore is "unused" only when it
/// matches no finding the file actually has, and the run exits 3 if any are
/// found so CI can keep the ignore list clean.
pub(super) fn lint_report_unused_suppressions(
    args: &LintReportArgs,
    files: &[std::path::PathBuf],
) -> CommandResult {
    let mut entries = Vec::new();

    for file in files {
        let (input, dialect, tree) = read_input_dialect_and_tree(Some(file.clone()), args.dialect)?;
        let present = findings_by_line(file, dialect, &tree, &input.text)?;
        let suppressions = LintSuppressions::parse_in_tree(&input.text, &tree);
        for unused in suppressions.unused_directives(&present, args.require_suppression_reason) {
            entries.push((file.display().to_string(), unused));
        }
    }

    let unused_count = entries.len();
    print_lint_unused_suppressions(&entries, args.output)?;

    if unused_count > 0 {
        return Err(crate::presentation::cli::gate::gate_failure(format!(
            "lint-report policy failed: {unused_count} unused suppression(s)"
        )));
    }

    Ok(())
}

/// Reports every inline suppression directive whose `-until` date has passed,
/// whether or not it currently silences anything. Unlike
/// [`lint_report_unused_suppressions`], use is irrelevant here: a directive
/// still actively hiding a finding past its own deadline is the one that most
/// needs a human decision. Exits 3 if any are found.
pub(super) fn lint_report_expired_suppressions(
    args: &LintReportArgs,
    files: &[std::path::PathBuf],
) -> CommandResult {
    let today = Date::today();
    let mut entries = Vec::new();

    for file in files {
        let (input, _dialect, tree) =
            read_input_dialect_and_tree(Some(file.clone()), args.dialect)?;
        let suppressions = LintSuppressions::parse_in_tree(&input.text, &tree);
        for expired in suppressions.expired_directives(today) {
            entries.push((file.display().to_string(), expired));
        }
    }

    let expired_count = entries.len();
    print_lint_expired_suppressions(&entries, args.output)?;

    if expired_count > 0 {
        return Err(crate::presentation::cli::gate::gate_failure(format!(
            "lint-report policy failed: {expired_count} expired suppression(s)"
        )));
    }

    Ok(())
}

/// Lists every inline suppression directive across the scanned files, used or
/// not — the full survey `--report-suppressions` provides, one step past
/// `--report-unused-suppressions`'s stale-only view. Always exits 0: a survey,
/// not a gate.
pub(super) fn lint_report_suppressions(
    args: &LintReportArgs,
    files: &[std::path::PathBuf],
) -> CliResult<()> {
    let mut entries = Vec::new();

    for file in files {
        let (input, dialect, tree) = read_input_dialect_and_tree(Some(file.clone()), args.dialect)?;
        let present = findings_by_line(file, dialect, &tree, &input.text)?;
        let suppressions = LintSuppressions::parse_in_tree(&input.text, &tree);
        for entry in suppressions.inventory(&present) {
            entries.push((file.display().to_string(), entry));
        }
    }

    print_lint_suppression_inventory(&entries, args.output)
}

/// Drops files under any `--suppress-path` prefix, so lint findings never
/// surface for generated code or vendored dependencies a project cannot edit
/// to carry an inline `paredit:ignore`. Scoped to `inspect lint` alone; other
/// commands still see these files — `paths.exclude` is the flag for hiding a
/// path everywhere.
pub(super) fn filter_suppressed_paths(
    files: Vec<std::path::PathBuf>,
    prefixes: &[std::path::PathBuf],
) -> Vec<std::path::PathBuf> {
    if prefixes.is_empty() {
        return files;
    }
    let normalized: Vec<std::path::PathBuf> = prefixes.iter().map(|p| normalize(p)).collect();
    files
        .into_iter()
        .filter(|file| {
            let candidate = normalize(file);
            !normalized
                .iter()
                .any(|prefix| candidate.starts_with(prefix))
        })
        .collect()
}

/// The absolute, canonical form of `path`, for a prefix comparison that a
/// relative invocation directory or a `..` cannot fool. Falls back to a plain
/// `current_dir`-joined path when `path` does not exist (a `--suppress-path`
/// is allowed to name a directory with nothing under it yet).
pub(super) fn normalize(path: &std::path::Path) -> std::path::PathBuf {
    std::fs::canonicalize(path)
        .unwrap_or_else(|_| std::env::current_dir().unwrap_or_default().join(path))
}
