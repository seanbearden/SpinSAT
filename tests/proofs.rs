//! A DRAT proof written with `--proof` must refute the input file itself.

use std::collections::HashMap;
use std::io::Write;
use std::process::Command;

use spinsat::dmm::Params;
use spinsat::formula::Formula;
use spinsat::solver::{solve, SolveResult, SolverConfig};
use spinsat::unsat_signal::SignalConfig;

struct Lcg(u64);

impl Lcg {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as usize % n
    }
}

/// Uniform random 3-SAT, far above the satisfiability threshold for `m > 5 n`.
fn random_3sat(n: usize, m: usize, seed: u64) -> Vec<Vec<i32>> {
    let mut rng = Lcg(seed);
    (0..m)
        .map(|_| {
            let mut clause: Vec<i32> = Vec::new();
            while clause.len() < 3 {
                let var = rng.below(n) as i32 + 1;
                if clause.iter().all(|l| l.abs() != var) {
                    clause.push(if rng.below(2) == 0 { var } else { -var });
                }
            }
            clause
        })
        .collect()
}

/// Read binary DRAT: `a` or `d`, then variable-length literals ending in 0.
fn parse_binary_drat(bytes: &[u8]) -> Vec<(bool, Vec<i32>)> {
    let mut steps = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let add = match bytes[i] {
            b'a' => true,
            b'd' => false,
            other => panic!("byte {i} is {other}, not a proof step"),
        };
        i += 1;
        let mut lits = Vec::new();
        loop {
            let (mut code, mut shift) = (0u64, 0);
            loop {
                let byte = bytes[i];
                i += 1;
                code |= u64::from(byte & 127) << shift;
                shift += 7;
                if byte < 128 {
                    break;
                }
            }
            if code == 0 {
                break;
            }
            let var = (code >> 1) as i32;
            lits.push(if code & 1 == 1 { -var } else { var });
        }
        steps.push((add, lits));
    }
    steps
}

/// Does unit propagation from the negation of `lemma` reach a conflict?
fn is_rup(clauses: &[Vec<i32>], lemma: &[i32]) -> bool {
    let mut value: HashMap<i32, bool> = HashMap::new();
    for &lit in lemma {
        value.insert(lit, false);
        value.insert(-lit, true);
    }
    loop {
        let mut changed = false;
        for clause in clauses {
            if clause.iter().any(|l| value.get(l) == Some(&true)) {
                continue;
            }
            let mut open = clause.iter().filter(|l| !value.contains_key(l));
            match (open.next(), open.next()) {
                (None, _) => return true,
                (Some(&lit), None) => {
                    value.insert(lit, true);
                    value.insert(-lit, false);
                    changed = true;
                }
                _ => {}
            }
        }
        if !changed {
            return false;
        }
    }
}

/// Every lemma follows by unit propagation and the empty clause is reached.
/// Deletions are ignored, which can only make more lemmas checkable. All lemmas
/// CaDiCaL writes for these small formulas are of this kind.
fn refutes(input: &[Vec<i32>], proof: &[u8]) -> Result<(), String> {
    let mut clauses = input.to_vec();
    for (add, lemma) in parse_binary_drat(proof) {
        if !add {
            continue;
        }
        if !is_rup(&clauses, &lemma) {
            return Err(format!("lemma {lemma:?} does not follow from the input"));
        }
        if lemma.is_empty() {
            return Ok(());
        }
        clauses.push(lemma);
    }
    if is_rup(&clauses, &[]) {
        Ok(())
    } else {
        Err("the proof never reaches a contradiction".into())
    }
}

#[test]
fn checker_accepts_and_rejects() {
    let unsat = [vec![1, 2], vec![1, -2], vec![-1, 2], vec![-1, -2]];
    // Lemma "1", then the empty clause.
    assert!(refutes(&unsat, &[b'a', 2, 0, b'a', 0]).is_ok());
    // The same proof for a formula it does not refute.
    assert!(refutes(&unsat[1..], &[b'a', 2, 0, b'a', 0]).is_err());
}

/// Preprocessing renumbers the variables and drops clauses, so a proof about the
/// reduced formula says nothing about the input.
#[test]
fn proof_is_about_the_input_file_not_the_preprocessed_formula() {
    for seed in 0..3 {
        // The unit clause makes preprocessing remove a variable.
        let mut clauses = random_3sat(50, 260, seed);
        clauses.push(vec![7]);
        let mut cnf = tempfile::NamedTempFile::new().unwrap();
        writeln!(cnf, "p cnf 50 {}", clauses.len()).unwrap();
        for c in &clauses {
            writeln!(cnf, "{} {} 0", c[0], c[1..].iter().map(|l| l.to_string()).collect::<Vec<_>>().join(" ")).unwrap();
        }
        let proof = tempfile::NamedTempFile::new().unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_spinsat"))
            .args(["--cdcl-fallback", "--timeout", "20", "--stagnation-patience", "1", "--proof"])
            .arg(proof.path())
            .arg(cnf.path())
            .output()
            .unwrap();
        assert_eq!(output.stdout, b"s UNSATISFIABLE\n", "seed {seed}: {output:?}");
        let bytes = std::fs::read(proof.path()).unwrap();
        refutes(&clauses, &bytes).unwrap_or_else(|e| panic!("seed {seed}: {e}"));
    }
}

/// Literals CaDiCaL fixed in an earlier, unfinished call are not in the input. The
/// next call used to take them as clauses, and its proof then started from them.
#[test]
fn proof_does_not_assume_literals_learned_in_an_earlier_call() {
    for seed in [1, 3, 4, 9] {
        let clauses = random_3sat(100, 480, seed);
        let mut formula = Formula::new(100, clauses.clone());
        let proof = tempfile::NamedTempFile::new().unwrap();
        let config = SolverConfig {
            timeout_secs: 2.0,
            stagnation_check_interval: 20,
            stagnation_patience: u32::MAX,
            max_restarts: 200,
            enable_unsat_detection: true,
            signal_config: SignalConfig {
                warmup_checks: 1,
                stagnation_patience: 2,
                ..Default::default()
            },
            // Enough to fix some variables, too little to finish.
            cdcl_conflict_budget: 150,
            // The last word: an unlimited call on whatever the formula is by then.
            cdcl_fallback: true,
            proof_path: Some(proof.path().to_str().unwrap().into()),
            ..Default::default()
        };
        let result = solve(&mut formula, &Params::default(), &config);
        assert!(matches!(result, SolveResult::Unsat), "seed {seed}");
        let bytes = std::fs::read(proof.path()).unwrap();
        refutes(&clauses, &bytes).unwrap_or_else(|e| {
            panic!("seed {seed}, {} clauses at the end: {e}", formula.num_clauses())
        });
    }
}
