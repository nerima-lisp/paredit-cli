use serde_json::{Map, Value, json};

use paredit_core_lint_engine::policy::RuleDialectScope;
use paredit_core_lint_engine::rule::LintRule;
use paredit_core_syntax::dialect::{Dialect, SemanticOperation};
use paredit_feature_emacs_lisp::file_report::domain::supports_emacs_lisp_file_report_dialect;
use paredit_feature_inline::inline_function::domain::supports_inline_function_dialect;
use paredit_feature_inline::inline_let::domain::supports_inline_let_dialect;
use paredit_feature_lint_repl_debug::leftover_print_debug::domain::heads_for as leftover_print_debug_heads_for;
use paredit_feature_rename::rename::domain::supports_rename_at_dialect;

pub(super) const DIALECTS: [&str; 10] = [
    "common-lisp",
    "emacs-lisp",
    "lfe",
    "scheme",
    "racket",
    "clojure",
    "hy",
    "carp",
    "janet",
    "fennel",
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum CommandCategory {
    Introspection,
    Format,
    Structural,
    Semantic,
}

impl CommandCategory {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Introspection => "introspection",
            Self::Format => "format",
            Self::Structural => "structural",
            Self::Semantic => "semantic",
        }
    }
}

/// What a command needs from a dialect before its analysis means anything.
///
/// Every command in this tool parses the same balanced-parens tree, so the
/// interesting question is not whether it runs — nearly all of them exit zero
/// for every dialect — but whether it knows anything about the dialect it was
/// pointed at. A lint rule written against Common Lisp operators runs happily
/// over a Fennel file and reports nothing, which reads like a clean bill of
/// health and is not one.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CapabilityTier {
    /// Needs only the balanced-parens tree. Structural edits and formatting
    /// are complete for every dialect this build parses.
    Syntax,
    /// Needs the dialect's lexical scope and definition shapes.
    Scope,
    /// Needs the shared Common Lisp and Emacs Lisp form vocabulary. These
    /// commands carry an explicit `supports only Common Lisp and Emacs Lisp`
    /// gate rather than failing on the shape of the form.
    CommonLispFamily,
    /// Needs the Common Lisp operator, package and system model. This is where
    /// the lint rules and the package and CLOS reports live.
    CommonLispSemantics,
}

impl CapabilityTier {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Syntax => "syntax",
            Self::Scope => "scope",
            Self::CommonLispFamily => "common-lisp-family",
            Self::CommonLispSemantics => "common-lisp-semantics",
        }
    }

    /// Resolves this tier against a dialect using the predicates the runtime
    /// itself consults, so the matrix cannot drift from the behaviour.
    ///
    /// The category decides how an unmet tier presents itself. A refactor
    /// refuses outright — `convert-labels-to-flet` answers "supports only
    /// Common Lisp" and exits non-zero. A report does not: it exits zero and
    /// emits an empty finding list, which is why that case is `silent` rather
    /// than `unsupported`.
    fn status(self, dialect: Dialect, category: CommandCategory) -> SupportStatus {
        let satisfied = match self {
            Self::Syntax => dialect != Dialect::Unknown,
            Self::Scope => dialect.supports_semantic_operation(SemanticOperation::RenameBinding),
            Self::CommonLispFamily => {
                matches!(dialect, Dialect::CommonLisp | Dialect::EmacsLisp)
            }
            Self::CommonLispSemantics => dialect == Dialect::CommonLisp,
        };
        resolve_support_status(satisfied, category)
    }
}

/// Turns "does this dialect satisfy what the command needs" into the status
/// vocabulary, given how the command's category presents an unmet need.
///
/// Shared between [`CapabilityTier::status`] and the semantic-layer
/// predicates below so the two mechanisms cannot disagree about how a
/// refactor's outright refusal differs from a report's silence.
const fn resolve_support_status(satisfied: bool, category: CommandCategory) -> SupportStatus {
    if satisfied {
        SupportStatus::Supported
    } else if matches!(category, CommandCategory::Introspection) {
        SupportStatus::Silent
    } else {
        SupportStatus::Unsupported
    }
}

/// The semantic layers the `CommonLispSemantics` tier's introspection
/// commands are actually built from.
///
/// Before this enum existed, all six of these commands resolved dialect
/// support through the single `CommonLispSemantics` bucket, which could only
/// ever say "Common Lisp or nothing" — there was no way for, say, the typing
/// layer to support Emacs Lisp while narrowing stayed Common-Lisp-only. Each
/// layer now owns its own predicate in [`SemanticLayer::supports`], so a
/// change to one dialect's support for one layer (widening
/// `supports_type_inference` for Emacs Lisp, for instance) is a one-line edit
/// here rather than a restructuring of the tier/allowlist machinery above.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SemanticLayer {
    /// `inspect types`.
    Typing,
    /// `inspect narrowing`.
    Narrowing,
    /// `inspect constants`.
    Constants,
    /// `inspect value-propagation`.
    ValuePropagation,
    /// `inspect effects`.
    Effects,
    /// `inspect semantic-coverage`.
    SemanticCoverage,
}

impl SemanticLayer {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Typing => "typing",
            Self::Narrowing => "narrowing",
            Self::Constants => "constants",
            Self::ValuePropagation => "value-propagation",
            Self::Effects => "effects",
            Self::SemanticCoverage => "semantic-coverage",
        }
    }

    /// Whether this layer's own analysis models `dialect`.
    ///
    /// Mirrors each layer's own `supports_*`/`dialect_is_modelled` predicate
    /// exactly, so this matrix cannot drift from the behaviour it reports on.
    /// Typing and value propagation/constants have widened (see
    /// `paredit_core_semantics::semantics::typing::policy::supports_type_inference`
    /// and `...::value::policy::supports_value_propagation`); narrowing and
    /// narrowing and semantic-coverage stay Common-Lisp-only until their own
    /// step lands.
    const fn supports(self, dialect: Dialect) -> bool {
        match self {
            Self::Typing => matches!(
                dialect,
                Dialect::CommonLisp | Dialect::EmacsLisp | Dialect::Scheme | Dialect::Racket
            ),
            Self::Narrowing => matches!(dialect, Dialect::CommonLisp),
            Self::Constants | Self::ValuePropagation | Self::Effects => {
                matches!(dialect, Dialect::CommonLisp | Dialect::EmacsLisp)
            }
            Self::SemanticCoverage => matches!(dialect, Dialect::CommonLisp),
        }
    }
}

const SEMANTIC_LAYER_VALUES: [SemanticLayer; 6] = [
    SemanticLayer::Typing,
    SemanticLayer::Narrowing,
    SemanticLayer::Constants,
    SemanticLayer::ValuePropagation,
    SemanticLayer::Effects,
    SemanticLayer::SemanticCoverage,
];

/// The six `CommonLispSemantics`-tier introspection commands, paired with the
/// layer whose predicate actually decides their dialect support.
const INTROSPECTION_SEMANTIC_LAYERS: [(&str, SemanticLayer); 6] = [
    ("inspect types", SemanticLayer::Typing),
    ("inspect narrowing", SemanticLayer::Narrowing),
    ("inspect constants", SemanticLayer::Constants),
    ("inspect value-propagation", SemanticLayer::ValuePropagation),
    ("inspect effects", SemanticLayer::Effects),
    ("inspect semantic-coverage", SemanticLayer::SemanticCoverage),
];

fn introspection_semantic_layer(command_path: &str) -> Option<SemanticLayer> {
    INTROSPECTION_SEMANTIC_LAYERS
        .iter()
        .find(|(path, _)| *path == command_path)
        .map(|(_, layer)| *layer)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum SupportStatus {
    Supported,
    /// The command runs and succeeds, but carries no analysis for this dialect,
    /// so an empty result is not evidence of anything. Reported from schema
    /// version 3; earlier versions fold this into `unsupported`.
    Silent,
    Unsupported,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum DispatchDenial {
    Unsupported,
    Unknown,
}

impl SupportStatus {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Supported => "supported",
            Self::Silent => "silent",
            Self::Unsupported => "unsupported",
            Self::Unknown => "unknown",
        }
    }

    /// Collapses the status onto the vocabulary a schema version can express.
    ///
    /// Schema versions 1 and 2 predate `silent`; folding it onto `unsupported`
    /// keeps their documented three-value shape while still telling a consumer
    /// not to trust the command's output for that dialect.
    const fn for_schema(self, version: u8) -> Self {
        match (self, version) {
            (Self::Silent, 1 | 2) => Self::Unsupported,
            (status, _) => status,
        }
    }

    const fn dispatch_decision(self) -> Result<(), DispatchDenial> {
        match self {
            Self::Supported => Ok(()),
            Self::Silent | Self::Unsupported => Err(DispatchDenial::Unsupported),
            Self::Unknown => Err(DispatchDenial::Unknown),
        }
    }
}

/// Every `inspect` subcommand, by wire name.
///
/// # Stack budget — read this before growing the array
///
/// `InspectCommand::augment_subcommands` builds all of these in **one** stack
/// frame that an unoptimized build does not shrink: 1,613,280 bytes in the
/// debug binary today, about 5.5 KiB per subcommand. Rust gives a spawned
/// thread 2 MiB, which this exceeded at 290 commands, so `.cargo/config.toml`
/// raises `RUST_MIN_STACK` to 8 MiB — room for roughly 1,400 subcommands at
/// the current per-command cost.
///
/// Overflowing it does not abort with "thread has overflowed its stack". The
/// test thread simply stops, and `cargo test` hangs indefinitely at 0% CPU
/// with no failure reported. If that ever happens after a command is added
/// here, the stack floor is the first thing to check — and note that an
/// inherited `RUST_MIN_STACK` from the environment silently overrides
/// `.cargo/config.toml`, because cargo's `[env]` is unforced.
const INTROSPECTION_COMMANDS: [&str; 346] = [
    "inspect diff",
    "inspect check",
    "inspect dialect",
    "inspect stats",
    "inspect agent-report",
    "inspect capabilities",
    "inspect change",
    "inspect outline",
    "inspect form",
    "inspect resolve",
    "inspect find-symbol",
    "inspect symbols",
    "inspect calls",
    "inspect signature",
    "inspect call-graph",
    "inspect impact",
    "inspect workspace",
    "inspect sources",
    "inspect dotfiles",
    "inspect dependencies",
    "inspect packages",
    "inspect definitions",
    "inspect unused-definitions",
    "inspect duplicates",
    "inspect similarity",
    "inspect clone-classes",
    "inspect clone-sequences",
    "inspect clone-external",
    "inspect clone-threshold",
    "inspect clone-genealogy",
    "inspect lets",
    "inspect complexity",
    "inspect naming",
    "inspect reachability",
    "inspect unused-parameters",
    "inspect shadowed-bindings",
    "inspect unused-local-callables",
    "inspect package-boundaries",
    "inspect call-cycles",
    "inspect package-cycles",
    "inspect system-cycles",
    "inspect unused-packages",
    "inspect unused-exports",
    "inspect unused-nicknames",
    "inspect use-widening",
    "inspect package-conflicts",
    "inspect redefinitions",
    "inspect undefined-packages",
    "inspect api-surface",
    "inspect api-diff",
    "inspect test-map",
    "inspect test-risk",
    "inspect symbol-index",
    "inspect keyword-arity",
    "inspect unreachable-expressions",
    "inspect external-diagnostics",
    "inspect external-systems",
    "inspect licenses",
    "inspect license-headers",
    "inspect serial-consistency",
    "inspect blame",
    "inspect duplication-ratio",
    "inspect cohesion",
    "inspect hotspots",
    "inspect debt-score",
    "inspect indentation",
    "inspect docstrings",
    "inspect todo",
    "inspect line-metrics",
    "inspect macro-expansion",
    "inspect macro-hygiene",
    "inspect loop",
    "inspect format-directives",
    "inspect read-conditionals",
    "inspect read-time-eval",
    "inspect circular-literals",
    "inspect readtable-case",
    "inspect package-locks",
    "inspect method-combination",
    "inspect class-hierarchy",
    "inspect generic-dispatch",
    "inspect restarts",
    "inspect types",
    "inspect narrowing",
    "inspect constants",
    "inspect magic-numbers",
    "inspect value-propagation",
    "inspect effects",
    "inspect semantic-coverage",
    "inspect class-cycles",
    "inspect struct-cycles",
    "inspect system-conflicts",
    "inspect duplicate-setf-places",
    "inspect elisp-file",
    "inspect duplicate-slots",
    "inspect duplicate-methods",
    "inspect duplicate-case-keys",
    "inspect self-assignments",
    "inspect identical-if-branches",
    "inspect duplicate-cond-tests",
    "inspect duplicate-let-bindings",
    "inspect duplicate-boolean-operands",
    "inspect eql-string-comparison",
    "inspect lint",
    "inspect self-comparison",
    "inspect dead-boolean-operand",
    "inspect eq-number-comparison",
    "inspect setf-arity",
    "inspect duplicate-exports",
    "inspect eql-list-comparison",
    "inspect duplicate-parameters",
    "inspect redundant-quote",
    "inspect unreachable-cond-clause",
    "inspect malformed-let-binding",
    "inspect manual-incf",
    "inspect manual-push",
    "inspect manual-pushnew",
    "inspect if-arity",
    "inspect malformed-cond-clause",
    "inspect malformed-case-clause",
    "inspect unreachable-case-clause",
    "inspect malformed-iteration-spec",
    "inspect duplicate-lambda-list-keyword",
    "inspect lambda-list-keyword-order",
    "inspect modify-macro-arity",
    "inspect binds-constant",
    "inspect quoted-case-key",
    "inspect case-nil-key",
    "inspect typecase-nil-key",
    "inspect t-comparison",
    "inspect the-arity",
    "inspect equality-arity",
    "inspect accessor-arity",
    "inspect setq-non-variable",
    "inspect eval-when-situation",
    "inspect exhaustive-case-otherwise",
    "inspect explicit-step-delta",
    "inspect explicit-nil-return",
    "inspect redundant-progn",
    "inspect redundant-prog1",
    "inspect self-recursive-tail-call",
    "inspect negated-comparison",
    "inspect negated-if",
    "inspect negated-step-delta",
    "inspect if-to-or",
    "inspect if-not",
    "inspect if-to-unless",
    "inspect prog2-to-progn",
    "inspect handler-case-no-clauses",
    "inspect unwind-protect-no-cleanup",
    "inspect constant-if-test",
    "inspect constant-when-test",
    "inspect cons-to-list",
    "inspect double-reverse",
    "inspect append-list-to-cons",
    "inspect list-star-to-cons",
    "inspect values-list-of-list",
    "inspect multiple-value-list-of-values",
    "inspect append-nil",
    "inspect verbose-negation",
    "inspect negated-when-unless",
    "inspect nested-boolean",
    "inspect nested-cxr",
    "inspect package-level-shadowing",
    "inspect nthcdr-zero",
    "inspect subseq-zero",
    "inspect car-nthcdr",
    "inspect car-reverse",
    "inspect nthcdr-small-index",
    "inspect nth-constant-index",
    "inspect nested-progn",
    "inspect nested-unless",
    "inspect nested-when",
    "inspect nil-comparison",
    "inspect one-armed-if",
    "inspect one-step-arithmetic",
    "inspect single-operand-boolean",
    "inspect single-operand-list-op",
    "inspect single-operand-arithmetic",
    "inspect single-arg-comparison",
    "inspect single-clause-cond",
    "inspect cond-t-clause",
    "inspect single-value-bind",
    "inspect sign-comparison",
    "inspect format-missing-destination",
    "inspect format-to-string",
    "inspect format-newline",
    "inspect literal-place",
    "inspect zero-divisor",
    "inspect duplicate-keyword",
    "inspect defpackage-quoted",
    "inspect step-zero",
    "inspect eq-char-comparison",
    "inspect redundant-apply",
    "inspect redundant-eql-test",
    "inspect redundant-start-zero",
    "inspect redundant-end-nil",
    "inspect redundant-from-end-nil",
    "inspect redundant-count-nil",
    "inspect make-hash-table-test",
    "inspect gethash-default",
    "inspect giant-conditional-form",
    "inspect typep-predicate",
    "inspect coerce-to-t",
    "inspect redundant-identity-key",
    "inspect redundant-body-progn",
    "inspect redundant-boolean-identity",
    "inspect de-morgan",
    "inspect destructive-literal",
    "inspect eql-search-literal",
    "inspect redundant-identity",
    "inspect redundant-if-nil",
    "inspect redundant-let-star",
    "inspect redundant-funcall",
    "inspect redundant-the",
    "inspect funcall-lambda",
    "inspect sharp-quoted-lambda",
    "inspect char-op-string",
    "inspect string-case-fold",
    "inspect char-case-fold",
    "inspect nested-string-case",
    "inspect code-char-char-code",
    "inspect last-default-count",
    "inspect butlast-default-count",
    "inspect make-list-default-element",
    "inspect parse-integer-default-radix",
    "inspect getf-default-nil",
    "inspect make-array-default-keyword",
    "inspect nested-char-case",
    "inspect list-star-nil",
    "inspect empty-body",
    "inspect empty-let",
    "inspect identity-arithmetic",
    "inspect redundant-divisor",
    "inspect context-at",
    "inspect writability",
    "inspect data-check",
    "inspect kill-ring",
    // The `query` namespace's read-only leaves. Pattern matching needs the
    // balanced-parens tree and the dialect's reader, and nothing above them,
    // so both sit at the syntax tier below.
    "query find",
    "query count",
    // The `fix` namespace. `apply`, `check` and `plan` write, and are still
    // introspection *here*, because this table is about how an unmet dialect
    // tier presents itself: they exit zero having fixed nothing for a dialect
    // the lint rules do not model, exactly as `inspect lint --fix` does. A
    // semantic classification would claim they refuse, which they do not.
    "fix apply",
    "fix check",
    "fix plan",
    "fix list",
    // The `migrate` namespace's read-only leaves. Both read the recipe
    // catalogue and no source file.
    "migrate list",
    "migrate explain",
    // Leftover REPL-debugging artifacts.
    "inspect leftover-print-debug",
    "inspect leftover-trace-call",
    "inspect leftover-break-call",
    "inspect leftover-inspect-call",
    "inspect leftover-time-benchmark-call",
    "inspect leftover-step-call",
    "inspect commented-repl-transcript",
    "inspect leftover-format-debug-marker",
    // CLOS classes, generic functions and methods (`lint-object-system`).
    "inspect around-method-missing-call-next-method",
    "inspect defclass-required-slot-no-initform-or-initarg",
    "inspect defclass-slot-shadowing",
    "inspect duplicate-defmethod-signature",
    "inspect generic-function-no-methods",
    "inspect method-qualifier-typo",
    "inspect print-object-without-print-unreadable-object",
    "inspect slot-value-bypasses-accessor",
    // Condition system: signalling, handling and restarts (`lint-condition-system`).
    "inspect cerror-missing-continue-format",
    "inspect define-condition-empty-superclass-list",
    "inspect define-condition-missing-report-for-error-type",
    "inspect handler-bind-handler-returns-bare-value",
    "inspect ignore-errors-wraps-non-error-signal",
    "inspect restart-case-clause-without-report",
    "inspect signal-on-error-condition-returns-silently",
    // Iteration forms: `loop`, `do`, `dotimes`, `dolist` (`lint-iteration-flow`).
    "inspect dolist-result-form-references-loop-variable",
    "inspect dotimes-bound-mutation-has-no-effect",
    "inspect loop-clause-order-violation",
    "inspect loop-for-across-statically-known-list",
    "inspect loop-into-accumulator-kind-conflict",
    "inspect loop-unreachable-finally-clause",
    // Test definitions and what belongs inside them (`lint-testing`).
    "inspect disabled-test-left-in",
    "inspect duplicate-test-name",
    "inspect empty-test-body",
    "inspect sleep-in-test",
    "inspect test-asserts-constant",
    "inspect test-without-assertion",
    // Thread safety, locks and shared state (`lint-concurrency`).
    "inspect atom-swap-with-side-effect",
    "inspect dynamic-var-bound-across-thread-boundary",
    "inspect future-promise-never-realized",
    "inspect lock-acquired-not-released",
    "inspect recursive-lock-reentry-risk",
    "inspect thread-spawned-without-error-handler",
    "inspect unsynchronized-shared-mutation",
    // ASDF system definitions and package declarations (`lint-build-system`).
    "inspect asdf-perform-without-call-next-method",
    "inspect asdf-self-referential-depends-on",
    "inspect asdf-system-missing-version",
    "inspect defpackage-without-in-package",
    "inspect block-name-shadows-outer-block",
    "inspect dotimes-dolist-index-var-mutated",
    "inspect go-to-undefined-tag",
    "inspect multiple-value-bind-all-ignored",
    "inspect return-from-unmatched-block",
    "inspect return-outside-implicit-nil-block",
    "inspect tagbody-unreachable-tag",
    "inspect case-key-eql-pitfall",
    "inspect cond-to-case-candidate",
    "inspect nested-cond-flattenable",
    "inspect when-unless-implicit-nil-misused",
    "inspect deeply-nested-anonymous-lambda",
    "inspect nested-function-parameter-shadows-enclosing-parameter",
    "inspect overly-long-parameter-list",
    "inspect positional-argument-count-exceeds-readability",
    "inspect stringly-typed-dispatch",
    "inspect intern-dynamic-package-target",
    "inspect introspection-probe-unchecked",
    "inspect symbol-function-fset-dynamic-name",
    "inspect destructuring-bind-unused-whole",
    "inspect loop-collect-into-immediately-returned",
    "inspect flet-single-use-inlinable",
    "inspect multiple-value-setq-arity-mismatch",
    "inspect with-open-file-redundant-direction-default",
    "inspect ftype-values-arity-mismatch",
    "inspect with-accessors-empty-binding-list",
    "inspect quoted-form-contains-stray-unquote",
    "inspect hash-table-iteration-order-assumed",
    "inspect set-membership-via-linear-scan",
    "inspect nested-get-chain",
    "inspect redundant-into-empty-collection",
    "inspect mixed-float-precision-arithmetic",
    "inspect division-result-precision-loss",
    "inspect epsilon-less-float-loop-bound",
    "inspect redundant-precision-coercion",
    "inspect format-unknown-directive",
    "inspect format-percent-ampersand-adjacent-redundancy",
    "inspect format-nested-directive-unbalanced",
    "inspect package-circular-in-package-chain",
    "inspect with-open-returns-lazy-seq",
    "inspect def-inside-function-body",
    "inspect single-key-nested-path",
    "inspect apply-with-literal-collection",
    "inspect scheme-begin-single-form",
    "inspect scheme-let-star-independent-bindings",
    "inspect scheme-memq-assq-literal-key",
    "inspect scheme-named-let-never-recurs",
    "inspect eval-when-execute-only",
    "inspect eval-when-body-never-runs",
    "inspect defconstant-non-eql-value",
    "inspect go-block-blocking-channel-op",
    "inspect parking-op-outside-go-machinery",
    "inspect contains-on-non-associative",
    "inspect reference-type-operator-mismatch",
];

const FORMAT_COMMANDS: [&str; 3] = [
    "edit format",
    "edit repair-unclosed-lists",
    "edit canonicalize",
];

const STRUCTURAL_COMMANDS: [&str; 33] = [
    "edit select",
    "edit replace",
    "edit kill",
    "edit copy",
    "edit duplicate",
    "edit normalize-quotes",
    "edit yank",
    "edit wrap",
    "edit unwrap-prefix",
    "edit splice",
    "edit split",
    "edit join",
    "edit splice-killing-backward",
    "edit splice-killing-forward",
    "edit convolute",
    "edit raise",
    "edit transpose-forward",
    "edit transpose-backward",
    "edit slurp-forward",
    "edit slurp-backward",
    "edit barf-forward",
    "edit barf-backward",
    "edit transpose",
    "edit navigate",
    "edit delete-forward",
    "edit delete-backward",
    "edit newline",
    "edit reindent-defun",
    "edit split-string",
    "edit escape-string",
    "edit unescape-string",
    // Template rewriting is paren surgery: the pattern and the template are
    // read with the dialect's own reader and spliced by byte span, with no
    // operator vocabulary consulted anywhere. That is the syntax tier, which
    // is what this category resolves to unconditionally.
    //
    // `migrate run`'s *recipes* are dialect-scoped, but the scope is data in
    // the recipe rather than a limit on the command, and a recipe out of scope
    // is reported rather than refused.
    "query replace",
    "migrate run",
];

const SEMANTIC_COMMANDS: [&str; 90] = [
    "refactor step",
    "refactor bulk",
    "refactor unwrap-body",
    "refactor create-checkpoint",
    "refactor list-checkpoints",
    "refactor restore-checkpoint",
    "refactor delete-checkpoint",
    "refactor patch",
    "refactor plan",
    "refactor verify",
    "refactor preview",
    "refactor check",
    "refactor status",
    "refactor apply",
    "refactor undo",
    "refactor diff",
    "refactor workspace-plan",
    "refactor workspace-preview",
    "refactor workspace-execute",
    "refactor execute",
    "refactor remove-definition",
    "refactor remove-unused-definitions",
    "refactor add-ignore-declaration",
    "refactor fold-constants",
    "refactor move-definition",
    "refactor split-file",
    "refactor sort-definitions",
    "refactor move-form",
    "refactor insert-top-level",
    "refactor replacement-plan",
    "refactor replace-forms",
    "refactor add-export",
    "refactor sort-package-exports",
    "refactor sort-package-options",
    "refactor merge-package-options",
    "refactor rename-package",
    "refactor rename-at",
    "refactor rename-symbol",
    "refactor rename-in-form",
    "refactor rename-binding",
    "refactor rename-block",
    "refactor rename-tag",
    "refactor remove-unused-block",
    "refactor remove-unused-tag",
    "refactor rename-symbols",
    "refactor rename-function",
    "refactor rename-macrolet",
    "refactor rename-symbol-macro",
    "refactor rename-local-function",
    "refactor replace-function-calls",
    "refactor wrap-function-calls",
    "refactor unwrap-function-calls",
    "refactor unwrap-call",
    "refactor thread-expression",
    "refactor unthread-expression",
    "refactor extract-function",
    "refactor extract-local-function",
    "refactor extract-constant",
    "refactor inline-function",
    "refactor inline-lambda",
    "refactor inline-local-function",
    "refactor inline-symbol-macro",
    "refactor inline-literal-constant",
    "refactor add-function-parameter",
    "refactor move-function-parameter",
    "refactor swap-function-parameters",
    "refactor reorder-function-parameters",
    "refactor remove-function-parameter",
    "refactor introduce-let",
    "refactor inline-let",
    "refactor convert-let-to-let-star",
    "refactor convert-let-star-to-let",
    "refactor convert-do-star-to-do",
    "refactor convert-prog-star-to-prog",
    "refactor merge-nested-let-star",
    "refactor merge-nested-let",
    "refactor merge-nested-flet",
    "refactor split-let-star",
    "refactor split-let",
    "refactor eliminate-empty-binding-form",
    "refactor flatten-progn",
    "refactor convert-if-to-cond",
    "refactor convert-cond-to-if",
    "refactor convert-when-to-if",
    "refactor convert-unless-to-if",
    "refactor convert-if-to-when",
    "refactor convert-if-to-unless",
    "refactor convert-labels-to-flet",
    "refactor convert-flet-to-labels",
    "refactor remove-unused-binding",
];

/// Reports that read only the balanced-parens tree, with no dialect vocabulary
/// beyond the head names the parser already resolves.
///
/// The tier names what a command *needs*, not which dialects it answers for.
/// `inspect elisp-file` reads the parse and the comments beside it and nothing
/// more, yet it answers for Emacs Lisp alone — its own gate says so, the same
/// way `refactor rename-at` sits at the scope tier and is gated to three
/// dialects.
const SYNTAX_TIER_REPORTS: [&str; 22] = [
    "inspect context-at",
    "inspect diff",
    "inspect elisp-file",
    "inspect check",
    "inspect dialect",
    "inspect stats",
    "inspect capabilities",
    "inspect change",
    "inspect outline",
    "inspect form",
    "inspect find-symbol",
    "inspect workspace",
    "inspect sources",
    "inspect dotfiles",
    "inspect writability",
    "inspect data-check",
    "inspect kill-ring",
    "query find",
    "query count",
    // The three catalogue commands read no source at all: `fix list` prints
    // the rule table, and the two `migrate` leaves print the recipe table.
    // Their output is identical for every dialect, so reporting them as
    // "carries no analysis for this dialect" would be a warning about nothing.
    "fix list",
    "migrate list",
    "migrate explain",
];

/// Reports built on the dialect-neutral definition and scope shapes, which
/// every dialect with a verified semantic policy provides.
const SCOPE_TIER_REPORTS: [&str; 36] = [
    "inspect resolve",
    "inspect giant-conditional-form",
    "inspect self-recursive-tail-call",
    "inspect test-map",
    "inspect symbol-index",
    "inspect unreachable-expressions",
    "inspect blame",
    "inspect duplication-ratio",
    "inspect cohesion",
    "inspect hotspots",
    "inspect debt-score",
    "inspect indentation",
    "inspect docstrings",
    "inspect todo",
    "inspect line-metrics",
    "inspect definitions",
    "inspect complexity",
    "inspect naming",
    "inspect call-graph",
    "inspect calls",
    "inspect signature",
    "inspect impact",
    "inspect symbols",
    "inspect unused-definitions",
    "inspect unused-parameters",
    "inspect shadowed-bindings",
    "inspect package-level-shadowing",
    "inspect lets",
    "inspect duplicates",
    "inspect similarity",
    "inspect clone-classes",
    "inspect clone-sequences",
    "inspect clone-external",
    "inspect clone-threshold",
    "inspect clone-genealogy",
    "inspect call-cycles",
];

/// Reports whose model recognizes Common Lisp and Emacs Lisp forms only.
const COMMON_LISP_FAMILY_REPORTS: [&str; 1] = ["inspect test-risk"];

/// Structural refactors and workflow plumbing that need no dialect-specific
/// semantic model. This tier does not promise preservation of program meaning.
const SYNTAX_TIER_REFACTORS: [&str; 24] = [
    "refactor step",
    "refactor bulk",
    "refactor unwrap-body",
    "refactor create-checkpoint",
    "refactor list-checkpoints",
    "refactor restore-checkpoint",
    "refactor delete-checkpoint",
    "refactor patch",
    "refactor plan",
    "refactor verify",
    "refactor preview",
    "refactor check",
    "refactor status",
    "refactor apply",
    "refactor undo",
    "refactor diff",
    "refactor workspace-plan",
    "refactor workspace-preview",
    "refactor workspace-execute",
    "refactor execute",
    "refactor move-form",
    "refactor insert-top-level",
    "refactor replacement-plan",
    "refactor replace-forms",
];

/// Refactors driven by the dialect-neutral scope and definition shapes.
const SCOPE_TIER_REFACTORS: [&str; 12] = [
    "refactor rename-at",
    "refactor rename-binding",
    "refactor rename-symbol",
    "refactor rename-symbols",
    "refactor rename-in-form",
    "refactor introduce-let",
    "refactor inline-let",
    "refactor extract-function",
    "refactor extract-constant",
    "refactor remove-unused-binding",
    "refactor remove-definition",
    "refactor sort-definitions",
];

/// Refactors whose own gate is `supports only Common Lisp and Emacs Lisp`.
///
/// Read off the validators in `paredit_core_edit`, not inferred: the binding
/// and control-flow conversions share a form vocabulary between the two
/// dialects, while their siblings below are Common Lisp only.
const COMMON_LISP_FAMILY_REFACTORS: [&str; 13] = [
    "refactor convert-let-to-let-star",
    "refactor merge-nested-let",
    "refactor merge-nested-let-star",
    "refactor split-let",
    "refactor split-let-star",
    "refactor eliminate-empty-binding-form",
    "refactor flatten-progn",
    "refactor convert-if-to-cond",
    "refactor convert-cond-to-if",
    "refactor convert-when-to-if",
    "refactor convert-unless-to-if",
    "refactor convert-if-to-when",
    "refactor convert-if-to-unless",
];

/// Returns what `command_path` needs from a dialect.
///
/// Structural editing and formatting are pure paren surgery. The rest defaults
/// to the Common Lisp model, because that is what the lint rules and the
/// package, system and CLOS reports are written against; the lists above name
/// the commands that reach a dialect-neutral layer instead.
fn capability_tier(command_path: &str, category: CommandCategory) -> CapabilityTier {
    match category {
        CommandCategory::Format | CommandCategory::Structural => CapabilityTier::Syntax,
        CommandCategory::Introspection => {
            if SYNTAX_TIER_REPORTS.contains(&command_path) {
                CapabilityTier::Syntax
            } else if SCOPE_TIER_REPORTS.contains(&command_path) {
                CapabilityTier::Scope
            } else if COMMON_LISP_FAMILY_REPORTS.contains(&command_path) {
                CapabilityTier::CommonLispFamily
            } else {
                CapabilityTier::CommonLispSemantics
            }
        }
        CommandCategory::Semantic => {
            if SYNTAX_TIER_REFACTORS.contains(&command_path) {
                CapabilityTier::Syntax
            } else if SCOPE_TIER_REFACTORS.contains(&command_path) {
                CapabilityTier::Scope
            } else if COMMON_LISP_FAMILY_REFACTORS.contains(&command_path) {
                CapabilityTier::CommonLispFamily
            } else {
                CapabilityTier::CommonLispSemantics
            }
        }
    }
}

const COMMAND_GROUPS: [(&[&str], CommandCategory); 4] = [
    (&INTROSPECTION_COMMANDS, CommandCategory::Introspection),
    (&FORMAT_COMMANDS, CommandCategory::Format),
    (&STRUCTURAL_COMMANDS, CommandCategory::Structural),
    (&SEMANTIC_COMMANDS, CommandCategory::Semantic),
];

const STATUS_VALUES: [SupportStatus; 4] = [
    SupportStatus::Supported,
    SupportStatus::Silent,
    SupportStatus::Unsupported,
    SupportStatus::Unknown,
];

const TIER_VALUES: [CapabilityTier; 4] = [
    CapabilityTier::Syntax,
    CapabilityTier::Scope,
    CapabilityTier::CommonLispFamily,
    CapabilityTier::CommonLispSemantics,
];

const SEMANTIC_OPERATIONS: [SemanticOperation; 3] = [
    SemanticOperation::IntroduceLet,
    SemanticOperation::RenameBinding,
    SemanticOperation::ExtractFunction,
];

/// The declared dialect scope of the lint commands whose rule is not
/// Common-Lisp-only, or `None` for every other command path.
///
/// `lint-testing`'s six rules recognize the test-definition vocabulary of
/// three dialects (`def-test`/`deftest`/`define-test`, `ert-deftest`, and
/// `clojure.test`'s `deftest`), while two of `lint-concurrency`'s seven encode
/// Clojure's `atom` and `future`/`promise` semantics, which have no Common
/// Lisp counterpart at all. In `lint-call-shape` and `lint-introspection`,
/// `lambda` nesting and `string=` dispatch read the
/// same in Emacs Lisp, `symbol-function`/`fset` name both dialects' function
/// cells, and `boundp`/`fboundp`-style probes are spelled in Clojure too.
/// The relevant `lint-sequence` and `lint-numeric` rules are scoped away from
/// Common Lisp: `get-in` and `into` are Clojure's, and
/// integer `/` truncating towards zero is Emacs Lisp's — in Common Lisp the same
/// form is an exact ratio and nothing is lost. The `lint-clojure-idiom` and
/// `lint-scheme-idiom` rules do not run on Common Lisp: `with-open`, an inline
/// `def`, `get-in`/`assoc-in`/`update-in`
/// and a spread `[…]` literal are Clojure's, while `begin`, `let*` shadowing
/// rules, `memq`/`assq` and the named `let` are Scheme's. Three of the four
/// Scheme rules name Racket alongside Scheme. The `lint-clojure-depth` rules
/// are `CLOJURE_ONLY` and use core.async or reference-type vocabulary — the only
/// commands in this table whose heads (`let`, `loop`, `binding`, `go`) are
/// ordinary Common Lisp operators as well, so the scope is doing more work here
/// than anywhere else in the list. Each answer is read from the rule's own
/// [`LintRule::dialect_scope`] — the very declaration the engine's dispatcher
/// consults before it walks anything — so this matrix cannot claim a dialect
/// the rule would decline, or stay silent about one it handles.
fn lint_rule_dialect_scope(command_path: &str) -> Option<RuleDialectScope> {
    Some(match command_path {
        "inspect disabled-test-left-in" => {
            paredit_feature_lint_testing::disabled_test_left_in::rule::RULE.dialect_scope()
        }
        "inspect duplicate-test-name" => {
            paredit_feature_lint_testing::duplicate_test_name::rule::RULE.dialect_scope()
        }
        "inspect empty-test-body" => {
            paredit_feature_lint_testing::empty_test_body::rule::RULE.dialect_scope()
        }
        "inspect sleep-in-test" => {
            paredit_feature_lint_testing::sleep_in_test::rule::RULE.dialect_scope()
        }
        "inspect test-asserts-constant" => {
            paredit_feature_lint_testing::test_asserts_constant::rule::RULE.dialect_scope()
        }
        "inspect test-without-assertion" => {
            paredit_feature_lint_testing::test_without_assertion::rule::RULE.dialect_scope()
        }
        "inspect atom-swap-with-side-effect" => {
            paredit_feature_lint_concurrency::atom_swap_with_side_effect::rule::RULE.dialect_scope()
        }
        "inspect future-promise-never-realized" => {
            paredit_feature_lint_concurrency::future_promise_never_realized::rule::RULE
                .dialect_scope()
        }
        "inspect deeply-nested-anonymous-lambda" => {
            paredit_feature_lint_call_shape::deeply_nested_anonymous_lambda::rule::RULE
                .dialect_scope()
        }
        "inspect stringly-typed-dispatch" => {
            paredit_feature_lint_call_shape::stringly_typed_dispatch::rule::RULE.dialect_scope()
        }
        "inspect introspection-probe-unchecked" => {
            paredit_feature_lint_introspection::introspection_probe_unchecked::rule::RULE
                .dialect_scope()
        }
        "inspect symbol-function-fset-dynamic-name" => {
            paredit_feature_lint_introspection::symbol_function_fset_dynamic_name::rule::RULE
                .dialect_scope()
        }
        "inspect nested-get-chain" => {
            paredit_feature_lint_sequence::nested_get_chain::rule::RULE.dialect_scope()
        }
        "inspect redundant-into-empty-collection" => {
            paredit_feature_lint_sequence::redundant_into_empty_collection::rule::RULE
                .dialect_scope()
        }
        "inspect division-result-precision-loss" => {
            paredit_feature_lint_numeric::division_result_precision_loss::rule::RULE.dialect_scope()
        }
        "inspect with-open-returns-lazy-seq" => {
            paredit_feature_lint_clojure_idiom::with_open_returns_lazy_seq::rule::RULE
                .dialect_scope()
        }
        "inspect def-inside-function-body" => {
            paredit_feature_lint_clojure_idiom::def_inside_function_body::rule::RULE.dialect_scope()
        }
        "inspect single-key-nested-path" => {
            paredit_feature_lint_clojure_idiom::single_key_nested_path::rule::RULE.dialect_scope()
        }
        "inspect apply-with-literal-collection" => {
            paredit_feature_lint_clojure_idiom::apply_with_literal_collection::rule::RULE
                .dialect_scope()
        }
        "inspect scheme-begin-single-form" => {
            paredit_feature_lint_scheme_idiom::begin_single_form::rule::RULE.dialect_scope()
        }
        "inspect scheme-let-star-independent-bindings" => {
            paredit_feature_lint_scheme_idiom::let_star_independent_bindings::rule::RULE
                .dialect_scope()
        }
        "inspect scheme-memq-assq-literal-key" => {
            paredit_feature_lint_scheme_idiom::memq_assq_literal_key::rule::RULE.dialect_scope()
        }
        "inspect scheme-named-let-never-recurs" => {
            paredit_feature_lint_scheme_idiom::named_let_never_recurs::rule::RULE.dialect_scope()
        }
        "inspect go-block-blocking-channel-op" => {
            paredit_feature_lint_clojure_depth::go_block_blocking_channel_op::rule::RULE
                .dialect_scope()
        }
        "inspect parking-op-outside-go-machinery" => {
            paredit_feature_lint_clojure_depth::parking_op_outside_go_machinery::rule::RULE
                .dialect_scope()
        }
        "inspect contains-on-non-associative" => {
            paredit_feature_lint_clojure_depth::contains_on_non_associative::rule::RULE
                .dialect_scope()
        }
        "inspect reference-type-operator-mismatch" => {
            paredit_feature_lint_clojure_depth::reference_type_operator_mismatch::rule::RULE
                .dialect_scope()
        }
        _ => return None,
    })
}

pub(super) fn support_status(command_path: &str, dialect: &str) -> SupportStatus {
    if !DIALECTS.contains(&dialect) {
        return SupportStatus::Unknown;
    }
    let Some(category) = command_category(command_path) else {
        return SupportStatus::Unknown;
    };
    let Ok(dialect) = dialect.parse::<Dialect>() else {
        return SupportStatus::Unknown;
    };

    // A command that owns an explicit runtime gate is answered by that gate,
    // so the matrix and the refusal can never disagree.
    let gated = match command_path {
        "refactor rename-at" => Some(supports_rename_at_dialect(dialect)),
        "refactor inline-function" => Some(supports_inline_function_dialect(dialect)),
        "refactor inline-let" => Some(supports_inline_let_dialect(dialect)),
        "inspect elisp-file" => Some(supports_emacs_lisp_file_report_dialect(dialect)),
        // `leftover-print-debug` reuses its own `heads_for` directly, so this
        // matrix cannot drift from what the rule actually recognizes;
        // `leftover-trace-call`'s CL+Elisp scope is stated inline.
        "inspect leftover-print-debug" => Some(!leftover_print_debug_heads_for(dialect).is_empty()),
        "inspect leftover-trace-call" => {
            Some(matches!(dialect, Dialect::CommonLisp | Dialect::EmacsLisp))
        }
        // The twenty-seven commands whose rule declares a dialect scope other
        // than Common Lisp alone answer from that declaration directly.
        other => lint_rule_dialect_scope(other).map(|scope| scope.includes(dialect)),
    };
    match gated {
        Some(true) => SupportStatus::Supported,
        // A gate that says no presents itself the same way an unmet tier
        // does, and for the same reason: a refactor refuses and exits
        // non-zero, a report exits zero with an empty result. Deciding this
        // here rather than per gate is what keeps `inspect elisp-file` —
        // which reports nothing for a `.lisp` file — `silent` rather than
        // claiming it would refuse.
        Some(false) if matches!(category, CommandCategory::Introspection) => SupportStatus::Silent,
        Some(false) => SupportStatus::Unsupported,
        // The six `CommonLispSemantics`-tier introspection commands answer
        // through their own semantic layer's predicate rather than the flat
        // tier check, so widening one layer's dialect support never touches
        // the others.
        None => match introspection_semantic_layer(command_path) {
            Some(layer) => resolve_support_status(layer.supports(dialect), category),
            None => capability_tier(command_path, category).status(dialect, category),
        },
    }
}

#[allow(dead_code)]
pub(super) fn dispatch_decision(command_path: &str, dialect: &str) -> Result<(), DispatchDenial> {
    support_status(command_path, dialect).dispatch_decision()
}

#[allow(dead_code)]
pub(super) fn dispatch_allowed(command_path: &str, dialect: &str) -> bool {
    dispatch_decision(command_path, dialect).is_ok()
}

pub(super) fn dialect_contract_report(schema_version: u8) -> Value {
    let commands = COMMAND_GROUPS
        .iter()
        .flat_map(|(paths, category)| {
            paths.iter().map(move |path| {
                let path = *path;
                let support = DIALECTS
                    .iter()
                    .map(|dialect| {
                        (
                            (*dialect).to_owned(),
                            Value::String(
                                support_status(path, dialect)
                                    .for_schema(schema_version)
                                    .as_str()
                                    .to_owned(),
                            ),
                        )
                    })
                    .collect::<Map<String, Value>>();

                let mut report = json!({
                    "path": path,
                    "category": category.as_str(),
                    "support": support,
                });
                if schema_version >= 3 {
                    report["tier"] =
                        Value::String(capability_tier(path, *category).as_str().to_owned());
                    if let Some(layer) = introspection_semantic_layer(path) {
                        report["layer"] = Value::String(layer.as_str().to_owned());
                    }
                }
                report
            })
        })
        .collect::<Vec<_>>();

    let statuses: Vec<&str> = STATUS_VALUES
        .iter()
        .filter(|status| schema_version >= 3 || **status != SupportStatus::Silent)
        .map(|status| status.as_str())
        .collect();

    let mut report = json!({
        "command_count": commands.len(),
        "dialect_count": DIALECTS.len(),
        "cell_count": commands.len() * DIALECTS.len(),
        "categories": ["introspection", "format", "structural", "semantic"],
        "statuses": statuses,
        "dialects": DIALECTS,
        "commands": commands,
    });
    if schema_version >= 3 {
        report["tiers"] = json!(TIER_VALUES.map(CapabilityTier::as_str));
        report["semantic_layers"] = json!(SEMANTIC_LAYER_VALUES.map(SemanticLayer::as_str));
        report["dialect_depth"] = dialect_depth_report();
    }
    report
}

/// Summarises, per dialect, how many commands land in each status.
///
/// This is the answer to "how deep does this tool actually go for my dialect",
/// which otherwise costs an agent one failed invocation per command. The
/// `silent` count is the important one: those commands succeed and report
/// nothing, which is not the same as finding nothing.
fn dialect_depth_report() -> Value {
    let paths: Vec<(&str, CommandCategory)> = COMMAND_GROUPS
        .iter()
        .flat_map(|(paths, category)| paths.iter().map(move |path| (*path, *category)))
        .collect();

    let entries = DIALECTS
        .iter()
        .map(|dialect| {
            let mut counts = [0usize; STATUS_VALUES.len()];
            for (path, _) in &paths {
                let status = support_status(path, dialect);
                let index = STATUS_VALUES
                    .iter()
                    .position(|candidate| *candidate == status)
                    .unwrap_or(STATUS_VALUES.len() - 1);
                counts[index] += 1;
            }
            let by_status = STATUS_VALUES
                .iter()
                .zip(counts)
                .map(|(status, count)| (status.as_str().to_owned(), json!(count)))
                .collect::<Map<String, Value>>();

            let parsed = dialect.parse::<Dialect>().unwrap_or(Dialect::Unknown);
            json!({
                "dialect": dialect,
                "family": parsed.family(),
                "separates_function_namespace": parsed.separates_function_namespace(),
                "verified_semantic_operations": SEMANTIC_OPERATIONS
                    .iter()
                    .filter(|operation| parsed.supports_semantic_operation(**operation))
                    .map(|operation| operation.label())
                    .collect::<Vec<_>>(),
                "by_status": by_status,
            })
        })
        .collect::<Vec<_>>();

    Value::Array(entries)
}

/// The category [`crate::presentation::cli::capabilities::classify`] keys its
/// own write and error-code classification on, so that classification cannot
/// drift from the dialect contract's own per-command inventory — this *is*
/// the command inventory the dialect contract publishes, read a second way.
pub(super) fn command_category(command_path: &str) -> Option<CommandCategory> {
    COMMAND_GROUPS
        .iter()
        .find(|(paths, _)| paths.contains(&command_path))
        .map(|(_, category)| *category)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn support_status_decision_is_fail_closed() {
        assert_eq!(SupportStatus::Supported.dispatch_decision(), Ok(()));
        for status in [SupportStatus::Silent, SupportStatus::Unsupported] {
            assert_eq!(
                status.dispatch_decision(),
                Err(DispatchDenial::Unsupported),
                "{status:?}"
            );
        }
        assert_eq!(
            SupportStatus::Unknown.dispatch_decision(),
            Err(DispatchDenial::Unknown)
        );
    }

    #[test]
    fn tier_tables_only_name_commands_that_exist() {
        let tables = [
            ("SYNTAX_TIER_REPORTS", SYNTAX_TIER_REPORTS.as_slice()),
            ("SCOPE_TIER_REPORTS", SCOPE_TIER_REPORTS.as_slice()),
            (
                "COMMON_LISP_FAMILY_REPORTS",
                COMMON_LISP_FAMILY_REPORTS.as_slice(),
            ),
            ("SYNTAX_TIER_REFACTORS", SYNTAX_TIER_REFACTORS.as_slice()),
            ("SCOPE_TIER_REFACTORS", SCOPE_TIER_REFACTORS.as_slice()),
            (
                "COMMON_LISP_FAMILY_REFACTORS",
                COMMON_LISP_FAMILY_REFACTORS.as_slice(),
            ),
        ];

        for (table, paths) in tables {
            for path in paths {
                assert!(
                    command_category(path).is_some(),
                    "{table} names {path}, which is not a registered command"
                );
            }
        }
    }

    #[test]
    fn every_cell_is_answered_for_every_known_dialect() {
        for (paths, _) in COMMAND_GROUPS {
            for path in paths {
                for dialect in DIALECTS {
                    assert_ne!(
                        support_status(path, dialect),
                        SupportStatus::Unknown,
                        "{path} / {dialect}"
                    );
                }
            }
        }
    }

    /// Commands whose subject is one dialect, so they say nothing about the
    /// rest — Common Lisp included.
    ///
    /// `inspect elisp-file` reads an Emacs Lisp file's own conventions. The
    /// next two are the first built-in lint rules scoped *away* from Common
    /// Lisp: `swap!`/`alter` on an atom and `future`/`promise` are Clojure
    /// constructs with no Common Lisp spelling, so both rules declare
    /// `RuleDialectScope::CLOJURE_ONLY` and are correctly silent on a `.lisp`
    /// file. `inspect nested-get-chain` and `inspect
    /// redundant-into-empty-collection` are the same case — `get-in` and `into`
    /// are Clojure's — and `inspect division-result-precision-loss` is the
    /// mirror image: integer `/` truncates towards zero in Emacs Lisp, while in
    /// Common Lisp the identical form is an exact ratio, so the rule declares
    /// `RuleDialectScope::EMACS_LISP_ONLY` and would be *wrong* to fire on a
    /// `.lisp` file.
    ///
    /// The last eight are `lint-clojure-idiom` and `lint-scheme-idiom`, the
    /// first two packages written entirely outside Common Lisp. The four
    /// Scheme ones are also what forced
    /// `a_dialect_specific_report_is_supported_for_a_proper_subset_of_dialects`
    /// below to stop asserting *exactly one* dialect: three of them declare
    /// `[Scheme, Racket]`, because `begin`, `let*` and the named `let` read
    /// identically in both. Only `scheme-memq-assq-literal-key` is Scheme
    /// alone: Racket's `memq` is `eq?`-based too, but Racket *specifies* the
    /// two cases R7RS 6.4 leaves open — fixnums compare `eq?` by guarantee and
    /// characters have been normatively `eq?` since 9.0.0.10 — so every
    /// finding on Racket would complain about code the language promises will
    /// work. That test is
    /// still what keeps this list from becoming a place to hide a rule that is
    /// merely under-supported: a report named here has to be supported
    /// *somewhere*, and not everywhere.
    ///
    /// The last four are `lint-clojure-depth`, all `CLOJURE_ONLY`, and they are
    /// the entry most dependent on that declaration rather than on the rules'
    /// vocabulary: `let`, `loop`, `binding` and `go` are all Common Lisp
    /// operators too — `go` is `tagbody`'s transfer, which takes a tag and not
    /// a body — so these four head-match a great deal of Common Lisp. Nothing
    /// but the scope keeps them off it, which is why the package pins the
    /// declaration with its own test as well as being listed here. The other
    /// seven rules of the same branch (`lint-racket-depth`,
    /// `lint-elisp-depth`) are registry-only: they ship no `cli/` directory, so
    /// they have no command to name here and this list does not move for them.
    const DIALECT_SPECIFIC_REPORTS: [&str; 18] = [
        "inspect elisp-file",
        "inspect atom-swap-with-side-effect",
        "inspect future-promise-never-realized",
        "inspect nested-get-chain",
        "inspect redundant-into-empty-collection",
        "inspect division-result-precision-loss",
        "inspect with-open-returns-lazy-seq",
        "inspect def-inside-function-body",
        "inspect single-key-nested-path",
        "inspect apply-with-literal-collection",
        "inspect scheme-begin-single-form",
        "inspect scheme-let-star-independent-bindings",
        "inspect scheme-memq-assq-literal-key",
        "inspect scheme-named-let-never-recurs",
        "inspect go-block-blocking-channel-op",
        "inspect parking-op-outside-go-machinery",
        "inspect contains-on-non-associative",
        "inspect reference-type-operator-mismatch",
    ];

    #[test]
    fn only_reports_go_silent_and_only_outside_the_dialect_they_are_written_for() {
        for (paths, category) in COMMAND_GROUPS {
            for path in paths {
                for dialect in DIALECTS {
                    let status = support_status(path, dialect);
                    if status != SupportStatus::Silent {
                        continue;
                    }
                    // A refactor without dialect knowledge refuses; only a
                    // report succeeds while knowing nothing.
                    assert!(
                        matches!(category, CommandCategory::Introspection),
                        "{path} / {dialect} is {category:?}, which refuses instead of going silent",
                    );
                    // Common Lisp is what the analysis layer is written
                    // against, so a general report is never silent there. A
                    // report *about another dialect* is the exception, and it
                    // has to be named rather than inferred.
                    if DIALECT_SPECIFIC_REPORTS.contains(path) {
                        continue;
                    }
                    assert_ne!(dialect, "common-lisp", "{path}");
                }
            }
        }
    }

    /// A report may only be listed as dialect-specific if it is genuinely
    /// scoped: supported for at least one dialect, and not for all of them.
    ///
    /// This was `== 1` until `lint-scheme-idiom` arrived, on the accident that
    /// every scoped rule until then named a single dialect. A rule that models
    /// a construct two dialects share — `(begin expr)` in Scheme and Racket —
    /// is not a weaker claim than one that names one, so the bound is the
    /// proper-subset property rather than the arity. The lower bound is what
    /// stops a merely under-supported report from being parked here; the upper
    /// bound is what stops a general report from being.
    #[test]
    fn a_dialect_specific_report_is_supported_for_a_proper_subset_of_dialects() {
        for path in DIALECT_SPECIFIC_REPORTS {
            let supported = DIALECTS
                .iter()
                .filter(|dialect| support_status(path, dialect) == SupportStatus::Supported)
                .count();
            assert!(
                (1..DIALECTS.len()).contains(&supported),
                "{path} is supported for {supported} of {} dialects",
                DIALECTS.len()
            );
        }
    }

    #[test]
    fn older_schema_versions_keep_their_three_value_vocabulary() {
        for version in [1, 2] {
            assert_eq!(
                SupportStatus::Silent.for_schema(version),
                SupportStatus::Unsupported
            );
        }
        assert_eq!(SupportStatus::Silent.for_schema(3), SupportStatus::Silent);
        for status in [
            SupportStatus::Supported,
            SupportStatus::Unsupported,
            SupportStatus::Unknown,
        ] {
            for version in [1, 2, 3] {
                assert_eq!(status.for_schema(version), status, "{status:?}");
            }
        }
    }

    #[test]
    fn dispatch_adapter_allows_only_verified_supported_cells() {
        let supported = [
            ("refactor rename-at", "common-lisp"),
            ("refactor rename-at", "fennel"),
            ("refactor rename-at", "lfe"),
            ("refactor rename-at", "scheme"),
            ("refactor rename-at", "racket"),
            ("refactor inline-function", "common-lisp"),
            ("refactor inline-function", "emacs-lisp"),
            ("refactor inline-let", "common-lisp"),
            ("refactor inline-let", "emacs-lisp"),
            ("refactor inline-let", "scheme"),
            ("refactor inline-let", "clojure"),
            ("refactor inline-let", "janet"),
            ("refactor inline-let", "fennel"),
            // Structural editing and formatting are pure paren surgery.
            ("edit wrap", "carp"),
            ("edit format", "hy"),
            // Reports built on the dialect-neutral shapes.
            ("inspect outline", "janet"),
            ("inspect definitions", "fennel"),
            ("inspect lets", "carp"),
        ];
        for (command_path, dialect) in supported {
            assert_eq!(
                dispatch_decision(command_path, dialect),
                Ok(()),
                "{command_path} / {dialect}"
            );
            assert!(dispatch_allowed(command_path, dialect));
        }

        let unsupported = [
            ("refactor inline-function", "scheme"),
            ("refactor inline-function", "clojure"),
            ("refactor inline-function", "janet"),
            ("refactor inline-function", "fennel"),
            // Parenthesised binding lists are not how these dialects spell a
            // `let`, so the conversions have nothing to rewrite.
            ("refactor convert-let-to-let-star", "clojure"),
            ("refactor split-let", "fennel"),
            ("refactor convert-let-to-let-star", "lfe"),
            // No Common Lisp operator model outside Common Lisp.
            ("refactor convert-labels-to-flet", "janet"),
            ("refactor convert-do-star-to-do", "hy"),
        ];
        for (command_path, dialect) in unsupported {
            assert_eq!(
                dispatch_decision(command_path, dialect),
                Err(DispatchDenial::Unsupported),
                "{command_path} / {dialect}"
            );
            assert!(!dispatch_allowed(command_path, dialect));
        }

        // A report that has no rules for the dialect still runs and still
        // exits zero, so it is denied for dispatch but reported separately.
        let silent = [
            ("inspect lint", "fennel"),
            ("inspect redundant-progn", "lfe"),
            ("inspect packages", "janet"),
        ];
        for (command_path, dialect) in silent {
            assert_eq!(
                support_status(command_path, dialect),
                SupportStatus::Silent,
                "{command_path} / {dialect}"
            );
            assert!(!dispatch_allowed(command_path, dialect));
        }

        let unknown = [
            ("refactor rename-at", "elisp"),
            ("refactor inline-function", "unknown"),
            ("refactor inline-function extra", "common-lisp"),
            ("refactor inline", "common-lisp"),
            ("future command", "common-lisp"),
        ];
        for (command_path, dialect) in unknown {
            assert_eq!(
                dispatch_decision(command_path, dialect),
                Err(DispatchDenial::Unknown)
            );
            assert!(!dispatch_allowed(command_path, dialect));
        }

        for status in STATUS_VALUES {
            assert_eq!(
                status.dispatch_decision().is_ok(),
                status == SupportStatus::Supported
            );
        }
    }

    /// Each of the six `common-lisp-semantics`-tier introspection commands
    /// resolves through its own [`SemanticLayer`], not the flat tier bucket —
    /// this is the mechanism FR-001 introduced so steps 2-6 can each widen one
    /// layer's dialect support without touching `capability_tier` or its
    /// allowlist arrays again.
    #[test]
    fn introspection_semantic_commands_resolve_through_their_own_layer() {
        for (path, layer) in INTROSPECTION_SEMANTIC_LAYERS {
            assert_eq!(
                capability_tier(path, CommandCategory::Introspection),
                CapabilityTier::CommonLispSemantics,
                "{path} is expected to sit in the common-lisp-semantics tier"
            );
            for dialect in DIALECTS {
                let parsed = dialect.parse::<Dialect>().expect("known dialect");
                let expected =
                    resolve_support_status(layer.supports(parsed), CommandCategory::Introspection);
                assert_eq!(
                    support_status(path, dialect),
                    expected,
                    "{path} / {dialect} should follow its {layer:?} layer"
                );
            }
        }
    }

    /// Pins each layer's dialect support to exactly what FR-001 through
    /// FR-005 have widened it to, so a future step that flips one arm without
    /// updating its own tests still trips this one.
    #[test]
    fn semantic_layers_support_exactly_their_declared_dialects() {
        let expectations: [(SemanticLayer, &[Dialect]); 6] = [
            // FR-002/FR-003: Common Lisp, Emacs Lisp, Scheme, Racket typing.
            (
                SemanticLayer::Typing,
                &[
                    Dialect::CommonLisp,
                    Dialect::EmacsLisp,
                    Dialect::Scheme,
                    Dialect::Racket,
                ],
            ),
            (SemanticLayer::Narrowing, &[Dialect::CommonLisp]),
            // FR-004: Common Lisp, Emacs Lisp constant folding/propagation.
            (
                SemanticLayer::Constants,
                &[Dialect::CommonLisp, Dialect::EmacsLisp],
            ),
            (
                SemanticLayer::ValuePropagation,
                &[Dialect::CommonLisp, Dialect::EmacsLisp],
            ),
            // FR-005: Common Lisp, Emacs Lisp effects.
            (
                SemanticLayer::Effects,
                &[Dialect::CommonLisp, Dialect::EmacsLisp],
            ),
            (SemanticLayer::SemanticCoverage, &[Dialect::CommonLisp]),
        ];
        for (layer, expected) in expectations {
            for dialect in DIALECTS {
                let parsed = dialect.parse::<Dialect>().expect("known dialect");
                assert_eq!(
                    layer.supports(parsed),
                    expected.contains(&parsed),
                    "{layer:?} / {dialect}"
                );
            }
        }
    }

    #[test]
    fn dialect_contract_report_names_the_layer_behind_each_semantic_command() {
        let report = dialect_contract_report(3);
        let commands = report["commands"].as_array().expect("commands");
        let layered_paths: std::collections::BTreeSet<&str> = INTROSPECTION_SEMANTIC_LAYERS
            .iter()
            .map(|(path, _)| *path)
            .collect();

        for command in commands {
            let path = command["path"].as_str().expect("path");
            if layered_paths.contains(path) {
                let expected = introspection_semantic_layer(path)
                    .expect("layered path")
                    .as_str();
                assert_eq!(command["layer"], expected, "{path}");
            } else {
                assert!(
                    command.get("layer").is_none(),
                    "{path} should carry no layer"
                );
            }
        }

        let semantic_layers = report["semantic_layers"]
            .as_array()
            .expect("semantic_layers");
        assert_eq!(semantic_layers.len(), SEMANTIC_LAYER_VALUES.len());
    }
}
