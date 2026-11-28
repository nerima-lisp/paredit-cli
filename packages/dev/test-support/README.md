# paredit-dev-test-support

Dev-only support code shared by the workspace's property tests: proptest
strategies, document generators, an exhaustive enumerator, seed corpora,
coverage counters, an Emacs indentation oracle, and lint-test helpers.

This crate is `publish = false` and must only appear in the
`[dev-dependencies]` of other crates, never in `[dependencies]`.

## Do not use it from the unit tests of its own dependencies

This crate depends on `paredit-core-syntax` and `paredit-core-lint-engine`.
If one of those crates (call it X) dev-depends on this crate, Cargo builds X
twice for X's own unit tests: once as the crate under test, and once as the
copy this crate links against. The two copies define distinct types, so a
`SyntaxTree` produced here is not the `SyntaxTree` the unit test sees, and the
mismatch surfaces as confusing type errors.

Use this crate from X's integration tests (the `tests/` directory), which link
the library once, or from crates that depend on X normally.

## Modules

- `strategies`: symbol strategies shared by the property tests.
- `lint`: `run_rule_fixed`, which runs one rule set end to end and returns each
  finding's message with the source after its fix is applied.
- `generate`: per-dialect document and expression strategies for the ten
  dialects the parser and formatter own (`DIALECTS`).
- `enumerate`: exhaustive enumeration of every S-expression up to a node count
  over a small lexicon, plus `count_sexprs` to size it without generating it.
  A node may carry a chain of reader prefixes (`''a`, `#''(a)`) that adds no
  node; `Lexicon::with_max_prefix_chain` bounds the chain length (default 2),
  which keeps each node count finite.
- `seeds`: `SeedCorpus`, the existing example inputs (builtin seeds under
  `seeds/`). A package adds its own with
  `SeedCorpus::builtin().with(dialect, name, text)`. A property test uses both
  entry points: `replay` (one dialect) or `replay_all` applies the property to
  every seed exactly once and is what guarantees each known input is checked,
  and `mixed_strategy` samples seeds among generated documents to explore, with
  no guarantee that one run draws every seed.
- `coverage`: `Coverage`, hit counters for node kinds, reader prefixes,
  delimiters and lint rules. Set `PAREDIT_PROPTEST_COVERAGE=1` and run with
  `--no-capture` to print the table.
- `emacs_oracle`: `indent_region(input, dialect)` runs `emacs --batch` and
  returns the `indent-region` result. A test that needs Emacs is
  `#[ignore = "needs Emacs: ..."]`, starts with
  `assert!(oracle_requested(), ..)` and then calls `indent_region(..).expect(..)`;
  run those with
  `PAREDIT_EMACS_ORACLE=1 cargo nextest run -p paredit-dev-test-support --run-ignored only`.
  A missing Emacs or major mode is an error, never a skip. All dialects except
  Carp (no Emacs mode known in nixpkgs) must have their mode, so on a host
  lacking one the all-dialects test fails; point `PAREDIT_EMACS` at an Emacs
  that has it. Providing those modes (pinning them in the flake) is a separate
  change.
