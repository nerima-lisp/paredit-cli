//! `refactor create-checkpoint` / `list-checkpoints` / `restore-checkpoint` /
//! `delete-checkpoint` — a named point in time an agent can return to across
//! separate CLI invocations.
//!
//! `refactor step` and `refactor undo` already give a caller a way back from
//! *one* write, as long as it kept the `--undo-out` path around. Neither
//! helps once several turns have passed: the journal has no name, so an agent
//! that wants "put src/foo.lisp back to how it was before I started this
//! experiment" has to have remembered a file path from three tool calls ago.
//!
//! Checkpoints store snapshots alongside identity journal entries. Restoration
//! rejects drift unless `--force` is supplied. Version 1 checkpoints contain no
//! snapshot and cannot be force-restored.

pub mod cli;
pub mod domain;
pub mod store;
