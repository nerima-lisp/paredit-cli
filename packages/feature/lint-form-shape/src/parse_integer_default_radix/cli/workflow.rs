use paredit_core_cli::CommandResult;

use crate::parse_integer_default_radix::cli::args::ParseIntegerDefaultRadixReportArgs;
use crate::parse_integer_default_radix::cli::render::print_parse_integer_default_radix_report;
use crate::parse_integer_default_radix::usecase::{
    build_parse_integer_default_radix_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn parse_integer_default_radix_report(
    args: ParseIntegerDefaultRadixReportArgs,
) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_parse_integer_default_radix_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_parse_integer_default_radix_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "parse-integer-default-radix-report policy failed: {message}"
        )));
    }

    Ok(())
}
