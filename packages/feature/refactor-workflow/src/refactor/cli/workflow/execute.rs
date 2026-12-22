use super::super::args::*;
use super::super::render::print_workspace_refactor_execute;
use super::super::types::execute::{WorkspaceRefactorExecute, WorkspaceRefactorExecuteOutcome};
use super::preview::{
    BuildRefactorPreviewRequest, build_refactor_preview, finish_refactor_preview_failure,
    write_refactor_preview,
};
use super::verification::build_refactor_verification_from_sources;
use super::workspace::discover_workspace_refactor_scope;
use crate::refactor::usecase::execute::RefactorExecutePostVerificationResult;
use crate::refactor::usecase::execute::{
    RefactorExecuteGateInputs, RefactorExecuteMode, RefactorExecuteOutputParseResult,
    RefactorExecutePolicyResult, RefactorExecutePreVerificationResult,
    RefactorExecutePreflightInputs, build_refactor_execute_decision,
    build_refactor_execute_preflight_decision,
};
use crate::refactor::usecase::preview::RefactorPreviewPolicyOptions as DomainRefactorPreviewPolicyOptions;
use paredit_core_cli::CommandResult;

pub fn workspace_refactor_execute(args: WorkspaceRefactorExecuteArgs) -> CommandResult {
    let resolved = args.input.resolve(&args.roots)?;
    let workspace = discover_workspace_refactor_scope(&args.input, args.roots.clone(), &resolved)?;
    execute(
        args.options,
        &workspace.paths,
        None,
        Some(workspace.workspace),
        true,
        args.mode,
    )
}

pub fn refactor_execute(args: RefactorExecuteArgs) -> CommandResult {
    execute(
        args.options,
        &args.files,
        args.dialect,
        None,
        false,
        args.mode,
    )
}

fn execute(
    args: RefactorExecuteOptions,
    paths: &[std::path::PathBuf],
    dialect: Option<paredit_core_cli::args::DialectArg>,
    workspace: Option<super::super::types::plan::WorkspaceRefactorPlanDiscovery>,
    workspace_mode: bool,
    mode: RefactorPreviewMode,
) -> CommandResult {
    let (mut preview, mut sources) = build_refactor_preview(BuildRefactorPreviewRequest {
        paths,
        dialect,
        from: &args.from,
        to: &args.to,
        mode,
        max_preview_bytes: args.max_preview_bytes,
        write: args.write,
        policy_options: DomainRefactorPreviewPolicyOptions::new(
            args.fail_on_no_change,
            args.fail_on_parse_error,
            args.fail_on_target_conflict,
            args.require_changed_files,
            args.require_definitions,
            args.require_edits,
        )
        .map_err(|message| paredit_core_cli::ArgumentError::FlagCombination { message })?,
        workspace,
        capture_sources: true,
    })?;

    let policy_passed = preview.policy.passed();
    let policy_message = preview.policy.violations().join("; ");
    let mode = if args.write {
        RefactorExecuteMode::Write
    } else {
        RefactorExecuteMode::DryRun
    };
    let policy_result = if policy_passed {
        RefactorExecutePolicyResult::Passed
    } else {
        RefactorExecutePolicyResult::Failed
    };
    let output_parse_result = if preview.summary.all_outputs_parse() {
        RefactorExecuteOutputParseResult::Parseable
    } else {
        RefactorExecuteOutputParseResult::Unparsable
    };
    let preflight_decision = build_refactor_execute_preflight_decision(
        RefactorExecutePreflightInputs::new(mode, policy_result, output_parse_result),
    );

    let pre_verification = if preflight_decision.run_pre_verification() {
        refresh_sources(&mut sources, &preview, false, dialect)?;
        Some(build_refactor_verification_from_sources(
            &sources,
            &args.from,
            Some(&args.to),
            args.operation,
            VerificationPhase::Pre,
            None,
        )?)
    } else {
        None
    };
    let pre_passed = pre_verification
        .as_ref()
        .is_none_or(|verification| verification.passed);
    let pre_verification_result = if pre_passed {
        RefactorExecutePreVerificationResult::Passed
    } else {
        RefactorExecutePreVerificationResult::Failed
    };
    let execute_decision = build_refactor_execute_decision(RefactorExecuteGateInputs::new(
        mode,
        policy_result,
        output_parse_result,
        pre_verification_result,
    ));

    if execute_decision.apply_preview() {
        refresh_sources(&mut sources, &preview, false, dialect)?;
        let expected = capture_expected_targets(&sources)?;
        write_refactor_preview(&mut preview, Some(&expected))?;
    }

    let target_kind_hint = pre_verification
        .as_ref()
        .map(|verification| verification.target_kind);
    let post_verification = if execute_decision.run_post_verification() {
        refresh_sources(&mut sources, &preview, true, dialect)?;
        Some(build_refactor_verification_from_sources(
            &sources,
            &args.from,
            Some(&args.to),
            args.operation,
            VerificationPhase::Post,
            target_kind_hint,
        )?)
    } else {
        None
    };
    let post_passed = post_verification
        .as_ref()
        .is_none_or(|verification| verification.passed);
    let outcome = WorkspaceRefactorExecuteOutcome::from_decision(
        execute_decision,
        post_verification.as_ref().map(|verification| {
            if verification.passed {
                RefactorExecutePostVerificationResult::Passed
            } else {
                RefactorExecutePostVerificationResult::Failed
            }
        }),
    )
    .map_err(|message| paredit_core_cli::ArgumentError::FlagCombination {
        message: message.to_owned(),
    })?;
    let execution = WorkspaceRefactorExecute {
        preview,
        preflight_decision,
        execute_decision,
        outcome,
        pre_verification,
        post_verification,
    };

    let label = if workspace_mode {
        "refactor workspace-execute"
    } else {
        "refactor execute"
    };
    print_workspace_refactor_execute(&execution, args.output, label)?;
    finish_refactor_preview_failure(
        label,
        policy_passed,
        &policy_message,
        execute_decision.write_parse_refused(),
    )?;

    if !pre_passed {
        return Err(paredit_core_cli::error::FeatureRefusal::message(
            paredit_core_cli::diagnosis::ErrorCode::GateFailed,
            format!("{label} preflight failed"),
        )
        .into());
    }

    if !post_passed {
        return Err(paredit_core_cli::error::FeatureRefusal::message(
            paredit_core_cli::diagnosis::ErrorCode::GateFailed,
            format!("{label} post verification failed"),
        )
        .into());
    }

    Ok(())
}

fn capture_expected_targets(
    sources: &[paredit_feature_project_analysis::impact_report::domain::ImpactReportSource],
) -> paredit_core_cli::CliResult<Vec<paredit_core_cli::shared::ExpectedWriteTarget>> {
    sources
        .iter()
        .map(|source| {
            paredit_core_cli::shared::check_deadline_for_read(Some(&source.path))?;
            let (text, expected) = paredit_core_cli::shared::read_text_file_with_expected_target(
                &source.path,
                paredit_core_safety::limits::effective().max_input_bytes,
            )?;
            if text != source.tree.source() {
                return Err(paredit_core_cli::error::FeatureRefusal::message(
                    paredit_core_cli::diagnosis::ErrorCode::GateFailed,
                    format!("refactor input changed: {}", source.path.display()),
                )
                .into());
            }
            Ok(expected)
        })
        .collect()
}

fn refresh_sources(
    sources: &mut [paredit_feature_project_analysis::impact_report::domain::ImpactReportSource],
    preview: &super::super::types::preview::RefactorPreview,
    after_write: bool,
    dialect: Option<paredit_core_cli::args::DialectArg>,
) -> paredit_core_cli::CliResult<()> {
    if sources.len() != preview.files.len() {
        return Err(paredit_core_cli::error::FeatureRefusal::message(
            paredit_core_cli::diagnosis::ErrorCode::GateFailed,
            "refactor snapshot does not match preview",
        )
        .into());
    }
    for (source, file) in sources.iter_mut().zip(&preview.files) {
        refresh_source(
            source,
            &file.path,
            (after_write && file.written).then_some(file.rewritten.as_str()),
            dialect,
        )?;
    }
    Ok(())
}

fn refresh_source(
    source: &mut paredit_feature_project_analysis::impact_report::domain::ImpactReportSource,
    path: &std::path::Path,
    rewritten: Option<&str>,
    explicit: Option<paredit_core_cli::args::DialectArg>,
) -> paredit_core_cli::CliResult<()> {
    paredit_core_cli::shared::check_deadline_for_read(Some(&source.path))?;
    let (input, dialect) =
        paredit_core_cli::shared::read_input_and_dialect(Some(source.path.clone()), explicit)?;
    let expected = rewritten.unwrap_or_else(|| source.tree.source());
    if source.path != path || dialect != source.dialect || input.text != expected {
        return Err(paredit_core_cli::error::FeatureRefusal::message(
            paredit_core_cli::diagnosis::ErrorCode::GateFailed,
            format!("refactor input changed: {}", source.path.display()),
        )
        .into());
    }
    if rewritten.is_some() {
        source.tree = paredit_core_cli::shared::parse_document(&input, dialect)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use paredit_core_syntax::{
        dialect::Dialect,
        sexpr::{SymbolName, SyntaxTree, measure_parse_calls},
    };
    use paredit_feature_project_analysis::impact_report::domain::ImpactReportSource;

    #[test]
    fn expected_targets_refuse_input_changed_after_preview() {
        let path =
            std::env::temp_dir().join(format!("paredit-execute-drift-{}.lisp", std::process::id()));
        let original = "(defun old () nil)\n";
        std::fs::write(&path, original).unwrap();
        let source = ImpactReportSource::new(
            path.clone(),
            Dialect::CommonLisp,
            SyntaxTree::parse_with_dialect(original, Dialect::CommonLisp).unwrap(),
        );
        std::fs::write(&path, "(defun changed () nil)\n").unwrap();
        assert!(capture_expected_targets(&[source]).is_err());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn refresh_only_parses_written_sources_and_rejects_drift() {
        let dir = std::env::temp_dir().join(format!("paredit-snapshot-{}", std::process::id()));
        std::fs::create_dir(&dir).expect("create fixture directory");
        let first = dir.join("first.lisp");
        let second = dir.join("second.lisp");
        let old = "(defun old () nil)\n";
        let new = "(defun new () nil)\n";
        std::fs::write(&first, old).expect("write first fixture");
        std::fs::write(&second, old).expect("write second fixture");
        let mut a = ImpactReportSource::new(
            first.clone(),
            Dialect::CommonLisp,
            SyntaxTree::parse_with_dialect(old, Dialect::CommonLisp).unwrap(),
        );
        let mut b = ImpactReportSource::new(
            second.clone(),
            Dialect::CommonLisp,
            SyntaxTree::parse_with_dialect(old, Dialect::CommonLisp).unwrap(),
        );
        let symbol = SymbolName::new("old").unwrap();
        let (_, pre_calls) = measure_parse_calls(|| {
            build_refactor_verification_from_sources(
                std::slice::from_ref(&a),
                &symbol,
                None,
                RefactorOperation::Rename,
                VerificationPhase::Pre,
                None,
            )
            .expect("verify preview sources")
        });
        let (_, broken_pre_calls) = measure_parse_calls(|| {
            for _ in 0..2 {
                SyntaxTree::parse_with_dialect(old, Dialect::CommonLisp).unwrap();
            }
        });
        let reuses_preview = |calls| calls == 0;
        assert!(reuses_preview(pre_calls));
        assert!(!reuses_preview(broken_pre_calls));
        std::fs::write(&first, new).expect("write changed fixture");
        let (result, calls) = measure_parse_calls(|| {
            refresh_source(&mut a, &first, Some(new), None)?;
            refresh_source(&mut b, &second, None, None)
        });
        result.expect("refresh snapshots");
        let (_, broken_calls) = measure_parse_calls(|| {
            for _ in 0..2 {
                SyntaxTree::parse_with_dialect(old, Dialect::CommonLisp).unwrap();
            }
        });
        let only_changed = |count| count == 1;
        assert!(only_changed(calls));
        assert!(!only_changed(broken_calls));
        std::fs::write(&second, "(unexpected)\n").expect("change fixture");
        assert!(refresh_source(&mut b, &second, None, None).is_err());
        std::fs::remove_dir_all(dir).expect("remove fixture directory");
    }
}
