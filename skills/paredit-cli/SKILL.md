---
name: paredit-cli
description: Use for Lisp structural editing, renaming, extraction and inlining, lint and autofix, S-expression queries, code generation, and schema validation with paredit.
---

# paredit

Use `paredit` to edit Lisp-family source through its parse tree.
Select the dialect by file extension or pass `--dialect`.

## Discover commands

Use `paredit --help` for namespaces and `paredit <namespace> <command> --help` for flags.
Filter the catalog by namespace, command, or text before requesting details.

```sh
paredit inspect capabilities --namespace refactor --summary --output json
paredit --compact-json inspect capabilities --namespace refactor --command execute --output json
paredit inspect capabilities --query rename --summary --output json
```

Use `--compact-json` for one-line JSON.
Use `--changed-only` on supported multi-file JSON reports to omit files without results.
Use `--omit-rewritten` on supported refactor JSON reports to omit source text.

## Inspect and edit

Run `inspect check` before and after edits.
Resolve a target by `--path`, `--name`, `--query`, or `--id` where supported.
Paths are zero-based and dotted.
Resolve paths and IDs again after each write.
Query patterns bind one form with `?x` and a sequence with `?x...`.
Review a preview before applying a change.
Editing transformations print rewritten source to stdout by default.
Pass `--write` to update the file given by `--file`.
`rename-symbol` and `rename-in-form` rename matching atoms without considering scope.
Treat a refused transformation as a safety result and read its reason.

```sh
paredit inspect check --file source.lisp
paredit inspect lint --active-rules-only --output json source.lisp
paredit refactor rename-at --file source.lisp --at 42 --to new-name
paredit refactor execute --from old-name --to new-name --omit-rewritten --changed-only --output json source.lisp
paredit refactor bulk --request operations.json --diff source.lisp
```

`refactor execute` verifies an explicit file set.
Add `--write` to apply it.
`refactor bulk` applies disjoint operations against one original snapshot.
Inspect its request format in `--help`.
For Common Lisp code with a local function and variable of the same name, review `rename-at` and `rename-local-function` results for changes to both namespaces.
Give the bindings distinct names before applying the rename, or review the diff and test the result.
Use the workspace variants for directory roots.
Use command-specific `--fail-on-*` and `--require-*` gates to detect missing edits.
Exit code 0 means success.
Exit code 1 means an operational failure, 2 a usage error, and 3 a failed gate.
After a failed write, inspect the touched files and resolve any rollback failure before further edits.

Use `refactor restore-checkpoint --name NAME` to inspect a restore.
Add `--write --force` only after reviewing changes that a drifted snapshot will overwrite.

## Other workflows

Use `query find`, `query count`, and `query replace` for S-expression patterns.
Use `fix plan` or `fix apply --diff` to inspect fixes, then `fix apply` to write them.
Use `migrate list`, `migrate explain`, and `migrate run` for ordered recipes.
Use `generate` for Common Lisp source and `schema` for schema validation.
Check each command's help for its inputs and write behavior.

```sh
paredit query find --help
paredit fix plan --help
paredit migrate list --help
paredit generate tests --help
paredit schema check --help
```

## Long-lived integrations

Start `paredit mcp --read-only` for read-only MCP access.
Use MCP `paredit_capabilities` for discovery and `paredit_run` for execution.
An empty capabilities request returns a namespace index.
Pass `namespace` to obtain command names.
Use `paredit serve` to share a parse and lint cache across HTTP and JSON-RPC requests.
Set a timeout for automated commands.
Read stdout and stderr separately.
