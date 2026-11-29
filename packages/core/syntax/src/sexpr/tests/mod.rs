use super::*;

mod edit;
mod error;
mod formatter;
mod janet_indent;
mod parser;
mod property;
mod tree;

fn parse_path(path: &str) -> ExpressionPath {
    path.parse().expect("valid path")
}
