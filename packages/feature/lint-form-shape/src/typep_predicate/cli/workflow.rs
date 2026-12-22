use paredit_core_cli::CommandResult;

use crate::typep_predicate::cli::args::TypepPredicateReportArgs;
use crate::typep_predicate::cli::render::print_typep_predicate_report;
use crate::typep_predicate::usecase::{
    build_typep_predicate_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn typep_predicate_report(args: TypepPredicateReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_typep_predicate_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_typep_predicate_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "typep-predicate-report policy failed: {message}"
        )));
    }

    Ok(())
}
