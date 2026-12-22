use paredit_core_cli::CliResult;
use paredit_core_cli::safe_text;
use serde_json::json;

use crate::giant_conditional_form::domain::{
    GiantConditionalFormPolicy, GiantConditionalFormSummary,
};
use paredit_core_cli::args::OutputFormat;

pub fn print_giant_conditional_form_report(
    summary: &GiantConditionalFormSummary,
    policy: &GiantConditionalFormPolicy,
    output: OutputFormat,
) -> CliResult<()> {
    match output {
        OutputFormat::Text => {
            println!("scanned_form_count\t{}", summary.scanned_form_count);
            println!("violation_count\t{}", summary.violations.len());
            if policy.fail_on_violation {
                println!("policy\tfail_on_violation=true\tpassed={}", policy.passed);
            }
            for item in &summary.violations {
                println!(
                    "violation\t{}\t{}\t{}\t{}\t{}",
                    safe_text!(item.path.display()),
                    item.span.start().get(),
                    item.head,
                    item.count,
                    item.threshold,
                );
            }
        }
        OutputFormat::Json => {
            println!(
                "{}",
                paredit_core_cli::runtime::report_json(&json!({
                    "schema_version": 1,
                    "scanned_form_count": summary.scanned_form_count,
                    "violation_count": summary.violations.len(),
                    "policy": {
                        "fail_on_violation": policy.fail_on_violation,
                        "passed": policy.passed,
                        "violations": &policy.violations,
                    },
                    "violations": summary.violations
                        .iter()
                        .map(|item| json!({
                            "path": item.path.display().to_string(),
                            "span": {
                                "start": item.span.start().get(),
                                "end": item.span.end().get(),
                            },
                            "head": item.head,
                            "count": item.count,
                            "threshold": item.threshold,
                        }))
                        .collect::<Vec<_>>(),
                }))?
            );
        }
    }

    Ok(())
}
