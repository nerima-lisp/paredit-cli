use paredit_core_cli::CommandResult;

use crate::nested_string_case::cli::args::NestedStringCaseReportArgs;
use crate::nested_string_case::cli::render::print_nested_string_case_report;
use crate::nested_string_case::usecase::{
    build_nested_string_case_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn nested_string_case_report(args: NestedStringCaseReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_nested_string_case_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_nested_string_case_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "nested-string-case-report policy failed: {message}"
        )));
    }

    Ok(())
}
