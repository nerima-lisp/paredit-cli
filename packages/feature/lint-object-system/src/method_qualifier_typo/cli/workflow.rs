use paredit_core_cli::CommandResult;

use crate::method_qualifier_typo::cli::args::MethodQualifierTypoReportArgs;
use crate::method_qualifier_typo::cli::render::print_method_qualifier_typo_report;
use crate::method_qualifier_typo::usecase::{
    build_method_qualifier_typo_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn method_qualifier_typo_report(args: MethodQualifierTypoReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_method_qualifier_typo_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_method_qualifier_typo_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "method-qualifier-typo-report policy failed: {message}"
        )));
    }

    Ok(())
}
