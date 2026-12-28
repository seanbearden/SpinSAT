//! Faults of the command line: each test failed before its fix.

use std::io::Write;
use std::process::{Command, Output};
use std::time::Instant;

use tempfile::NamedTempFile;

fn fixture(bytes: &[u8]) -> NamedTempFile {
    let mut file = NamedTempFile::new().unwrap();
    file.write_all(bytes).unwrap();
    file
}

fn run(file: &NamedTempFile, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_spinsat"))
        .arg(file.path())
        .args(args)
        .output()
        .unwrap()
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

const EASY: &[u8] = b"p cnf 3 3\n1 2 3 0\n-1 2 0\n-2 3 0\n";
/// Every assignment of two variables violates one clause.
const UNSAT: &[u8] = b"p cnf 2 4\n1 2 0\n1 -2 0\n-1 2 0\n-1 -2 0\n";

/// A value that could not be read used to be replaced silently: `--zeta 0,01` ran
/// with zeta 0.1, `--seed -1` with seed 42 and `--timeout 10s` with 5000 s.
#[test]
fn unreadable_option_values_are_errors() {
    let file = fixture(EASY);
    let cases: &[&[&str]] = &[
        &["--zeta", "0,01"],
        &["--zeta", "nan"],
        &["--zeta"],
        &["--seed", "-1"],
        &["--timeout", "10s"],
        &["--timeout", "nan"],
        &["--timeout", "-5"],
        &["--beta", "x"],
        &["--gamma", "inf"],
        &["--dt-min", "0"],
        &["--stagnation-patience", "1e3"],
        &["--restart-noise", ""],
        &["--proof"],
    ];
    for args in cases {
        let output = run(&file, args);
        assert_eq!(output.status.code(), Some(1), "{args:?}: {output:?}");
        assert!(output.stdout.is_empty(), "{args:?}: {output:?}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.contains(args[0]), "{args:?}: {stderr}");
    }
}

#[test]
fn two_input_files_are_an_error() {
    let file = fixture(EASY);
    let output = run(&file, &[file.path().to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
}

/// The solver stopped with UNKNOWN after 1000 restarts, however much of the time
/// limit was left.
#[test]
fn runs_until_the_time_limit() {
    let file = fixture(UNSAT);
    let start = Instant::now();
    let output = run(
        &file,
        &["--no-preprocess", "--stagnation-patience", "1", "--timeout", "3"],
    );
    assert_eq!(stdout(&output), "s UNKNOWN\n");
    let elapsed = start.elapsed().as_secs_f64();
    assert!(elapsed >= 3.0, "gave up after {elapsed:.2} s of 3 s");
}

/// Old benchmark files carry author names in Latin-1.
#[test]
fn comments_need_not_be_utf8() {
    let mut cnf = b"c caf\xe9 M\xfcller\n".to_vec();
    cnf.extend_from_slice(EASY);
    let output = run(&fixture(&cnf), &[]);
    assert!(stdout(&output).starts_with("s SATISFIABLE\n"), "{output:?}");
}
