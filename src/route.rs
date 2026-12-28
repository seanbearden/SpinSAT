//! Formula router for the Kissat + SpinSAT portfolio (`spinsat-hybrid`).
//!
//! The router reads a DIMACS CNF once and decides whether the formula looks
//! like random k-SAT, the only kind of formula on which SpinSAT's dynamics have
//! ever beaten a complete solver. Everything else goes to Kissat alone.
//!
//! A formula is "random-like" when all of these hold:
//! - every clause has the same width k, with 3 <= k <= 7;
//! - no clause repeats a variable (no duplicate literal, no tautology);
//! - at least [`MIN_VARS`] variables occur;
//! - the coefficient of variation of the variable degrees (occurrence counts)
//!   is within a factor [`CV_FACTOR`] of the Poisson value 1/sqrt(k M / N).
//!
//! In a random formula each of the k M literal slots picks a variable uniformly,
//! so a variable's degree is Binomial(kM, 1/N), close to Poisson with mean
//! lambda = kM/N, whose coefficient of variation is 1/sqrt(lambda). Structured
//! (industrial, crafted) formulas have heavy-tailed degrees and fail this test;
//! they also almost never have a single clause width.

use std::io::{self, BufRead};

/// Smallest clause width routed to SpinSAT.
pub const MIN_WIDTH: usize = 3;
/// Largest clause width routed to SpinSAT.
pub const MAX_WIDTH: usize = 7;
/// Fewest occurring variables routed to SpinSAT (smaller formulas are trivial for Kissat).
pub const MIN_VARS: usize = 50;
/// Allowed ratio between the measured and the Poisson coefficient of variation.
pub const CV_FACTOR: f64 = 1.5;

/// Why the router decided as it did.
#[derive(Debug, Clone, PartialEq)]
pub enum Reason {
    /// All tests passed.
    RandomLike,
    /// A clause width differs from the first clause's width (or the header is missing).
    MixedWidth,
    /// The common width is outside [MIN_WIDTH, MAX_WIDTH].
    WidthOutOfRange(usize),
    /// A clause repeats a variable.
    RepeatedVariable,
    /// Too few occurring variables.
    TooSmall(usize),
    /// The degree spread does not look Poisson.
    DegreeSpread { cv: f64, poisson_cv: f64 },
    /// No clauses at all.
    Empty,
}

/// The router's answer, with the formula kept when it is routed to SpinSAT
/// (the portfolio checks SpinSAT's model against it).
#[derive(Debug)]
pub struct Route {
    pub reason: Reason,
    pub num_vars: usize,
    pub num_clauses: usize,
    pub width: usize,
    /// Clauses as a flat list, each clause `width` literals, kept only when routed.
    pub clauses: Vec<i32>,
}

impl Route {
    /// True when the formula should get the SpinSAT lane.
    pub fn random_like(&self) -> bool {
        self.reason == Reason::RandomLike
    }
}

/// Read a DIMACS CNF and decide. Stops reading at the first clause whose width
/// differs, so a structured formula costs only the first few lines.
pub fn route<R: BufRead>(mut input: R) -> io::Result<Route> {
    let mut num_vars_header = 0usize;
    let mut width = 0usize;
    let mut clauses: Vec<i32> = Vec::new();
    let mut current: Vec<i32> = Vec::with_capacity(8);
    let mut line = String::new();
    let mut seen_header = false;

    let early = |reason: Reason, n: usize, m: usize, w: usize| Route {
        reason,
        num_vars: n,
        num_clauses: m,
        width: w,
        clauses: Vec::new(),
    };

    loop {
        line.clear();
        if input.read_line(&mut line)? == 0 {
            break;
        }
        let t = line.trim_start();
        if t.is_empty() || t.starts_with('c') || t.starts_with('%') {
            continue;
        }
        if t.starts_with('p') {
            let mut it = t.split_whitespace().skip(2);
            num_vars_header = it.next().and_then(|s| s.parse().ok()).unwrap_or(0);
            seen_header = true;
            continue;
        }
        if !seen_header {
            return Ok(early(Reason::MixedWidth, 0, 0, 0));
        }
        for tok in t.split_whitespace() {
            let lit: i64 = match tok.parse() {
                Ok(v) => v,
                Err(_) => return Ok(early(Reason::MixedWidth, num_vars_header, 0, 0)),
            };
            if lit != 0 {
                if lit.unsigned_abs() as usize > num_vars_header || current.len() > MAX_WIDTH {
                    // Wider than any routed width, or a literal beyond the header: not ours.
                    return Ok(early(
                        Reason::WidthOutOfRange(current.len() + 1),
                        num_vars_header,
                        clauses.len() / width.max(1),
                        width,
                    ));
                }
                current.push(lit as i32);
                continue;
            }
            // End of clause.
            let w = current.len();
            if width == 0 {
                if !(MIN_WIDTH..=MAX_WIDTH).contains(&w) {
                    return Ok(early(Reason::WidthOutOfRange(w), num_vars_header, 0, w));
                }
                width = w;
            } else if w != width {
                return Ok(early(
                    Reason::MixedWidth,
                    num_vars_header,
                    clauses.len() / width,
                    width,
                ));
            }
            for i in 0..w {
                for j in (i + 1)..w {
                    if current[i].abs() == current[j].abs() {
                        return Ok(early(
                            Reason::RepeatedVariable,
                            num_vars_header,
                            clauses.len() / width,
                            width,
                        ));
                    }
                }
            }
            clauses.extend_from_slice(&current);
            current.clear();
        }
    }
    if !current.is_empty() {
        // A last clause without its terminating 0 is still a clause in DIMACS practice.
        let w = current.len();
        if width != 0 && w != width {
            return Ok(early(
                Reason::MixedWidth,
                num_vars_header,
                clauses.len() / width,
                width,
            ));
        }
        clauses.extend_from_slice(&current);
    }
    if width == 0 || clauses.is_empty() {
        return Ok(early(Reason::Empty, num_vars_header, 0, 0));
    }
    let m = clauses.len() / width;

    let mut degree = vec![0u32; num_vars_header + 1];
    for &l in &clauses {
        degree[l.unsigned_abs() as usize] += 1;
    }
    let occurring: Vec<f64> = degree[1..]
        .iter()
        .filter(|&&d| d > 0)
        .map(|&d| d as f64)
        .collect();
    let n = occurring.len();
    if n < MIN_VARS {
        return Ok(early(Reason::TooSmall(n), num_vars_header, m, width));
    }
    let mean = occurring.iter().sum::<f64>() / n as f64;
    let var = occurring
        .iter()
        .map(|d| (d - mean) * (d - mean))
        .sum::<f64>()
        / n as f64;
    let cv = var.sqrt() / mean;
    // Poisson value from the header's N, so unused variables count as degree 0 the way
    // a random generator would produce them; conditioning on degree >= 1 changes it little
    // at the ratios that matter (lambda = k*M/N >= 9 for 3-SAT near threshold).
    let lambda = (width * m) as f64 / num_vars_header.max(1) as f64;
    let poisson_cv = 1.0 / lambda.sqrt();
    let reason = if cv <= poisson_cv * CV_FACTOR && cv >= poisson_cv / CV_FACTOR {
        Reason::RandomLike
    } else {
        Reason::DegreeSpread { cv, poisson_cv }
    };
    let routed = reason == Reason::RandomLike;
    Ok(Route {
        reason,
        num_vars: num_vars_header,
        num_clauses: m,
        width,
        clauses: if routed { clauses } else { Vec::new() },
    })
}

/// Check a model (1-based variable i is true iff `model[i]`) against flat clauses of one width.
pub fn model_satisfies(clauses: &[i32], width: usize, model: &[bool]) -> bool {
    clauses.chunks(width).all(|c| {
        c.iter().any(|&l| {
            let v = l.unsigned_abs() as usize;
            v < model.len() && model[v] == (l > 0)
        })
    })
}

/// Parse the `v` lines of a solver's output into a model of `num_vars` variables.
/// Returns None when a variable is missing or out of range.
pub fn parse_model(output: &str, num_vars: usize) -> Option<Vec<bool>> {
    let mut model = vec![false; num_vars + 1];
    let mut seen = vec![false; num_vars + 1];
    for line in output.lines() {
        let Some(rest) = line.strip_prefix('v') else {
            continue;
        };
        for tok in rest.split_whitespace() {
            let lit: i64 = tok.parse().ok()?;
            if lit == 0 {
                continue;
            }
            let v = lit.unsigned_abs() as usize;
            if v > num_vars {
                return None;
            }
            model[v] = lit > 0;
            seen[v] = true;
        }
    }
    // SpinSAT prints every variable; a missing one means a cut-off output.
    if seen[1..].iter().all(|&s| s) {
        Some(model)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn random_3sat(n: usize, m: usize, seed: u64) -> String {
        let mut s = seed;
        let mut next = || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s
        };
        let mut out = format!("p cnf {n} {m}\n");
        for _ in 0..m {
            let mut vs: Vec<usize> = Vec::new();
            while vs.len() < 3 {
                let v = (next() % n as u64) as usize + 1;
                if !vs.contains(&v) {
                    vs.push(v);
                }
            }
            for v in vs {
                let sign = if next() % 2 == 0 { "" } else { "-" };
                out.push_str(&format!("{sign}{v} "));
            }
            out.push_str("0\n");
        }
        out
    }

    #[test]
    fn random_3sat_is_routed() {
        let cnf = random_3sat(300, 1278, 0x9e3779b97f4a7c15);
        let r = route(cnf.as_bytes()).unwrap();
        assert!(r.random_like(), "{:?}", r.reason);
        assert_eq!(r.width, 3);
        assert_eq!(r.num_clauses, 1278);
        assert_eq!(r.clauses.len(), 3 * 1278);
    }

    #[test]
    fn mixed_width_is_not_routed() {
        let cnf = "p cnf 4 2\n1 2 3 0\n-1 4 0\n";
        let r = route(cnf.as_bytes()).unwrap();
        assert_eq!(r.reason, Reason::MixedWidth);
        assert!(r.clauses.is_empty());
    }

    #[test]
    fn binary_formula_is_not_routed() {
        let r = route("p cnf 3 2\n1 2 0\n-2 3 0\n".as_bytes()).unwrap();
        assert_eq!(r.reason, Reason::WidthOutOfRange(2));
    }

    #[test]
    fn wide_clause_stops_early() {
        let r = route("p cnf 9 1\n1 2 3 4 5 6 7 8 9 0\n".as_bytes()).unwrap();
        assert!(matches!(r.reason, Reason::WidthOutOfRange(_)));
    }

    #[test]
    fn repeated_variable_is_not_routed() {
        let r = route("p cnf 3 1\n1 -1 2 0\n".as_bytes()).unwrap();
        assert_eq!(r.reason, Reason::RepeatedVariable);
    }

    #[test]
    fn skewed_degrees_are_not_routed() {
        // Every clause contains variable 1: a hub, far from Poisson.
        let mut cnf = String::from("p cnf 200 600\n");
        for i in 0..600 {
            let a = 2 + (i % 199);
            let b = 2 + ((i * 7 + 3) % 199);
            let b = if b == a { 2 + ((b - 1) % 199) } else { b };
            cnf.push_str(&format!("1 {a} -{b} 0\n"));
        }
        let r = route(cnf.as_bytes()).unwrap();
        assert!(
            matches!(r.reason, Reason::DegreeSpread { .. }),
            "{:?}",
            r.reason
        );
    }

    #[test]
    fn tiny_formula_is_not_routed() {
        let r = route("p cnf 3 1\n1 2 3 0\n".as_bytes()).unwrap();
        assert_eq!(r.reason, Reason::TooSmall(3));
    }

    #[test]
    fn model_check_and_parse() {
        let clauses = vec![1, -2, 3, -1, 2, 3];
        let model = parse_model("s SATISFIABLE\nv 1 2 -3 0\n", 3).unwrap();
        assert!(model_satisfies(&clauses, 3, &model));
        let bad = parse_model("v -1 2 -3 0\n", 3).unwrap();
        assert!(!model_satisfies(&clauses, 3, &bad));
        assert!(parse_model("v 1 2 0\n", 3).is_none());
        assert!(parse_model("v 1 2 4 0\n", 3).is_none());
    }
}
