// Prints, for each CNF file, a fingerprint of the preprocessed formula and the time preprocessing took.
use spinsat::{parser, preprocess};
use std::time::Instant;

fn fnv(h: &mut u64, x: u64) {
    for b in x.to_le_bytes() {
        *h ^= b as u64;
        *h = h.wrapping_mul(0x100000001b3);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let reps: usize = std::env::var("REPS").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
    for path in &args {
        let mut best = f64::INFINITY;
        let mut line = String::new();
        for _ in 0..reps {
            let raw = parser::parse_dimacs(path).unwrap();
            let nv = raw.num_vars;
            let rc = raw.into_raw_clauses();
            let m0 = rc.len();
            let t = Instant::now();
            let r = preprocess::preprocess_with_deadline(nv, rc, None);
            let secs = t.elapsed().as_secs_f64();
            best = best.min(secs);
            let mut h = 0xcbf29ce484222325u64;
            fnv(&mut h, r.num_vars as u64);
            for c in &r.clauses {
                fnv(&mut h, c.len() as u64);
                for &l in c {
                    fnv(&mut h, l as i64 as u64);
                }
            }
            for &v in &r.var_map {
                fnv(&mut h, v as u64);
            }
            let mut fixed = r.fixed_vars.clone();
            fixed.sort_unstable();
            for (v, b) in fixed {
                fnv(&mut h, v as u64);
                fnv(&mut h, b as u64);
            }
            for e in &r.bve_stack {
                fnv(&mut h, e.var as u64);
                for c in &e.original_clauses {
                    fnv(&mut h, c.len() as u64);
                    for &l in c {
                        fnv(&mut h, l as i64 as u64);
                    }
                }
            }
            let stats = format!("{:?}", r.stats);
            for b in stats.bytes() {
                fnv(&mut h, b as u64);
            }
            line = format!("{} n={} m={} -> n={} m={} hash={:016x} {}", path.rsplit('/').next().unwrap(), nv, m0, r.num_vars, r.clauses.len(), h, stats);
        }
        println!("{line} secs={best:.6}");
    }
}
