use super::*;
use crate::dialect::Dialect;

#[test]
fn a_trailing_comment_stays_with_the_last_form_on_its_line() {
    for dialect in Dialect::ALL {
        if dialect == Dialect::Janet {
            continue;
        }
        let tree = SyntaxTree::parse_with_dialect("a b ; c", dialect).expect("parse");
        assert_eq!(
            Formatter::with_dialect(2, dialect).format(&tree),
            "a\n\nb ; c\n",
            "{dialect:?}"
        );
    }
}
