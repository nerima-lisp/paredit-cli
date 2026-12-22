use paredit_core_cli::CommandResult;

use crate::accessor_arity::cli::args::AccessorArityReportArgs;
use crate::accessor_arity::cli::render::print_accessor_arity_report;
use crate::accessor_arity::usecase::{
    collect_accessor_arity_violations, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn accessor_arity_report(args: AccessorArityReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        collect_accessor_arity_violations(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_accessor_arity_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "accessor-arity-report policy failed: {message}"
        )));
    }

    Ok(())
}
