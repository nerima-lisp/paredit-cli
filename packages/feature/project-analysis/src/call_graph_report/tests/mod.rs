use std::path::PathBuf;

use proptest::prelude::*;

use paredit_core_syntax::dialect::Dialect;
use paredit_core_syntax::sexpr::SyntaxTree;
use paredit_dev_test_support::strategies::symbol_strategy_unfiltered;

use crate::call_graph_report::domain::*;

mod basics;
mod definitions_policy;
mod shadowing;

fn parse(input: &str) -> SyntaxTree {
    SyntaxTree::parse(input).expect("valid lisp")
}

fn source(input: &str) -> CallGraphReportSource {
    CallGraphReportSource {
        path: PathBuf::from("sample.lisp"),
        dialect: Dialect::CommonLisp,
        tree: parse(input),
    }
}

fn source_with_dialect(input: &str, path: &str, dialect: Dialect) -> CallGraphReportSource {
    CallGraphReportSource {
        path: PathBuf::from(path),
        dialect,
        tree: parse(input),
    }
}
