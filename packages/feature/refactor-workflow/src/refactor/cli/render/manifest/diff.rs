use super::super::super::manifest::status::refactor_manifest_decision;
use super::super::super::types::diff::RefactorDiffResult;
use super::{
    blocked_reason_labels, blocked_reason_text, decision_steps_json, decision_summary_json,
    print_decision_summary,
};
use crate::refactor::cli::manifest::status::{
    ManifestOutputs, ManifestPolicy, RefactorManifestChecks, RefactorManifestMismatchCounts,
};
use paredit_core_cli::CliResult;
use paredit_core_cli::args::OutputFormat;
use paredit_core_cli::color::{Painter, colorize_diff};
use paredit_core_cli::safe_text;
use serde_json::json;

pub fn print_refactor_diff_result(
    result: &RefactorDiffResult,
    output: OutputFormat,
) -> CliResult<()> {
    let decision = refactor_manifest_decision(RefactorManifestChecks {
        policy: ManifestPolicy::from_passed(result.manifest_policy_passed),
        outputs: ManifestOutputs::from_parse(result.manifest_outputs_parse),
        counts: RefactorManifestMismatchCounts {
            stale_files: result.summary.stale_file_count,
            output_hash_mismatches: result.summary.output_hash_mismatch_count,
            parse_errors: result.summary.parse_error_count,
            manifest_flag_mismatches: result.summary.manifest_flag_mismatch_count,
        },
    });

    match output {
        OutputFormat::Text => {
            let painter = Painter::stdout();
            println!(
                "manifest_path\t{}",
                safe_text!(result.manifest.path.display())
            );
            println!("manifest_hash\t{}", result.manifest.hash);
            println!("mode\t{}", result.manifest.mode);
            println!("from\t{}", safe_text!(result.manifest.from));
            println!("to\t{}", safe_text!(result.manifest.to));
            println!("root_enforced\t{}", result.root.enforced);
            if let Some(path) = &result.root.path {
                println!("root\t{}", safe_text!(path.display()));
            }
            println!("status\t{}", decision.status.label());
            println!("next_action\t{}", decision.next_action.label());
            println!("manifest_policy_passed\t{}", result.manifest_policy_passed);
            println!("manifest_outputs_parse\t{}", result.manifest_outputs_parse);
            println!(
                "blocked_reasons\t{}",
                blocked_reason_text(&decision.blocked_reasons)
            );
            for step in decision.steps() {
                println!(
                    "decision_step\t{}\tstatus={}",
                    safe_text!(step.name),
                    step.status.label()
                );
            }
            print_decision_summary(decision.summary());
            println!("can_apply\t{}", result.summary.can_apply);
            println!("files\t{}", result.summary.file_count);
            println!("changed_file_count\t{}", result.summary.changed_file_count);
            for path in &result.summary.changed_files {
                println!("changed_file\t{}", safe_text!(path));
            }
            println!("edit_count\t{}", result.summary.edit_count);
            println!("stale_file_count\t{}", result.summary.stale_file_count);
            println!(
                "output_hash_mismatch_count\t{}",
                result.summary.output_hash_mismatch_count
            );
            println!("parse_error_count\t{}", result.summary.parse_error_count);
            println!(
                "manifest_flag_mismatch_count\t{}",
                result.summary.manifest_flag_mismatch_count
            );
            for file in &result.files {
                println!(
                    "file\t{}\tchanged={}\texpected_changed={}\tedits={}\tinput_hash_matches={}\toutput_hash_matches={}\tparse={}\texpected_parse={}\tmanifest_flags_match={}\tstale={}",
                    safe_text!(file.path.display()),
                    file.changed,
                    file.expected_changed,
                    file.edit_count,
                    file.input_hash_matches(),
                    file.output_hash_matches(),
                    file.output_parse_ok,
                    file.expected_output_parse_ok,
                    file.manifest_flags_match(),
                    file.stale()
                );
                if !file.diff.is_empty() {
                    print!("{}", colorize_diff(painter, &file.diff));
                }
            }
        }
        OutputFormat::Json => println!(
            "{}",
            paredit_core_cli::runtime::report_json(&json!({
                "schema_version": 1,
                "manifest": {
                    "path": result.manifest.path.display().to_string(),
                    "hash": result.manifest.hash.as_str(),
                    "mode": result.manifest.mode.as_str(),
                    "from": result.manifest.from.as_str(),
                    "to": result.manifest.to.as_str(),
                },
                "root": {
                    "enforced": result.root.enforced,
                    "path": result.root.path.as_ref().map(|path| path.display().to_string()),
                },
                "status": decision.status.label(),
                "next_action": decision.next_action.label(),
                "manifest_policy_passed": result.manifest_policy_passed,
                "manifest_outputs_parse": result.manifest_outputs_parse,
                "blocked_reasons": blocked_reason_labels(&decision.blocked_reasons),
                "steps": decision_steps_json(decision.steps()),
                "decision_summary": decision_summary_json(decision.summary()),
                    "summary": {
                        "file_count": result.summary.file_count,
                        "changed_file_count": result.summary.changed_file_count,
                        "changed_files": &result.summary.changed_files,
                        "edit_count": result.summary.edit_count,
                    "stale_file_count": result.summary.stale_file_count,
                    "output_hash_mismatch_count": result.summary.output_hash_mismatch_count,
                    "parse_error_count": result.summary.parse_error_count,
                    "manifest_flag_mismatch_count": result.summary.manifest_flag_mismatch_count,
                    "can_apply": result.summary.can_apply,
                },
                "files": result.files
                    .iter()
                    .map(|file| json!({
                        "path": file.path.display().to_string(),
                        "changed": file.changed,
                        "expected_changed": file.expected_changed,
                        "edit_count": file.edit_count,
                        "input_hash": file.input_hash.as_str(),
                        "output_hash": file.output_hash.as_str(),
                        "expected_input_hash": file.expected_input_hash.as_str(),
                        "expected_output_hash": file.expected_output_hash.as_str(),
                        "input_hash_matches": file.input_hash_matches(),
                        "output_hash_matches": file.output_hash_matches(),
                        "output_parse_ok": file.output_parse_ok,
                        "expected_output_parse_ok": file.expected_output_parse_ok,
                        "manifest_flags_match": file.manifest_flags_match(),
                        "stale": file.stale(),
                        "diff": file.diff.as_str(),
                    }))
                    .collect::<Vec<_>>(),
            }))?
        ),
    }

    Ok(())
}
