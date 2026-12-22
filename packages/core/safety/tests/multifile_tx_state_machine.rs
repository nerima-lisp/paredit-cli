use std::fs;
use std::path::Path;

use paredit_core_cli::shared::{
    read_text_file_with_expected_target, write_files_with_rollback_expected,
};
use paredit_core_syntax::dialect::Dialect;

#[derive(Clone, Copy, Debug)]
enum Injection {
    None,
    Changed,
    Removed,
}

fn observe(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok()
}

fn exercise(injection: Injection, broken: bool) -> (bool, Option<String>, Option<String>) {
    let directory = tempfile::tempdir().expect("temporary directory");
    let first = directory.path().join("first.lisp");
    let second = directory.path().join("second.lisp");
    fs::write(&first, "(old-first)\n").expect("first input");
    fs::write(&second, "(old-second)\n").expect("second input");
    let (_, first_expected) =
        read_text_file_with_expected_target(&first, 1024).expect("first guard");
    let (_, second_expected) =
        read_text_file_with_expected_target(&second, 1024).expect("second guard");
    match injection {
        Injection::None => {}
        Injection::Changed => fs::write(&second, "(external)\n").expect("inject conflict"),
        Injection::Removed => fs::remove_file(&second).expect("inject removal"),
    }
    let first_write = (
        first.clone(),
        "(new-first)\n".to_owned(),
        first_expected,
        Dialect::CommonLisp,
    );
    let second_write = (
        second.clone(),
        "(new-second)\n".to_owned(),
        second_expected,
        Dialect::CommonLisp,
    );
    let result = if broken {
        write_files_with_rollback_expected([first_write])
            .and_then(|()| write_files_with_rollback_expected([second_write]))
    } else {
        write_files_with_rollback_expected([first_write, second_write])
    };
    (result.is_ok(), observe(&first), observe(&second))
}

#[test]
fn filesystem_traces_refine_transaction_model() {
    let mut checked = 0;
    for injection in [Injection::None, Injection::Changed, Injection::Removed] {
        let (success, first, second) = exercise(injection, false);
        let (expected_success, expected_first, expected_second) = match injection {
            Injection::None => (true, Some("(new-first)\n"), Some("(new-second)\n")),
            Injection::Changed => (false, Some("(old-first)\n"), Some("(external)\n")),
            Injection::Removed => (false, Some("(old-first)\n"), None),
        };
        assert_eq!(
            (success, first.as_deref(), second.as_deref()),
            (expected_success, expected_first, expected_second),
            "{injection:?}"
        );
        checked += 1;
    }
    let (success, first, second) = exercise(Injection::Changed, true);
    assert!(!success);
    assert_eq!(first.as_deref(), Some("(new-first)\n"));
    assert_eq!(second.as_deref(), Some("(external)\n"));
    println!(
        "checked {checked} real filesystem traces; broken sequential variant has 1 counterexample"
    );
}
