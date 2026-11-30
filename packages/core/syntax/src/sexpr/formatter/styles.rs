mod common_lisp;
mod fennel;
mod hy;
mod janet;
mod lfe;

use super::Formatter;
use crate::clojure::{ClojureIndentStyle, clojure_indent_style_for_head};
use crate::common_lisp::{CommonLispOperator, normalize_common_lisp_operator_head};
use crate::dialect::Dialect;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ListStyle {
    Definition,
    SystemDefinition,
    Defmethod,
    DefinitionNameBody,
    CustomVariable,
    Lambda,
    NamedLambda,
    Binding,
    LocalFunctions,
    OneArgumentBody,
    TwoArgumentBody,
    ClauseForm,
    CondClauses,
    CaseClauses,
    ConditionCase,
    Do,
    Prog,
    Declaration,
    PairAssignment,
    Loop {
        /// Columns from the opening delimiter to subsequent clauses. Emacs
        /// `cl-indent.el` defaults `lisp-loop-keyword-indentation` to 6;
        /// Emacs Lisp aligns under the first argument of `(cl-loop ` at 9.
        continuation_offset: usize,
        /// Indent actions nested under conditional clauses by one indent step.
        indent_nested: bool,
    },
    HeadBody,
    If,
    ElispIf,
    /// `if` in Common Lisp: the test is on the head line and all branches
    /// (then, else) align at the same distinguished column (two indent
    /// steps from the form's opening delimiter — the equivalent of Emacs
    /// `common-lisp-indent-function`'s `(&rest nil)` for `if`).
    IfAligned,
    /// `(defn name [params]` with the body indented below, falling back to only
    /// the name on the head line when a docstring, attribute map, or multi-arity
    /// clause list follows it.
    ClojureDefinition,
    /// `(fn [params]` or `(fn name [params]` with the body indented below.
    ClojureFunction,
    ClojureLetfn,
    /// The head plus this many children share the head line and every remaining
    /// child is indented one per line.
    ///
    /// `ClojurePrefixBody(0)` is the head-alone layout, so Clojure does not need
    /// a separate [`ListStyle::HeadBody`] mapping.
    ClojurePrefixBody(usize),
    /// `(-> value` with one threading step per line, aligned under the value.
    /// The payload is how many children share the head line.
    ClojureThreading(usize),
    /// One test/result pair per line. The payload is how many children precede
    /// the clauses and stay on the head line.
    ClojurePairClauses(usize),
    /// A body form that retains general-list line breaking.
    DistinguishedBody {
        /// Number of arguments preceding the body.
        distinguished_args: usize,
        /// Offset from the opening delimiter when the first argument breaks.
        first_arg_offset: usize,
        compact: bool,
    },
    General,
}

impl ListStyle {
    pub(super) const fn can_compact(self) -> bool {
        matches!(
            self,
            Self::General | Self::DistinguishedBody { compact: true, .. }
        )
    }
}

/// The vocabulary a project's `paredit.toml` may use in `format.indent-table`
/// and `format.width-profiles` (see [`Formatter::with_indent_overrides`] and
/// [`Formatter::with_width_profiles`]).
///
/// Deliberately narrower than [`ListStyle`]: every entry here has a single,
/// generic, dialect-independent behavior a plain string can name without
/// ambiguity. Left out, each for its own reason:
///
/// - Every `Clojure*` variant — dialect-specific, and three of them
///   (`ClojureThreading`, `ClojurePrefixBody`, `ClojurePairClauses`) carry an
///   internal `usize` a bare style name has nowhere to put.
/// - [`ListStyle::SystemDefinition`] — the ASDF `defsystem` keyword/value
///   plist header is narrow and Common-Lisp-specific enough that retargeting
///   an unrelated symbol onto it would almost certainly be a mistake, not an
///   intentional override.
/// - [`ListStyle::Defmethod`] — CLOS method syntax has an optional qualifier
///   before the lambda list that plain [`ListStyle::Definition`] does not;
///   an arbitrary symbol given this style would have that slot misread.
/// - [`ListStyle::NamedLambda`] — renders identically to
///   [`ListStyle::TwoArgumentBody`]/[`ListStyle::If`] (all three call
///   `format_prefix_body` with the same prefix length); a second name for
///   the same behavior is a synonym, not a capability worth the surface area.
/// - [`ListStyle::LocalFunctions`] — the `flet`/`labels` nested
///   binding-list-of-lists shape is specific to that pair of operators.
/// - [`ListStyle::ClauseForm`], [`ListStyle::Do`], [`ListStyle::Prog`] —
///   `do`/`prog`'s bindings/end-test/body shape is a fixed positional
///   structure, not a generic "body" a `defun`-like symbol would want.
/// - [`ListStyle::Declaration`], [`ListStyle::PairAssignment`] —
///   `declare`/`setq`'s pairing shape is specific to those forms.
/// - [`ListStyle::Loop`] — has its own internal loop-keyword clause grammar,
///   unrelated to every other style here.
pub const STYLE_NAMES: &[&str] = &[
    "general",
    "definition",
    "name-body",
    "lambda",
    "binding-list",
    "one-argument-body",
    "two-argument-body",
    "if-then-else",
    "if-aligned",
    "cond-clauses",
    "case-clauses",
    "head-body",
];

/// Resolves one of [`STYLE_NAMES`] to the style it names. `None` when `name`
/// is not in that list.
pub(super) fn style_from_name(name: &str) -> Option<ListStyle> {
    match name {
        "general" => Some(ListStyle::General),
        "definition" => Some(ListStyle::Definition),
        "name-body" => Some(ListStyle::DefinitionNameBody),
        "lambda" => Some(ListStyle::Lambda),
        "binding-list" => Some(ListStyle::Binding),
        "one-argument-body" => Some(ListStyle::OneArgumentBody),
        "two-argument-body" => Some(ListStyle::TwoArgumentBody),
        "if-then-else" => Some(ListStyle::If),
        "if-aligned" => Some(ListStyle::IfAligned),
        "cond-clauses" => Some(ListStyle::CondClauses),
        "case-clauses" => Some(ListStyle::CaseClauses),
        "head-body" => Some(ListStyle::HeadBody),
        _ => None,
    }
}

impl Formatter {
    pub(super) fn style_for_head(&self, head: &str) -> ListStyle {
        // A project's `paredit.toml` entry always wins over the built-in
        // per-dialect table for the same symbol — the configuration layer
        // this codebase treats as highest-precedence everywhere else (see
        // `packages/core/config/src/load.rs`). Searched in reverse so that,
        // per this struct's `indent_overrides` field doc, a later entry for
        // the same symbol wins over an earlier one — the same "later beats
        // earlier" precedence `load.rs` uses across configuration layers.
        if let Some((_, style)) = self
            .indent_overrides
            .iter()
            .rev()
            .find(|(symbol, _)| symbol == head)
        {
            return *style;
        }
        match self.dialect {
            Dialect::Clojure => Self::clojure_style_for_head(head),
            Dialect::CommonLisp => {
                common_lisp::style(head).unwrap_or_else(|| Self::common_lisp_style_for_head(head))
            }
            Dialect::Hy => {
                hy::style(head).unwrap_or_else(|| Self::common_lisp_style_for_head(head))
            }
            Dialect::Fennel => {
                fennel::style(head).unwrap_or_else(|| Self::common_lisp_style_for_head(head))
            }
            Dialect::Janet => Self::janet_style_for_head(head),
            Dialect::Lfe => lfe::style(head),
            Dialect::EmacsLisp => Self::elisp_style_for_head(head),
            Dialect::Scheme => Self::scheme_style_for_head(head),
            Dialect::Racket => Self::racket_style_for_head(head),
            _ => Self::common_lisp_style_for_head(head),
        }
    }

    /// Maps [`ClojureIndentStyle`] onto the formatter's rendering styles.
    ///
    /// `Call` must map to [`ListStyle::General`], because [`Formatter::inline_list`]
    /// and [`Formatter::compact_node`] refuse to compact any list whose head
    /// carries a style. Giving ordinary calls a style of their own would stop
    /// every Clojure form from ever fitting on one line.
    fn clojure_style_for_head(head: &str) -> ListStyle {
        match clojure_indent_style_for_head(head) {
            ClojureIndentStyle::Definition => ListStyle::ClojureDefinition,
            ClojureIndentStyle::Function => ListStyle::ClojureFunction,
            // A Clojure binding vector lays out exactly like a Common Lisp
            // binding list: the vector stays on the head line with one
            // name/value pair per line, and the body is indented below it.
            ClojureIndentStyle::BindingVector => ListStyle::Binding,
            ClojureIndentStyle::LocalFunctions => ListStyle::ClojureLetfn,
            ClojureIndentStyle::Threading(prefix) => ListStyle::ClojureThreading(prefix),
            ClojureIndentStyle::PairClauses(prefix) => ListStyle::ClojurePairClauses(prefix),
            ClojureIndentStyle::Body(prefix) => ListStyle::ClojurePrefixBody(prefix),
            ClojureIndentStyle::HeadBody => ListStyle::ClojurePrefixBody(0),
            ClojureIndentStyle::Call => ListStyle::General,
        }
    }

    fn elisp_style_for_head(head: &str) -> ListStyle {
        let normalized_head = normalize_common_lisp_operator_head(head);
        match normalized_head.to_ascii_lowercase().as_str() {
            "defcustom" => ListStyle::CustomVariable,
            "defvar" | "defconst" => ListStyle::Definition,
            "defgroup"
            | "defalias"
            | "defvaralias"
            | "define-derived-mode"
            | "define-minor-mode" => ListStyle::DefinitionNameBody,
            "save-excursion"
            | "save-restriction"
            | "save-current-buffer"
            | "save-match-data"
            | "with-temp-buffer"
            | "track-mouse" => ListStyle::HeadBody,
            "while"
            | "when-let"
            | "when-let*"
            | "with-current-buffer"
            | "with-eval-after-load"
            | "pcase-let"
            | "pcase-let*"
            | "pcase-dolist"
            | "prog1"
            | "prog2" => ListStyle::OneArgumentBody,
            "condition-case" | "condition-case-unless-debug" => ListStyle::ConditionCase,
            "if" | "if-let" | "if-let*" => ListStyle::ElispIf,
            "pcase" | "pcase-exhaustive" | "cl-case" | "cl-ecase" | "cl-typecase"
            | "cl-etypecase" => ListStyle::CaseClauses,
            // With no indent property, Emacs aligns clauses under the first
            // argument of `(cl-loop `, nine columns after the opening paren.
            "cl-loop" => ListStyle::Loop {
                continuation_offset: 9,
                indent_nested: false,
            },
            "throw" => ListStyle::General,
            "when" | "unless" | "let" => Self::common_lisp_style_for_head(head),
            _ => Self::elisp_indent_spec(&normalized_head.to_ascii_lowercase()).map_or_else(
                || Self::common_lisp_style_for_head(head),
                |(args, offset)| Self::distinguished_body(args, offset),
            ),
        }
    }

    fn elisp_indent_spec(head: &str) -> Option<(usize, usize)> {
        match head {
            // Emacs lisp-mode.el sets save-excursion to indent 0; a broken
            // first argument starts two columns after the opening delimiter.
            "ignore-errors" | "eval-when-compile" | "with-no-warnings" | "save-excursion" => {
                Some((0, 2))
            }
            "when"
            | "unless"
            | "let"
            | "cl-block"
            | "cl-return-from"
            | "cl-dolist"
            | "cl-dotimes"
            | "cl-once-only"
            | "cl-letf"
            | "seq-doseq"
            | "eval-after-load"
            | "with-suppressed-warnings"
            | "let-alist"
            | "cl-defstruct"
            | "def-edebug-elem-spec" => Some((1, 4)),
            "use-package"
            | "pcase-lambda"
            | "define-button-type"
            | "define-obsolete-function-alias"
            | "defface" => Some((1, 2)),
            "if"
            | "cl-destructuring-bind"
            | "cl-callf"
            | "cl-define-compiler-macro"
            | "gv-letplace"
            | "macroexp-let2*"
            | "defsubst"
            | "cl-defun"
            | "cl-defmacro"
            | "cl-defgeneric"
            | "pcase-defmacro"
            | "ert-deftest"
            | "cl-do"
            | "named-let"
            | "seq-let"
            | "map-let" => Some((2, 4)),
            "macroexp-let2" | "cl-callf2" => Some((3, 4)),
            _ => None,
        }
    }

    fn scheme_style_for_head(head: &str) -> ListStyle {
        match head {
            "cond" => ListStyle::CondClauses,
            "define" | "define-syntax" | "syntax-rules" => Self::distinguished_body(1, 2),
            "define-values"
            | "define-record-type"
            | "define-library"
            | "let-values"
            | "let*-values"
            | "and-let*"
            | "let-syntax"
            | "letrec-syntax"
            | "letrec"
            | "letrec*"
            | "with-syntax"
            | "library"
            | "parameterize"
            | "guard"
            | "match"
            | "match-let*"
            | "match-letrec"
            | "call-with-input-file"
            | "call-with-output-file"
            | "call-with-port"
            | "with-input-from-file"
            | "with-input-from-port"
            | "with-output-to-file"
            | "with-output-to-port"
            | "call-with-values"
            | "test-group"
            | "test-group-with-cleanup"
            | "opt-lambda"
            | "opt*-lambda"
            | "check-case"
            | "lambda-checked"
            | "element"
            | "mode"
            | "with-mode"
            | "make"
            | "style"
            | "root"
            | "λ"
            | "fluid-let"
            | "in-package"
            | "local-declare"
            | "macro"
            | "using-syntax"
            | "with-values"
            | "list-transform-positive"
            | "list-transform-negative"
            | "list-search-positive"
            | "list-search-negative"
            | "access-components"
            | "assignment-components"
            | "combination-components"
            | "comment-components"
            | "conditional-components"
            | "disjunction-components"
            | "declaration-components"
            | "definition-components"
            | "delay-components"
            | "in-package-components"
            | "lambda-components"
            | "lambda-components*"
            | "lambda-components**"
            | "open-block-components"
            | "pathname-components"
            | "procedure-components"
            | "sequence-components"
            | "unassigned?-components"
            | "unbound?-components"
            | "variable-components" => Self::distinguished_body(1, 4),
            "syntax-case"
            | "receive"
            | "let-optionals"
            | "let-optionals*"
            | "syntax-table-define" => Self::distinguished_body(2, 4),
            "dynamic-wind" => Self::distinguished_body(3, 4),
            "begin" | "delay" | "sequence" | "match-lambda" | "match-lambda*"
            | "make-environment" => Self::distinguished_body(0, 2),
            _ if head.starts_with("def")
                && head.len() > 3
                && Self::common_lisp_style_for_head(head) == ListStyle::General =>
            {
                Self::distinguished_body(1, 2)
            }
            _ => Self::common_lisp_style_for_head(head),
        }
    }

    fn racket_style_for_head(head: &str) -> ListStyle {
        let plain_head = head.strip_suffix(':').unwrap_or(head);
        match plain_head {
            "catch" | "case" | "fn" | "let*" | "letrec" | "unless" | "when"
                if head != plain_head =>
            {
                Self::distinguished_body(1, 4)
            }
            "lambda" | "λ" | "lambda/kw" if head != plain_head => Self::distinguished_body(1, 2),
            "do" if head != plain_head => Self::distinguished_body(2, 4),
            "cond" if head != plain_head => Self::distinguished_body(0, 2),
            "define"
            | "define-syntax"
            | "define-values"
            | "define-record-type"
            | "define-library"
            | "call-with-input-file"
            | "call-with-input-file*"
            | "call-with-output-file"
            | "call-with-output-file*"
            | "class"
            | "class*"
            | "let/cc"
            | "let/ec"
            | "match-define"
            | "λ"
            | "lambda/kw"
            | "struct"
            | "unit" => Self::distinguished_body(1, 2),
            "begin0"
            | "interface"
            | "letrec-values"
            | "letrec"
            | "let-values"
            | "let*-values"
            | "let+"
            | "let-syntax"
            | "let-syntaxes"
            | "letrec-syntax"
            | "letrec-syntaxes"
            | "local"
            | "match"
            | "match*"
            | "match-let"
            | "match-let*"
            | "match-let*-values"
            | "match-let-values"
            | "match-letrec"
            | "match-letrec-values"
            | "match/values"
            | "module+"
            | "opt-lambda"
            | "parameterize"
            | "parameterize-break"
            | "parameterize*"
            | "place"
            | "place/context"
            | "quasisyntax/loc"
            | "require/typed"
            | "require/typed/provide"
            | "send*"
            | "shared"
            | "sigaction"
            | "splicing-let"
            | "splicing-letrec"
            | "splicing-let-values"
            | "splicing-letrec-values"
            | "splicing-let-syntax"
            | "splicing-letrec-syntax"
            | "splicing-let-syntaxes"
            | "splicing-letrec-syntaxes"
            | "splicing-local"
            | "splicing-syntax-parameterize"
            | "syntax-rules"
            | "syntax-id-rules"
            | "syntax-parse"
            | "syntax-parameterize"
            | "syntax/loc"
            | "test-case"
            | "while" => Self::distinguished_body(1, 4),
            "c-lambda" | "instantiate" | "mixin" | "module" | "module*" | "receive"
            | "syntax-case" | "unit/sig" => Self::distinguished_body(2, 4),
            "syntax-case*" => Self::distinguished_body(3, 4),
            "c-declare" | "case-lambda" | "compound-unit/sig" | "delay" | "dynamic-wind"
            | "match-lambda" | "match-lambda*" | "syntax-parser" | "test-begin" => {
                Self::distinguished_body(0, 2)
            }
            // Racket aligns negative-spec distinguished forms. When the first
            // argument breaks, its initial one-column indentation is an Emacs
            // fixed point because no preceding argument is available to align.
            "for/lists"
            | "for/fold"
            | "for/foldr"
            | "for*/lists"
            | "for*/fold"
            | "for*/foldr"
            | "letrec-syntaxes+values"
            | "splicing-letrec-syntaxes+values" => Self::distinguished_body(2, 1),
            "for" | "for*" => Self::distinguished_body(1, 1),
            _ if head.starts_with("for/") || head.starts_with("for*/") => {
                Self::distinguished_body(1, 1)
            }
            _ if (head.starts_with("def")
                || head.starts_with("with-")
                || head.starts_with("begin"))
                && Self::common_lisp_style_for_head(head) == ListStyle::General =>
            {
                Self::distinguished_body(if head.starts_with("begin") { 0 } else { 1 }, 2)
            }
            _ => Self::common_lisp_style_for_head(head),
        }
    }

    pub(super) const fn distinguished_body(
        distinguished_args: usize,
        first_arg_offset: usize,
    ) -> ListStyle {
        Self::distinguished_body_with_compact(distinguished_args, first_arg_offset, true)
    }

    const fn distinguished_body_with_compact(
        distinguished_args: usize,
        first_arg_offset: usize,
        compact: bool,
    ) -> ListStyle {
        ListStyle::DistinguishedBody {
            distinguished_args,
            first_arg_offset,
            compact,
        }
    }

    pub(super) const fn uses_named_let_indent(&self, head: &str) -> bool {
        matches!(self.dialect, Dialect::Scheme | Dialect::Racket)
            && matches!(head.as_bytes(), [b'l', b'e', b't'])
    }

    pub(super) const fn cond_clause_offset(&self) -> Option<usize> {
        if matches!(
            self.dialect,
            Dialect::EmacsLisp | Dialect::Scheme | Dialect::Fennel | Dialect::Lfe
        ) {
            Some(1)
        } else {
            None
        }
    }

    pub(super) fn is_symbol_head(&self, head: &str, opaque: bool) -> bool {
        match self.dialect {
            Dialect::EmacsLisp => !opaque && !head.starts_with('"'),
            Dialect::Lfe => lfe::is_symbol_head(head),
            _ => true,
        }
    }

    pub(super) const fn body_clause_offset(&self) -> Option<usize> {
        if matches!(
            self.dialect,
            Dialect::CommonLisp
                | Dialect::EmacsLisp
                | Dialect::Hy
                | Dialect::Fennel
                | Dialect::Janet
                | Dialect::Lfe
        ) {
            Some(1)
        } else {
            None
        }
    }

    pub(super) fn body_clause_child_offset(&self, head: Option<&str>, position: usize) -> usize {
        let spec = head.and_then(|head| {
            match self.dialect {
                // `cl-indent.el` gives a case or cond clause the spec
                // `(&whole 2 &rest 1)`: its head is data, not an operator, so
                // the elisp table below must not read it.
                Dialect::CommonLisp => return None,
                // A clause is an ordinary call unless its head has a rule of
                // its own in `lfe-indent.el`.
                Dialect::Lfe => return lfe::indent_spec(head),
                Dialect::Hy | Dialect::Fennel | Dialect::Janet => {
                    if !matches!(
                        self.style_for_head(head),
                        ListStyle::DistinguishedBody { .. }
                    ) {
                        return None;
                    }
                    return match self.dialect {
                        Dialect::Hy => hy::indent_spec(head),
                        Dialect::Fennel => fennel::indent_spec(head),
                        Dialect::Janet => Self::janet_indent_spec(head),
                        _ => None,
                    };
                }
                _ => {}
            }
            if matches!(
                Self::elisp_style_for_head(head),
                ListStyle::DistinguishedBody { .. }
            ) {
                if !matches!(
                    self.style_for_head(head),
                    ListStyle::DistinguishedBody { .. }
                ) {
                    return None;
                }
                Self::elisp_indent_spec(
                    &normalize_common_lisp_operator_head(head).to_ascii_lowercase(),
                )
            } else {
                Self::elisp_indent_spec(head)
            }
        });
        match spec {
            Some((distinguished_args, first_arg_offset)) if position <= distinguished_args => {
                first_arg_offset
            }
            Some(_) => 2,
            None if matches!(self.dialect, Dialect::Hy) => 2,
            None => 1,
        }
    }

    /// Whether `lfe-indent-function` gives a call with this head a rule of its
    /// own, rather than treating it as an ordinary call.
    pub(super) fn lfe_head_has_rule(&self, head: Option<&str>) -> bool {
        head.is_some_and(|head| lfe::indent_spec(head).is_some())
    }

    pub(super) const fn do_end_has_extra_indent(&self) -> bool {
        matches!(self.dialect, Dialect::Scheme | Dialect::Racket)
    }

    fn common_lisp_style_for_head(head: &str) -> ListStyle {
        if let Some(operator) = CommonLispOperator::from_head(head) {
            match operator {
                operator if operator.is_method_definition() => {
                    return ListStyle::Defmethod;
                }
                CommonLispOperator::Lambda => return ListStyle::Lambda,
                CommonLispOperator::DefineSymbolMacro => return ListStyle::DefinitionNameBody,
                CommonLispOperator::Defvar
                | CommonLispOperator::Defconstant
                | CommonLispOperator::Defparameter
                | CommonLispOperator::Defglobal
                | CommonLispOperator::Defstruct
                | CommonLispOperator::DefineCondition => {
                    return ListStyle::DefinitionNameBody;
                }
                CommonLispOperator::Defpackage
                | CommonLispOperator::InPackage
                | CommonLispOperator::Provide
                | CommonLispOperator::Require
                | CommonLispOperator::UsePackage
                | CommonLispOperator::Import => {
                    return ListStyle::General;
                }
                operator if operator.is_asdf_system_definition() => {
                    return ListStyle::SystemDefinition;
                }
                operator if operator.definition_category().is_some() => {
                    return ListStyle::Definition;
                }
                operator if operator.is_let_binding() || operator.is_handler_bind_binding() => {
                    return ListStyle::Binding;
                }
                operator if operator.is_local_callable_binding() => {
                    return ListStyle::LocalFunctions;
                }
                operator if operator.is_iteration_binding() || operator.is_slot_binding() => {
                    return ListStyle::OneArgumentBody;
                }
                operator if operator.is_value_binding() => return ListStyle::TwoArgumentBody,
                operator if operator.is_clause_binding() => return ListStyle::ClauseForm,
                operator if operator.is_do_binding() => return ListStyle::Do,
                operator if operator.is_prog_binding() => return ListStyle::Prog,
                // Emacs cl-indent defaults lisp-loop-keyword-indentation to 6.
                CommonLispOperator::Loop => {
                    return ListStyle::Loop {
                        continuation_offset: 6,
                        indent_nested: true,
                    };
                }
                _ => {}
            }
        }

        let normalized_head = normalize_common_lisp_operator_head(head);
        match normalized_head.to_ascii_lowercase().as_str() {
            "named-lambda" => ListStyle::NamedLambda,
            "if" => ListStyle::IfAligned,
            "when"
            | "unless"
            | "with-open-file"
            | "with-open-stream"
            | "with-input-from-string"
            | "with-output-to-string"
            | "with-hash-table-iterator"
            | "with-package-iterator"
            | "block"
            | "catch"
            | "unwind-protect"
            | "eval-when" => ListStyle::OneArgumentBody,
            "cond" => ListStyle::CondClauses,
            "case" | "ccase" | "ecase" | "typecase" | "ctypecase" | "etypecase" => {
                ListStyle::CaseClauses
            }
            "progn" | "prog1" | "prog2" | "tagbody" | "locally" => ListStyle::HeadBody,
            "declare" | "declaim" | "proclaim" => ListStyle::Declaration,
            "setq" | "psetq" | "setf" | "psetf" | "multiple-value-setq" | "multiple-value-setf" => {
                ListStyle::PairAssignment
            }
            "multiple-value-call"
            | "multiple-value-prog1"
            | "pprint-logical-block"
            | "with-compilation-unit"
            | "with-standard-io-syntax"
            | "return-from"
            | "throw" => ListStyle::OneArgumentBody,
            "progv" | "with-condition-restarts" | "print-unreadable-object" => {
                ListStyle::TwoArgumentBody
            }
            "generic-flet" | "generic-labels" => ListStyle::LocalFunctions,
            _ => ListStyle::General,
        }
    }
}
