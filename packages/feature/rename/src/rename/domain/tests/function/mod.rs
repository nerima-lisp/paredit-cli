use super::*;
use paredit_core_syntax::dialect::Dialect;
use paredit_core_syntax::sexpr::SymbolName;

macro_rules! assert_function_rename {
    (
        input: $input:expr,
        dialect: $dialect:expr,
        from: $from:expr,
        to: $to:expr,
        definitions: $definitions:expr,
        calls: $calls:expr,
        changed: $changed:expr,
        rewritten_contains: [$($fragment:expr),+ $(,)?]
    ) => {{
        let plan = plan_rename_function(RenameFunctionRequest {
            input: $input,
            dialect: $dialect,
            from: SymbolName::new($from).unwrap(),
            to: SymbolName::new($to).unwrap(),
        })
        .unwrap();

        assert_eq!(plan.definitions.len(), $definitions);
        assert_eq!(plan.calls.len(), $calls);
        assert_eq!(plan.changed, $changed);
        $(
            assert!(
                plan.rewritten.contains($fragment),
                "missing fragment `{}` in rewritten output: {}",
                $fragment,
                plan.rewritten
            );
        )+
    }};
}

mod generic_forms;
mod macro_forms;
mod property;
mod scoping;
mod setf_scoping;

#[test]
fn refuses_rename_when_a_let_binding_has_the_same_name() {
    let input = "(let ((foo 10)) (list foo 'foo #:foo (ext-pkg:foo foo) #'ext-pkg::foo))";
    let result = validate_rename_function_safety(
        &RenameFunctionRequest {
            input,
            dialect: Dialect::CommonLisp,
            from: SymbolName::new("foo").unwrap(),
            to: SymbolName::new("bar").unwrap(),
        },
        true,
    );
    assert!(result.is_err());
}

#[test]
fn refuses_qualified_names_and_local_bindings() {
    for input in [
        "(ext-pkg:foo 1)",
        "#'ext-pkg::foo",
        "(defun ext-pkg:foo () 1)",
        "(let* ((foo 1)) foo)",
        "(multiple-value-bind (foo) (values 1) foo)",
        "(destructuring-bind (foo) xs foo)",
        "(flet ((foo () 1)) (foo))",
        "(labels ((foo () 1)) (foo))",
        "(flet (((setf foo) (value object) value)) #'(setf foo))",
        "(labels (((setf foo) (value object) value)) #'(setf foo))",
        "(defmacro m () `(flet (((setf foo) (value object) value)) #'(setf foo)))",
        "`#(,(flet (((setf foo) (value object) value)) (foo)))",
    ] {
        let result = validate_rename_function_safety(
            &RenameFunctionRequest {
                input,
                dialect: Dialect::CommonLisp,
                from: SymbolName::new("foo").unwrap(),
                to: SymbolName::new("bar").unwrap(),
            },
            true,
        );
        assert!(
            matches!(result, Err(crate::error::RenameError::UnsafeFunctionRename)),
            "{input}: {result:?}"
        );
    }
}

#[test]
fn allows_value_bindings_not_selected_as_calls() {
    for input in [
        "(defun foo (foo) (list foo))",
        "(lambda (foo) foo)",
        "(defvar foo 1)",
        "'(flet (((setf foo) (value object) value)) #'(setf foo))",
        "(quote (flet (((setf foo) (value object) value)) #'(setf foo)))",
        "#((flet (((setf foo) (value object) value)) 1))",
    ] {
        let request = RenameFunctionRequest {
            input,
            dialect: Dialect::CommonLisp,
            from: SymbolName::new("foo").unwrap(),
            to: SymbolName::new("bar").unwrap(),
        };
        assert!(
            validate_rename_function_safety(&request, true).is_ok(),
            "{input}"
        );
    }
}
