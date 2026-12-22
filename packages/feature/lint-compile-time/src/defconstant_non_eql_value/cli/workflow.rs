use paredit_core_cli::CommandResult;

use crate::defconstant_non_eql_value::cli::args::DefconstantNonEqlValueReportArgs;
use crate::defconstant_non_eql_value::cli::render::print_defconstant_non_eql_value_report;
use crate::defconstant_non_eql_value::usecase::{
    build_defconstant_non_eql_value_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn defconstant_non_eql_value_report(args: DefconstantNonEqlValueReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_defconstant_non_eql_value_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_defconstant_non_eql_value_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "defconstant-non-eql-value-report policy failed: {message}"
        )));
    }

    Ok(())
}
