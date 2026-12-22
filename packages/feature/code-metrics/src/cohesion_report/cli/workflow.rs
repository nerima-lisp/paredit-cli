use paredit_core_cli::CommandResult;

use paredit_core_cli::shared::{analyze_files_ordered_bounded, expand_input_files};

use crate::cohesion_report::cli::args::CohesionReportArgs;
use crate::cohesion_report::cli::render::print_isolated_report;
use crate::cohesion_report::usecase::{build_cohesion_report, evaluate_fail_on_isolated_policy};

pub fn cohesion_report(args: CohesionReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports = analyze_files_ordered_bounded(&files, args.dialect, |file, dialect, tree, _| {
        paredit_core_cli::CliResult::Ok(build_cohesion_report(file, dialect, tree))
    })
    .into_iter()
    .collect::<paredit_core_cli::CliResult<Vec<_>>>()?;

    let policy = evaluate_fail_on_isolated_policy(args.fail_on_isolated, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_isolated_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "inspect cohesion policy failed: {message}"
        )));
    }

    Ok(())
}
