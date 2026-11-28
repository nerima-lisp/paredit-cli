use proptest::prelude::*;

use crate::call_report::usecase::build_call_report;
use paredit_core_syntax::sexpr::SyntaxTree;
use paredit_dev_test_support::strategies::symbol_strategy;

fn parse(input: &str) -> SyntaxTree {
    SyntaxTree::parse(input).expect("test input should parse")
}

mod basics;
mod local_callables;
mod property;
mod special_forms;
