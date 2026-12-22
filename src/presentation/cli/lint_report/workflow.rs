use paredit_core_cli::{CliResult, CommandResult};
#[path = "scan.rs"]
mod scan;
use scan::*;
#[path = "catalog.rs"]
mod catalog;
use catalog::*;
#[path = "fix_flow.rs"]
mod fix_flow;
use fix_flow::*;
#[path = "stats.rs"]
mod stats;
use stats::*;
#[path = "suppressions.rs"]
mod suppressions;
use suppressions::*;
#[path = "interop.rs"]
mod interop;
use interop::*;
use paredit_core_lint_engine::suppression::{Date, LintSuppressions};

use crate::lint::custom::{self, CustomRules, RuleMetaResolver};
use crate::lint::pipeline::{merge_custom, retain_unsuppressed};
use crate::lint::report::{
    CATEGORIES, FindingId, LintFinding, LintPassRequest, LintPolicyOptions, RULES, RuleFilter,
    RuleFixFor, RulePreset, RuleSettings, RuleTag, RuleTimings, Severity, SeverityOverrides,
    apply_severity_override, collect_lint_findings, evaluate_lint_policy, lint_gate_violations,
    resolve_active_rules, rule_setting, rule_tags, rule_timing_report, run_lint_pass,
    summarize_lint_findings,
};
use crate::presentation::cli::lint_report::args::{EmitFormat, LintReportArgs};
use crate::presentation::cli::lint_report::baseline::{BaselineEntry, LintBaseline};
use crate::presentation::cli::lint_report::next_commands::{
    fix_apply_next_commands, fix_plan_next_commands,
};
use crate::presentation::cli::lint_report::render::{
    CustomLintTiming, DensityBucket, FindingIds, LintDisplay, LintFileFix, LintFix,
    LintFixGroupResult, LintFixPlanEntry, LintReplacement, LintSarifResult, LintStats,
    LintSuppressionRemoval, LintTiming, SeverityDensitySuggestion, print_custom_lint_explanation,
    print_lint_docs, print_lint_expired_suppressions, print_lint_explanation, print_lint_fix_plan,
    print_lint_fix_report, print_lint_github_annotation, print_lint_presets, print_lint_report,
    print_lint_rule_catalog, print_lint_sarif, print_lint_stats, print_lint_suggest_severity,
    print_lint_suppression_inventory, print_lint_suppression_removal, print_lint_tags,
    print_lint_timings, print_lint_unused_suppressions,
};
use paredit_core_cli::report::FindingSeverity;
use paredit_core_cli::report::interop::{self as report_interop, Flattened, Row};
use paredit_core_syntax::dialect::Dialect;
use paredit_core_syntax::sexpr::{ByteOffset, ByteSpan, SyntaxTree};
use paredit_feature_change_summary::change_summary::domain::{ChangeSummary, summarise};
use paredit_feature_change_summary::change_summary::prose;
use paredit_feature_project_analysis::impact_report::domain::collect_impact_definitions;

use crate::presentation::cli::shared::{
    FileFailure, analyze_files, analyze_files_lazy, apply_byte_span_edits, expand_input_files,
    note_partial_file_failures, read_input_dialect_and_tree, stable_text_hash, total_file_failure,
    unified_diff,
};
use paredit_core_cli::shared::{prepare_expected_write, write_files_with_rollback_expected};

/// The group key for a file with no `in-package` of its own.
///
/// Same spelling as `refactor apply --group-by-impact-area`'s
/// `NO_PACKAGE_GROUP`: both commands group by declared package, and a file
/// with none should read the same way from either report.
const NO_PACKAGE_GROUP: &str = "<no-package>";

pub(in crate::presentation::cli) fn lint_report(args: LintReportArgs) -> CommandResult {
    lint_report_with_parser(args, paredit_core_cli::shared::parse_document)
}

fn lint_report_with_parser(
    args: LintReportArgs,
    parse: impl Fn(
        &paredit_core_cli::args::SourceInput,
        paredit_core_syntax::dialect::Dialect,
    ) -> CliResult<SyntaxTree>
    + Sync,
) -> CommandResult {
    let loaded = crate::presentation::cli::config::workflow::load(
        &crate::presentation::cli::config::args::ConfigLocationArgs::default(),
    )?;
    if loaded.has_errors() {
        return Err(paredit_core_cli::error::FeatureRefusal::message(
            paredit_core_cli::diagnosis::ErrorCode::InputUnparsable,
            "invalid lint configuration",
        )
        .into());
    }
    // Loaded first — and before any file is read — so a rule file that does
    // not parse fails the run rather than contributing nothing to a green
    // one, and so the rule selectors resolved next (FR-E16) see the loaded
    // ruleset's names alongside the shipped catalogue's.
    let custom = custom::load(args.custom_rules.as_deref())?;
    let custom_names: Vec<&'static str> = custom.names().collect();

    // Resolve the selected rules first so the catalogue-only modes honor the
    // same `--rule`/`--exclude`/`--category`/`--tag`/`--preset` selectors as a
    // scan. Every name is validated here, before any file is read, against
    // both the shipped catalogue and the custom rules just loaded.
    let filter = RuleFilter {
        only: &args.rules,
        exclude: &args.exclude,
        categories: &args.categories,
        tags: &args.tags,
        preset: args.preset.into(),
        experimental: args.experimental,
    };
    let active = resolve_active_rules(&filter, &custom_names)?;
    let overrides = resolve_severity_overrides(&args, &custom)?;
    let settings = resolve_rule_settings(&args)?;
    let meta = RuleMetaResolver::new(&overrides, &custom);

    if args.test_rules {
        return lint_report_test_rules(&args, &custom);
    }

    if let Some(rule) = &args.explain {
        // A custom rule loaded successfully above and already shows up in
        // `--list-rules`/`--docs` through the same catalogue; refusing to
        // explain it here would be the one place it is not indistinguishable
        // from a shipped rule. Checked first since a custom rule's name can
        // never collide with a shipped one (`Ruleset::validate` rejects that
        // at load time), so the order cannot change which branch answers.
        if let Some(found) = custom.rule(rule) {
            return Ok(print_custom_lint_explanation(found, args.output)?);
        }
        if !RULES.contains(&rule.as_str()) {
            let suggestion =
                paredit_core_lint_engine::error::did_you_mean(RULES.iter().copied(), rule);
            return Err(paredit_core_cli::error::FeatureRefusal::message(
    paredit_core_cli::diagnosis::ErrorCode::ArgumentFlagCombination,
    format!("unknown lint rule {rule:?}; run `inspect lint --list-rules` for the catalogue{suggestion}"),
)
.into());
        }
        return Ok(print_lint_explanation(rule, args.output)?);
    }

    if args.list_presets {
        let counts = RulePreset::ALL
            .into_iter()
            .map(|preset| {
                let scoped = RuleFilter {
                    preset,
                    experimental: args.experimental,
                    ..RuleFilter::default()
                };
                resolve_active_rules(&scoped, &[]).map(|rules| (preset, rules.len()))
            })
            .collect::<std::result::Result<Vec<_>, _>>()?;
        return Ok(print_lint_presets(&counts, args.output)?);
    }

    if args.list_tags {
        return Ok(print_lint_tags(args.output)?);
    }

    if args.docs {
        return Ok(print_lint_docs(&active, &custom, &args.categories)?);
    }

    if args.list_rules {
        return Ok(print_lint_rule_catalog(
            &active,
            &custom,
            args.fixable,
            args.output,
        )?);
    }

    let files = expand_input_files(&args.files, args.dialect)?;
    let files = filter_suppressed_paths(files, &args.suppress_paths);

    if args.timings {
        return Ok(lint_report_timings(
            &args, &files, &active, &settings, &custom,
        )?);
    }

    if args.sarif || args.emit == Some(EmitFormat::Sarif) {
        return lint_report_sarif(&args, &files, &active, &meta, &custom, &settings);
    }

    if args.github || args.emit == Some(EmitFormat::Github) {
        return lint_report_github(&args, &files, &active, &meta, &custom);
    }

    if let Some(format) = args.emit {
        return lint_report_interop(format, &args, &files, &active, &meta, &custom);
    }

    if args.stats {
        return Ok(lint_report_stats(&args, &files, &active, &meta, &custom)?);
    }

    if args.suggest_severity {
        return Ok(lint_report_suggest_severity(
            &args, &files, &active, &meta, &custom,
        )?);
    }

    if args.remove_unused_suppressions {
        return Ok(lint_report_remove_unused_suppressions(&args, &files)?);
    }

    if args.report_unused_suppressions {
        return lint_report_unused_suppressions(&args, &files);
    }

    if args.report_expired_suppressions {
        return lint_report_expired_suppressions(&args, &files);
    }

    if args.report_suppressions {
        return Ok(lint_report_suppressions(&args, &files)?);
    }

    if let Some(out_path) = args.write_baseline.clone() {
        return Ok(lint_report_write_baseline(
            &args, &files, &active, &custom, &out_path,
        )?);
    }

    if args.fix_plan {
        return Ok(lint_report_fix_plan(&args, &files, &active, &settings)?);
    }

    if args.fix {
        return lint_report_fix(&args, &files, &active, &custom, &settings);
    }

    let baseline = load_baseline(&args)?;
    let mut findings = Vec::new();
    let mut ids: FindingIds = Vec::new();

    let cache = open_lint_cache(&args)?;
    // Everything about this request, other than the file's own bytes, that can
    // change what the rules report. Getting this wrong is the one way a
    // content-addressed cache can be wrong, so it is derived from the resolved
    // values rather than from the flags the caller typed.
    let discriminator = lint_cache_discriminator(&active, &custom, &settings);
    let statistics = std::sync::Mutex::new(paredit_core_safety::cache::CacheStatistics::default());
    // FR-E12: how many loaded custom rules a file's dialect put out of scope,
    // summed across the run. `:dialects` is a guard, not a hint — a rule it
    // excludes never even attempts to match — so this is worth reporting
    // rather than leaving a project to notice only that a rule never fires.
    let dialect_skips = std::sync::Mutex::new(0usize);

    // The 170-rule pass over each file is the heaviest per-file work in this
    // tool and has no dependency between files, so it runs on every core.
    // `analyze_files` returns results in input order, which is what keeps the
    // report byte-identical however the workers were scheduled.
    let analysis = analyze_files_lazy(&files, args.dialect, |file, dialect, input| {
        if !custom.is_empty() {
            let skipped = custom.dialect_skip_count(dialect);
            if skipped > 0 {
                if let Ok(mut total) = dialect_skips.lock() {
                    *total += skipped;
                }
            }
        }
        // The cached value is the *pre-baseline* finding set: a baseline is a
        // filter over the answer, not part of the question, so changing one
        // must not throw the analysis away.
        let key = cache.as_ref().map(|cache| {
            cache.key(
                "lint",
                &format!("{discriminator}|dialect={dialect:?}"),
                &input.text,
            )
        });

        let cached = key
            .as_deref()
            .and_then(|key| cache.as_ref().and_then(|cache| cache.get(key)))
            .as_ref()
            .and_then(|cached| decode_cached_findings(cached, file));
        let (unfiltered, hit) = cached_or_compute(cached, || {
            let tree = parse(input, dialect)?;
            let computed = run_lint_pass(
                file,
                dialect,
                &tree,
                &input.text,
                LintPassRequest {
                    active: &[],
                    selection: Some(&active),
                    settings: Some(&settings),
                    measure: false,
                },
            )?
            .findings;
            let computed = merge_custom(computed, &custom, file, dialect, &tree);
            let computed = retain_unsuppressed(computed, &input.text, &tree);
            if let (Some(cache), Some(key)) = (cache.as_ref(), key.as_deref()) {
                let written = cache.put(key, &encode_cached_findings(&computed));
                if let Ok(mut statistics) = statistics.lock() {
                    statistics.misses += 1;
                    if !written {
                        statistics.write_failures += 1;
                    }
                }
            } else if let Ok(mut statistics) = statistics.lock() {
                statistics.misses += 1;
            }
            CliResult::Ok(computed)
        })?;
        if hit {
            if let Ok(mut statistics) = statistics.lock() {
                statistics.hits += 1;
            }
        }

        let file_findings = retain_unbaselined(unfiltered, &input.text, baseline.as_ref());
        // Ids are assigned per file, against that file's source, and the
        // summary keeps the findings in the order they arrive — so the two
        // lists stay aligned as long as `summarize_lint_findings` only ever
        // filters, which it does.
        let kept: Vec<LintFinding> = file_findings
            .into_iter()
            .filter(|finding| active.contains(&finding.rule))
            .collect();
        let file_ids = assign_finding_ids(&kept, &input.text);
        CliResult::Ok((kept, file_ids))
    });
    if analysis.is_total_failure() {
        return Err(total_failure(analysis.failed).into());
    }
    note_partial_failures(&analysis.failed);
    let file_failures = analysis.failed;

    for (kept, file_ids) in analysis.succeeded {
        ids.extend(file_ids);
        findings.extend(kept);
    }

    // Reported on stderr rather than in the JSON: the cache is an execution
    // detail, and putting it in the report would make the report depend on
    // whether a cache was configured — which is exactly what a cache must
    // never change.
    if cache.is_some() {
        if let Ok(statistics) = statistics.lock() {
            eprintln!(
                "cache: {} hit(s), {} miss(es){}",
                statistics.hits,
                statistics.misses,
                match statistics.write_failures {
                    0 => String::new(),
                    failures => format!(", {failures} unwritable"),
                }
            );
        }
    }
    if let Ok(skipped) = dialect_skips.lock() {
        if *skipped > 0 {
            eprintln!("custom rules: {skipped} rule application(s) skipped by :dialects scope");
        }
    }

    // `active` already carries the eligible custom rule names alongside the
    // shipped ones (FR-E16's widened `resolve_active_rules`), so a rule
    // `lint.disable` excluded is excluded from the checklist here too.
    let summary = summarize_lint_findings(findings, &active);
    let policy = evaluate_lint_policy(
        &overrides,
        LintPolicyOptions::new(args.fail_on_finding, args.fail_on.map(Severity::from)),
        &summary,
    );
    let policy_passed = policy.passed;
    let policy_message = policy.violations.join("; ");

    print_lint_report(
        &summary,
        &policy,
        &ids,
        &file_failures,
        &meta,
        args.output,
        LintDisplay {
            active_rules_only: args.active_rules_only,
            max_findings: args.max_findings,
        },
    )?;

    if !policy_passed {
        return Err(crate::presentation::cli::gate::gate_failure(format!(
            "lint-report policy failed: {policy_message}"
        )));
    }

    Ok(())
}

/// Reports what each rule cost across the scanned files, slowest first.
///
/// Findings are computed and thrown away: the point is the clock, and running
/// the real pass is the only way to measure the real cost. Files are scanned
/// with every rule the selection admits, so the numbers describe the run the
/// caller would otherwise have made.
///
/// Deliberately serial, unlike the report and SARIF paths. Sixteen workers
/// contending for memory bandwidth measure the machine rather than the rules,
/// and a per-rule cost that changes with `--jobs` is not a per-rule cost.
///
/// The loaded custom rules (FR-E5) are measured the same way, serially, for
/// the identical reason — see [`paredit_feature_lint_custom::timed_run`] —
/// and reported as their own section, since they cannot join
/// [`RuleTimings`]: that table is indexed by a rule's compile-time
/// registration position, which a rule read from a file at startup does not
/// have.
fn lint_report_timings(
    args: &LintReportArgs,
    files: &[std::path::PathBuf],
    active: &[&str],
    settings: &RuleSettings,
    custom: &CustomRules,
) -> CliResult<()> {
    let mut total: Option<RuleTimings> = None;
    let mut custom_total: std::collections::BTreeMap<String, (std::time::Duration, u64)> =
        std::collections::BTreeMap::new();

    for file in files {
        let (input, dialect, tree) = read_input_dialect_and_tree(Some(file.clone()), args.dialect)?;
        let result = run_lint_pass(
            file,
            dialect,
            &tree,
            &input.text,
            LintPassRequest {
                active,
                selection: Some(active),
                settings: Some(settings),
                measure: true,
            },
        )?;
        if let Some(measured) = result.timings {
            match &mut total {
                Some(accumulated) => accumulated.merge(&measured),
                None => total = Some(measured),
            }
        }
        if !custom.is_empty() {
            for (rule, elapsed) in custom.timed_findings(&tree, dialect) {
                let entry = custom_total
                    .entry(rule)
                    .or_insert((std::time::Duration::ZERO, 0));
                entry.0 += elapsed;
                entry.1 += 1;
            }
        }
    }

    let custom_total_micros: u128 = custom_total
        .values()
        .map(|(elapsed, _)| elapsed.as_micros())
        .sum();
    let mut custom_rows: Vec<CustomLintTiming> = custom_total
        .into_iter()
        .filter(|(rule, _)| active.contains(&rule.as_str()))
        .map(|(rule, (elapsed, invocations))| {
            let micros = elapsed.as_micros();
            CustomLintTiming {
                rule,
                micros,
                invocations,
                #[allow(clippy::cast_precision_loss)]
                share: if custom_total_micros == 0 {
                    0.0
                } else {
                    (micros as f64 / custom_total_micros as f64) * 100.0
                },
            }
        })
        .collect();
    custom_rows.sort_by(|a, b| b.micros.cmp(&a.micros).then(a.rule.cmp(&b.rule)));

    let Some(total) = total else {
        return print_lint_timings(
            &[],
            0,
            files.len(),
            &custom_rows,
            custom_total_micros,
            args.output,
        );
    };
    let total_micros = total.total().as_micros();
    let mut rows: Vec<LintTiming> = rule_timing_report(&total)
        .into_iter()
        .filter(|(rule, _, invocations)| *invocations > 0 && active.contains(rule))
        .map(|(rule, elapsed, invocations)| {
            let micros = elapsed.as_micros();
            LintTiming {
                rule,
                micros,
                invocations,
                #[allow(clippy::cast_precision_loss)]
                share: if total_micros == 0 {
                    0.0
                } else {
                    (micros as f64 / total_micros as f64) * 100.0
                },
            }
        })
        .collect();
    // Slowest first, ties broken by name so two runs of the same input print
    // the same table.
    rows.sort_by(|a, b| b.micros.cmp(&a.micros).then(a.rule.cmp(b.rule)));

    print_lint_timings(
        &rows,
        total_micros,
        files.len(),
        &custom_rows,
        custom_total_micros,
        args.output,
    )
}

/// Deletes the `paredit:ignore` directives that silence nothing, and narrows
/// the ones only partly stale, writing each changed file through the rollback
/// writer.
///
/// Detection runs against *all* rules — independent of `--rule`/`--exclude` —
/// for the same reason [`lint_report_unused_suppressions`] does: an ignore is
/// stale only when the file has no finding it could have silenced, and a
/// narrowed rule selection would make perfectly live ignores look dead and
/// delete them.
fn lint_report_remove_unused_suppressions(
    args: &LintReportArgs,
    files: &[std::path::PathBuf],
) -> CliResult<()> {
    let mut changed = Vec::new();
    let mut writes = Vec::new();
    let mut removed_total = 0;

    for file in files {
        let (input, dialect, tree) = read_input_dialect_and_tree(Some(file.clone()), args.dialect)?;
        let present = findings_by_line(file, dialect, &tree, &input.text)?;
        let suppressions = LintSuppressions::parse_in_tree(&input.text, &tree);
        let edits = suppressions.removal_edits(&present);
        if edits.is_empty() {
            continue;
        }

        let mut text = input.text.clone();
        // Back to front, so an earlier edit's offsets stay valid.
        for edit in edits.iter().rev() {
            text.replace_range(edit.start..edit.end, &edit.text);
        }
        // Removing a comment cannot unbalance a form, but the guard is what
        // makes that a checked fact rather than an assumption.
        SyntaxTree::parse_with_dialect(&text, dialect).map_err(|_| {
            paredit_core_cli::error::FeatureRefusal::message(
                paredit_core_cli::diagnosis::ErrorCode::RefusalRewriteDoesNotReparse,
                "refusing to edit: source with suppressions removed does not reparse",
            )
        })?;

        let directives: Vec<(usize, Vec<String>)> = edits
            .iter()
            .map(|edit| {
                (
                    edit.comment_line,
                    edit.removed_rules.clone().unwrap_or_default(),
                )
            })
            .collect();
        removed_total += directives.len();
        changed.push(LintSuppressionRemoval {
            path: file.display().to_string(),
            removed: directives.len(),
            directives,
        });
        writes.push(prepare_expected_write(&input, dialect, text)?);
    }

    if !writes.is_empty() {
        write_files_with_rollback_expected(writes)?;
    }

    print_lint_suppression_removal(&changed, removed_total, args.output)
}

/// Line -> the rules that reported a finding there, across every rule.
fn findings_by_line(
    file: &std::path::Path,
    dialect: paredit_core_syntax::dialect::Dialect,
    tree: &SyntaxTree,
    text: &str,
) -> CliResult<std::collections::HashMap<usize, std::collections::HashSet<&'static str>>> {
    let mut present: std::collections::HashMap<usize, std::collections::HashSet<&'static str>> =
        std::collections::HashMap::new();
    for finding in collect_lint_findings(file, dialect, tree)? {
        let (line, _) = line_and_column(text, finding.span.start().get());
        present.entry(line).or_default().insert(finding.rule);
    }
    Ok(present)
}

/// Emits findings from the active rules as SARIF 2.1.0, computing each
/// finding's line/column from its source file, then applies the same
/// `--fail-on-finding` gate as the standard report.
fn lint_report_sarif(
    args: &LintReportArgs,
    files: &[std::path::PathBuf],
    active: &[&str],
    meta: &RuleMetaResolver<'_>,
    custom: &CustomRules,
    settings: &RuleSettings,
) -> CommandResult {
    let baseline = load_baseline(args)?;
    let mut results = Vec::new();
    // Disambiguates identical (rule, line-content) fingerprints so two findings
    // on look-alike lines get distinct stable ids.
    let mut fingerprint_seen: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();

    // The analysis is parallel; the *fingerprint* assignment is not, and must
    // not be. `fingerprint_seen` counts occurrences across the whole run, so a
    // finding's suffix depends on how many identical-looking lines preceded it
    // — which is only well defined in file order. Computing per file in
    // parallel and numbering afterwards keeps both properties.
    let analysis = analyze_files(files, args.dialect, |file, dialect, tree, input| {
        let pass = run_lint_pass(
            file,
            dialect,
            tree,
            &input.text,
            LintPassRequest {
                active,
                selection: Some(active),
                settings: Some(settings),
                measure: false,
            },
        )?;
        let mut fixes = fix_map(pass.fixes);
        let findings = merge_custom(pass.findings, custom, file, dialect, tree);
        custom_fixes(custom, file, dialect, tree, active, &mut fixes);
        let findings = retain_unsuppressed(findings, &input.text, tree);
        let findings = retain_unbaselined(findings, &input.text, baseline.as_ref());
        let findings: Vec<LintFinding> = findings
            .into_iter()
            .filter(|finding| active.contains(&finding.rule))
            .collect();
        let ids = assign_finding_ids(&findings, &input.text);
        CliResult::Ok((findings, ids, fixes, input.text.clone()))
    });
    if analysis.is_total_failure() {
        return Err(total_failure(analysis.failed).into());
    }
    note_partial_failures(&analysis.failed);

    for (findings, ids, fixes, text) in analysis.succeeded {
        let lines = LineIndex::new(&text);
        for (index, finding) in findings.into_iter().enumerate() {
            let start = finding.span.start().get();
            let end = finding.span.end().get();
            let (start_line, start_column) = lines.locate(start);
            let fingerprint =
                line_fingerprint(finding.rule, &lines, start_line, &mut fingerprint_seen);
            let fix = fixes.get(&(finding.rule, start, end)).cloned();
            results.push(LintSarifResult {
                rule: finding.rule,
                message: finding.message,
                path: finding.path.display().to_string(),
                start_line,
                start_column,
                byte_offset: start,
                byte_length: end.saturating_sub(start),
                fingerprint,
                finding_id: ids.get(index).cloned().unwrap_or_default(),
                fix,
            });
        }
    }

    let finding_rules: Vec<&'static str> = results.iter().map(|result| result.rule).collect();
    print_lint_sarif(&results, meta)?;

    if let Some(message) = gate_message(&finding_rules, args, meta.overrides()) {
        return Err(crate::presentation::cli::gate::gate_failure(format!(
            "lint-report policy failed: {message}"
        )));
    }

    Ok(())
}

/// Writes the current findings (for the active rules plus any custom rules,
/// after suppression) to a baseline file, so a later `--baseline` run can gate
/// only on new findings.
/// Prints a one-line summary and exits 0.
///
/// Custom findings are merged in exactly as [`lint_report_stats`] and the main
/// scan do: a rule that is "indistinguishable from a shipped one" everywhere
/// downstream (see `custom.rs`'s module doc) must also be something
/// `--write-baseline` can capture, or a later `--baseline` run has no entry to
/// suppress it with.
fn lint_report_write_baseline(
    args: &LintReportArgs,
    files: &[std::path::PathBuf],
    active: &[&str],
    custom: &CustomRules,
    out_path: &std::path::Path,
) -> CliResult<()> {
    let mut entries = Vec::new();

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
        for finding in findings {
            if !active.contains(&finding.rule) {
                continue;
            }
            entries.push(BaselineEntry {
                path: finding.path.display().to_string(),
                rule: finding.rule.to_owned(),
                hash: finding_content_hash(&input.text, &finding),
            });
        }
    }

    let baseline = LintBaseline::from_entries(entries);
    let entry_count = baseline.len();
    paredit_core_cli::shared::write_artifact_with_rollback(
        out_path.to_path_buf(),
        baseline.to_json()?,
    )?;

    match args.output {
        crate::presentation::cli::OutputFormat::Text => {
            println!("baseline_written\t{}", out_path.display());
            println!("entry_count\t{entry_count}");
        }
        crate::presentation::cli::OutputFormat::Json => {
            println!(
                "{}",
                paredit_core_cli::runtime::report_json(&serde_json::json!({
                    "schema_version": 1,
                    "baseline_written": out_path.display().to_string(),
                    "entry_count": entry_count,
                }))?
            );
        }
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// The incremental cache.
//
// A lint pass runs 170 rules over every file, every time; on a re-run almost
// all of that is spent rediscovering that nothing changed. The cache is
// content-addressed, so a hit means "this exact question was answered", never
// "a file with this name was seen". See `paredit_core_safety::cache`.
// ---------------------------------------------------------------------------

/// Opens the cache the caller asked for, or `None`.
///
/// A cache directory that cannot be created is an error rather than a silent
/// fallback: the caller asked for a cache, and a run that quietly does not use
/// one looks identical to a run that does, only slower — which is the hardest
/// kind of configuration mistake to notice.
fn open_lint_cache(
    args: &LintReportArgs,
) -> CliResult<Option<paredit_core_safety::cache::AnalysisCache>> {
    if paredit_core_safety::authority::current()
        .check(
            paredit_core_safety::authority::CommandEffect::CacheMutate,
            None,
        )
        .is_err()
    {
        return Ok(None);
    }
    args.cache_dir
        .as_deref()
        .map(|root| {
            paredit_core_safety::cache::AnalysisCache::open(root, env!("CARGO_PKG_VERSION"))
                .map_err(|error| {
                    if paredit_core_safety::authority::current()
                        .root_guard
                        .is_some()
                    {
                        paredit_core_cli::error::FeatureRefusal::message(
                            paredit_core_cli::diagnosis::ErrorCode::RefusalWriteTarget,
                            format!("refusing lint cache {}: {error}", root.display()),
                        )
                        .into()
                    } else {
                        paredit_core_cli::CliError::io(format!(
                            "opening lint cache {}",
                            root.display()
                        ))(error)
                    }
                })
        })
        .transpose()
}

fn cached_or_compute<T, E>(
    cached: Option<T>,
    compute: impl FnOnce() -> Result<T, E>,
) -> Result<(T, bool), E> {
    match cached {
        Some(value) => Ok((value, true)),
        None => compute().map(|value| (value, false)),
    }
}

/// Everything other than the file's bytes that changes what the rules report.
///
/// The active rule *names* rather than the flags that selected them: `--preset
/// recommended` and an explicit `--rule` list that happens to name the same
/// rules are the same question and should share an entry. The custom rules are
/// keyed by their source, since a project can edit a rule without renaming it.
fn lint_cache_discriminator(
    active: &[&str],
    custom: &CustomRules,
    settings: &RuleSettings,
) -> String {
    let mut parts = vec![format!("rules={}", active.join(","))];
    parts.push(format!(
        "settings={}",
        settings
            .entries()
            .map(|(rule, key, value)| format!("{rule}.{key}={value}"))
            .collect::<Vec<_>>()
            .join(",")
    ));
    // Custom rules are keyed by name *and* by what each one reports on a
    // canonical probe, so editing a rule's pattern without renaming it changes
    // the key. Name alone would let an edited rule serve stale findings.
    parts.push(format!(
        "custom={}",
        stable_text_hash(&custom.test().join("\n"))
    ));
    parts.join("|")
}

/// A file's findings, in the cache's on-disk form.
///
/// **The path is deliberately not stored.** The key is the file's *content*,
/// so two files with identical bytes share one entry — which is correct and
/// is the reason a renamed or copied file hits. Storing the path in the value
/// would then serve whichever duplicate wrote the entry first, and every other
/// copy would be reported under the wrong name. A 1065-file corpus containing
/// 135 duplicates surfaced exactly that, as findings whose path belonged to a
/// different file.
///
/// The path is context, not result. It is re-attached on decode from the file
/// actually being reported.
///
/// `rule` is a `&'static str` in memory and a string on disk, so decoding has
/// to map it back onto the registry — a cached name that no longer exists
/// makes the whole entry a miss rather than a finding with a dangling rule.
fn encode_cached_findings(findings: &[LintFinding]) -> serde_json::Value {
    serde_json::json!({
        "findings": findings
            .iter()
            .map(|finding| serde_json::json!({
                "rule": finding.rule,
                "start": finding.span.start().get(),
                "end": finding.span.end().get(),
                "message": finding.message,
            }))
            .collect::<Vec<_>>(),
    })
}

/// Reads a cached entry back, or `None` when anything about it is unusable.
fn decode_cached_findings(
    value: &serde_json::Value,
    path: &std::path::Path,
) -> Option<Vec<LintFinding>> {
    value
        .get("findings")?
        .as_array()?
        .iter()
        .map(|entry| {
            let name = entry.get("rule")?.as_str()?;
            // The `&'static str` the rest of the pipeline expects, and the
            // check that this build still has the rule. A cached name that no
            // longer exists makes the whole entry a miss, which is the right
            // answer: the analysis that produced it is not this one.
            let rule = RULES.iter().copied().find(|candidate| *candidate == name)?;
            let start = usize::try_from(entry.get("start")?.as_u64()?).ok()?;
            let end = usize::try_from(entry.get("end")?.as_u64()?).ok()?;
            Some(LintFinding {
                rule,
                path: path.to_path_buf(),
                span: ByteSpan::new(ByteOffset::new(start), ByteOffset::new(end)),
                message: entry.get("message")?.as_str()?.to_owned(),
            })
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Custom rules, merged into the shipped suite's findings.
//
// The two passes stay separate (see `custom.rs` for why the engine cannot hold
// a rule read at startup), and they meet here: one function that appends the
// custom findings to a file's list, and one that adds their fixes to the map
// `--fix` and `--fix-plan` index. Everything downstream — suppressions, the
// baseline, ids, the gate, every output format — then treats both alike.
// ---------------------------------------------------------------------------

/// Adds the custom rules' rewrites to a file's fix map.
///
/// Only for a rule in `active`: `lint.disable`/`--exclude` (FR-E16) excludes a
/// custom rule's fixes the same way it excludes a shipped rule's — offering a
/// fix for a rule the run just excluded would be the one output mode where
/// exclusion did not hold.
fn custom_fixes(
    custom: &CustomRules,
    _file: &std::path::Path,
    dialect: paredit_core_syntax::dialect::Dialect,
    tree: &SyntaxTree,
    active: &[&str],
    fixes: &mut FixMap,
) {
    if custom.is_empty() {
        return;
    }
    for (rule, finding) in custom.findings(tree, dialect) {
        if !active.contains(&rule) {
            continue;
        }
        let Some(replacement) = finding.fix else {
            continue;
        };
        let (start, end) = (finding.span.start().get(), finding.span.end().get());
        fixes.insert(
            (rule, start, end),
            LintFix {
                description: format!("Apply the custom rule {rule}"),
                replacements: vec![LintReplacement {
                    byte_offset: start,
                    byte_length: end.saturating_sub(start),
                    text: replacement,
                }],
            },
        );
    }
}

/// Runs the `deftest` clauses in the custom rule files.
///
/// A separate mode rather than part of a scan: a rule file is code, and code
/// nobody can check goes wrong quietly. Exits 3 on any failure so CI can keep
/// a project's own rules correct the same way it keeps its own tests correct.
///
/// Honors `--output`: text keeps the original tab-separated lines, and JSON
/// emits one object per [`paredit_feature_lint_custom::TestFailure`] (`rule`,
/// `clause`, `input`, `expected`, `actual`) instead of flattening it into a
/// single string, so a caller parsing the output does not have to re-split
/// the text-mode line.
fn lint_report_test_rules(args: &LintReportArgs, custom: &CustomRules) -> CommandResult {
    let failures = custom.test_failures();
    let rule_count = custom.ruleset().rules.len();
    let test_count = custom.ruleset().tests.len();

    match args.output {
        crate::presentation::cli::OutputFormat::Text => {
            println!("custom_rule_count\t{rule_count}");
            println!("custom_test_count\t{test_count}");
            println!("failure_count\t{}", failures.len());
            for failure in &failures {
                println!(
                    "failure\t{}\t{}\t{}\texpected {}\tgot {}",
                    failure.rule, failure.clause, failure.input, failure.expected, failure.actual
                );
            }
        }
        crate::presentation::cli::OutputFormat::Json => {
            println!(
                "{}",
                paredit_core_cli::runtime::report_json(&serde_json::json!({
                    "schema_version": 1,
                    "custom_rule_count": rule_count,
                    "custom_test_count": test_count,
                    "failure_count": failures.len(),
                    "failures": failures
                        .iter()
                        .map(|failure| serde_json::json!({
                            "rule": failure.rule,
                            "clause": failure.clause,
                            "input": failure.input,
                            "expected": failure.expected,
                            "actual": failure.actual,
                        }))
                        .collect::<Vec<_>>(),
                }))?
            );
        }
    }

    if !failures.is_empty() {
        return Err(crate::presentation::cli::gate::gate_failure(format!(
            "{} custom rule test(s) failed",
            failures.len()
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lint::report::{FIXABLE_RULES, RULES};

    #[test]
    fn warm_lint_cache_skips_the_parser() {
        use clap::Parser;
        use std::sync::atomic::{AtomicUsize, Ordering};

        #[derive(Parser)]
        struct TestArgs {
            #[command(flatten)]
            lint: LintReportArgs,
        }

        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("test.lisp");
        let cache = directory.path().join("cache");
        std::fs::write(&file, "(defun test () nil)").unwrap();
        let parses = AtomicUsize::new(0);
        for _ in 0..2 {
            let args = TestArgs::try_parse_from([
                std::ffi::OsString::from("test"),
                file.as_os_str().to_owned(),
                std::ffi::OsString::from("--cache-dir"),
                cache.as_os_str().to_owned(),
            ])
            .unwrap()
            .lint;
            lint_report_with_parser(args, |input, dialect| {
                parses.fetch_add(1, Ordering::Relaxed);
                paredit_core_cli::shared::parse_document(input, dialect)
            })
            .unwrap();
            assert_eq!(parses.load(Ordering::Relaxed), 1);
        }
    }

    #[test]
    fn cached_input_is_not_parsed_during_loading() {
        use clap::Parser;

        #[derive(Parser)]
        struct TestArgs {
            #[command(flatten)]
            lint: LintReportArgs,
        }

        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("invalid.lisp");
        let cache_path = directory.path().join("cache");
        let input = "(unclosed";
        std::fs::write(&file, input).unwrap();
        let args = TestArgs::try_parse_from([
            std::ffi::OsString::from("test"),
            file.as_os_str().to_owned(),
            std::ffi::OsString::from("--cache-dir"),
            cache_path.as_os_str().to_owned(),
            std::ffi::OsString::from("--rule"),
            std::ffi::OsString::from("empty-let"),
        ])
        .unwrap()
        .lint;
        let custom = custom::load(args.custom_rules.as_deref()).unwrap();
        let settings = resolve_rule_settings(&args).unwrap();
        let discriminator = lint_cache_discriminator(&["empty-let"], &custom, &settings);
        let cache = open_lint_cache(&args).unwrap().unwrap();
        let key = cache.key(
            "lint",
            &format!("{discriminator}|dialect={:?}", Dialect::CommonLisp),
            input,
        );
        assert!(cache.put(&key, &encode_cached_findings(&[])));
        lint_report_with_parser(args, |_, _| panic!("cache hit parsed input")).unwrap();
    }
    use paredit_core_syntax::dialect::Dialect;
    use std::collections::BTreeSet;
    use std::path::PathBuf;

    /// Guards that [`FIXABLE_RULES`] names exactly the rules `collect_lint_fixes`
    /// can actually produce a fix for. Each line below is the minimal trigger
    /// for one fixable rule; a non-fixable trigger (`if-arity`) is included to
    /// prove no stray fix leaks in.
    ///
    /// Two fixtures, because a rule declares the dialects it applies to and the
    /// dispatcher skips one whose scope excludes the file's: an Emacs Lisp rule
    /// can only be triggered by an Emacs Lisp file, and asking a Common Lisp
    /// fixture to cover one would fail for a reason that has nothing to do with
    /// the fix engine.
    #[test]
    fn fixable_rules_match_the_fix_engine() {
        let source = concat!(
            "(list '5)\n",                                           // redundant-quote
            "(progn only)\n",                                        // redundant-progn
            "(progn a (progn b c))\n", // nested-progn (the inner progn)
            "(when q (progn s t))\n",  // redundant-body-progn
            "(let () (ela) (elb))\n",  // empty-let
            "(if c d nil)\n",          // redundant-if-nil
            "(funcall #'g m)\n",       // redundant-funcall
            "(the t whatever)\n",      // redundant-the
            "(funcall (lambda (fx) fx) 9)\n", // funcall-lambda
            "(mapcar #'(lambda (sq) sq) sqs)\n", // sharp-quoted-lambda
            "(identity h)\n",          // redundant-identity
            "(cons e nil)\n",          // cons-to-list
            "(reverse (reverse dr))\n", // double-reverse
            "(append (list al) ar)\n", // append-list-to-cons
            "(format nil \"~A\" fs)\n", // format-to-string
            "(format t \"~%\")\n",     // format-newline
            "(floor fq 1)\n",          // redundant-divisor
            "(- 0 amt)\n",             // verbose-negation
            "(list* la lb)\n",         // list-star-to-cons
            "(values-list (list va vb))\n", // values-list-of-list
            "(prog1 (p1x))\n",         // redundant-prog1
            "(subseq sz 0)\n",         // subseq-zero
            "(car (nthcdr cn cx))\n",  // car-nthcdr
            "(car (reverse crx))\n",   // car-reverse
            "(append anx nil)\n",      // append-nil
            "(multiple-value-list (values mva mvb))\n", // multiple-value-list-of-values
            "(typep tpx 'string)\n",   // typep-predicate
            "(coerce ctx t)\n",        // coerce-to-t
            "(gethash gdk gdh nil)\n", // gethash-default
            "(make-hash-table :test 'eql)\n", // make-hash-table-test
            "(let* ((a 1)) a)\n",      // redundant-let-star
            "(cond (ok (run)))\n",     // single-clause-cond
            "(cond (t (r1) (r2)))\n",  // cond-t-clause
            "(incf tally 1)\n",        // explicit-step-delta
            "(incf nsd -3)\n",         // negated-step-delta
            "(return-from blk nil)\n", // explicit-nil-return
            "(multiple-value-bind (mv) (vals) mv)\n", // single-value-bind
            "(or za (or pb qc))\n",    // nested-boolean
            "(when wa (when wb (wc)))\n", // nested-when
            "(unless ua (unless ub (uc)))\n", // nested-unless
            "(and x)\n",               // single-operand-boolean
            "(append solo)\n",         // single-operand-list-op
            "(* x)\n",                 // single-operand-arithmetic
            "(when (not r) y)\n",      // negated-when-unless
            "(if p q)\n",              // one-armed-if
            "(setf ctr (1+ ctr))\n",   // manual-incf
            "(setf lst (cons e lst))\n", // manual-push
            "(setf st (adjoin e st))\n", // manual-pushnew
            "(car (cdr z))\n",         // nested-cxr
            "(nth 0 zs)\n",            // nth-constant-index
            "(nthcdr 0 nz)\n",         // nthcdr-zero
            "(nthcdr 2 ns)\n",         // nthcdr-small-index
            "(apply #'g (list m))\n",  // redundant-apply
            "(find ret lst :test #'eql)\n", // redundant-eql-test
            "(find rsz lst :start 0)\n", // redundant-start-zero
            "(find ren lst :end nil)\n", // redundant-end-nil
            "(find rfe lst :from-end nil)\n", // redundant-from-end-nil
            "(remove rcn lst :count nil)\n", // redundant-count-nil
            "(string= (string-downcase sa) (string-downcase sb))\n", // string-case-fold
            "(char= (char-downcase ca) (char-downcase cb))\n", // char-case-fold
            "(string-upcase (string-downcase nsc))\n", // nested-string-case
            "(code-char (char-code ccc))\n", // code-char-char-code
            "(last ldc 1)\n",          // last-default-count
            "(butlast bdc 1)\n",       // butlast-default-count
            "(make-list mde :initial-element nil)\n", // make-list-default-element
            "(parse-integer pir :radix 10)\n", // parse-integer-default-radix
            "(getf gdn :key nil)\n",   // getf-default-nil
            "(make-array madk :adjustable nil)\n", // make-array-default-keyword
            "(char-upcase (char-downcase ncc))\n", // nested-char-case
            "(list* lsn1 lsn2 nil)\n", // list-star-nil
            "(sort rik #'< :key #'identity)\n", // redundant-identity-key
            "(= tally 0)\n",           // sign-comparison
            "(not (< a b))\n",         // negated-comparison
            "(if (not c) a b)\n",      // negated-if
            "(if iv iv jv)\n",         // if-to-or
            "(if iw nil t)\n",         // if-not
            "(if iu nil (iue))\n",     // if-to-unless
            "(prog2 (p2a) (p2b))\n",   // prog2-to-progn
            "(handler-case (hcx))\n",  // handler-case-no-clauses
            "(unwind-protect (upx))\n", // unwind-protect-no-cleanup
            "(+ osa 1)\n",             // one-step-arithmetic
            "(if t on off)\n",         // constant-if-test
            "(when t (bd))\n",         // constant-when-test
            "(and p t q)\n",           // redundant-boolean-identity
            "(and (not p) (not q))\n", // de-morgan
            "(equal w nil)\n",         // nil-comparison
            "(eq n 7)\n",              // eq-number-comparison
            "(eq c #\\a)\n",           // eq-char-comparison
            "(length (copy-list ucx))\n", // unnecessary-copy
            "(nreverse (copy-list cbd))\n", // copy-before-destructive
            "(code-char 65)\n",        // ascii-code-char
            "(princ lpd)\n",           // leftover-print-debug
            "(trace ltc)\n",           // leftover-trace-call
            "(break)\n",               // leftover-break-call
            "(inspect lic)\n",         // leftover-inspect-call
            "(time (ltbc))\n",         // leftover-time-benchmark-call
            "(step (lsc))\n",          // leftover-step-call
            "(format t \"DEBUG lfdm\")\n", // leftover-format-debug-marker
            "(if a b c d)\n",          // if-arity — NOT fixable
        );
        // The Emacs Lisp half. Its rules declare `Dialect::EmacsLisp` only, so
        // they never see the fixture above.
        let elisp_source = ";;; -*- lexical-binding: t -*-\n(mapcar '(lambda (x) x) xs)\n";
        // The Scheme half, for the same reason: `lint-scheme-idiom`'s four
        // rules declare `[Scheme, Racket]` (or Scheme alone), so neither
        // fixture above reaches them. They are also the only fixable rules
        // outside Common Lisp and Emacs Lisp, which is what made this test the
        // one that noticed them — a `Fixability::Fixable` the fix engine never
        // exercises is a `--fix` that silently does nothing.
        let scheme_source = concat!(
            "(begin (sbs-body))\n",                       // scheme-begin-single-form
            "(let* ((slsa 1) (slsb 2)) (+ slsa slsb))\n", // scheme-let-star-independent-bindings
            "(memq 101 smk)\n",                           // scheme-memq-assq-literal-key
            "(let sln ((slni 0)) (* slni 2))\n",          // scheme-named-let-never-recurs
        );
        // The Carp half, added for the same reason the Scheme half was: its one
        // fixable rule is `Dialect::Carp` only, so no fixture above reaches it.
        // Note `=>` must not be shadowed by a local `->` definition in this
        // file — the rule withholds its fix when it is, which would make this
        // test fail for a reason that has nothing to do with the fix engine.
        let carp_source = "(=> cdtm (f) (g))\n"; // carp-deprecated-thread-macro
        // The Racket half, added for the third time this test has caught the
        // same class. `lint-racket-depth`'s two fixable rules declare
        // `[Dialect::Racket]` *alone*, where `lint-scheme-idiom`'s declare
        // `[Scheme, Racket]` — so the Scheme fixture above parses as
        // `Dialect::Scheme` and reaches neither of them. Without this fixture
        // both are `Fixability::Fixable` rules the fix engine never exercises,
        // which is a `--fix` that silently does nothing.
        let racket_source = concat!(
            "(begin0 (rb0-body))\n",                 // racket-begin0-single-form
            "(case-lambda [(rcl-x) (* rcl-x 2)])\n", // racket-case-lambda-single-clause
        );

        let active: Vec<&str> = RULES.to_vec();
        let mut produced: BTreeSet<&str> = BTreeSet::new();
        for (text, dialect, name) in [
            (source, Dialect::CommonLisp, "fixture.lisp"),
            (elisp_source, Dialect::EmacsLisp, "fixture.el"),
            (scheme_source, Dialect::Scheme, "fixture.scm"),
            (carp_source, Dialect::Carp, "fixture.carp"),
            (racket_source, Dialect::Racket, "fixture.rkt"),
        ] {
            let tree = paredit_core_syntax::sexpr::SyntaxTree::parse_with_dialect(text, dialect)
                .expect("parse fixture");
            let fixes = collect_lint_fixes(
                &PathBuf::from(name),
                dialect,
                &tree,
                text,
                &active,
                &RuleSettings::new(),
            )
            .expect("collect fixes");
            produced.extend(fixes.keys().map(|(rule, _, _)| *rule));
        }

        let declared: BTreeSet<&str> = FIXABLE_RULES.iter().copied().collect();
        assert_eq!(
            produced, declared,
            "collect_lint_fixes must produce a fix for exactly the FIXABLE_RULES"
        );
    }
}
