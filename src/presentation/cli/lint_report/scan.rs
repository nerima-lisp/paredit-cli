use super::*;

pub(super) fn collect_selected_findings(
    file: &std::path::Path,
    dialect: Dialect,
    tree: &SyntaxTree,
    active: &[&str],
) -> CliResult<Vec<LintFinding>> {
    Ok(run_lint_pass(
        file,
        dialect,
        tree,
        tree.source(),
        LintPassRequest {
            active,
            selection: Some(active),
            settings: None,
            measure: false,
        },
    )?
    .findings)
}

pub(super) struct LineIndex<'a> {
    text: &'a str,
    starts: Vec<usize>,
}

impl<'a> LineIndex<'a> {
    pub(super) fn new(text: &'a str) -> Self {
        let mut starts = vec![0];
        starts.extend(
            text.bytes()
                .enumerate()
                .filter_map(|(i, byte)| (byte == b'\n').then_some(i + 1)),
        );
        Self { text, starts }
    }

    pub(super) fn locate(&self, offset: usize) -> (usize, usize) {
        let offset = offset.min(self.text.len());
        let line = self.starts.partition_point(|start| *start <= offset) - 1;
        (line + 1, offset - self.starts[line] + 1)
    }

    pub(super) fn text(&self, line: usize) -> &'a str {
        let Some(&start) = self.starts.get(line.saturating_sub(1)) else {
            return "";
        };
        let end = self.starts.get(line).copied().unwrap_or(self.text.len());
        self.text[start..end].trim()
    }
}

/// The 1-based line and byte-based column of a byte offset in `text`.
pub(super) fn line_and_column(text: &str, offset: usize) -> (usize, usize) {
    let clamped = offset.min(text.len());
    let bytes = text.as_bytes();
    let mut line = 1;
    let mut last_newline = None;
    for (index, byte) in bytes.iter().enumerate().take(clamped) {
        if *byte == b'\n' {
            line += 1;
            last_newline = Some(index);
        }
    }
    let column = match last_newline {
        Some(newline) => clamped - newline,
        None => clamped + 1,
    };
    (line, column)
}

/// Every file `analyze_files` could not analyze failed the same way: none of
/// them did. There is no partial report to produce, so this is the one case
/// where a lint run still fails outright — naming the first failure by input
/// order, the same file a fully serial run would have stopped on first.
pub(super) fn total_failure(failures: Vec<FileFailure>) -> paredit_core_cli::error::FeatureRefusal {
    let first = failures
        .into_iter()
        .next()
        .expect("total failure has at least one failure");
    paredit_core_cli::error::FeatureRefusal::message(
        paredit_core_cli::diagnosis::ErrorCode::InputUnparsable,
        format!(
            "failed to analyze {}: {}",
            first.file.display(),
            first.message
        ),
    )
}

/// Notes, on stderr, any files `analyze_files` could not produce a result
/// for — without failing the command over them. The files that did succeed
/// still have a report worth producing; mirrors the cache-statistics note
/// already printed for the same reason (an aside about the run, not part of
/// the report body).
pub(super) fn note_partial_failures(failures: &[FileFailure]) {
    if failures.is_empty() {
        return;
    }
    eprintln!(
        "warning: {} of the requested files could not be analyzed and are excluded from this report:",
        failures.len()
    );
    for failure in failures {
        eprintln!("  {}: {}", failure.file.display(), failure.message);
    }
}

/// A SARIF `primaryLocationLineHash` for a finding: a hash of the rule and the
/// trimmed content of its source line, so it stays stable when unrelated lines
/// are inserted or removed above it. An occurrence suffix disambiguates two
/// findings that share the same rule and line text.
pub(super) fn line_fingerprint(
    rule: &str,
    lines: &LineIndex<'_>,
    line: usize,
    seen: &mut std::collections::HashMap<String, usize>,
) -> String {
    let line_text = lines.text(line);
    let base = stable_text_hash(&format!("{rule}\n{line_text}"));
    let index = seen.entry(base.clone()).or_insert(0);
    let fingerprint = format!("{base}:{index}");
    *index += 1;
    fingerprint
}

/// The content-derived id of each finding, in the order they are reported.
///
/// The occurrence counter that disambiguates two findings with the same rule
/// and the same normalized form text is scoped per `(path, rule, fingerprint)`,
/// so it is assigned here — where the whole file's findings are in hand —
/// rather than by each rule, which sees one node at a time.
pub(super) fn assign_finding_ids(findings: &[LintFinding], text: &str) -> Vec<String> {
    let mut seen: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    findings
        .iter()
        .map(|finding| {
            let form = text
                .get(finding.span.start().get()..finding.span.end().get())
                .unwrap_or_default();
            // Key on the id a zero occurrence would produce: two findings
            // collide exactly when that string matches, which is the same test
            // `FindingId` itself applies.
            let base = FindingId::new(finding.rule, form, 0);
            let occurrence = seen.entry(base.as_str().to_owned()).or_insert(0);
            let id = FindingId::new(finding.rule, form, *occurrence);
            *occurrence += 1;
            id.as_str().to_owned()
        })
        .collect()
}

/// A finding's baseline identity hash: a hash of its *trimmed source line*, so
/// the identity survives unrelated edits elsewhere in the file (the rule and
/// path complete the key).
pub(super) fn finding_content_hash(text: &str, finding: &LintFinding) -> String {
    finding_content_hash_indexed(&LineIndex::new(text), finding)
}

fn finding_content_hash_indexed(lines: &LineIndex<'_>, finding: &LintFinding) -> String {
    let (line, _) = lines.locate(finding.span.start().get());
    stable_text_hash(lines.text(line))
}

/// The gate-failure message for a set of reported finding rules, honoring both
/// `--fail-on-finding` (any finding) and `--fail-on <severity>` (findings at or
/// above a severity). Returns `None` when neither gate trips. Shared by the
/// SARIF and GitHub paths; the default report uses `evaluate_lint_policy`, which
/// applies the same two rules.
pub(super) fn gate_message(
    finding_rules: &[&'static str],
    args: &LintReportArgs,
    overrides: &SeverityOverrides,
) -> Option<String> {
    let options = LintPolicyOptions::new(args.fail_on_finding, args.fail_on.map(Severity::from));
    let violations = lint_gate_violations(overrides, options, finding_rules);
    (!violations.is_empty()).then(|| violations.join("; "))
}

/// Loads the `--baseline` file, or `None` when the flag is absent.
pub(super) fn load_baseline(args: &LintReportArgs) -> CliResult<Option<LintBaseline>> {
    match &args.baseline {
        None => Ok(None),
        Some(path) => {
            let text = if paredit_core_safety::authority::current()
                .root_guard
                .is_some()
            {
                paredit_core_cli::shared::read_text_file_with_limit(path, u64::MAX - 1)?
            } else {
                std::fs::read_to_string(path).map_err(paredit_core_cli::CliError::io(format!(
                    "reading baseline file {}",
                    path.display()
                )))?
            };
            Ok(Some(LintBaseline::parse(&text)?))
        }
    }
}

/// Drops findings recorded in `baseline` (matched by path + rule + line-content
/// hash), so only new findings survive. A no-op when `baseline` is `None`.
pub(super) fn retain_unbaselined(
    findings: Vec<LintFinding>,
    text: &str,
    baseline: Option<&LintBaseline>,
) -> Vec<LintFinding> {
    let Some(baseline) = baseline else {
        return findings;
    };
    let lines = LineIndex::new(text);
    findings
        .into_iter()
        .filter(|finding| {
            let path = finding.path.display().to_string();
            let hash = finding_content_hash_indexed(&lines, finding);
            !baseline.contains(&path, finding.rule, &hash)
        })
        .collect()
}

/// The automatic fixes for one file, keyed by `(rule, finding start, finding
/// end)` so the fix engine can pair a finding with its rewrite.
///
/// The rules themselves now own their repairs (see
/// [`crate::lint::report::collect_lint_fixes`]); this only reshapes the
/// domain's list into the map the fixpoint loop, SARIF writer, and fix plan
/// all index by. Later entries overwrite earlier ones on an identical key,
/// which is what a rule reporting twice on one span has always resolved to.
pub(super) fn collect_lint_fixes(
    file: &std::path::Path,
    dialect: paredit_core_syntax::dialect::Dialect,
    tree: &paredit_core_syntax::sexpr::SyntaxTree,
    text: &str,
    active: &[&str],
    settings: &RuleSettings,
) -> CliResult<FixMap> {
    let fixable: Vec<&str> = active
        .iter()
        .copied()
        .filter(|rule| crate::lint::report::rule_is_fixable(rule))
        .collect();
    Ok(fix_map(
        run_lint_pass(
            file,
            dialect,
            tree,
            text,
            LintPassRequest {
                active,
                selection: Some(&fixable),
                settings: Some(settings),
                measure: false,
            },
        )?
        .fixes,
    ))
}

/// Fixes keyed by `(rule, finding start, finding end)`, which is how the
/// fixpoint loop, the SARIF writer, and the fix plan all pair a finding with
/// its rewrite.
pub(super) type FixMap = std::collections::HashMap<(&'static str, usize, usize), LintFix>;

pub(super) fn fix_map(fixes: Vec<RuleFixFor>) -> FixMap {
    let mut map = std::collections::HashMap::new();
    for (rule, span, fix) in fixes {
        let (start, end) = (span.start().get(), span.end().get());
        map.insert(
            (rule, start, end),
            LintFix {
                description: fix.description().to_owned(),
                replacements: fix
                    .replacements()
                    .map(|replacement| LintReplacement {
                        byte_offset: replacement.span().start().get(),
                        byte_length: replacement.span().len(),
                        text: replacement.text().to_owned(),
                    })
                    .collect(),
            },
        );
    }
    map
}
