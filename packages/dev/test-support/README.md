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
- `seeds`: `SeedCorpus`, the existing example inputs (builtin seeds under
  `seeds/`) mixed into generated ones. A package adds its own with
  `SeedCorpus::builtin().with(dialect, name, text)`.
- `coverage`: `Coverage`, hit counters for node kinds, reader prefixes,
  delimiters and lint rules. Set `PAREDIT_PROPTEST_COVERAGE=1` and run with
  `--no-capture` to print the table.
- `emacs_oracle`: `indent_region(input, dialect)` runs `emacs --batch` and
  returns the `indent-region` result. Tests call `indent_region_if_requested`,
  which does nothing unless `PAREDIT_EMACS_ORACLE=1` and fails, never skips,
  when Emacs or the dialect's major mode is missing. `PAREDIT_EMACS` overrides
  the executable.
