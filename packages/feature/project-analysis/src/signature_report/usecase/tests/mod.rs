use std::path::PathBuf;

use proptest::prelude::*;

use super::*;
use paredit_core_syntax::dialect::Dialect;
use paredit_core_syntax::sexpr::SyntaxTree;
use paredit_dev_test_support::strategies::symbol_strategy;

mod basics;
mod definitions;
mod policy_property;

fn source(input: &str) -> SignatureReportSource {
    SignatureReportSource {
        path: PathBuf::from("input.lisp"),
        dialect: Dialect::CommonLisp,
        tree: SyntaxTree::parse(input).expect("test input should parse"),
    }
}
