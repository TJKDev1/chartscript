//! What the tests share: scripts made from a few lines of code, and compiling them.

use chartscript_check::check;
use chartscript_syntax::parse;
use chartscript_vm::{CompileError, InputValue, Program, Settings, compile};

/// `code` as a whole indicator. Its first line is line 3.
pub(crate) fn script(code: &str) -> String {
    format!("chartscript 1\nindicator \"t\"\n{code}\n")
}

/// Compiles `source`, which has no errors, with the settings `values` for the inputs named.
pub(crate) fn compile_source(
    source: &str,
    values: &[(&str, InputValue)],
) -> Result<Program, CompileError> {
    let tree = parse(source).unwrap();
    let checked = check(&tree);
    let messages: Vec<String> = checked
        .errors()
        .iter()
        .map(|error| error.message(source).to_string())
        .collect();
    assert_eq!(messages, Vec::<String>::new(), "the checker takes {source}");
    let mut settings = Settings::new();
    for (name, value) in values {
        let declared = checked
            .names()
            .declarations()
            .iter()
            .find(|found| found.name.text(source) == *name)
            .unwrap();
        let id = checked.names().declared_by(declared.node).unwrap();
        settings.set(id, *value);
    }
    compile(&checked, &settings)
}

/// Compiles `code`, the body of an indicator, with every input at its default.
pub(crate) fn compile_code(code: &str) -> Program {
    let source = script(code);
    match compile_source(&source, &[]) {
        Ok(program) => program,
        Err(error) => panic!("{}\n{code}", error.located(&source)),
    }
}

/// The error of `code`, as a user sees it, with the settings `values` for the inputs named.
pub(crate) fn error_with(code: &str, values: &[(&str, InputValue)]) -> String {
    let source = script(code);
    match compile_source(&source, values) {
        Ok(program) => panic!("this compiles:\n{code}\n{}", program.listing()),
        Err(error) => error.located(&source).to_string(),
    }
}

/// The error of `code`, as a user sees it, with every input at its default.
pub(crate) fn error_of(code: &str) -> String {
    error_with(code, &[])
}
