use paredit_core_cli::CommandResult;

use paredit_core_cli::shared::{analyze_files_ordered_bounded, expand_input_files};

use crate::macro_hygiene_report::cli::args::MacroHygieneReportArgs;
use crate::macro_hygiene_report::cli::render::print_risk_report;
use crate::macro_hygiene_report::usecase::{
    build_macro_hygiene_report, evaluate_fail_on_risk_policy,
};

pub fn macro_hygiene_report(args: MacroHygieneReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports = analyze_files_ordered_bounded(&files, args.dialect, |file, dialect, tree, _| {
        paredit_core_cli::CliResult::Ok(build_macro_hygiene_report(file, dialect, tree))
    })
    .into_iter()
    .collect::<paredit_core_cli::CliResult<Vec<_>>>()?;

    let policy = evaluate_fail_on_risk_policy(args.fail_on_risk, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_risk_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "inspect macro-hygiene policy failed: {message}"
        )));
    }

    Ok(())
}
