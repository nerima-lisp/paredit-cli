//! Per-dialect document generators.
//!
//! [`document_strategy`] yields whole documents and [`expression_strategy`]
//! yields a single top-level expression. Every value either returns parses
//! with `SyntaxTree::parse_with_dialect(source, dialect)`; the property tests
//! in `tests/generate_parses.rs` check that for all ten dialects in
//! [`DIALECTS`].
//!
//! # What is generated
//!
//! The vocabulary for each dialect was read off the reader tables in
//! `paredit-core-syntax` (`sexpr/reader_policy.rs`), not off the language
//! specifications: a construct appears only where that reader accepts it.
//!
//! * Atoms: symbols, operators, numbers (including radix spellings where the
//!   dialect has them), keywords, strings with escapes and literal newlines,
//!   character literals (`#\a`, Emacs Lisp `?a`, Clojure and Carp `\a`) with
//!   delimiter payloads such as `#\;`, `#\"`, `?\(` and `\)`, `|quoted
//!   symbols|`, and the dialect-specific literals (Janet long strings, Hy
//!   f-strings and bracket strings, Racket regexps and here strings, ...).
//! * Lists in each bracket kind the dialect admits, including glued dispatch
//!   openers such as `#(`, `#{`, `#hash(`, `@[` and `#?(`.
//! * Reader prefixes (`'`, `` ` ``, `,`, `,@`, `#'`, `,.`, Clojure `@`,
//!   Carp `&`, Janet `|`, Racket `#,@`, ...), quasiquote templates with nested
//!   unquotes and splices, Clojure `^meta` pairs and tagged literals, and
//!   Common Lisp `#+`/`#-` conditionals.
//! * Trivia: line comments (always newline-terminated), block comments where
//!   the dialect has them, datum comments (`#;`, `#_`), blank lines, commas as
//!   whitespace in Clojure and Carp, and `#lang`/shebang headers.
//!
//! # Constraints that keep every value parseable
//!
//! * A reader prefix is always glued to a complete node, never to a closing
//!   delimiter or end of input.
//! * A datum comment is always followed by a node in the same list or
//!   document. The parser's scanning path (`skip_form`, used inside opaque
//!   dispatch forms such as `#hash(...)` and inside discarded forms) refuses a
//!   datum comment directly before a closing delimiter, while its main path
//!   accepts one; always following it with a node satisfies both.
//! * Children are separated by whitespace, so no two atoms merge.
//! * Atoms never contain a character the dialect treats as a reader prefix,
//!   comment marker or delimiter, except inside strings, comments, character
//!   literals and `|...|` symbols.
//!
//! # Deliberately not generated
//!
//! * Common Lisp `[]` and `{}`, and Emacs Lisp and Scheme `{}`, because the
//!   reader treats them as constituents or refuses them.
//! * Carp and Janet datum comments, which those dialects do not have.
//! * Here strings at the root of [`expression_strategy`]: their terminator
//!   line needs a newline after it, which would break the "no surrounding
//!   whitespace" contract. They appear nested.

use paredit_core_syntax::dialect::Dialect;
use proptest::prelude::*;
use proptest::sample::select;
use proptest::strategy::Union;

use crate::strategies::symbol_strategy_unfiltered;

/// The ten dialects the formatter and parser own: [`Dialect::ALL`] without
/// [`Dialect::Unknown`], in the same order.
pub const DIALECTS: [Dialect; 10] = [
    Dialect::CommonLisp,
    Dialect::EmacsLisp,
    Dialect::Lfe,
    Dialect::Scheme,
    Dialect::Racket,
    Dialect::Clojure,
    Dialect::Hy,
    Dialect::Carp,
    Dialect::Janet,
    Dialect::Fennel,
];

/// Maximum nesting depth of generated nodes.
const RECURSION_DEPTH: u32 = 4;
/// Target node count of one generated tree.
const RECURSION_SIZE: u32 = 24;
/// Expected number of children per branch.
const RECURSION_BRANCH: u32 = 4;

const OPERATORS: &[&str] = &[
    "+",
    "-",
    "*",
    "<=",
    "->",
    "foo?",
    "bar!",
    "a/b",
    "*earmuffs*",
];
const NUMBERS: &[&str] = &["0", "42", "-7", "3.14", "1e3"];

/// Pieces of string bodies. Each piece is self-contained: no piece ends in a
/// lone backslash or contains an unescaped double quote, so any concatenation
/// is a well-formed string body in every dialect.
const STRING_PIECES: &[&str] = &[
    "abc", "x1", " ", "(", ")", "[", "]", "{", "}", ";", ",", "'", "`", "#|", "|#", "#", "|",
    "\\\"", "\\\\", "\\n", "\n",
];

/// Line comment bodies. They hold delimiters and quotes on purpose.
const COMMENT_BODIES: &[&str] = &[
    "note",
    "(unbalanced",
    "\"open string",
    "a ; b",
    "]",
    "'q ,x `y",
    "#| not a block",
    "TODO: (fix",
];

/// Block comment bodies. Nesting is balanced.
const BLOCK_COMMENT_BODIES: &[&str] = &["note", "(x", "\"s", "a ; b", "#| inner |#", "multi\nline"];

const BLANK_LINES: &[&str] = &["", "\n", "\n\n"];
const DOC_SEPARATORS: &[&str] = &["\n", "\n\n", " ", "\n\n\n"];

const METADATA: &[&str] = &["^:private", "^:dynamic", "^String", "^{:doc \"d\"}"];
const TAGGED_TAGS: &[&str] = &["inst", "uuid", "my/tag"];
const SIGNS: &[&str] = &["+", "-"];
const FEATURES: &[&str] = &[
    "sbcl",
    "ccl",
    "(and sbcl x86-64)",
    "(or abcl ecl)",
    "(not clisp)",
];

const SPACE_SEPARATORS: &[&str] = &[" ", "\n", "  ", "\n  "];
/// A comma is whitespace in Clojure and Carp.
const COMMA_SEPARATORS: &[&str] = &[" ", "\n", ", ", ",\n"];

const PAREN: (&str, &str) = ("(", ")");
const BRACKET: (&str, &str) = ("[", "]");
const BRACE: (&str, &str) = ("{", "}");

const NO_STRINGS: &[&str] = &[];

/// The static vocabulary of one dialect.
#[derive(Clone, Copy)]
struct Spec {
    keywords: &'static [&'static str],
    chars: &'static [&'static str],
    specials: &'static [&'static str],
    here_strings: &'static [&'static str],
    prefixes: &'static [&'static str],
    quasi: Option<&'static str>,
    unquotes: &'static [&'static str],
    lists: &'static [(&'static str, &'static str)],
    separators: &'static [&'static str],
    line_comment: &'static str,
    block_comments: bool,
    discard: Option<&'static str>,
    headers: &'static [&'static str],
    clojure_forms: bool,
    feature_conditionals: bool,
}

const fn spec_for(dialect: Dialect) -> Spec {
    let base = Spec {
        keywords: NO_STRINGS,
        chars: NO_STRINGS,
        specials: NO_STRINGS,
        here_strings: NO_STRINGS,
        prefixes: &["'", "`", ",", ",@"],
        quasi: Some("`"),
        unquotes: &[",", ",@"],
        lists: &[PAREN, BRACKET, BRACE],
        separators: SPACE_SEPARATORS,
        line_comment: "; ",
        block_comments: false,
        discard: None,
        headers: NO_STRINGS,
        clojure_forms: false,
        feature_conditionals: false,
    };
    match dialect {
        Dialect::CommonLisp => Spec {
            keywords: &[":key", ":test"],
            chars: &[
                "#\\a",
                "#\\space",
                "#\\Newline",
                "#\\(",
                "#\\)",
                "#\\;",
                "#\\\"",
            ],
            specials: &[
                "#xFF",
                "#b101",
                "#o17",
                "#16rFF",
                "#:foo",
                "#p\"/tmp/x\"",
                "|a b|",
                "|x(y)|",
                "*print-base*",
                "foo:bar",
                "&optional",
            ],
            prefixes: &["'", "`", ",", ",@", ",.", "#'", "#."],
            unquotes: &[",", ",@", ",."],
            lists: &[PAREN, ("#(", ")"), ("#s(", ")"), ("#c(", ")")],
            block_comments: true,
            headers: &["#!/usr/bin/env sbcl --script\n"],
            feature_conditionals: true,
            ..base
        },
        Dialect::EmacsLisp => Spec {
            keywords: &[":key"],
            chars: &[
                "?a", "?\\n", "?\\s", "?\\(", "?\\)", "?\\;", "?\\\"", "?\\\\", "?;", "?\"", "?(",
                "?)",
            ],
            specials: &["#xff", "#b101", "#o17"],
            prefixes: &["'", "`", ",", ",@", "#'"],
            lists: &[PAREN, BRACKET],
            headers: &["#!/usr/bin/emacs --script\n"],
            ..base
        },
        Dialect::Lfe => Spec {
            chars: &["#\\a", "#\\(", "#\\)", "#\\;", "#\\\""],
            specials: &["#xff", "#b101", "#\"bin\"", "|a b|", "lists:map"],
            prefixes: &["'", "`", ",", ",@", "#'", "#."],
            lists: &[
                PAREN,
                BRACKET,
                ("#(", ")"),
                ("#b(", ")"),
                ("#B(", ")"),
                ("#m(", ")"),
            ],
            block_comments: true,
            ..base
        },
        Dialect::Scheme => Spec {
            keywords: &["#:kw"],
            chars: &[
                "#\\a",
                "#\\space",
                "#\\newline",
                "#\\(",
                "#\\)",
                "#\\;",
                "#\\\"",
            ],
            specials: &["#t", "#f", "#xff", "#b101", "#e1.5", "|a b|", "|x(y)|"],
            prefixes: &["'", "`", ",", ",@", "#'", "#`", "#,", "#,@"],
            lists: &[PAREN, BRACKET, ("#(", ")"), ("#u8(", ")"), ("#vu8(", ")")],
            block_comments: true,
            discard: Some("#;"),
            ..base
        },
        Dialect::Racket => Spec {
            keywords: &["#:kw"],
            chars: &[
                "#\\a",
                "#\\space",
                "#\\newline",
                "#\\(",
                "#\\)",
                "#\\;",
                "#\\\"",
            ],
            specials: &[
                "#t",
                "#f",
                "#true",
                "#false",
                "#xff",
                "#b101",
                "#%app",
                "#rx\"a+\"",
                "#px\"\\\\d+\"",
                "#\"bytes\"",
                "|a b|",
                "|x(y)|",
            ],
            here_strings: &[
                "#<<END\nalpha\nEND\n",
                "#<<END\n(beta \"gamma\n;delta\nEND\n",
                "#<<END\nEND\n",
            ],
            prefixes: &["'", "`", ",", ",@", "#'", "#`", "#,", "#,@", "#&"],
            lists: &[
                PAREN,
                BRACKET,
                BRACE,
                ("#(", ")"),
                ("#[", "]"),
                ("#{", "}"),
                ("#hash(", ")"),
                ("#hasheq(", ")"),
                ("#s(", ")"),
                ("#fx(", ")"),
                ("#3(", ")"),
            ],
            block_comments: true,
            discard: Some("#;"),
            headers: &[
                "#lang racket/base\n",
                "#lang racket\n",
                "#!/usr/bin/env racket\n",
            ],
            ..base
        },
        Dialect::Clojure => Spec {
            keywords: &[":kw", ":ns/kw", "::auto"],
            chars: &[
                "\\a",
                "\\space",
                "\\newline",
                "\\(",
                "\\)",
                "\\[",
                "\\;",
                "\\\"",
            ],
            specials: &[
                "0xFF",
                "2r101",
                "1/2",
                "1.5M",
                "10N",
                "#\"a+\"",
                "#\"a\\\\d+\"",
                "%",
                "%1",
                "%&",
            ],
            prefixes: &["'", "`", "~", "~@", "@", "#'"],
            unquotes: &["~", "~@"],
            lists: &[
                PAREN,
                BRACKET,
                BRACE,
                ("#(", ")"),
                ("#{", "}"),
                ("#?(", ")"),
                ("#?@(", ")"),
                ("#:foo{", "}"),
                ("#::{", "}"),
            ],
            separators: COMMA_SEPARATORS,
            discard: Some("#_"),
            clojure_forms: true,
            ..base
        },
        Dialect::Hy => Spec {
            keywords: &[":kw"],
            specials: &[
                "f\"v={x}\"",
                "r\"a\\\\b\"",
                "b\"bytes\"",
                "#[[raw (text) \"q\"]]",
                "#[x[a ]] b]x]",
                "~name",
                "~@items",
                "#*",
                "*args",
                "**kwargs",
            ],
            prefixes: &["'", "`", "~", "~@"],
            unquotes: &["~", "~@"],
            lists: &[PAREN, BRACKET, BRACE, ("#(", ")"), ("#{", "}")],
            discard: Some("#_"),
            headers: &["#!/usr/bin/env hy\n"],
            ..base
        },
        Dialect::Carp => Spec {
            chars: &["\\a", "\\space", "\\(", "\\)", "\\;", "\\\""],
            specials: &["#\"a+\""],
            prefixes: &["'", "`", "&", "@", "~", "%", "%@"],
            unquotes: &["%", "%@"],
            lists: &[PAREN, BRACKET, BRACE, ("$[", "]")],
            separators: COMMA_SEPARATORS,
            ..base
        },
        Dialect::Janet => Spec {
            keywords: &[":kw"],
            specials: &["0xff", "1_000", "`abc def`", "`line1\nline2 (x) \"q\" ;`"],
            prefixes: &["'", "~", ",", ";", "|"],
            quasi: Some("~"),
            unquotes: &[",", ";"],
            lists: &[PAREN, BRACKET, BRACE, ("@[", "]"), ("@{", "}")],
            line_comment: "# ",
            ..base
        },
        Dialect::Fennel => Spec {
            keywords: &[":kw"],
            specials: &["..", "$1", "~="],
            lists: &[PAREN, BRACKET, BRACE, ("#(", ")")],
            ..base
        },
        Dialect::Unknown => Spec {
            keywords: &[":kw"],
            prefixes: &["'", "`", ",", ",@", "#'"],
            lists: &[PAREN, BRACKET, BRACE, ("#(", ")")],
            block_comments: true,
            discard: Some("#;"),
            ..base
        },
    }
}

/// A dialect's vocabulary plus the atom strategies built from it.
#[derive(Clone)]
struct Profile {
    spec: Spec,
    /// Atoms that never end in whitespace.
    atom: BoxedStrategy<String>,
    /// [`Self::atom`] plus the literals that end in a newline.
    leaf: BoxedStrategy<String>,
}

impl Profile {
    fn new(dialect: Dialect) -> Self {
        let spec = spec_for(dialect);
        let atom = atom_strategy(&spec);
        let leaf = if spec.here_strings.is_empty() {
            atom.clone()
        } else {
            weighted(vec![(12, atom.clone()), (1, words(spec.here_strings))])
        };
        Self { spec, atom, leaf }
    }
}

fn words(values: &'static [&'static str]) -> BoxedStrategy<String> {
    select(values).prop_map(|word| word.to_owned()).boxed()
}

fn weighted(options: Vec<(u32, BoxedStrategy<String>)>) -> BoxedStrategy<String> {
    Union::new_weighted(options).boxed()
}

fn string_literal() -> BoxedStrategy<String> {
    prop::collection::vec(select(STRING_PIECES), 0..5)
        .prop_map(|pieces| format!("\"{}\"", pieces.concat()))
        .boxed()
}

fn atom_strategy(spec: &Spec) -> BoxedStrategy<String> {
    let mut options = vec![
        (6, symbol_strategy_unfiltered().boxed()),
        (2, words(OPERATORS)),
        (2, words(NUMBERS)),
        (3, string_literal()),
    ];
    if !spec.keywords.is_empty() {
        options.push((2, words(spec.keywords)));
    }
    if !spec.chars.is_empty() {
        options.push((2, words(spec.chars)));
    }
    if !spec.specials.is_empty() {
        options.push((3, words(spec.specials)));
    }
    weighted(options)
}

/// A comment: always a complete line comment (newline included) or a
/// balanced block comment.
fn comment(profile: &Profile) -> BoxedStrategy<String> {
    let marker = profile.spec.line_comment;
    let line = select(COMMENT_BODIES)
        .prop_map(move |body| format!("{marker}{body}\n"))
        .boxed();
    let mut options = vec![(3, line)];
    if profile.spec.block_comments {
        let block = select(BLOCK_COMMENT_BODIES)
            .prop_map(|body| format!("#| {body} |#"))
            .boxed();
        options.push((1, block));
    }
    weighted(options)
}

/// Trivia that may precede a node: a comment, or a datum comment over a node.
///
/// The caller always follows it with a node; see the module documentation.
fn lead_trivia(profile: &Profile, child: &BoxedStrategy<String>) -> BoxedStrategy<String> {
    let mut options = vec![(3, comment(profile))];
    if let Some(discard) = profile.spec.discard {
        let discarded = child
            .clone()
            .prop_map(move |node| format!("{discard} {node}"))
            .boxed();
        options.push((2, discarded));
    }
    weighted(options)
}

/// A node optionally preceded by trivia.
fn element(profile: &Profile, child: &BoxedStrategy<String>) -> BoxedStrategy<String> {
    (
        prop::option::weighted(0.15_f64, lead_trivia(profile, child)),
        child.clone(),
    )
        .prop_map(|(lead, node)| match lead {
            Some(trivia) => format!("{trivia} {node}"),
            None => node,
        })
        .boxed()
}

/// A list in one of the dialect's bracket kinds, with children drawn from
/// `child`, separated by whitespace, and possibly ending in a comment.
fn list_node(profile: &Profile, child: &BoxedStrategy<String>) -> BoxedStrategy<String> {
    (
        select(profile.spec.lists),
        select(profile.spec.separators),
        prop::collection::vec(element(profile, child), 0..5),
        prop::option::weighted(0.1_f64, comment(profile)),
    )
        .prop_map(|((open, close), separator, mut parts, trailing)| {
            parts.extend(trailing);
            format!("{open}{}{close}", parts.join(separator))
        })
        .boxed()
}

fn prefixed(profile: &Profile, target: BoxedStrategy<String>) -> BoxedStrategy<String> {
    (select(profile.spec.prefixes), target)
        .prop_map(|(prefix, node)| format!("{prefix}{node}"))
        .boxed()
}

/// A quasiquote template: the quasiquote prefix over a tree whose branches are
/// lists, unquotes and splices, and further quasiquotes.
fn template(profile: &Profile, quasi: &'static str) -> BoxedStrategy<String> {
    let inner_profile = profile.clone();
    profile
        .atom
        .clone()
        .prop_recursive(2, 10, 3, move |tree| {
            let mut options = vec![(3, list_node(&inner_profile, &tree))];
            if !inner_profile.spec.unquotes.is_empty() {
                let unquoted = (select(inner_profile.spec.unquotes), tree.clone())
                    .prop_map(|(unquote, node)| format!("{unquote}{node}"))
                    .boxed();
                options.push((3, unquoted));
            }
            let nested = list_node(&inner_profile, &tree)
                .prop_map(move |list| format!("{quasi}{list}"))
                .boxed();
            options.push((1, nested));
            weighted(options)
        })
        .prop_map(move |body| format!("{quasi}{body}"))
        .boxed()
}

/// One level of the recursive node grammar over `inner`.
fn composite(profile: &Profile, inner: &BoxedStrategy<String>) -> BoxedStrategy<String> {
    let mut options = vec![
        (6, list_node(profile, inner)),
        (3, prefixed(profile, inner.clone())),
    ];
    if profile.spec.clojure_forms {
        // The metadata pair is two forms to the reader, so it only ever
        // appears nested; `expression_strategy` never puts it at the root.
        let metadata = (select(METADATA), inner.clone())
            .prop_map(|(meta, node)| format!("{meta} {node}"))
            .boxed();
        options.push((2, metadata));
        let tagged = (select(TAGGED_TAGS), string_literal())
            .prop_map(|(tag, payload)| format!("#{tag} {payload}"))
            .boxed();
        options.push((1, tagged));
    }
    if profile.spec.feature_conditionals {
        let conditional = (select(SIGNS), select(FEATURES), inner.clone())
            .prop_map(|(sign, feature, node)| format!("#{sign}{feature} {node}"))
            .boxed();
        options.push((1, conditional));
    }
    if let Some(quasi) = profile.spec.quasi {
        options.push((1, template(profile, quasi)));
    }
    weighted(options)
}

fn node(profile: &Profile) -> BoxedStrategy<String> {
    let recursive_profile = profile.clone();
    profile
        .leaf
        .clone()
        .prop_recursive(
            RECURSION_DEPTH,
            RECURSION_SIZE,
            RECURSION_BRANCH,
            move |inner| composite(&recursive_profile, &inner),
        )
        .boxed()
}

fn corner_cases(dialect: Dialect) -> BoxedStrategy<String> {
    let comment = spec_for(dialect).line_comment;
    let adjacent = format!("(a(b)c {comment}corner\n d)");
    let dotted = match dialect {
        Dialect::CommonLisp | Dialect::EmacsLisp | Dialect::Lfe | Dialect::Scheme => "(a . b)",
        Dialect::Racket => "(a . b . c)",
        _ => "(. t k)",
    };
    let mut cases = vec![adjacent, dotted.to_owned()];
    if dialect == Dialect::Clojure {
        cases.push("(^:private x y)".to_owned());
    }
    select(cases).boxed()
}

fn header(profile: &Profile) -> BoxedStrategy<String> {
    if profile.spec.headers.is_empty() {
        return Just(String::new()).boxed();
    }
    weighted(vec![
        (3, Just(String::new()).boxed()),
        (1, words(profile.spec.headers)),
    ])
}

/// Documents that parse in `dialect`: one or more top-level forms with
/// comments, datum comments and blank lines between them, an optional `#lang`
/// or shebang header where the dialect reads one, and a final newline.
pub fn document_strategy(dialect: Dialect) -> BoxedStrategy<String> {
    let profile = Profile::new(dialect);
    let top_node = node(&profile);
    let item = element(&profile, &top_node);
    let generated = (
        header(&profile),
        select(BLANK_LINES),
        prop::collection::vec(item, 1..5),
        select(DOC_SEPARATORS),
        prop::option::weighted(0.3_f64, comment(&profile)),
    )
        .prop_map(|(header, blank, mut items, separator, trailing)| {
            items.extend(trailing);
            format!("{header}{blank}{}\n", items.join(separator))
        })
        .boxed();
    weighted(vec![
        (9, generated),
        (
            1,
            corner_cases(dialect)
                .prop_map(|value| format!("{value}\n"))
                .boxed(),
        ),
    ])
}

/// A single top-level expression in `dialect`, with no surrounding whitespace.
///
/// The reader sees exactly one root form: the root is an atom, a list, a
/// prefix over one of those, or a quasiquote template. Constructs that are
/// several forms to the reader (Clojure `^meta target`) and literals that end
/// in a newline (Racket here strings) occur only nested inside a list.
pub fn expression_strategy(dialect: Dialect) -> BoxedStrategy<String> {
    let profile = Profile::new(dialect);
    let child = node(&profile);
    let list = list_node(&profile, &child);
    let target = weighted(vec![(2, profile.atom.clone()), (3, list.clone())]);
    let mut options = vec![
        (3, profile.atom.clone()),
        (6, list),
        (3, prefixed(&profile, target)),
        (1, corner_cases(dialect)),
    ];
    if let Some(quasi) = profile.spec.quasi {
        options.push((2, template(&profile, quasi)));
    }
    weighted(options)
}
