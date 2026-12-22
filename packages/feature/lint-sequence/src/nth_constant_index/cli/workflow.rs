use paredit_core_cli::CommandResult;

use crate::nth_constant_index::cli::args::NthConstantIndexReportArgs;
use crate::nth_constant_index::cli::render::print_nth_constant_index_report;
use crate::nth_constant_index::usecase::{
    build_nth_constant_index_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn nth_constant_index_report(args: NthConstantIndexReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_nth_constant_index_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_nth_constant_index_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "nth-constant-index-report policy failed: {message}"
        )));
    }

    Ok(())
}
