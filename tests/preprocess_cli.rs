//! The binary must not claim a model when preprocessing leaves an empty clause.

use std::io::Write;
use std::process::Command;

fn run(cnf: &str) -> (bool, String) {
    let mut file = tempfile::NamedTempFile::new().unwrap();
    file.write_all(cnf.as_bytes()).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_spinsat"))
        .arg(file.path())
        .output()
        .unwrap();
    (out.status.success(), String::from_utf8(out.stdout).unwrap())
}

/// `x and not x`: preprocessing eliminates every variable but keeps an empty clause.
#[test]
fn empty_clause_with_no_variables_left_is_not_satisfiable() {
    let (ok, stdout) = run("p cnf 1 2\n1 0\n-1 0\n");
    assert!(ok);
    assert_eq!(stdout.trim(), "s UNKNOWN");
}

/// Above 50,000 clauses subsumption is skipped, so variables survive next to the
/// empty clause. The solver cannot integrate an empty clause and used to panic.
#[test]
fn empty_clause_with_variables_left_does_not_reach_the_solver() {
    let mut cnf = String::from("p cnf 3 50004\n1 0\n-1 0\n");
    cnf.push_str(&"2 3 0\n-2 -3 0\n".repeat(25_001));
    let (ok, stdout) = run(&cnf);
    assert!(ok);
    assert_eq!(stdout.trim(), "s UNKNOWN");
}
