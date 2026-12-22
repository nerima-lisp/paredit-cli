use paredit_core_cli::CommandResult;

use crate::commented_repl_transcript::cli::args::CommentedReplTranscriptReportArgs;
use crate::commented_repl_transcript::cli::render::print_commented_repl_transcript_report;
use crate::commented_repl_transcript::domain::{
    CommentedReplTranscriptPolicyOptions, collect_commented_repl_transcript,
    evaluate_commented_repl_transcript_policy, summarize_commented_repl_transcript,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn commented_repl_transcript_report(args: CommentedReplTranscriptReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let mut scanned_form_count = 0;
    let mut violations = Vec::new();

    let results = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        collect_commented_repl_transcript(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    });
    for result in results {
        let (file_form_count, file_violations) = result?;
        scanned_form_count += file_form_count;
        violations.extend(file_violations);
    }

    let summary = summarize_commented_repl_transcript(scanned_form_count, violations);
    let policy = evaluate_commented_repl_transcript_policy(
        CommentedReplTranscriptPolicyOptions::new(args.fail_on_violation),
        &summary,
    );
    let policy_passed = policy.passed;
    let policy_message = policy.violations.join("; ");

    print_commented_repl_transcript_report(&summary, &policy, args.output)?;

    if !policy_passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "commented-repl-transcript-report policy failed: {policy_message}"
        )));
    }

    Ok(())
}
