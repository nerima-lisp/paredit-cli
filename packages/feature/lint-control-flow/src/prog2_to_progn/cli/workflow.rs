use paredit_core_cli::CommandResult;

use crate::prog2_to_progn::cli::args::Prog2ToPrognReportArgs;
use crate::prog2_to_progn::cli::render::print_prog2_to_progn_report;
use crate::prog2_to_progn::usecase::{
    build_prog2_to_progn_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn prog2_to_progn_report(args: Prog2ToPrognReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_prog2_to_progn_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_prog2_to_progn_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "prog2-to-progn-report policy failed: {message}"
        )));
    }

    Ok(())
}
