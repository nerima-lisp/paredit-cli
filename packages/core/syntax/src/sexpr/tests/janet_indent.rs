use super::*;
use crate::dialect::Dialect;

#[test]
fn janet_mode_heads_match_emacs_indentation() {
    for (input, expected) in [
        (
            include_str!("fixtures/indent/janet-mode-heads.in"),
            include_str!("fixtures/indent/janet-mode-heads.emacs"),
        ),
        (
            include_str!("fixtures/indent/janet-broken-first.in"),
            include_str!("fixtures/indent/janet-broken-first.emacs"),
        ),
        (
            include_str!("fixtures/indent/janet-nested-clauses.in"),
            include_str!("fixtures/indent/janet-nested-clauses.emacs"),
        ),
    ] {
        let tree = SyntaxTree::parse_with_dialect(input, Dialect::Janet).expect("valid fixture");
        let formatted = Formatter::with_dialect(2, Dialect::Janet).format(&tree);
        assert_eq!(formatted.trim_end(), expected.trim_end());
    }
}
