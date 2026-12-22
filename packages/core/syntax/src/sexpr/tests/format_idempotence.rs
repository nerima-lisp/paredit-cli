use super::*;
use crate::dialect::Dialect;

/// The `format_idempotence` fuzz properties, plus the root form count, in
/// every dialect that accepts `source`.
fn assert_format_stable(source: &str) {
    let mut accepted = 0;
    for dialect in Dialect::ALL {
        let Ok(tree) = SyntaxTree::parse_with_dialect(source, dialect) else {
            continue;
        };
        accepted += 1;
        let formatter = Formatter::with_dialect(2, dialect);
        let once = formatter.format(&tree);
        let reparsed = SyntaxTree::parse_with_dialect(&once, dialect).unwrap_or_else(|error| {
            panic!("{dialect:?}: {source:?} formatted to unparsable {once:?} ({error})")
        });
        assert_eq!(
            reparsed.root_view().children.len(),
            tree.root_view().children.len(),
            "{dialect:?}: {source:?} formatted to {once:?}"
        );
        assert_eq!(
            formatter.format(&reparsed),
            once,
            "{dialect:?}: formatting did not converge for {source:?}"
        );
    }
    assert!(accepted > 0, "no dialect accepts {source:?}");
}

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
#[test]
fn whitespace_inside_a_datum_comment_is_not_trimmed() {
    assert_format_stable("#;\u{b};##");
    for blank in ['\u{b}', '\u{85}', '\u{a0}', '\u{2028}'] {
        assert_format_stable(&format!("#;{blank}"));
        assert_format_stable(&format!("#_{blank}"));
    }
}
#[test]
fn trimming_a_line_comment_keeps_whitespace_that_opens_it() {
    assert_format_stable("#! ");
}
#[test]
fn trimming_a_line_comment_does_not_continue_it_onto_the_next_line() {
    assert_format_stable("#!/x\\\n\n(b)\n");
    assert_format_stable("a b #!/x\\");
    assert_format_stable(
        "d#\u{c}i!#\u{c}\u{11}\u{c}#!/\u{7f}#\u{c}i|\\i|!/{#\u{c}i!#\u{c}\u{11}\u{c}#!/\u{7f}#\u{c}i|\\i|\\",
    );
}
#[test]
fn a_final_newline_does_not_turn_a_token_tail_into_a_comment() {
    assert_format_stable("\u{1}\0\0\0\0#lang");
    assert_format_stable("\"a\"#lang x");
    assert_format_stable("a#lang");
}

#[test]
fn a_comment_opener_inside_a_token_is_part_of_the_token() {
    for dialect in [Dialect::Scheme, Dialect::Racket] {
        for source in ["a#lang x", "(a#lang x)"] {
            let tree = SyntaxTree::parse_with_dialect(source, dialect)
                .unwrap_or_else(|error| panic!("{dialect:?}: {source:?}: {error}"));
            assert!(tree.comments.is_empty(), "{dialect:?}: {source:?}");
        }
    }
}
