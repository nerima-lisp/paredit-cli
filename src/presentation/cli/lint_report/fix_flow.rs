use super::*;

/// Emits the machine-readable fix plan: for each file, every fixable finding's
/// exact byte-region replacements, without writing anything. Uses the same
/// per-file structure as the SARIF path (so byte offsets are unambiguous) and
/// honors inline suppressions and `--baseline`, matching the set `--fix` would
/// touch on its first pass. Unlike `--fix`, this does not iterate to a fixpoint:
/// re-running after applying one entry surfaces any fix it unlocks. Exits 0.
pub(super) fn lint_report_fix_plan(
    args: &LintReportArgs,
    files: &[std::path::PathBuf],
    active: &[&str],
    settings: &RuleSettings,
) -> CliResult<()> {
    let baseline = load_baseline(args)?;
    let mut entries = Vec::new();

    for file in files {
        let (input, dialect, tree) = read_input_dialect_and_tree(Some(file.clone()), args.dialect)?;
        let pass = run_lint_pass(
            file,
            dialect,
            &tree,
            &input.text,
            LintPassRequest {
                active,
                selection: Some(active),
                settings: Some(settings),
                measure: false,
            },
        )?;
        let fixes = fix_map(pass.fixes);
        let findings = retain_unsuppressed(pass.findings, &input.text, &tree);
        let findings = retain_unbaselined(findings, &input.text, baseline.as_ref());
        let findings: Vec<LintFinding> = findings
            .into_iter()
            .filter(|finding| active.contains(&finding.rule))
            .collect();
        let ids = assign_finding_ids(&findings, &input.text);
        for (index, finding) in findings.into_iter().enumerate() {
            let start = finding.span.start().get();
            let end = finding.span.end().get();
            // A fix is keyed by (rule, form-span); a finding without one is a
            // report-only rule and simply contributes no plan entry.
            let Some(fix) = fixes.get(&(finding.rule, start, end)).cloned() else {
                continue;
            };
            entries.push(LintFixPlanEntry {
                rule: finding.rule,
                path: finding.path.display().to_string(),
                byte_offset: start,
                byte_length: end.saturating_sub(start),
                finding_id: ids.get(index).cloned().unwrap_or_default(),
                fix,
            });
        }
    }

    let next_commands = fix_plan_next_commands(entries.len(), files);
    print_lint_fix_plan(&entries, &next_commands, args.output)?;
    Ok(())
}

/// The most fix passes to run over one file before giving up. Each pass applies
/// at least one fix and strictly shrinks the source (fixes only remove
/// wrappers/quotes), so the loop converges well within this bound; the cap is a
/// backstop against a pathological rule, not an expected limit.
pub(super) const MAX_FIX_PASSES: usize = 64;

/// Applies every available auto-fix for the active rules to each input file,
/// iterating to a fixpoint so that fixes exposed by earlier fixes (e.g.
/// unwrapping `(progn (or x))` into `(or x)` then into `x`) are also applied.
/// Only rules with a registered fix contribute; the rest are ignored here.
///
/// With `args.diff` this is a preview: a unified diff of each changed file is
/// printed and nothing is written. With `args.check` nothing is written either,
/// but a non-empty pending set fails the run (exit 3) — a CI gate that a build
/// keeps green by having no auto-fixable lint left. Otherwise each rewrite is
/// reparsed and persisted with `write_file_with_rollback`, so a malformed result
/// can never overwrite good source.
/// A rule's position in the registry, used as the last tie-break when two
/// rules offer a fix for the exact same span.
///
/// Without it the winner came out of a `HashMap` iteration, so two runs over
/// the same file could rewrite it differently — a determinism hole in the one
/// command that writes to disk.
pub(super) fn registration_rank(rule: &str) -> usize {
    RULES
        .iter()
        .position(|name| *name == rule)
        .unwrap_or(RULES.len())
}

pub(super) fn lint_report_fix(
    args: &LintReportArgs,
    files: &[std::path::PathBuf],
    active: &[&str],
    custom: &CustomRules,
    settings: &RuleSettings,
) -> CommandResult {
    let mut file_fixes = Vec::new();
    let mut fixes_applied = 0;
    let mut fix_conflicts = 0;
    // How many destructive-tagged fixes `--no-destructive-fixes` left on the
    // table, across every file — a snapshot of the *converged* text's own
    // remaining fixes, not a per-pass tally, so it names exactly what this
    // run deliberately did not apply.
    let mut fix_skipped_destructive = 0;
    // Fed straight from the before/after text this loop already reads and
    // rewrites — never a second diff, mirroring `refactor apply`'s headline.
    // A file whose text does not compare (rare: `summarise` re-parses both
    // sides, and the rewrite already had to reparse to be adopted at all) is
    // silently left out of the headline rather than guessed at.
    let mut change_summaries: Vec<ChangeSummary> = Vec::new();
    // Validate every rewritten file before starting any write. Grouped runs
    // also retain the declared-package key for each independent transaction.
    let mut deferred_writes: Vec<(std::path::PathBuf, String, String, Dialect)> = Vec::new();
    let mut expected_targets = std::collections::BTreeMap::new();

    for file in files {
        let (input, dialect, tree) = read_input_dialect_and_tree(Some(file.clone()), args.dialect)?;
        let mut text = input.text.clone();
        let mut tree = tree;
        // The group key is the file's own declared package, read from its
        // content before any fix touches it — the same "declared package as
        // impact-area" policy `refactor apply --group-by-impact-area`
        // established, so the two commands group files the same way.
        let group_key = if args.group_by_impact_area {
            collect_impact_definitions(&tree, dialect)
                .ok()
                .and_then(|(package, _definitions)| package)
                .unwrap_or_else(|| NO_PACKAGE_GROUP.to_owned())
        } else {
            String::new()
        };
        let mut per_rule: std::collections::BTreeMap<&'static str, usize> =
            std::collections::BTreeMap::new();
        let mut applied = 0;
        // How often two fixes wanted overlapping regions in one pass. The
        // shadowed one is not lost — the next pass re-offers it once the outer
        // form has been rewritten — so this measures contention, not backlog.
        let mut conflicts = 0;
        // How many destructive-tagged fixes were still on the table on the
        // *last* pass this loop ran. Overwritten every pass rather than
        // accumulated, so it reflects the converged text's own remaining
        // fixes and not a sum across every pass that ever saw one.
        let mut skipped_destructive = 0;

        for _ in 0..MAX_FIX_PASSES {
            let mut fixes = collect_lint_fixes(file, dialect, &tree, &text, active, settings)?;
            custom_fixes(custom, file, dialect, &tree, active, &mut fixes);
            // Re-parse suppressions each pass: line numbers shift as edits land,
            // but the directive comment and its form move together.
            let suppressions = LintSuppressions::parse_in_tree(&text, &tree);
            if !suppressions.is_empty() {
                fixes.retain(|(rule, start, _end), _| {
                    let (line, _) = line_and_column(&text, *start);
                    !suppressions.is_suppressed(rule, line)
                });
            }
            if args.no_destructive_fixes {
                let before = fixes.len();
                fixes.retain(|(rule, _, _), _| !rule_tags(rule).contains(RuleTag::Destructive));
                skipped_destructive = before - fixes.len();
            }
            if fixes.is_empty() {
                break;
            }

            // Choose a non-overlapping subset, preferring the *outermost* fix on
            // any overlap; nested fixes it shadows are caught on the next pass
            // once the outer form has been rewritten. Each candidate occupies
            // its finding span [start, end); its edits (one, or several for a
            // multi-region fix) all fall within it.
            //
            // The sort key is total and derived only from the data, so the
            // choice is the same on every run: earliest start first, then the
            // widest span (the enclosing form), then registry order for two
            // rules that report the identical span.
            let mut candidates: Vec<(&'static str, usize, usize, Vec<LintReplacement>)> = fixes
                .into_iter()
                .map(|((rule, start, end), fix)| (rule, start, end, fix.replacements))
                .collect();
            candidates.sort_by_key(|(rule, start, end, _)| {
                (
                    *start,
                    std::cmp::Reverse(*end),
                    registration_rank(rule),
                    *rule,
                )
            });

            let mut edits = Vec::new();
            let mut chosen_rules = Vec::new();
            let mut last_end = 0;
            for (rule, start, end, replacements) in candidates {
                if start < last_end {
                    conflicts += 1;
                    continue;
                }
                last_end = end;
                for replacement in replacements {
                    let edit_start = replacement.byte_offset;
                    let edit_end = replacement.byte_offset + replacement.byte_length;
                    edits.push((
                        ByteSpan::new(ByteOffset::new(edit_start), ByteOffset::new(edit_end)),
                        replacement.text,
                    ));
                }
                chosen_rules.push(rule);
            }

            let rewritten = apply_byte_span_edits(&text, edits)?;
            // Guard the rewrite before adopting it, mirroring the write path.
            tree = SyntaxTree::parse_with_dialect(&rewritten, dialect).map_err(|_| {
                paredit_core_cli::error::FeatureRefusal::message(
                    paredit_core_cli::diagnosis::ErrorCode::RefusalRewriteDoesNotReparse,
                    "refusing to fix: rewritten source does not reparse",
                )
            })?;
            text = rewritten;
            for rule in chosen_rules {
                *per_rule.entry(rule).or_insert(0) += 1;
                applied += 1;
            }
        }
        fix_conflicts += conflicts;
        fix_skipped_destructive += skipped_destructive;

        if applied > 0 && text != input.text {
            if args.diff {
                // Preview only: the unified diff is the payload (stdout, so it
                // pipes to a file/pager), and nothing is written.
                print!(
                    "{}",
                    paredit_core_cli::color::colorize_diff(
                        paredit_core_cli::color::Painter::stdout(),
                        &unified_diff(file, &input.text, &text)
                    )
                );
            } else if !args.check {
                if let Some(summary) = summarise(&input.text, &text, dialect) {
                    change_summaries.push(summary);
                }
                let (path, content, expected, dialect) =
                    prepare_expected_write(&input, dialect, text)?;
                expected_targets.insert(path.clone(), expected);
                deferred_writes.push((path, content, group_key, dialect));
            }
            fixes_applied += applied;
            file_fixes.push(LintFileFix {
                path: file.display().to_string(),
                applied,
                per_rule: per_rule.into_iter().collect(),
            });
        }
    }

    // --check is a CI gate: nothing is written, and a non-empty pending set
    // fails the build (exit 3). Combines with --diff, which already printed the
    // diffs above. Checked before the --diff early return so its exit code wins.
    if args.check {
        if fixes_applied > 0 {
            return Err(crate::presentation::cli::gate::gate_failure(format!(
                "{fixes_applied} auto-fixable finding(s) across {} file(s) are not applied; \
                 run `inspect lint --fix` to apply them",
                file_fixes.len()
            )));
        }
        eprintln!("no pending auto-fixes");
        return Ok(());
    }

    if args.diff {
        // Keep stdout pure diff (a JSON/text summary would corrupt it); the
        // one-line tally goes to stderr, and nothing was written.
        eprintln!(
            "{fixes_applied} fix(es) across {} file(s) — preview only, nothing written",
            file_fixes.len()
        );
        return Ok(());
    }

    // Only ever non-empty with `--group-by-impact-area`; every other run
    // reports no groups, mirroring `refactor apply`. Reached only when
    // neither `--check` nor `--diff` returned early above, so every deferred
    // write here really is one this run means to make.
    let mut impact_area_groups: Vec<LintFixGroupResult> = Vec::new();
    if args.group_by_impact_area {
        let mut file_failures: Vec<FileFailure> = Vec::new();
        let mut any_written = false;
        for (group, members) in group_writes_by_key(deferred_writes) {
            let file_count = members.len();
            // Each group is an independent rollback transaction. A group's
            // write failure does not undo earlier successful groups or stop
            // later groups from being attempted.
            let writes = members
                .iter()
                .map(|(path, content, dialect)| {
                    (
                        path.clone(),
                        content.clone(),
                        expected_targets[path],
                        *dialect,
                    )
                })
                .collect::<Vec<_>>();
            match write_files_with_rollback_expected(writes) {
                Ok(()) => {
                    any_written = true;
                    impact_area_groups.push(LintFixGroupResult {
                        group,
                        file_count,
                        written: true,
                        failure: None,
                    });
                }
                Err(error) => {
                    let message = paredit_core_cli::error::error_chain(&error);
                    for (path, _content, _dialect) in &members {
                        file_failures.push(FileFailure {
                            file: path.clone(),
                            message: message.clone(),
                        });
                    }
                    impact_area_groups.push(LintFixGroupResult {
                        group,
                        file_count,
                        written: false,
                        failure: Some(message),
                    });
                }
            }
        }

        // The same total-failure threshold `migrate run` and `refactor apply
        // --group-by-impact-area` use: only when nothing at all survived does
        // this refuse outright, since a run with even one written group has a
        // partial result worth reporting.
        if !any_written && !file_failures.is_empty() {
            return Err(total_file_failure(file_failures).into());
        }
        note_partial_file_failures(&file_failures);
    } else {
        let writes = deferred_writes
            .into_iter()
            .map(|(path, content, _group, dialect)| {
                let expected = expected_targets[&path];
                (path, content, expected, dialect)
            })
            .collect::<Vec<_>>();
        if !writes.is_empty() {
            write_files_with_rollback_expected(writes)?;
        }
    }

    let headline = build_fix_headline(&change_summaries, file_fixes.len());
    let next_commands = fix_apply_next_commands(fix_skipped_destructive, files);

    Ok(print_lint_fix_report(
        &file_fixes,
        fixes_applied,
        fix_conflicts,
        &headline,
        &impact_area_groups,
        &next_commands,
        args.compact,
        args.output,
    )?)
}

/// One group key with the files written together, each with the dialect it was
/// read in.
pub(super) type WriteGroup = (String, Vec<(std::path::PathBuf, String, Dialect)>);

/// Partitions `writes` by their own group key, in first-seen group order.
///
/// First-seen rather than sorted: `files` lists the run's inputs in an order
/// the caller chose (or `expand_input_files` discovered them in), and
/// preserving it is what makes "continues to the next group if one fails"
/// mean something predictable rather than an alphabetical accident. Mirrors
/// `refactor apply --group-by-impact-area`'s `group_indexes_by_key`.
pub(super) fn group_writes_by_key(
    writes: Vec<(std::path::PathBuf, String, String, Dialect)>,
) -> Vec<WriteGroup> {
    let mut groups: Vec<WriteGroup> = Vec::new();
    for (path, content, key, dialect) in writes {
        match groups.iter_mut().find(|(existing, _)| *existing == key) {
            Some((_, members)) => members.push((path, content, dialect)),
            None => groups.push((key, vec![(path, content, dialect)])),
        }
    }
    groups
}

/// The one-line "N added, M renamed ... definitions." for every file this fix
/// run changed, combined.
///
/// Mirrors `refactor apply`'s `build_apply_headline`: never a second
/// summarizer, only a concatenation of what `summarise` (the same comparison
/// `inspect change` uses) already found per file, handed to `prose::headline`
/// unmodified.
pub(super) fn build_fix_headline(
    change_summaries: &[ChangeSummary],
    changed_file_count: usize,
) -> String {
    if changed_file_count == 0 {
        return prose::headline(&ChangeSummary {
            changes: Vec::new(),
            identical: true,
            formatting_only: false,
            before_definitions: 0,
            after_definitions: 0,
        });
    }
    if change_summaries.is_empty() {
        // Every changed file's before/after text failed to compare (rare: the
        // rewrite already had to reparse to be adopted at all, so this is the
        // before side). Silence here would read as "nothing changed", which
        // is false.
        return format!(
            "{changed_file_count} file(s) changed; no per-definition summary was available."
        );
    }
    let merged = ChangeSummary {
        changes: change_summaries
            .iter()
            .flat_map(|summary| summary.changes.clone())
            .collect(),
        identical: false,
        formatting_only: change_summaries
            .iter()
            .all(|summary| summary.changes.is_empty()),
        before_definitions: change_summaries
            .iter()
            .map(|summary| summary.before_definitions)
            .sum(),
        after_definitions: change_summaries
            .iter()
            .map(|summary| summary.after_definitions)
            .sum(),
    };
    prose::headline(&merged)
}

#[cfg(test)]
mod fix_group_tests {
    use super::*;

    #[test]
    fn writes_are_partitioned_by_key_in_first_seen_group_order() {
        let writes = vec![
            (
                std::path::PathBuf::from("a.lisp"),
                "(a)".to_owned(),
                "app".to_owned(),
                Dialect::CommonLisp,
            ),
            (
                std::path::PathBuf::from("u.lisp"),
                "(u)".to_owned(),
                "util".to_owned(),
                Dialect::CommonLisp,
            ),
            (
                std::path::PathBuf::from("b.lisp"),
                "(b)".to_owned(),
                "app".to_owned(),
                Dialect::CommonLisp,
            ),
        ];
        let groups = group_writes_by_key(writes);
        assert_eq!(
            groups
                .iter()
                .map(|(key, _)| key.clone())
                .collect::<Vec<_>>(),
            vec!["app".to_owned(), "util".to_owned()]
        );
        assert_eq!(groups[0].1.len(), 2);
        assert_eq!(groups[1].1.len(), 1);
    }

    #[test]
    fn an_empty_write_list_produces_no_groups() {
        assert!(group_writes_by_key(Vec::new()).is_empty());
    }
}

#[cfg(test)]
mod fix_headline_tests {
    use super::*;
    use paredit_core_syntax::dialect::Dialect;

    #[test]
    fn no_changed_files_reports_no_change() {
        assert_eq!(
            build_fix_headline(&[], 0),
            "No change: the two versions are identical."
        );
    }

    #[test]
    fn changed_files_with_no_comparable_summary_says_so_rather_than_nothing() {
        let headline = build_fix_headline(&[], 2);
        assert!(headline.contains('2'), "{headline}");
        assert!(!headline.contains("identical"), "{headline}");
    }

    #[test]
    fn one_file_s_summary_passes_straight_through() {
        let summary = summarise(
            "(defun old-name (x) x)\n",
            "(defun new-name (x) x)\n",
            Dialect::CommonLisp,
        )
        .expect("parses");
        let headline = build_fix_headline(&[summary], 1);
        assert_eq!(headline, "1 renamed definition.");
    }

    #[test]
    fn several_files_combine_into_one_headline() {
        let a = summarise(
            "(defun f (x) x)\n",
            "(defun f (x) x)\n(defun g (y) y)\n",
            Dialect::CommonLisp,
        )
        .expect("parses");
        let b = summarise("(defun h (z) z)\n", "", Dialect::CommonLisp).expect("parses");
        let headline = build_fix_headline(&[a, b], 2);
        assert!(headline.contains("added"), "{headline}");
        assert!(headline.contains("removed"), "{headline}");
    }
}
