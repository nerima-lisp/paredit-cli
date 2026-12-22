use paredit_core_cli::CommandResult;

use crate::eq_char_comparison::cli::args::EqCharComparisonReportArgs;
use crate::eq_char_comparison::cli::render::print_eq_char_comparison_report;
use crate::eq_char_comparison::usecase::{
    build_eq_char_comparison_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn eq_char_comparison_report(args: EqCharComparisonReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_eq_char_comparison_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_eq_char_comparison_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "eq-char-comparison-report policy failed: {message}"
        )));
    }

    Ok(())
}
