use paredit_core_cli::CommandResult;

use crate::nested_cond_flattenable::cli::args::NestedCondFlattenableReportArgs;
use crate::nested_cond_flattenable::cli::render::print_nested_cond_flattenable_report;
use crate::nested_cond_flattenable::usecase::{
    build_nested_cond_flattenable_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn nested_cond_flattenable_report(args: NestedCondFlattenableReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_nested_cond_flattenable_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_nested_cond_flattenable_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "nested-cond-flattenable-report policy failed: {message}"
        )));
    }

    Ok(())
}
