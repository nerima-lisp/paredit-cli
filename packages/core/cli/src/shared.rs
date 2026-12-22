use crate::error::{ArgumentError, CliError, CliResult, IoRefusal};
use std::collections::BTreeSet;
use std::num::NonZeroUsize;
use std::path::{Path as FsPath, PathBuf};

use crate::args::{CompactSelectorArgs, DialectArg, EditTargetArgs, SelectorArgs, SourceInput};
use paredit_core_syntax::common_lisp::{
    common_lisp_operator_head_eq, common_lisp_symbol_reference_eq,
};
use paredit_core_syntax::dialect::Dialect;
use paredit_core_syntax::selector::{
    SelectorError, SelectorTarget, ambiguous_candidates, resolve as resolve_selector,
};
use paredit_core_syntax::sexpr::{
    AtomOccurrence, ByteSpan, Delimiter, Edit, ExpressionKind, ExpressionView, Path, Selection,
    SexprResult, SymbolName, SyntaxTree,
};
use paredit_core_workspace::workspace::{
    IgnoreOptions, WorkspaceDiscoveryOptions, WorkspaceLimits, discover_workspace_files_with_limits,
};

#[path = "diff.rs"]
mod diff;
#[path = "io.rs"]
mod io;
#[cfg(target_os = "macos")]
#[path = "macos_acl.rs"]
mod macos_acl;

pub use diff::{AggregateDiffStat, DiffStat, diff_stat, unified_diff};
pub use io::{AnchoredExpectedWrite, write_files_with_rollback_expected_anchored};
pub use io::{
    ExpectedWriteTarget, MAX_SOURCE_INPUT_BYTES, WritabilityCheck, check_deadline_for_read,
    check_writable, open_regular_input_file, parse_document, read_file_or_empty,
    read_input_and_dialect, read_input_dialect_and_tree,
    read_input_dialect_tree_and_expected_target, read_text_file_with_expected_target,
    read_text_file_with_limit, read_text_with_limit, write_artifact_with_rollback,
    write_file_with_rollback, write_files_with_rollback, write_files_with_rollback_expected,
};
#[cfg(unix)]
pub use io::{delete_artifact_anchored, write_artifact_anchored};

mod terminal_escape;
pub use terminal_escape::{
    TerminalSafe, TerminalSafeErrorChain, terminal_safe, terminal_safe_error_chain,
};

pub fn apply_byte_span_edits(input: &str, mut edits: Vec<(ByteSpan, String)>) -> CliResult<String> {
    for (span, _) in &edits {
        span.validate_against(input)
            .map_err(|_| IoRefusal::RewriteSpanOutOfBounds)?;
    }
    edits.sort_by_key(|(span, _)| span.start());
    ensure_non_overlapping_spans(edits.iter().map(|(span, _)| *span))?;

    let mut output = String::with_capacity(input.len());
    let mut cursor = 0;
    for (span, replacement) in edits {
        output.push_str(&input[cursor..span.start().get()]);
        output.push_str(&replacement);
        cursor = span.end().get();
    }
    output.push_str(&input[cursor..]);
    Ok(output)
}

/// Applies disjoint edits and returns the number of reparses used for normalization.
pub fn apply_disjoint_replacements_with_parse_count(
    input: &str,
    edits: Vec<(ByteSpan, String)>,
    dialect: Dialect,
) -> CliResult<(String, usize)> {
    let rewritten = apply_byte_span_edits(input, edits)?;
    if rewritten == input {
        return Ok((rewritten, 0));
    }
    Ok((
        Edit::normalize_changed_line_trivia(input, rewritten, dialect)?,
        1,
    ))
}

// Re-exported rather than defined here since the undo journal started
// comparing against the same digest. Two spellings of one hash would agree
// until the day one of them changed.
pub use paredit_core_safety::hash::stable_text_hash;

#[must_use]
pub fn bounded_preview(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_owned();
    }

    let mut end = max_bytes.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", &text[..end])
}

fn ensure_non_overlapping_spans(spans: impl IntoIterator<Item = ByteSpan>) -> CliResult<()> {
    let mut previous_end = None;
    for span in spans {
        let start = span.start().get();
        let end = span.end().get();
        if let Some(previous_end) = previous_end {
            if start < previous_end {
                return Err(IoRefusal::OverlappingRewriteSpans.into());
            }
        }
        previous_end = Some(end);
    }
    Ok(())
}

pub fn package_context_before_top_level(
    tree: &SyntaxTree,
    dialect: Dialect,
    target_index: usize,
) -> CliResult<Option<String>> {
    if dialect != Dialect::CommonLisp {
        return Ok(None);
    }

    let mut current_package = None;
    for index in 0..target_index {
        let path = Path::from_indexes(vec![index]);
        let view = tree.select_path(&path)?.view();
        if view.reader_prefixes.is_empty()
            && view
                .children
                .first()
                .is_some_and(|head| head.reader_prefixes.is_empty())
            && list_head(&view).is_some_and(|head| common_lisp_operator_head_eq(head, "in-package"))
        {
            let package = view.children.get(1).filter(|package| {
                package.reader_prefixes.is_empty()
                    && package.kind == ExpressionKind::Atom
                    && view.children.len() == 2
            });
            let Some(package_name) = package.and_then(atom_text) else {
                return Err(crate::error::FeatureRefusal::message(
                    crate::diagnosis::ErrorCode::ArgumentFlagCombination,
                    "cannot determine package context from an invalid in-package designator",
                )
                .into());
            };
            current_package = Some(package_name.to_owned());
        }
    }
    Ok(current_package)
}

#[must_use]
pub fn atom_text(view: &ExpressionView) -> Option<&str> {
    (view.kind == ExpressionKind::Atom)
        .then_some(view.text.as_deref())
        .flatten()
}

pub fn atom_child(view: &ExpressionView, index: usize) -> Option<&str> {
    view.children.get(index).and_then(atom_text)
}

#[must_use]
pub fn list_head(view: &ExpressionView) -> Option<&str> {
    if view.kind != ExpressionKind::List || view.delimiter != Some(Delimiter::Paren) {
        return None;
    }

    atom_child(view, 0)
}

#[must_use]
pub fn matching_symbol_occurrences(tree: &SyntaxTree, symbol: &SymbolName) -> Vec<AtomOccurrence> {
    tree.atom_occurrences()
        .into_iter()
        // Bare quoted-symbol designators (`'foo`) are also included: they are
        // the standard idiom for referencing a symbol as data (e.g. `(error
        // 'foo ...)`, `(typep x 'foo)`), and a rename that skips them would
        // silently leave behind a reference to a definition that no longer
        // exists.
        .chain(tree.quoted_symbol_designator_occurrences())
        .filter(|occurrence| common_lisp_symbol_reference_eq(&occurrence.text, symbol.as_str()))
        .collect()
}

/// Resolves a selector into the forms it names, in source order.
///
/// The one entry point for every selector kind. Callers that can only act on
/// a single form use [`resolve_one`]; callers that can fan out
/// (`--all`) keep the whole list.
pub fn resolve_targets(
    tree: &SyntaxTree,
    dialect: Dialect,
    selector: &SelectorArgs,
) -> CliResult<Vec<SelectorTarget>> {
    let request = selector.to_request(dialect)?;
    Ok(resolve_selector(tree, dialect, &request)?)
}

/// Resolves a selector that must name exactly one whole form.
///
/// Two things are refused here rather than silently collapsed to a first
/// form, because for a command that acts on one form both would be a wrong
/// action rather than a failed one:
///
/// - a `--from`/`--to` range or a multi-form rest capture, and
/// - `--all` on a selector that matched several forms. `--all` is meaningful
///   only where the caller can fan out; passing it to a single-form command
///   would otherwise quietly discard every match but the first.
pub fn resolve_one_target(
    tree: &SyntaxTree,
    dialect: Dialect,
    selector: &SelectorArgs,
    command: &str,
) -> CliResult<SelectorTarget> {
    let request = selector.to_request(dialect)?;
    let targets = resolve_selector(tree, dialect, &request)?;
    exactly_one_target(tree, targets, &request.describe(), command)
}

/// Resolves a [`CompactSelectorArgs`] into the one form it names.
///
/// The `--path` / `--at` / `--select` counterpart of [`resolve_one_target`],
/// for the commands whose own flags already claim `--name` and `--from`.
pub fn resolve_compact_target(
    tree: &SyntaxTree,
    dialect: Dialect,
    selector: &CompactSelectorArgs,
    command: &str,
) -> CliResult<SelectorTarget> {
    let request = selector.to_request(dialect)?;
    let targets = resolve_selector(tree, dialect, &request)?;
    exactly_one_target(tree, targets, &request.describe(), command)
}

fn exactly_one_target(
    tree: &SyntaxTree,
    targets: Vec<SelectorTarget>,
    selector: &str,
    command: &str,
) -> CliResult<SelectorTarget> {
    let count = targets.len();
    if count > 1 {
        return Err(SelectorError::Ambiguous {
            selector: selector.to_owned(),
            count,
            candidates: ambiguous_candidates(tree, &targets),
        }
        .into());
    }
    let target = targets
        .into_iter()
        .next()
        // Unreachable while `resolve` refuses an empty result, which it does;
        // stated as a refusal rather than an index so the invariant cannot
        // become a panic if that ever changes.
        .ok_or_else(|| SelectorError::NoMatch {
            selector: selector.to_owned(),
        })?;
    require_single_form(&target, command)?;
    Ok(target)
}

/// [`resolve_compact_target`] as a [`Selection`], for callers that only edit.
pub fn resolve_compact<'a>(
    tree: &'a SyntaxTree,
    dialect: Dialect,
    selector: &CompactSelectorArgs,
    command: &str,
) -> CliResult<Selection<'a>> {
    let target = resolve_compact_target(tree, dialect, selector, command)?;
    Ok(tree.select_path(&target.path)?)
}

/// [`resolve_one_target`] as a [`Selection`], for callers that only edit.
pub fn resolve_one<'a>(
    tree: &'a SyntaxTree,
    dialect: Dialect,
    selector: &SelectorArgs,
    command: &str,
) -> CliResult<Selection<'a>> {
    let target = resolve_one_target(tree, dialect, selector, command)?;
    Ok(tree.select_path(&target.path)?)
}

fn require_single_form(target: &SelectorTarget, command: &str) -> CliResult<()> {
    let count = target.form_count();
    if count > 1 {
        return Err(SelectorError::RangeUnsupported {
            command: command.to_owned(),
            count,
        }
        .into());
    }
    Ok(())
}

/// Runs one structural edit over every form the selector names.
///
/// Matches are applied **right to left**, and each application re-parses the
/// document it produced. That ordering is what makes `--all` safe without a
/// span-remapping pass: an edit never moves the text before it, so the spans
/// still to be visited are still correct. Each one is re-resolved by offset
/// and checked against the span it had, so an edit that *did* disturb a later
/// match — `slurp-forward` swallowing the next match, say — stops with a
/// refusal instead of rewriting the wrong form.
pub fn edit_target(
    args: EditTargetArgs,
    f: fn(&str, &SyntaxTree, Selection<'_>) -> SexprResult<String>,
) -> CliResult<()> {
    edit_target_in_dialect(args, move |source, tree, selection, _| {
        f(source, tree, selection)
    })
}

/// Runs one dialect-aware structural edit over every form the selector names.
pub fn edit_target_in_dialect(
    args: EditTargetArgs,
    f: impl Fn(&str, &SyntaxTree, Selection<'_>, Dialect) -> SexprResult<String>,
) -> CliResult<()> {
    edit_target_with(args, f, |_| Ok(()))
}

/// Applies independent, span-local edits in a batch when the input permits it.
pub fn edit_target_in_dialect_local(
    args: EditTargetArgs,
    f: impl Fn(&str, &SyntaxTree, Selection<'_>, Dialect) -> SexprResult<String>,
) -> CliResult<()> {
    edit_target_with_policy(args, f, |_| Ok(()), true)
}

/// [`edit_target`] with a hook that sees each selection before it is edited.
///
/// It exists for `edit kill --to-ring`: capturing what an edit removes must not
/// cost the command `--all`, the range refusal, or the shifted-match guard, and
/// resolving the selector a second time in the caller would cost all three —
/// and would read stdin twice.
///
/// The hook runs in reverse source order, the same order the edits are applied
/// in, because applying them forward would invalidate every span after the
/// first.
pub fn edit_target_with(
    args: EditTargetArgs,
    f: impl Fn(&str, &SyntaxTree, Selection<'_>, Dialect) -> SexprResult<String>,
    observe: impl FnMut(Selection<'_>) -> CliResult<()>,
) -> CliResult<()> {
    edit_target_with_policy(args, f, observe, false)
}

fn edit_target_with_policy(
    args: EditTargetArgs,
    f: impl Fn(&str, &SyntaxTree, Selection<'_>, Dialect) -> SexprResult<String>,
    mut observe: impl FnMut(Selection<'_>) -> CliResult<()>,
    local: bool,
) -> CliResult<()> {
    let target = args.target;
    let (input, dialect) = read_input_and_dialect(target.file, target.dialect)?;
    let tree = parse_document(&input, dialect)?;
    let targets = resolve_targets(&tree, dialect, &target.selector)?;
    for resolved in &targets {
        require_single_form(resolved, "this edit")?;
    }

    let mut spans = targets
        .iter()
        .map(|resolved| resolved.span)
        .collect::<Vec<_>>();
    spans.sort_by_key(ByteSpan::start);

    if local
        && spans.len() > 1
        && spans
            .windows(2)
            .all(|pair| pair[0].end() <= pair[1].start())
        && input
            .text
            .lines()
            .all(|line| !line.trim_end_matches('\r').ends_with([' ', '\t']))
        && spans
            .iter()
            .all(|span| !span.slice(&input.text).contains('\n'))
    {
        let mut edits = Vec::with_capacity(spans.len());
        let mut valid = true;
        for span in spans.iter().rev() {
            let selection = tree.select_at(span.start().get())?;
            if selection.span() != *span {
                valid = false;
                break;
            }
            let Ok(rewritten) = f(&input.text, &tree, selection, dialect) else {
                valid = false;
                break;
            };
            let prefix = span.start().get();
            let suffix = &input.text[span.end().get()..];
            if !rewritten.starts_with(&input.text[..prefix])
                || !rewritten.ends_with(suffix)
                || rewritten.len() < prefix + suffix.len()
            {
                valid = false;
                break;
            }
            let replacement = &rewritten[prefix..rewritten.len() - suffix.len()];
            if replacement.contains('\n') {
                valid = false;
                break;
            }
            edits.push((*span, replacement.to_owned()));
        }
        if valid {
            let (rewritten, _) =
                apply_disjoint_replacements_with_parse_count(&input.text, edits, dialect)?;
            return emit_document(&input, dialect, args.write, args.diff, rewritten);
        }
    }

    let mut current = input.text.clone();
    // The loop needs a tree of `current` on every pass, and used to parse one
    // even when a parse of exactly those bytes had just been made and dropped:
    // once above, to resolve the selector, and once per pass inside
    // `normalize_changed_line_trivia`, which parses the rewrite it is handed.
    // Carrying those forward halves the parses a many-match `--all` run does,
    // which is most of its cost. Each is a full parse of the whole document,
    // not an incremental one, so what changes here is how often the loop
    // parses -- never what it parses, or what it gets back.
    let mut parsed = Some(tree);
    for span in spans.into_iter().rev() {
        let tree = match parsed.take() {
            Some(tree) => tree,
            None => SyntaxTree::parse_with_dialect(&current, dialect)
                .map_err(|_| IoRefusal::RewriteDoesNotReparse)?,
        };
        debug_assert_eq!(
            tree.source(),
            current,
            "a carried-forward parse must belong to the document being edited"
        );
        let selection = tree.select_at(span.start().get())?;
        if selection.span() != span {
            return Err(ArgumentError::AllMatchShifted {
                start: span.start().get(),
            }
            .into());
        }
        observe(selection)?;
        let rewritten = f(&current, &tree, selection, dialect)?;
        let (normalized, reusable) =
            Edit::normalize_changed_line_trivia_reusing_parse(&current, rewritten, dialect)?;
        // An edit that rewrote the document to itself leaves the parse in hand
        // valid, and is the one case `normalize` reports nothing back from: it
        // returns before parsing at all when the rewrite matches its input.
        parsed = if normalized == current {
            Some(tree)
        } else {
            reusable
        };
        current = normalized;
    }

    emit_document(&input, dialect, args.write, args.diff, current)
}

/// Print the rewritten document to stdout, or with `write` persist it back to
/// the source file after confirming the result reparses with the input dialect.
/// With `diff`, stdout carries a unified diff instead of the whole document.
///
/// The rewrite always arrives with bare `\n` line endings — a whole-document
/// reformat has no other line ending to work from — so a CRLF-authored input
/// is restored to CRLF here, once, rather than in every command that produces
/// one. Without this, `format --diff` on a CRLF file would show every line as
/// changed, and `--write` would silently convert the file's line endings.
pub fn emit_document(
    input: &SourceInput,
    dialect: Dialect,
    write: bool,
    diff: bool,
    rewritten: String,
) -> CliResult<()> {
    let rewritten = restore_line_ending(&input.text, rewritten, dialect);
    if write {
        let path = require_output_file(input.file.as_ref())?.clone();
        let document = io::ValidatedDocument::new(rewritten, dialect)?;
        if diff {
            print!(
                "{}",
                crate::color::colorize_diff(
                    crate::color::Painter::stdout(),
                    &unified_diff(&path, &input.text, document.text())
                )
            );
        }
        return io::write_validated_document(path, document);
    }

    if diff {
        let path = input.file.clone().unwrap_or_else(|| PathBuf::from("stdin"));
        print!(
            "{}",
            crate::color::colorize_diff(
                crate::color::Painter::stdout(),
                &unified_diff(&path, &input.text, &rewritten)
            )
        );
        return Ok(());
    }

    print!("{rewritten}");
    Ok(())
}

pub fn prepare_expected_write(
    input: &SourceInput,
    dialect: Dialect,
    rewritten: String,
) -> CliResult<(PathBuf, String, ExpectedWriteTarget, Dialect)> {
    let path = require_output_file(input.file.as_ref())?.clone();
    let (current, expected) = read_text_file_with_expected_target(&path, MAX_SOURCE_INPUT_BYTES)?;
    if current != input.text {
        return Err(IoRefusal::TargetChangedSinceParsing {
            path: path.display().to_string(),
        }
        .into());
    }
    Ok((
        path,
        restore_line_ending(&input.text, rewritten, dialect),
        expected,
        dialect,
    ))
}

/// Re-applies `original`'s line ending to `rewritten` when `original` is
/// CRLF-dominant.
///
/// Normalizes any `\r\n` already in `rewritten` back to a bare `\n` first, so
/// this is safe to call on a rewrite that already preserved CRLF in an
/// untouched region (a targeted edit's output) as well as one that has none
/// at all (a whole-document reformat) — either way the result ends up with
/// exactly one line ending throughout, matching `original`.
///
/// Only newlines *outside* every atom are touched. A newline inside an atom is
/// not a line ending at all, it is program data — the `\n` in a multi-line
/// string literal, or the newline that *is* the character in Common Lisp's
/// `#\<newline>` — and a whole-document substitution turns it into `\r\n`,
/// silently changing what the program means. Atom text is copied verbatim from
/// the source by every rewrite, so a CRLF file's multi-line atoms already carry
/// `\r\n` and need nothing done to them; leaving them alone is both the safe
/// choice and the correct one.
///
/// A rewrite that no longer parses is returned untouched: the write path
/// refuses it a few lines below anyway, and guessing at line endings in text
/// whose structure is unknown is exactly how the data above gets corrupted.
fn restore_line_ending(original: &str, rewritten: String, dialect: Dialect) -> String {
    if !rewritten.contains('\n') || !prefers_crlf(original) {
        return rewritten;
    }
    let Ok(tree) = SyntaxTree::parse_with_dialect(&rewritten, dialect) else {
        return rewritten;
    };
    let mut atoms = Vec::new();
    collect_atom_spans(&tree.root_view(), &mut atoms);
    atoms.sort_by_key(ByteSpan::start);

    let mut restored = String::with_capacity(rewritten.len());
    let mut cursor = 0usize;
    for atom in atoms {
        let (start, end) = (atom.start().get(), atom.end().get());
        if start < cursor {
            continue;
        }
        push_crlf_line_endings(&mut restored, &rewritten[cursor..start]);
        restored.push_str(&rewritten[start..end]);
        cursor = end;
    }
    push_crlf_line_endings(&mut restored, &rewritten[cursor..]);
    restored
}

/// Collects every atom's content span (its text past any reader prefix), in
/// document order for a well-formed tree.
fn collect_atom_spans(view: &ExpressionView, spans: &mut Vec<ByteSpan>) {
    if view.kind == ExpressionKind::Atom {
        spans.push(view.content_span);
    }
    for child in &view.children {
        collect_atom_spans(child, spans);
    }
}

/// Appends `segment` with every line ending rewritten to `\r\n`, whichever of
/// the two it arrived as.
fn push_crlf_line_endings(out: &mut String, segment: &str) {
    let bytes = segment.as_bytes();
    let mut start = 0usize;
    for (index, &byte) in bytes.iter().enumerate() {
        if byte != b'\n' {
            continue;
        }
        let end = if index > 0 && bytes[index - 1] == b'\r' {
            index - 1
        } else {
            index
        };
        out.push_str(&segment[start..end]);
        out.push_str("\r\n");
        start = index + 1;
    }
    out.push_str(&segment[start..]);
}

/// Whether `text` uses `\r\n` line endings more often than a bare `\n`.
///
/// Strictly more, not merely as often: a file with no clear majority is left
/// exactly as the rewrite produced it rather than guessed at.
fn prefers_crlf(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut crlf = 0usize;
    let mut lone_lf = 0usize;
    for (index, &byte) in bytes.iter().enumerate() {
        if byte != b'\n' {
            continue;
        }
        if index > 0 && bytes[index - 1] == b'\r' {
            crlf += 1;
        } else {
            lone_lf += 1;
        }
    }
    crlf > lone_lf
}

pub fn resolve_target<'a>(
    tree: &'a SyntaxTree,
    path: Option<&Path>,
    at: Option<usize>,
) -> CliResult<Selection<'a>> {
    match (path, at) {
        (Some(path), None) => Ok(tree.select_path(path)?),
        (None, Some(offset)) => Ok(tree.select_at(offset)?),
        (None, None) => Err(ArgumentError::TargetRequired.into()),
        (Some(_), Some(_)) => Err(ArgumentError::TargetAmbiguous.into()),
    }
}

/// Resolves the dialect for one input, consulting its `#lang` line.
///
/// An explicit `--dialect` always wins and a recognised extension is trusted
/// over the contents; the directive only breaks ties. That matters for stdin
/// and for the `.scm`-named Racket files that turn up in mixed projects,
/// where reading Racket as R7RS Scheme applies the wrong reader to `#:keyword`
/// literals and the wrong rules to `struct`.
///
/// After all of that, `[dialect]` in the configuration gets its say — as a
/// fallback for what detection could not place, or, with `dialect.force`, as
/// an override. It is consulted last precisely so that an explicit flag and a
/// recognised extension both still win over a file nobody re-read today.
pub fn detect_dialect(input: &SourceInput, explicit: Option<DialectArg>) -> Dialect {
    let detected =
        Dialect::detect_in_source(input.file.as_deref(), explicit.map(Into::into), &input.text);
    if explicit.is_some() {
        return detected;
    }
    crate::runtime::current().resolve_dialect(detected)
}

pub fn require_output_file(file: Option<&PathBuf>) -> CliResult<&PathBuf> {
    file.ok_or_else(|| ArgumentError::WriteRequiresFile.into())
}

/// Expands file/directory arguments into a deduplicated list of files: a
/// directory is walked for Lisp sources via workspace discovery, a file is
/// kept as-is. Argument order is preserved and duplicates (by canonical
/// path) are dropped. When `dialect` is set, unknown-extension files under a
/// directory are included, since the caller will parse them with that
/// dialect regardless of extension.
///
/// The `[paths]` configuration applies here, and only to the directory branch:
/// a file named outright on the command line is always processed. Excluding a
/// path someone typed would be the tool second-guessing an explicit request,
/// which is a different thing from bounding a directory walk.
pub fn expand_input_files(
    inputs: &[PathBuf],
    dialect: Option<DialectArg>,
) -> CliResult<Vec<PathBuf>> {
    let mut expanded = Vec::new();
    let mut seen = BTreeSet::new();
    let runtime = crate::runtime::current();

    let limits = workspace_limits();
    for input in inputs {
        if input.is_dir() {
            let discovery = discover_workspace_files_with_limits(
                &WorkspaceDiscoveryOptions {
                    roots: vec![input.clone()],
                    include_unknown: dialect.is_some(),
                    include_hidden: runtime.include_hidden,
                    include_generated: runtime.include_generated,
                    max_depth: runtime.max_depth,
                    exclude: runtime.exclude_paths.clone(),
                    // These commands take explicit paths and have no input flags of
                    // their own, so `[paths]` in `paredit.toml` and the environment
                    // are the only places a caller can say "look at the generated
                    // files too". The environment narrows what the file allowed,
                    // which is the precedence every other setting follows.
                    ignore: runtime.ignore_options(IgnoreOptions::from_environment()),
                    ..WorkspaceDiscoveryOptions::default()
                },
                limits,
            )?;
            let files = discovery.into_files();
            crate::progress::discovered(files.len(), input);
            for discovered in files {
                push_unique_path(&mut expanded, &mut seen, discovered);
            }
        } else {
            push_unique_path(&mut expanded, &mut seen, input.clone());
        }
    }

    Ok(expanded)
}

/// One file `analyze_files` could not produce a result for, and why.
#[derive(Debug, Clone)]
pub struct FileFailure {
    pub file: PathBuf,
    /// The failure's message chain, flattened the way `anyhow`'s `{:#}`
    /// flattens it — the same rendering a top-level command failure gets.
    pub message: String,
}

/// The result of analyzing a list of files: what succeeded, and what did not.
///
/// Never itself an error. A file that fails to read or parse is data a
/// report can act on — "N of M files analyzed cleanly" — not a reason to
/// discard every other file's result, which is what returning
/// `anyhow::Result<Vec<T>>` used to do: one bad file among a thousand good
/// ones threw the whole run away and told the caller nothing about the other
/// 999. Both fields preserve the input order of the files they came from.
#[derive(Debug)]
pub struct FileAnalysis<T> {
    pub succeeded: Vec<T>,
    pub failed: Vec<FileFailure>,
}

impl<T> FileAnalysis<T> {
    /// Whether nothing could be analyzed at all.
    ///
    /// The one case a caller cannot report around: if every file failed,
    /// there is no partial result to show, and the run should fail loudly
    /// rather than print an empty report that looks like a clean one.
    #[must_use]
    pub fn is_total_failure(&self) -> bool {
        self.succeeded.is_empty() && !self.failed.is_empty()
    }
}

/// The error a run whose every file failed should return.
///
/// Beside [`analyze_files`] because it is the other half of the same
/// abstraction: a per-file failure is data, right up until there is no file
/// left that succeeded, and then it is the command's failure. Names the
/// first failure by input order, the same file a fully serial run would have
/// stopped on first.
#[must_use]
pub fn total_file_failure(failures: Vec<FileFailure>) -> crate::error::FeatureRefusal {
    let first = failures
        .into_iter()
        .next()
        .expect("total failure has at least one failure");
    crate::error::FeatureRefusal::message(
        crate::diagnosis::ErrorCode::InputUnparsable,
        format!(
            "failed to analyze {}: {}",
            first.file.display(),
            first.message
        ),
    )
}

/// Notes on stderr the files [`analyze_files`] could not produce a result for,
/// without failing the command over them.
///
/// The files that *did* succeed still have a report worth producing — but a
/// report that quietly covers 1450 of 1453 files is a report that reads as
/// covering all of them. The note is on stderr because it is an aside about
/// the run rather than part of the report body, so a consumer piping stdout
/// through `jq` still gets clean JSON and a human still sees the warning.
pub fn note_partial_file_failures(failures: &[FileFailure]) {
    if failures.is_empty() {
        return;
    }
    eprintln!(
        "warning: {} of the requested files could not be analyzed and are excluded from this report:",
        failures.len()
    );
    for failure in failures {
        eprintln!("  {}: {}", failure.file.display(), failure.message);
    }
}

/// Reads, parses, and analyzes a list of files, using every available core.
///
/// The shape every multi-file report in this tool has is
/// "read, parse, analyze, collect" per file, with no dependency between files.
/// That is embarrassingly parallel and was entirely serial; on a large tree
/// the parse alone dominates, and it was being done on one core.
///
/// Three properties make this safe to substitute for the loop it replaces:
///
/// - **Order is preserved.** Results come back in input order regardless of
///   which thread finished first, so the report's bytes do not depend on
///   scheduling. Since [`claim_order_by_descending_size`] means the workers do
///   not even *start* the files in input order, that is now an explicit
///   reassembly rather than a happy accident of the partitioning: each result
///   travels back paired with the index of the file it came from and is placed
///   in that slot, and nothing is ever appended as it arrives. That is the
///   same-input-same-output contract. [`FileAnalysis::succeeded`] and
///   [`FileAnalysis::failed`] each keep that ordering independently.
/// - **Every failure is kept, not only the first.** A run over ten files
///   where files 2 and 7 both fail reports both, every time — not whichever
///   thread lost the race, and not only the earliest by input order.
/// - **One worker is the serial path.** With `--jobs 1`, or a list short
///   enough not to be worth a thread, no thread is spawned at all — and no
///   file is stat'd to schedule it either. A caller debugging a panic gets the
///   original stack.
///
/// `std::thread::scope` rather than a work-stealing pool: the work is a flat
/// map over a known list, and a scoped spawn needs no dependency, no runtime,
/// and no `'static` bound on the closure.
/// The closure names its own error type rather than returning `CliResult`: an
/// analysis is free to fail for reasons the I/O layer has no vocabulary for,
/// and each feature has its own. The only thing this needs of `E` is that it
/// can absorb the read failure this function itself produces, and that it can
/// be rendered — the failures are turned into [`FileFailure`] messages here
/// and never escape.
pub fn analyze_files<T, E, F>(
    files: &[PathBuf],
    dialect: Option<DialectArg>,
    analyze: F,
) -> FileAnalysis<T>
where
    T: Send,
    E: std::error::Error + From<CliError> + Send,
    F: Fn(&FsPath, Dialect, &SyntaxTree, &SourceInput) -> Result<T, E> + Sync,
{
    let results = analyze_files_ordered(files, dialect, analyze);

    let mut analysis = FileAnalysis {
        succeeded: Vec::with_capacity(results.len()),
        failed: Vec::new(),
    };
    for (file, result) in files.iter().zip(results) {
        match result {
            Ok(value) => analysis.succeeded.push(value),
            Err(error) => analysis.failed.push(FileFailure {
                file: file.clone(),
                message: crate::error::error_chain(&error),
            }),
        }
    }
    analysis
}

/// Analyzes files in parallel and preserves each typed result in input order.
pub fn analyze_files_ordered<T, E, F>(
    files: &[PathBuf],
    dialect: Option<DialectArg>,
    analyze: F,
) -> Vec<Result<T, E>>
where
    T: Send,
    E: From<CliError> + Send,
    F: Fn(&FsPath, Dialect, &SyntaxTree, &SourceInput) -> Result<T, E> + Sync,
{
    analyze_file_paths_ordered(files, |file| analyze_one(file, dialect, &analyze))
}

pub fn analyze_files_ordered_bounded<T, E, F>(
    files: &[PathBuf],
    dialect: Option<DialectArg>,
    analyze: F,
) -> Vec<Result<T, E>>
where
    T: Send,
    E: From<CliError> + Send,
    F: Fn(&FsPath, Dialect, &SyntaxTree, &SourceInput) -> Result<T, E> + Sync,
{
    let workers = bounded_worker_count();
    analyze_file_paths_with_workers(files, |file| analyze_one(file, dialect, &analyze), workers)
}

pub fn analyze_files_lazy<T, E, F>(
    files: &[PathBuf],
    dialect: Option<DialectArg>,
    analyze: F,
) -> FileAnalysis<T>
where
    T: Send,
    E: std::error::Error + From<CliError> + Send,
    F: Fn(&FsPath, Dialect, &SourceInput) -> Result<T, E> + Sync,
{
    let results = analyze_file_paths_with_workers(
        files,
        |file| {
            check_deadline_for_read(Some(file))?;
            let (input, resolved) = read_input_and_dialect(Some(file.to_path_buf()), dialect)?;
            analyze(file, resolved, &input)
        },
        bounded_worker_count(),
    );
    let mut analysis = FileAnalysis {
        succeeded: Vec::with_capacity(results.len()),
        failed: Vec::new(),
    };
    for (file, result) in files.iter().zip(results) {
        match result {
            Ok(value) => analysis.succeeded.push(value),
            Err(error) => analysis.failed.push(FileFailure {
                file: file.clone(),
                message: crate::error::error_chain(&error),
            }),
        }
    }
    analysis
}

fn analyze_file_paths_ordered<T, E, F>(files: &[PathBuf], analyze: F) -> Vec<Result<T, E>>
where
    T: Send,
    E: Send,
    F: Fn(&FsPath) -> Result<T, E> + Sync,
{
    analyze_file_paths_with_workers(files, analyze, worker_count(files.len()))
}

fn analyze_file_paths_with_workers<T, E, F>(
    files: &[PathBuf],
    analyze: F,
    workers: NonZeroUsize,
) -> Vec<Result<T, E>>
where
    T: Send,
    E: Send,
    F: Fn(&FsPath) -> Result<T, E> + Sync,
{
    if workers.get() == 1 {
        files.iter().map(|file| analyze(file)).collect()
    } else {
        analyze_in_parallel(files, &analyze, workers)
    }
}

fn bounded_worker_count() -> NonZeroUsize {
    paredit_core_safety::limits::effective_jobs_or_available()
        .min(paredit_core_safety::limits::available_parallelism())
}

/// Runs `analyze` over every file on `workers` threads, largest file first.
///
/// Files are claimed one at a time from a shared cursor rather than handed out
/// in contiguous chunks before any work starts. Static chunking divides the
/// work by file *count*, which is only a proxy for the work when the files are
/// a similar size, and the distribution a real tree has is not that: one
/// generated 4 MB file among a thousand 2 KB ones handed a single worker
/// essentially the whole run while the rest returned instantly and stayed
/// idle. A cursor cannot leave a worker idle while a file remains unclaimed,
/// whatever the distribution — and it needs no estimate of how long any
/// individual file will take, only that some file is left.
///
/// The cursor walks [`claim_order_by_descending_size`] rather than the input
/// order, because claim order still decides the tail: a queue that reaches the
/// largest file last spends the end of the run with one worker on it and every
/// other worker finished. Largest-first is the greedy
/// longest-processing-time-first rule, and it bounds the tail at the cost of
/// one `stat` per file — against a read and a parse of that same file
/// moments later.
///
/// The only shared mutable state is the cursor, touched once per file with a
/// relaxed `fetch_add`; `Relaxed` suffices because the counter guards nothing
/// but itself, and every result crosses to this thread through the join rather
/// than through memory the workers share. Each worker accumulates its own
/// `(index, result)` pairs, so no lock is held across an analysis and no two
/// workers ever address the same slot.
///
/// **Ordering.** A worker's pairs come back in the order it happened to claim
/// them, which is neither input order nor the same twice. Input order is
/// restored by the indexed placement below — `slots[index] = Some(result)` —
/// and by nothing else. Appending here instead would make the report depend on
/// which worker won a race.
fn analyze_in_parallel<T, E, F>(
    files: &[PathBuf],
    analyze: &F,
    workers: NonZeroUsize,
) -> Vec<Result<T, E>>
where
    T: Send,
    E: Send,
    F: Fn(&FsPath) -> Result<T, E> + Sync,
{
    use std::sync::atomic::{AtomicUsize, Ordering};

    let claim_order = claim_order_by_descending_size(files);
    let cursor = AtomicUsize::new(0);
    let claim_order = &claim_order;
    let cursor = &cursor;
    let expected_per_worker = files.len().div_ceil(workers.get());

    let claimed: Vec<Vec<(usize, Result<T, E>)>> = std::thread::scope(|scope| {
        let handles = (0..workers.get())
            .map(|_| {
                scope.spawn(move || {
                    // Dynamic scheduling deliberately makes the exact share
                    // unknowable. The even-share lower estimate reserves no
                    // more than one spare slot per worker while avoiding the
                    // allocator growth path for the common balanced case.
                    let mut mine = Vec::with_capacity(expected_per_worker);
                    loop {
                        let position = cursor.fetch_add(1, Ordering::Relaxed);
                        let Some(&index) = claim_order.get(position) else {
                            break;
                        };
                        mine.push((index, analyze(&files[index])));
                    }
                    mine
                })
            })
            .collect::<Vec<_>>();

        let mut claimed = Vec::with_capacity(workers.get());
        for handle in handles {
            match handle.join() {
                Ok(mine) => claimed.push(mine),
                // Rather than `expect`, which would render the payload as
                // `Any { .. }`: a worker panic reaches the caller carrying its
                // original payload and message. `thread::scope` used to
                // propagate it too, but replaced the payload with a generic
                // "a scoped thread panicked", so this is strictly more
                // informative than what it replaced.
                Err(payload) => std::panic::resume_unwind(payload),
            }
        }
        claimed
    });

    let mut slots: Vec<Option<Result<T, E>>> = files.iter().map(|_| None).collect();
    for mine in claimed {
        for (index, result) in mine {
            slots[index] = Some(result);
        }
    }
    slots
        .into_iter()
        .map(|slot| slot.expect("every index is claimed exactly once"))
        .collect()
}

/// The order the workers claim `files` in: largest first.
///
/// A permutation of the indices into `files`, not a reordering of the list
/// itself. The index is what puts each result back where it belongs, so it has
/// to survive the scheduling decision rather than be consumed by it.
///
/// A file whose size cannot be read sorts as empty. Guessing high would put a
/// path that may not even exist at the head of the queue; sorting it last
/// costs nothing, because whatever is wrong with it surfaces as that file's own
/// read failure a moment later either way.
fn claim_order_by_descending_size(files: &[PathBuf]) -> Vec<usize> {
    let sizes = files
        .iter()
        .map(|file| std::fs::metadata(file).map_or(0, |metadata| metadata.len()))
        .collect::<Vec<_>>();
    let mut order = (0..files.len()).collect::<Vec<_>>();
    // The index is the tie-breaker, so equal-sized files are claimed in input
    // order without stable sort's auxiliary allocation. The report does not
    // depend on the schedule, but a schedule that moves between runs of the
    // same tree makes a wall-clock measurement of it unreadable.
    order.sort_unstable_by_key(|&index| (std::cmp::Reverse(sizes[index]), index));
    order
}

fn analyze_one<T, E, F>(file: &FsPath, dialect: Option<DialectArg>, analyze: &F) -> Result<T, E>
where
    E: From<CliError>,
    F: Fn(&FsPath, Dialect, &SyntaxTree, &SourceInput) -> Result<T, E>,
{
    let (input, resolved, tree) = read_input_dialect_and_tree(Some(file.to_path_buf()), dialect)?;
    analyze(file, resolved, &tree, &input)
}

/// How many workers to use for `count` files.
///
/// A thread costs more than parsing a handful of small files, so a short list
/// stays serial. `--jobs` is the caller's override and 0 means "as many as the
/// machine has".
fn worker_count(count: usize) -> NonZeroUsize {
    const PARALLEL_THRESHOLD: usize = 8;

    if count < PARALLEL_THRESHOLD {
        return NonZeroUsize::MIN;
    }
    NonZeroUsize::new(
        paredit_core_safety::limits::effective_jobs_or_available()
            .get()
            .min(count),
    )
    .expect("parallel threshold makes the worker count non-zero")
}

/// Restates this invocation's bounds in the traversal's own vocabulary.
///
/// The two types are separate on purpose: `ResourceLimits` is what a caller
/// asked for and `WorkspaceLimits` is what a traversal enforces, and the
/// traversal has no business knowing that a command line exists. This is the
/// one place they meet.
#[must_use]
pub fn workspace_limits() -> WorkspaceLimits {
    let limits = paredit_core_safety::limits::effective();
    WorkspaceLimits {
        max_roots: limits.max_roots,
        max_entries: limits.max_entries,
        max_files: limits.max_files,
        max_file_bytes: limits.max_file_bytes,
        max_total_bytes: limits.max_total_bytes,
    }
}

fn push_unique_path(expanded: &mut Vec<PathBuf>, seen: &mut BTreeSet<PathBuf>, path: PathBuf) {
    let canonical = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
    if seen.insert(canonical) {
        expanded.push(path);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Condvar, Mutex};

    use super::{
        CliError, CliResult, Dialect, PathBuf, analyze_files, bounded_worker_count,
        claim_order_by_descending_size, prefers_crlf, require_output_file, restore_line_ending,
        terminal_safe, terminal_safe_error_chain, worker_count,
    };

    #[test]
    fn bounded_workers_never_exceed_available_parallelism() {
        let available = paredit_core_safety::limits::available_parallelism();
        let configured = paredit_core_safety::limits::effective_jobs_or_available();
        assert_eq!(bounded_worker_count(), configured.min(available));
    }

    fn restore(original: &str, rewritten: &str) -> String {
        restore_line_ending(original, rewritten.to_owned(), Dialect::CommonLisp)
    }

    #[test]
    fn package_context_preserves_qualified_declaration_designators() {
        for input in [
            "(in-package :app)",
            "(CL:IN-PACKAGE #:app)",
            "(common-lisp:in-package \"App\")",
            "(in-package |App|)",
        ] {
            let tree = paredit_core_syntax::sexpr::SyntaxTree::parse_with_dialect(
                input,
                Dialect::CommonLisp,
            )
            .expect("parse declaration");
            let root = tree.root_view();
            let expected = super::atom_child(&root.children[0], 1);
            assert_eq!(
                super::package_context_before_top_level(&tree, Dialect::CommonLisp, 1)
                    .expect("package context")
                    .as_deref(),
                expected,
                "{input}",
            );
        }
    }

    #[test]
    fn package_context_ignores_quoted_forms_and_nonstandard_operators() {
        for ignored in [
            "'(in-package :other)",
            "`(in-package :other)",
            "('in-package :other)",
            "(app:in-package :other)",
        ] {
            let input = format!("(in-package :app) {ignored}");
            let tree = paredit_core_syntax::sexpr::SyntaxTree::parse_with_dialect(
                &input,
                Dialect::CommonLisp,
            )
            .expect("parse forms");
            assert_eq!(
                super::package_context_before_top_level(&tree, Dialect::CommonLisp, 2)
                    .expect("package context")
                    .as_deref(),
                Some(":app"),
                "{input}",
            );
        }
    }

    #[test]
    fn package_context_refuses_invalid_declarations_instead_of_reusing_an_old_package() {
        for invalid in [
            "(in-package)",
            "(in-package (find-package :other))",
            "(in-package 'other)",
            "(in-package :other :extra)",
        ] {
            let input = format!("(in-package :app) {invalid}");
            let tree = paredit_core_syntax::sexpr::SyntaxTree::parse_with_dialect(
                &input,
                Dialect::CommonLisp,
            )
            .expect("parse forms");
            assert!(
                super::package_context_before_top_level(&tree, Dialect::CommonLisp, 2).is_err(),
                "{input}",
            );
        }
    }

    static TEST_FILE_COUNTER: AtomicU64 = AtomicU64::new(0);

    /// A file under a fresh temp directory, so parallel test binaries never
    /// collide.
    fn test_file(name: &str, content: &str) -> PathBuf {
        let directory = std::env::temp_dir().join(format!(
            "paredit-cli-shared-{name}-{}-{}",
            std::process::id(),
            TEST_FILE_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&directory).expect("create test directory");
        let path = directory.join(format!("{name}.lisp"));
        std::fs::write(&path, content).expect("write test file");
        path
    }

    #[test]
    fn analyze_files_partitions_successes_and_failures_by_input_order() {
        let files = vec![
            test_file("a", "(defun a () 1)"),
            test_file("b", "(defun b (\n"), // unclosed: fails
            test_file("c", "(defun c () 3)"),
        ];

        let analysis = analyze_files(&files, None, |file, _dialect, _tree, _input| {
            CliResult::Ok(file.file_stem().unwrap().to_string_lossy().into_owned())
        });

        assert!(!analysis.is_total_failure());
        assert_eq!(analysis.succeeded, vec!["a".to_owned(), "c".to_owned()]);
        assert_eq!(analysis.failed.len(), 1);
        assert_eq!(analysis.failed[0].file, files[1]);
        assert!(
            analysis.failed[0].message.contains("unclosed list"),
            "{}",
            analysis.failed[0].message
        );
    }

    #[test]
    fn analyze_files_reports_every_failure_not_only_the_first() {
        let files = vec![
            test_file("first-broken", "(defun a (\n"),
            test_file("clean", "(defun b () 2)"),
            test_file("second-broken", "(defun c (\n"),
        ];

        let analysis = analyze_files(&files, None, |_file, _dialect, _tree, _input| {
            CliResult::Ok(())
        });

        assert_eq!(analysis.succeeded, vec![()]);
        assert_eq!(analysis.failed.len(), 2);
        assert_eq!(analysis.failed[0].file, files[0]);
        assert_eq!(analysis.failed[1].file, files[2]);
    }

    #[test]
    fn analyze_files_is_a_total_failure_only_when_nothing_succeeded() {
        let all_broken = vec![
            test_file("total-a", "(defun a (\n"),
            test_file("total-b", "(defun b (\n"),
        ];
        let analysis = analyze_files(&all_broken, None, |_file, _dialect, _tree, _input| {
            CliResult::Ok(())
        });
        assert!(analysis.is_total_failure());

        let all_clean = vec![test_file("clean-only", "(defun a () 1)")];
        let analysis = analyze_files(&all_clean, None, |_file, _dialect, _tree, _input| {
            CliResult::Ok(())
        });
        assert!(!analysis.is_total_failure());

        let empty: Vec<PathBuf> = Vec::new();
        let analysis = analyze_files(&empty, None, |_file, _dialect, _tree, _input| {
            CliResult::Ok(())
        });
        assert!(!analysis.is_total_failure());
    }

    /// The same partitioning holds on the parallel path — the worker
    /// threshold is small enough to exercise from a unit test without a
    /// slow fixture.
    #[test]
    fn analyze_files_partitions_correctly_on_the_parallel_path() {
        let files: Vec<PathBuf> = (0..10)
            .map(|index| {
                if index == 4 {
                    test_file(&format!("parallel-broken-{index}"), "(defun f (\n")
                } else {
                    test_file(&format!("parallel-ok-{index}"), "(defun f () 1)")
                }
            })
            .collect();

        let analysis = analyze_files(&files, None, |_file, _dialect, _tree, _input| {
            CliResult::Ok(())
        });

        assert_eq!(analysis.succeeded.len(), 9);
        assert_eq!(analysis.failed.len(), 1);
        assert_eq!(analysis.failed[0].file, files[4]);
    }

    /// A file list in which the file at `heavy` is a hundred times the size of
    /// every other, the distribution static count-based chunking handles worst.
    fn size_skewed_files(label: &str, count: usize, heavy: usize) -> Vec<PathBuf> {
        (0..count)
            .map(|index| {
                let forms = if index == heavy { 100 } else { 1 };
                let source = (0..forms)
                    .map(|form| format!("(defun f{index}-{form} (x)\n  (g x))\n"))
                    .collect::<String>();
                test_file(&format!("{label}-{index:02}"), &source)
            })
            .collect()
    }

    /// A rendezvous the analyses use to pin down which file finishes last.
    ///
    /// Completion order is otherwise a race, and a race that usually comes out
    /// in input order is exactly the race that lets an append-on-arrival
    /// collector pass. Forcing the order makes the assertion mean something on
    /// every run rather than on an unlucky one.
    struct Gate {
        arrived: Mutex<usize>,
        changed: Condvar,
    }

    impl Gate {
        fn new() -> Self {
            Self {
                arrived: Mutex::new(0),
                changed: Condvar::new(),
            }
        }

        fn arrive(&self) {
            *self.arrived.lock().expect("gate") += 1;
            self.changed.notify_all();
        }

        /// Blocks until `count` analyses have arrived, or thirty seconds pass.
        ///
        /// The timeout is a hang guard, not a deadline: a test that never
        /// returns reports nothing at all, where one that gives up still gets
        /// to make its assertion.
        fn wait_for(&self, count: usize) {
            let mut arrived = self.arrived.lock().expect("gate");
            while *arrived < count {
                let (guard, timeout) = self
                    .changed
                    .wait_timeout(arrived, std::time::Duration::from_secs(30))
                    .expect("gate");
                arrived = guard;
                if timeout.timed_out() {
                    break;
                }
            }
        }
    }

    /// The scheduler claims the biggest file first, so the run does not end
    /// with every worker but one waiting on it.
    #[test]
    fn the_claim_order_is_the_largest_file_first() {
        let files = size_skewed_files("claim-order", 4, 2);

        assert_eq!(claim_order_by_descending_size(&files), vec![2, 0, 1, 3]);
    }

    /// A path that cannot be stat'd sorts last rather than first: it may not be
    /// a file at all, and its read failure is a moment away regardless.
    #[test]
    fn an_unstattable_path_is_claimed_last() {
        let mut files = size_skewed_files("claim-order-missing", 2, 0);
        files.push(PathBuf::from(
            "/nonexistent/paredit/claim-order/missing.lisp",
        ));

        assert_eq!(claim_order_by_descending_size(&files), vec![0, 1, 2]);
    }

    /// The report is in input order even when the file that belongs *first* in
    /// it is provably the last one analysed.
    ///
    /// The first file is the huge one, so largest-first claims it before
    /// anything else and its worker is the one still running at the end — and
    /// the gate makes that certain rather than likely. A collector that pushed
    /// each result as its thread returned would move file 00 to the end of the
    /// report; the indexed reassembly in `analyze_in_parallel` cannot.
    #[test]
    fn the_largest_file_finishing_last_does_not_move_it_down_the_report() {
        const COUNT: usize = 24;
        let files = size_skewed_files("skew-heavy-first", COUNT, 0);
        // With one worker nothing else runs to open the gate, so the serial
        // path waits on itself.
        let parallel = worker_count(files.len()).get() > 1;
        let gate = Gate::new();
        let completion = Mutex::new(Vec::new());

        let analysis = analyze_files(&files, None, |file, _dialect, _tree, _input| {
            let index = files.iter().position(|f| f == file).expect("known file");
            if parallel && index == 0 {
                gate.wait_for(COUNT - 1);
            }
            completion.lock().expect("completion").push(index);
            // Arrives only after recording, so the count reaching COUNT - 1
            // means every other completion is already in the list rather than
            // merely about to be.
            if parallel && index != 0 {
                gate.arrive();
            }
            CliResult::Ok(index)
        });

        assert!(analysis.failed.is_empty(), "{:?}", analysis.failed);
        assert_eq!(analysis.succeeded, (0..COUNT).collect::<Vec<_>>());
        if parallel {
            assert_eq!(
                completion.lock().expect("completion").last(),
                Some(&0),
                "the gate did not make the first file finish last, so the \
                 assertion above proved nothing"
            );
        }
    }

    /// The mirror: the report is in input order even when the file that belongs
    /// *last* in it is the first one analysed.
    ///
    /// The huge file is at the end of the input, and largest-first claims it
    /// before any of the small ones — so here the fast workers are the ones
    /// that finish late, and an append-on-arrival collector would hoist file 23
    /// to the top of the report instead of dropping it to the bottom.
    #[test]
    fn the_largest_file_finishing_first_does_not_move_it_up_the_report() {
        const COUNT: usize = 24;
        let files = size_skewed_files("skew-heavy-last", COUNT, COUNT - 1);
        let parallel = worker_count(files.len()).get() > 1;
        let gate = Gate::new();
        let completion = Mutex::new(Vec::new());

        let analysis = analyze_files(&files, None, |file, _dialect, _tree, _input| {
            let index = files.iter().position(|f| f == file).expect("known file");
            // Safe from deadlock however many workers there are: the huge file
            // is at claim position 0, so it is always in flight in the first
            // round and never queued behind a waiter.
            if parallel && index != COUNT - 1 {
                gate.wait_for(1);
            }
            completion.lock().expect("completion").push(index);
            if parallel && index == COUNT - 1 {
                gate.arrive();
            }
            CliResult::Ok(index)
        });

        assert!(analysis.failed.is_empty(), "{:?}", analysis.failed);
        assert_eq!(analysis.succeeded, (0..COUNT).collect::<Vec<_>>());
        if parallel {
            assert_eq!(
                completion.lock().expect("completion").first(),
                Some(&(COUNT - 1)),
                "the gate did not make the last file finish first, so the \
                 assertion above proved nothing"
            );
        }
    }

    /// Failures keep input order under a skewed schedule too. They are
    /// collected in a second pass over the reassembled results rather than as
    /// they occur, so a broken file claimed early cannot outrun a broken file
    /// that precedes it in the input.
    #[test]
    fn failures_stay_in_input_order_when_the_schedule_is_size_ordered() {
        const COUNT: usize = 24;
        let files = size_skewed_files("skew-failures", COUNT, 3);
        // The tiny broken file precedes the big one in the input and follows it
        // in the claim order, so the order they must be reported in is neither
        // the order they are started in nor the order they finish in.
        std::fs::write(&files[1], "(defun broken (\n").expect("write test file");
        std::fs::write(
            &files[20],
            format!(
                "{}(defun also-broken (\n",
                "(defun pad (x)\n  (g x))\n".repeat(200)
            ),
        )
        .expect("write test file");

        let analysis = analyze_files(&files, None, |_file, _dialect, _tree, _input| {
            CliResult::Ok(())
        });

        assert_eq!(analysis.succeeded.len(), COUNT - 2);
        let failed = analysis
            .failed
            .iter()
            .map(|failure| failure.file.clone())
            .collect::<Vec<_>>();
        assert_eq!(failed, vec![files[1].clone(), files[20].clone()]);
    }

    #[test]
    fn require_output_file_rejects_missing_file() {
        let error = require_output_file(None).unwrap_err();
        assert_eq!(error.to_string(), "--write requires --file");
    }

    #[test]
    fn a_crlf_majority_is_detected_even_with_one_stray_lf() {
        assert!(prefers_crlf("(a)\r\n(b)\r\n(c)\n"));
    }

    #[test]
    fn a_pure_lf_document_does_not_prefer_crlf() {
        assert!(!prefers_crlf("(a)\n(b)\n"));
    }

    #[test]
    fn a_tie_does_not_prefer_crlf() {
        assert!(!prefers_crlf("(a)\r\n(b)\n"));
    }

    #[test]
    fn a_single_line_document_has_no_preference() {
        assert!(!prefers_crlf("(a)"));
    }

    #[test]
    fn restore_line_ending_converts_a_bare_lf_rewrite_back_to_crlf() {
        assert_eq!(restore("(a)\r\n(b)\r\n", "(a)\n(b)\n"), "(a)\r\n(b)\r\n");
    }

    #[test]
    fn restore_line_ending_does_not_double_convert_an_already_crlf_rewrite() {
        // A targeted edit's rewrite can already carry CRLF in an untouched
        // region; restore_line_ending must not turn that into `\r\r\n`.
        assert_eq!(
            restore("(a)\r\n(b)\r\n", "(a)\r\n(new)\n"),
            "(a)\r\n(new)\r\n"
        );
    }

    #[test]
    fn restore_line_ending_leaves_an_lf_document_untouched() {
        let rewritten = "(a)\n(c)\n";
        assert_eq!(restore("(a)\n(b)\n", rewritten), rewritten);
    }

    #[test]
    fn restore_line_ending_leaves_a_newline_inside_a_string_literal_alone() {
        // The `\n` between `one` and `two` is the string's own content, not a
        // line ending: turning it into `\r\n` changes the value the program
        // computes. Only the two real line endings may be converted.
        let original = "(defun f ()\r\n  \"line one\nline two\")\r\n";
        assert_eq!(
            restore(original, "(defun f ()\n  \"line one\nline two\")\n"),
            "(defun f ()\r\n  \"line one\nline two\")\r\n"
        );
    }

    #[test]
    fn restore_line_ending_leaves_a_newline_character_literal_alone() {
        // `#\` followed by a newline byte *is* the newline character in Common
        // Lisp; rewriting it to `\r\n` makes it the return character instead.
        let original = "(list #\\\n 1)\r\n(b)\r\n";
        assert_eq!(
            restore(original, "(list #\\\n 1)\n(b)\n"),
            "(list #\\\n 1)\r\n(b)\r\n"
        );
    }

    #[test]
    fn restore_line_ending_returns_an_unparseable_rewrite_untouched() {
        let rewritten = "(a\n";
        assert_eq!(restore("(a)\r\n(b)\r\n", rewritten), rewritten);
    }

    #[test]
    fn terminal_safe_escapes_record_and_display_controls() {
        let value = "safe\0\n\r\t\u{1b}\u{7f}\u{85}\u{61c}\u{200e}\u{200f}\u{2028}\u{202e}\u{2066}\u{2069}終";

        assert_eq!(
            terminal_safe(value).to_string(),
            "safe\\u{0}\\u{a}\\u{d}\\u{9}\\u{1b}\\u{7f}\\u{85}\\u{61c}\\u{200e}\\u{200f}\\u{2028}\\u{202e}\\u{2066}\\u{2069}終"
        );
    }

    #[test]
    fn terminal_safe_error_chain_escapes_each_context_as_one_value() {
        // A two-level typed chain, standing in for what
        // `anyhow!("leaf").context("context")` used to build here: the point
        // of the test is that each link is escaped as its own value and the
        // `": "` joiner survives, not which library produced the nesting.
        let error = CliError::Io {
            context: "context\t\u{1b}".to_owned(),
            source: std::io::Error::other("leaf\n\u{202e}"),
        };

        assert_eq!(
            terminal_safe_error_chain(&error).to_string(),
            "context\\u{9}\\u{1b}: leaf\\u{a}\\u{202e}"
        );
    }
}
