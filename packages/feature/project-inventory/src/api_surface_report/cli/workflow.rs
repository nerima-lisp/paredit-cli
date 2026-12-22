use paredit_core_cli::CommandResult;

use paredit_core_cli::shared::{analyze_files_ordered_bounded, expand_input_files};

use crate::api_surface_report::cli::args::ApiSurfaceReportArgs;
use crate::api_surface_report::cli::render::print_undefined_export_report;
use crate::api_surface_report::usecase::{
    build_api_surface_report, evaluate_fail_on_undefined_export_policy,
};

pub fn api_surface_report(args: ApiSurfaceReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports = analyze_files_ordered_bounded(&files, args.dialect, |file, dialect, tree, _| {
        paredit_core_cli::CliResult::Ok(build_api_surface_report(file, dialect, tree))
    })
    .into_iter()
    .collect::<paredit_core_cli::CliResult<Vec<_>>>()?;

    let policy = evaluate_fail_on_undefined_export_policy(args.fail_on_undefined_export, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_undefined_export_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "inspect api-surface policy failed: {message}"
        )));
    }

    Ok(())
}
