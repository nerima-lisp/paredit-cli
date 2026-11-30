//! What the nodes above a node say about whether the reader evaluates it.
//!
//! The dispatch hands a node to the rules registered for its head. That is
//! only right when the node is a call, and a vector literal is not: in Common
//! Lisp, Scheme, Racket and Emacs Lisp `#(car x)` is data, and so is every
//! element inside it. This type carries the one fact the walk needs to
//! tell, so the answer is decided here once rather than in each rule.
//!
//! Quotes are deliberately not tracked. A rule may choose to look inside
//! `'(...)`, and `single-operand-arithmetic` does on purpose, because quoted
//! templates are code in practice. A vector's elements are never code.

use paredit_core_syntax::dialect::Dialect;
use paredit_core_syntax::sexpr::{ExpressionView, ReaderPrefix};
use paredit_core_syntax::view_query::is_hash_vector_literal;

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Reading {
    /// Backquotes above the node that no comma has closed yet.
    backquotes: u32,
    /// Inside a vector literal that no backquote above it reaches into.
    ///
    /// A vector under a backquote is part of the template, and a comma in it
    /// returns to code, so it does not set this. A backquote *inside* a vector
    /// does not clear it: that backquote and its commas are the vector's
    /// elements, not a template the reader expands.
    in_vector_datum: bool,
}

impl Reading {
    /// The reading at `view` itself: what its own reader prefixes change.
    pub(super) fn at(mut self, view: &ExpressionView) -> Self {
        for prefix in &view.reader_prefixes {
            match prefix {
                ReaderPrefix::Quasiquote => self.backquotes += 1,
                ReaderPrefix::Unquote | ReaderPrefix::UnquoteSplicing => {
                    self.backquotes = self.backquotes.saturating_sub(1);
                }
                // Evaluated when the form is read, wherever it stands.
                ReaderPrefix::ReadEval => self.in_vector_datum = false,
                _ => {}
            }
        }
        self
    }

    /// Whether `view`, read as `self`, is a call its head names.
    pub(super) fn is_call(self, dialect: Dialect, view: &ExpressionView) -> bool {
        !self.in_vector_datum && !is_hash_vector_literal(dialect, view)
    }

    /// The reading for the children of `view`, given the reading `self` at it.
    pub(super) fn within(mut self, dialect: Dialect, view: &ExpressionView) -> Self {
        if self.backquotes == 0 && is_hash_vector_literal(dialect, view) {
            self.in_vector_datum = true;
        }
        self
    }
}
