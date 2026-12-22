//! The shape a per-file finding report shares, so no report has to restate it.
//!
//! Most reports in this tool produce per-file findings with a span, a line, and
//! a summary. The *envelope* is identical every time — the file list, the
//! unmodelled-dialect notice, the counts, the policy gate, the text/JSON
//! switch — while the finding is different every time. Factoring the envelope
//! and leaving the finding bespoke keeps each report's own file down to its
//! actual analysis, without erasing the finding into an untyped bag of strings.
//!
//! It lives in core rather than in one feature because three feature packages
//! now produce reports of this shape, and a copy per package is three places
//! for the output contract to drift.

pub mod budget;
pub mod graph;
pub mod interop;
pub mod next_command;
pub mod render;

pub use crate::shared::analyze_files_ordered;

pub use paredit_core_syntax::report_types::{
    FileFindings, Finding, FindingSeverity, ReportPolicy, line_of,
};
