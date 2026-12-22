use super::*;

/// Emits findings in one of the interchange formats the report envelope
/// already knows how to write.
///
/// Lint findings are not `FileFindings`, so this builds the flattened rows the
/// envelope's emitters consume directly rather than routing through a trait
/// impl. That is the whole adapter: a lint finding is already a rule, a path, a
/// span, and a message, which is exactly a row.
///
/// SARIF and GitHub annotations are deliberately *not* handled here. Both have
/// a richer lint-specific rendering — SARIF advertises the whole rule catalogue
/// and carries the auto-fixes, GitHub carries a column — and reaching them
/// through the generic path would be a downgrade.
pub(super) fn lint_report_interop(
    format: EmitFormat,
    args: &LintReportArgs,
    files: &[std::path::PathBuf],
    active: &[&str],
    meta: &RuleMetaResolver<'_>,
    custom: &CustomRules,
) -> CommandResult {
    let baseline = load_baseline(args)?;
    let mut rows = Vec::new();
    let mut finding_rules: Vec<&'static str> = Vec::new();

    for file in files {
        let (input, dialect, tree) = read_input_dialect_and_tree(Some(file.clone()), args.dialect)?;
        let findings = merge_custom(
            collect_selected_findings(file, dialect, &tree, active)?,
            custom,
            file,
            dialect,
            &tree,
        );
        let findings = retain_unsuppressed(findings, &input.text, &tree);
        let findings = retain_unbaselined(findings, &input.text, baseline.as_ref());
        let lines = LineIndex::new(&input.text);
        for finding in findings {
            if !active.contains(&finding.rule) {
                continue;
            }
            finding_rules.push(finding.rule);
            let start = finding.span.start().get();
            let (line, _) = lines.locate(start);
            rows.push(Row {
                path: finding.path.display().to_string(),
                dialect: dialect.label(),
                kind: finding.rule,
                severity: match meta.severity(finding.rule) {
                    Severity::Error => FindingSeverity::Error,
                    Severity::Warning => FindingSeverity::Warning,
                },
                line,
                span_start: start,
                span_end: finding.span.end().get(),
                message: finding.message,
                fields: vec![("category", serde_json::json!(meta.category(finding.rule)))],
            });
        }
    }

    let gate = gate_message(&finding_rules, args, meta.overrides());
    let flat = Flattened {
        command: "inspect lint",
        rows,
        // Every dialect this build parses has at least one applicable rule, so
        // lint has no "not examined" class to report.
        skipped: Vec::new(),
        file_count: files.len(),
        gate: gate_flag(args),
        gate_passed: gate.is_none(),
        violations: gate.iter().cloned().collect(),
    };

    match format {
        EmitFormat::Junit => print!("{}", report_interop::junit(&flat)),
        EmitFormat::CodeClimate => println!(
            "{}",
            paredit_core_cli::runtime::report_json(&report_interop::code_climate(&flat))?
        ),
        EmitFormat::Csv => print!("{}", report_interop::delimited(&flat, true)),
        EmitFormat::Tsv => print!("{}", report_interop::delimited(&flat, false)),
        EmitFormat::Html => print!("{}", report_interop::html(&flat)),
        EmitFormat::Markdown => print!("{}", report_interop::markdown(&flat)),
        // Routed to their richer lint-specific renderers before this call.
        EmitFormat::Sarif | EmitFormat::Github => unreachable!(),
    }

    if let Some(message) = gate {
        return Err(crate::presentation::cli::gate::gate_failure(format!(
            "lint-report policy failed: {message}"
        )));
    }

    Ok(())
}

/// Which flag armed the gate, for the formats that report it.
pub(super) const fn gate_flag(args: &LintReportArgs) -> Option<&'static str> {
    if args.fail_on.is_some() {
        Some("--fail-on")
    } else if args.fail_on_finding {
        Some("--fail-on-finding")
    } else {
        None
    }
}

/// Emits findings from the active rules as GitHub Actions annotations
/// (`::error file=...,line=...,col=...::rule: message`), which the Actions
/// runner renders as inline annotations on the pull request diff. Applies the
/// same `--fail-on-finding` gate as the standard report.
pub(super) fn lint_report_github(
    args: &LintReportArgs,
    files: &[std::path::PathBuf],
    active: &[&str],
    meta: &RuleMetaResolver<'_>,
    custom: &CustomRules,
) -> CommandResult {
    let baseline = load_baseline(args)?;
    let mut finding_rules: Vec<&'static str> = Vec::new();

    // Analysed in parallel, *printed* serially: an annotation stream that
    // interleaved by thread would be unreadable and, worse, unstable between
    // runs. The split is the general shape for adopting `analyze_files` in a
    // command that emits as it goes — compute per file, emit in file order.
    let analysis = analyze_files(files, args.dialect, |file, dialect, tree, input| {
        let findings = merge_custom(
            collect_selected_findings(file, dialect, tree, active)?,
            custom,
            file,
            dialect,
            tree,
        );
        let findings = retain_unsuppressed(findings, &input.text, tree);
        let findings = retain_unbaselined(findings, &input.text, baseline.as_ref());
        let lines = LineIndex::new(&input.text);
        CliResult::Ok(
            findings
                .into_iter()
                .filter(|finding| active.contains(&finding.rule))
                .map(|finding| {
                    let (line, column) = lines.locate(finding.span.start().get());
                    (finding, line, column)
                })
                .collect::<Vec<_>>(),
        )
    });
    if analysis.is_total_failure() {
        return Err(total_failure(analysis.failed).into());
    }
    note_partial_failures(&analysis.failed);

    for (finding, line, column) in analysis.succeeded.into_iter().flatten() {
        finding_rules.push(finding.rule);
        print_lint_github_annotation(
            &finding.path.display().to_string(),
            line,
            column,
            finding.rule,
            &finding.message,
            meta.severity(finding.rule),
        );
    }

    if let Some(message) = gate_message(&finding_rules, args, meta.overrides()) {
        return Err(crate::presentation::cli::gate::gate_failure(format!(
            "lint-report policy failed: {message}"
        )));
    }

    Ok(())
}
