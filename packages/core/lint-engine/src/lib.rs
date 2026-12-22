#![doc = include_str!("../README.org")]

pub mod engine;
pub mod error;
pub mod model;
pub mod policy;
pub mod rule;
pub mod support;
pub mod suppression;
pub mod view_eval;

pub use error::{LintError, LintResult, RuleSelectionError};
