use paredit_core_cli::CommandResult;

use crate::giant_conditional_form::cli::args::GiantConditionalFormReportArgs;
use crate::giant_conditional_form::cli::render::print_giant_conditional_form_report;
use crate::giant_conditional_form::domain::{
    GiantConditionalFormPolicyOptions, collect_giant_conditional_form,
    evaluate_giant_conditional_form_policy, summarize_giant_conditional_form,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn giant_conditional_form_report(args: GiantConditionalFormReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let mut scanned_form_count = 0;
    let mut violations = Vec::new();

    let results = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        collect_giant_conditional_form(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    });
    for result in results {
        let (file_form_count, file_violations) = result?;
        scanned_form_count += file_form_count;
        violations.extend(file_violations);
    }

    let summary = summarize_giant_conditional_form(scanned_form_count, violations);
    let policy = evaluate_giant_conditional_form_policy(
        GiantConditionalFormPolicyOptions::new(args.fail_on_violation),
        &summary,
    );
    let policy_passed = policy.passed;
    let policy_message = policy.violations.join("; ");

    print_giant_conditional_form_report(&summary, &policy, args.output)?;

    if !policy_passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "giant-conditional-form-report policy failed: {policy_message}"
        )));
    }

    Ok(())
}
