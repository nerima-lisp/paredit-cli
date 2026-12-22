#![doc = include_str!("../README.org")]

//! Dev-only support code shared by the workspace's property tests.
//!
//! This crate is `publish = false`. It must appear only in the
//! `[dev-dependencies]` of shipped crates, never in their `[dependencies]`.
//!
//! # Two copies of the types under test
//!
//! This crate depends on `paredit-core-syntax` and `paredit-core-lint-engine`.
//! A crate X that dev-depends on this crate while this crate depends on X sees
//! **two** copies of X's types inside X's own unit tests: the one being
//! tested, and the one this crate was built against. They are distinct types
//! even though they share a name, so a value built here does not type-check
//! against X's own API.
//!
//! Use this crate from X's integration tests (the `tests/` directory), or from
//! crates that depend on X normally.

pub mod coverage;
pub mod emacs_oracle;
pub mod enumerate;
pub mod generate;
pub mod lint;
pub mod lossless;
pub mod seeds;
pub mod strategies;

pub use proptest;
pub use proptest_state_machine;
