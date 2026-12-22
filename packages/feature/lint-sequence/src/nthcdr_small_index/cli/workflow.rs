use paredit_core_cli::CommandResult;

use crate::nthcdr_small_index::cli::args::NthcdrSmallIndexReportArgs;
use crate::nthcdr_small_index::cli::render::print_nthcdr_small_index_report;
use crate::nthcdr_small_index::usecase::{
    build_nthcdr_small_index_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn nthcdr_small_index_report(args: NthcdrSmallIndexReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_nthcdr_small_index_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_nthcdr_small_index_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "nthcdr-small-index-report policy failed: {message}"
        )));
    }

    Ok(())
}
