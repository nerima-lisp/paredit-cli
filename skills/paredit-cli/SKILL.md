---
name: paredit-cli
description: Use when refactoring or editing Lisp-family source (Common Lisp, Emacs Lisp, Scheme, Racket, Clojure, Janet, Fennel, Hy, LFE, Carp) with the `paredit` CLI, instead of hand-editing parentheses. Covers renames, moves, extract and inline, parameter changes, and removing unused code.
---

# paredit

`paredit` edits S-expressions through the parse tree. Never add, remove or rebalance delimiters by hand during a refactor; redo the step with a paredit command.

## Find the command

`paredit --help` lists namespaces, `paredit <namespace> --help` lists their commands with one-line descriptions, and `paredit <namespace> <command> --help` lists flags. Failures name the cause and a repair command (`error.repairs` in JSON). In the catalog each command also carries `gates` (its `--fail-on-*` and `--require-*` flags) and `writes`; `writes: false` is not a safety guarantee, since `--to-ring` and similar flags are not counted.

`paredit inspect capabilities --output json` is the full catalog and is several MB. Filter it with `jq`; do not read it whole.

<example>
paredit inspect capabilities --output json | jq -r '.commands[] | select(.name=="refactor") | .commands[] | "\(.name)\t\(.about)"'
</example>

The dialect comes from the file extension. For an unknown extension, or stdin, pass `--dialect`.

## Workflow

1. `paredit inspect check --file F` before and after every batch of edits. Exit 1 with an offset means the file is unbalanced.
2. Find the target with a report command, not by counting. A `--path` is zero-based and dotted: `0.3` is child 3 of top-level form 0, and child 0 is the head symbol. `--name` and `--query` select without a path (in a `--query` pattern, `?x` binds one form, `...` a run of forms, `?x...` binds that run, and a repeated `?x` must match equal forms). An ambiguous selector is refused until you narrow it or pass `--all`; `inspect resolve` shows what it matches.
3. Preview, read the preview, then write. Paths and selector ids go stale after any write to the file, so resolve again.
4. For a rename or move across files, pass the explicit file list and run the gated loop below. For directory roots use the `workspace-*` variants; do not mix the two in one step.

<example>
paredit refactor plan --symbol old-name --operation rename --fail-on-blocking-gate --require-definitions 1 --require-references 1 --output json src/*.lisp
paredit refactor preview --from old-name --to new-name --mode function --fail-on-no-change --fail-on-parse-error --fail-on-target-conflict --require-edits 1 --output json src/*.lisp
paredit refactor verify --symbol old-name --operation rename --phase pre --output json src/*.lisp
paredit refactor preview --from old-name --to new-name --mode function --fail-on-no-change --fail-on-parse-error --fail-on-target-conflict --require-edits 1 --write --output json src/*.lisp
paredit refactor verify --symbol old-name --new-symbol new-name --operation rename --phase post --output json src/*.lisp
</example>

For a large rewrite, save the preview with `--manifest-out`, then `refactor diff` and `refactor apply --expect-manifest-hash <hash> --write`. After `apply` the manifest is stale by design: `refactor check` exits 3 and `refactor status` exits 0 with `blocked`. Run them before it.

## What writes

- `paredit edit ...` prints the whole rewritten file to stdout and leaves the file alone until `--write`. Never redirect that stdout into the source file. Preview with `--diff`.
- `refactor`, `query replace` and `migrate run` print a plan until `--write`. `refactor rename-symbol` has no `--write` and only prints the result; `rename-symbols` and `rename-in-form` write. `--diff` exists on `edit`, `query replace`, `migrate run`, `fix apply` and `inspect lint --fix`, and on few `refactor` commands (not the `rename-*` ones); check `--help`.
- `fix apply` and `inspect lint --fix` rewrite files without `--write`; preview them with `--diff`.
- `--to-ring`, `--manifest-out` and `inspect lint --write-baseline` write their own file even without `--write`, and `mcp --read-only` does not block them.
- The global `--dry-run` turns `--write` into a no-op with a note. A command whose write is not `--write` (`fix apply`, `--to-ring`, `--manifest-out`) refuses instead and exits 1.

## Rename scope

Pick the narrowest command: `rename-package`, `rename-function`, `rename-local-function`, `rename-macrolet`, `rename-symbol-macro`, `rename-binding`, `rename-block`, `rename-tag`. `rename-symbol` and `rename-in-form` match every equal atom without regard to scope and skip strings and comments.

- `rename-in-form --path P` limits the edit to one form, but still renames every equal atom inside it.
- `rename-local-function` rewrites every flet/labels binding of that name in every file passed, not one definition. To limit it to one definition, use `rename-in-form --path <that definition>`.
- Common Lisp has separate function and variable namespaces, and these commands do not always respect that. With a local function and a `let` variable both named `total`, `rename-local-function` and `rename-at` renamed the variable binding without its uses, and `rename-binding` rewrote the call `(total 2)`. Each leaves the code inconsistent. Give them different names first, or review the diff and compile or test afterwards.

## Other rules

- Changing a function's parameters needs `--all-calls` or explicit `--call-path`. It updates calls only in the files you pass.
- A refused transform (capture, shadowing, ambiguity, evaluation order, unsupported shape) is a safety result. Read the reason; do not force it with another command.
- Pass the command's `--fail-on-*` and `--require-*` gates so an under-matching run fails instead of reporting success. Exit codes: 0 success; 1 operational failure (parse, IO, refused write or selection); 2 usage error, no JSON envelope; 3 a gate tripped after the report was printed, so read the report.
- Remove definitions only after `inspect unused-definitions --fail-on-unused` across every relevant file, then `refactor remove-unused-definitions` as a preview. The report sees exact atoms in the files you pass, not other files, `funcall` of a built name, strings or build-system references; search those separately.
- After a failed write, stop. Re-read and `inspect check` the touched files before any further edit. If the rollback itself failed, get human-confirmed recovery before writing again.
- Give automated runs a command timeout. Parse stdout and stderr separately.
- Keep structural edits (paredit) and logic changes (by hand) in separate steps.
