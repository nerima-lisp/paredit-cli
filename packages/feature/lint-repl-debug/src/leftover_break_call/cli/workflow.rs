use paredit_core_cli::CommandResult;

use crate::leftover_break_call::cli::args::LeftoverBreakCallReportArgs;
use crate::leftover_break_call::cli::render::print_leftover_break_call_report;
use crate::leftover_break_call::domain::{
    LeftoverBreakCallPolicyOptions, collect_leftover_break_call,
    evaluate_leftover_break_call_policy, summarize_leftover_break_call,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn leftover_break_call_report(args: LeftoverBreakCallReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let mut scanned_form_count = 0;
    let mut violations = Vec::new();

    let results = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        collect_leftover_break_call(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    });
    for result in results {
        let (file_form_count, file_violations) = result?;
        scanned_form_count += file_form_count;
        violations.extend(file_violations);
    }

    let summary = summarize_leftover_break_call(scanned_form_count, violations);
    let policy = evaluate_leftover_break_call_policy(
        LeftoverBreakCallPolicyOptions::new(args.fail_on_violation),
        &summary,
    );
    let policy_passed = policy.passed;
    let policy_message = policy.violations.join("; ");

    print_leftover_break_call_report(&summary, &policy, args.output)?;

    if !policy_passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "leftover-break-call-report policy failed: {policy_message}"
        )));
    }

    Ok(())
}
