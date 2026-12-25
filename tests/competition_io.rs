use std::collections::HashSet;
use std::io::Write;
use std::process::{Command, Output};

use spinsat::parser::parse_dimacs;
use tempfile::NamedTempFile;

fn fixture(cnf: &str) -> NamedTempFile {
    let mut file = NamedTempFile::new().unwrap();
    file.write_all(cnf.as_bytes()).unwrap();
    file
}

fn run(file: &NamedTempFile, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_spinsat"))
        .args(args)
        .arg(file.path())
        .output()
        .unwrap()
}

#[test]
fn invalid_dimacs_is_rejected_with_a_diagnostic_and_nonzero_exit() {
    // The declared variable count is an upper bound. A wrong clause count is
    // only a warning (see header_clause_count_is_a_warning).
    // Bad tokens, missing headers and unsupported formats must not be ignored.
    let cases = [
        (
            "too few declared variables",
            "p cnf 0 1\n1 0\n",
            "exceeds declared variable count 0",
        ),
        (
            "negative out-of-range literal",
            "p cnf 2 1\n-3 0\n",
            "Literal -3 on line 2",
        ),
        (
            "minimum i32 literal",
            "p cnf 2 1\n-2147483648 0\n",
            "Literal -2147483648 on line 2",
        ),
        (
            "unrepresentable variable count",
            "p cnf 2147483648 0\n",
            "Invalid variable count",
        ),
        (
            "bad literal",
            "p cnf 2 1\n1 nope 0\n",
            "Invalid literal 'nope' on line 2",
        ),
        (
            "not a standalone SATLIB marker",
            "p cnf 1 1\n1 0\n%garbage\n-1 0\n",
            "Invalid literal '%garbage' on line 3",
        ),
        ("missing header", "1 -2 0\n", "No 'p cnf' header"),
        ("empty file", "", "No 'p cnf' header"),
        (
            "non-CNF format",
            "p wcnf 2 1\n1 2 0\n",
            "Expected a 'p cnf' header",
        ),
        (
            "duplicate header",
            "p cnf 1 1\np cnf 1 1\n1 0\n",
            "Duplicate 'p cnf' header",
        ),
        ("missing clause count", "p cnf 1\n", "Invalid clause count"),
        (
            "extra header field",
            "p cnf 1 1 extra\n1 0\n",
            "Unexpected field in header",
        ),
        (
            "data before header",
            "1 0\np cnf 1 1\n1 0\n",
            "No 'p cnf' header before data",
        ),
    ];
    for (case, cnf, diagnostic) in cases {
        let file = fixture(cnf);
        let Err(error) = parse_dimacs(file.path()) else {
            panic!("{case}: reader accepted invalid input");
        };
        assert!(error.contains(diagnostic), "{case}: {error}");

        let output = run(&file, &[]);
        assert_eq!(output.status.code(), Some(1), "{case}: {output:?}");
        assert_eq!(output.stdout, b"s UNKNOWN\n", "{case}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.contains("Error parsing"), "{case}: {stderr}");
        assert!(stderr.contains(diagnostic), "{case}: {stderr}");
    }
}

#[test]
fn empty_clause_proves_unsatisfiability() {
    let file = fixture("p cnf 1 2\n1 0\n0\n");
    for args in [&[][..], &["--no-preprocess"][..]] {
        let output = run(&file, args);
        assert_eq!(output.status.code(), Some(0), "{args:?}: {output:?}");
        assert_eq!(output.stdout, b"s UNSATISFIABLE\n", "{args:?}");
    }

    // Contradictory units create an empty clause during preprocessing, not SAT
    // even if no variables remain afterward.
    let file = fixture("p cnf 1 2\n1 0\n-1 0\n");
    let output = run(&file, &[]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    // Derived, not read: no proof is written, so the answer is UNKNOWN.
    assert_eq!(output.stdout, b"s UNKNOWN\n");
}

#[test]
fn header_clause_count_is_a_warning() {
    // Old benchmark files often state a wrong count. Every clause in the file
    // is still read and the model must satisfy all of them.
    for cnf in ["p cnf 2 5\n1 0\n-2 0\n", "p cnf 2 1\n1 0\n-2 0\n"] {
        let file = fixture(cnf);
        let formula = parse_dimacs(file.path()).unwrap();
        assert_eq!(formula.into_raw_clauses(), [vec![1], vec![-2]]);
        let output = run(&file, &[]);
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert!(stdout.starts_with("s SATISFIABLE\nv 1 -2 0"), "{stdout}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.contains("Warning: header says"), "{stderr}");
    }
}

#[test]
fn exhausted_time_budget_prints_only_unknown() {
    // Contradictory units cannot yield a model before the first time check.
    // A zero budget is already expired, independent of machine speed.
    let output = run(
        &fixture("p cnf 1 2\n1 0\n-1 0\n"),
        &["--no-preprocess", "--timeout", "0", "--seed", "42"],
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(output.stdout, b"s UNKNOWN\n");
}

fn check_model(output: Output, num_vars: usize, clauses: &[Vec<i32>], context: &str) -> usize {
    // Both main.rs SAT paths currently return 0, not 10. run.sh uses exec,
    // so it does not translate the bundled binary's status.
    assert_eq!(output.status.code(), Some(0), "{context}: {output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    let mut lines = stdout.lines();
    assert_eq!(lines.next(), Some("s SATISFIABLE"), "{context}: {stdout:?}");

    let mut seen = HashSet::new();
    let mut model = HashSet::new();
    let mut model_lines = 0;
    for line in lines {
        model_lines += 1;
        assert!(line.len() < 4096, "{context}: overlong model line");
        let literals = line
            .strip_suffix(" 0")
            .and_then(|line| line.strip_prefix('v'))
            .filter(|tail| tail.is_empty() || tail.starts_with(' '))
            .unwrap_or_else(|| panic!("{context}: invalid model line {line:?}"))
            .trim();
        assert!(
            !literals.is_empty() || num_vars == 0,
            "{context}: empty model line"
        );
        for token in literals.split_whitespace() {
            let lit: i32 = token.parse().unwrap();
            let var = lit.unsigned_abs() as usize;
            assert!(
                (1..=num_vars).contains(&var),
                "{context}: unexpected literal {lit}"
            );
            assert!(seen.insert(var), "{context}: variable {var} repeated");
            model.insert(lit);
        }
    }
    assert!(model_lines > 0, "{context}: no model lines");
    assert_eq!(seen.len(), num_vars, "{context}: missing variables");
    for clause in clauses {
        assert!(
            clause.iter().any(|lit| model.contains(lit)),
            "{context}: model does not satisfy {clause:?}: {stdout}"
        );
    }
    model_lines
}

#[test]
fn long_model_wraps_and_includes_unused_original_variables() {
    let file = fixture("p cnf 3000 1\n-2000 0\n");
    for args in [&[][..], &["--no-preprocess"][..]] {
        let lines = check_model(run(&file, args), 3000, &[vec![-2000]], "long model");
        assert!(lines > 1, "{args:?}: model did not wrap");
    }
}

#[test]
fn zero_variable_model_has_a_terminator() {
    let file = fixture("p cnf 0 0\n");
    for args in [&[][..], &["--no-preprocess"][..]] {
        assert_eq!(check_model(run(&file, args), 0, &[], "zero variables"), 1);
    }
}

#[test]
fn seeded_models_satisfy_every_original_clause() {
    fn next(state: &mut u64) -> u64 {
        *state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
        *state >> 32
    }

    const VARS: usize = 8;
    for seed in 1..=52 {
        let mut state = seed;
        let width = 2 + (seed as usize - 1) % 4;
        let num_clauses = 10 + seed as usize % 7;
        let planted = [(); VARS].map(|()| next(&mut state).is_multiple_of(2));
        let mut cnf = format!("p cnf {VARS} {num_clauses}\n");
        let mut clauses = Vec::new();
        for _ in 0..num_clauses {
            let mut vars = [1, 2, 3, 4, 5, 6, 7, 8];
            let mut clause = Vec::new();
            for i in 0..width {
                let other = i + next(&mut state) as usize % (VARS - i);
                vars.swap(i, other);
                let var = vars[i];
                // Plant one satisfied literal; choose the other signs independently.
                let positive = if i == 0 {
                    planted[var as usize - 1]
                } else {
                    next(&mut state).is_multiple_of(2)
                };
                clause.push(if positive { var } else { -var });
            }
            for lit in &clause {
                cnf.push_str(&format!("{lit} "));
            }
            cnf.push_str("0\n");
            clauses.push(clause);
        }
        let file = fixture(&cnf);
        let seed_arg = seed.to_string();
        let mut args = vec!["--seed", &seed_arg];
        for preprocess in [true, false] {
            if !preprocess {
                args.push("--no-preprocess");
            }
            let context = format!("seed {seed}, width {width}, preprocess={preprocess}");
            check_model(run(&file, &args), VARS, &clauses, &context);
        }
    }
}
