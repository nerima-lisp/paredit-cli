use paredit_core_cli::CommandResult;

use crate::self_recursive_tail_call::cli::args::SelfRecursiveTailCallReportArgs;
use crate::self_recursive_tail_call::cli::render::print_self_recursive_tail_call_report;
use crate::self_recursive_tail_call::domain::{
    SelfRecursiveTailCallPolicyOptions, collect_self_recursive_tail_call,
    evaluate_self_recursive_tail_call_policy, summarize_self_recursive_tail_call,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn self_recursive_tail_call_report(args: SelfRecursiveTailCallReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let mut scanned_form_count = 0;
    let mut violations = Vec::new();

    let results = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        collect_self_recursive_tail_call(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    });
    for result in results {
        let (file_form_count, file_violations) = result?;
        scanned_form_count += file_form_count;
        violations.extend(file_violations);
    }

    let summary = summarize_self_recursive_tail_call(scanned_form_count, violations);
    let policy = evaluate_self_recursive_tail_call_policy(
        SelfRecursiveTailCallPolicyOptions::new(args.fail_on_violation),
        &summary,
    );
    let policy_passed = policy.passed;
    let policy_message = policy.violations.join("; ");

    print_self_recursive_tail_call_report(&summary, &policy, args.output)?;

    if !policy_passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "self-recursive-tail-call-report policy failed: {policy_message}"
        )));
    }

    Ok(())
}
