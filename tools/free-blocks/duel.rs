//! One file, both versions of the solver's Euler step, in turns of a few
//! milliseconds from the same start. Prints the CPU time per step of each and the
//! median over turns of old/new, and checks that both end in the same state.
//! duel <file.cnf> <turns> [clause-steps per turn]
macro_rules! side {
    ($name:ident, $c:ident) => {
        mod $name {
            use $c::{dmm::*, formula::Formula, integrator::euler_step, parser, preprocess};
            pub struct Side { pub f: Formula, s: DmmState, d: Derivatives, p: Params }
            impl Side {
                pub fn new(path: &str) -> Side {
                    let raw = parser::parse_dimacs(path).unwrap();
                    let n = raw.num_vars;
                    let r = preprocess::preprocess_with_deadline(n, raw.into_raw_clauses(), None);
                    let f = Formula::new(r.num_vars, r.clauses.clone());
                    let p = Params::default().with_auto_zeta(f.num_clauses() as f64 / f.num_vars as f64);
                    let mut s = DmmState::new(&f, 1, &p);
                    s.init_short_memory(&f);
                    let d = Derivatives::new(f.num_vars, f.num_clauses());
                    Side { f, s, d, p }
                }
                pub fn turn(&mut self, steps: usize) -> f64 {
                    let t = crate::cpu();
                    for _ in 0..steps { euler_step(&self.f, &mut self.s, &self.p, &mut self.d, -1.0); }
                    (crate::cpu() - t) / steps as f64
                }
                pub fn bits(&self) -> Vec<u64> {
                    let s = &self.s;
                    s.v.iter().chain(&s.x_s).chain(&s.x_l).chain(&s.alpha_m).chain([&s.t]).map(|x| x.to_bits()).collect()
                }
            }
        }
    };
}
side!(old, spinsat_old);
side!(new, spinsat);
fn cpu() -> f64 {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut t) };
    t.tv_sec as f64 + t.tv_nsec as f64 * 1e-9
}
fn q(v: &mut [f64], p: f64) -> f64 { v.sort_by(|a, b| a.total_cmp(b)); v[((v.len() - 1) as f64 * p) as usize] }
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let turns: usize = a[2].parse().unwrap();
    let work: f64 = a.get(3).map_or(1e6, |s| s.parse().unwrap());
    let (mut o, mut n) = (old::Side::new(&a[1]), new::Side::new(&a[1]));
    let m = n.f.num_clauses();
    let steps = ((work / m as f64) as usize).max(1);
    let (mut to, mut tn, mut r) = (vec![], vec![], vec![]);
    o.turn(steps); n.turn(steps);
    for i in 0..turns {
        let (x, y);
        if i % 2 == 0 { x = o.turn(steps); y = n.turn(steps); } else { y = n.turn(steps); x = o.turn(steps); }
        to.push(x); tn.push(y); r.push(x / y);
    }
    assert_eq!(o.bits(), n.bits(), "states differ");
    let name = a[1].rsplit('/').next().unwrap();
    println!("{{\"file\":\"{name}\",\"kernel\":\"{}\",\"vars\":{},\"clauses\":{m},\"steps\":{},\"old_us\":{:.3},\"new_us\":{:.3},\"gain\":{:.4},\"q1\":{:.4},\"q3\":{:.4},\"same_state\":true}}",
        spinsat::kernel::Kernel::best().name(), n.f.num_vars, steps * (turns + 1), q(&mut to, 0.5) * 1e6, q(&mut tn, 0.5) * 1e6, q(&mut r, 0.5), q(&mut r, 0.25), q(&mut r, 0.75));
}
