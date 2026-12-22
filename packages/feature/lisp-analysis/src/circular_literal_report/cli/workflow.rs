use paredit_core_cli::CommandResult;

use paredit_core_cli::shared::{analyze_files_ordered_bounded, expand_input_files};

use crate::circular_literal_report::cli::args::CircularLiteralReportArgs;
use crate::circular_literal_report::cli::render::print_label_report;
use crate::circular_literal_report::usecase::{
    build_circular_literal_report, evaluate_fail_on_label_policy,
};

pub fn circular_literal_report(args: CircularLiteralReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports = analyze_files_ordered_bounded(&files, args.dialect, |file, dialect, tree, _| {
        paredit_core_cli::CliResult::Ok(build_circular_literal_report(file, dialect, tree))
    })
    .into_iter()
    .collect::<paredit_core_cli::CliResult<Vec<_>>>()?;

    let policy = evaluate_fail_on_label_policy(args.fail_on_label, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_label_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "inspect circular-literals policy failed: {message}"
        )));
    }

    Ok(())
}
