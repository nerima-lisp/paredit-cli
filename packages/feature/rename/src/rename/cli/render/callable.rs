//! Shared renderer for the callable rename family (rename-function,
//! rename-macrolet, rename-local-function): identical report shape,
//! identical text/JSON output keys.
use paredit_core_cli::CliResult;
use paredit_core_cli::args::OutputFormat;
use paredit_core_cli::safe_text;
use serde_json::json;

use super::super::types::CallableRenameFileReport;
use super::shared::rename_occurrences_json;
use paredit_core_syntax::sexpr::SymbolName;

pub fn print_callable_rename_report(
    reports: &[CallableRenameFileReport],
    from: &SymbolName,
    to: &SymbolName,
    write: bool,
    output: OutputFormat,
) -> CliResult<()> {
    let definition_count = reports
        .iter()
        .map(|report| report.definitions.len())
        .sum::<usize>();
    let call_count = reports
        .iter()
        .map(|report| report.calls.len())
        .sum::<usize>();
    match output {
        OutputFormat::Text => {
            println!("from\t{}", safe_text!(from));
            println!("to\t{}", safe_text!(to));
            println!("write\t{write}");
            println!("definitionCount\t{definition_count}");
            println!("callCount\t{call_count}");
            for report in reports {
                println!(
                    "{}\t{}\tdefinitions={}\tcalls={}\tchanged={}\twritten={}",
                    safe_text!(report.path.display()),
                    report.dialect.label(),
                    report.definitions.len(),
                    report.calls.len(),
                    report.changed,
                    report.written
                );
            }
        }
        OutputFormat::Json => println!(
            "{}",
            paredit_core_cli::runtime::report_json(&json!({
                "schema_version": 1,
                "from": from.as_str(),
                "to": to.as_str(),
                "write": write,
                "definitionCount": definition_count,
                "callCount": call_count,
                "files": reports.iter().map(|report| json!({
                    "path": report.path.display().to_string(),
                    "dialect": report.dialect.label(),
                    "definitionCount": report.definitions.len(),
                    "callCount": report.calls.len(),
                    "changed": report.changed,
                    "written": report.written,
                    "definitions": rename_occurrences_json(&report.definitions),
                    "calls": rename_occurrences_json(&report.calls),
                    "rewritten": report.rewritten.as_str(),
                })).collect::<Vec<_>>(),
            }))?
        ),
    }
    Ok(())
}
