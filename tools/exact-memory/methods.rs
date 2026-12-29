// Steps of every method, old and new code taking turns in one program from the
// same state. Prints the median over turns of old/new time, with the quartiles,
// and stops if any number of the state differs in a single bit.
use std::time::Instant;
#[global_allocator]
static A: spinsat::aligned::CacheAligned = spinsat::aligned::CacheAligned;
macro_rules! side { ($m:ident, $c:ident) => { mod $m {
    use $c::{dmm::*, formula::Formula, integrator::*};
    pub struct Side { f: Formula, par: Params, s: DmmState, d: Derivatives, sc: ScratchBuffers, e: DerivEngine, fs: FsalState, pi: PiController, m: Method, with_pi: bool }
    impl Side {
        pub fn new(p: &str, m: &str) -> Side {
            let f: Formula = $c::parser::parse_dimacs(p).unwrap();
            let par = Params::default().with_auto_zeta(f.num_clauses() as f64 / f.num_vars as f64);
            let (s, d, sc, e, fs, pi) = {
                let mut s = DmmState::new(&f, 1, &par); s.init_short_memory(&f);
                let d = Derivatives::new(f.num_vars, f.num_clauses());
                let sc = ScratchBuffers::new(&f, &s);
                (s, d, sc, DerivEngine::Loop, FsalState::new(f.num_vars, f.num_clauses()), PiController::new(par.dt_min, par.dt_max))
            };
            Side { with_pi: m == "bs3", m: Method::from_str(m).unwrap(), f, par, s, d, sc, e, fs, pi }
        }
        pub fn size(&self) -> usize { self.f.num_clauses() }
        #[inline(never)]
        pub fn steps(&mut self, k: usize) { for _ in 0..k {
            if self.with_pi { bs3_step_with_pi(&self.f, &mut self.s, &self.par, &mut self.d, &mut self.sc, &mut self.fs, &mut self.pi, &mut self.e); }
            else { integration_step_with_engine(self.m, &self.f, &mut self.s, &self.par, &mut self.d, &mut self.sc, -1.0, &mut self.e); }
        } }
        pub fn bits(&self) -> Vec<u64> { self.s.v.iter().chain(&self.s.x_s).chain(&self.s.x_l).chain(&self.d.c_m).chain([&self.s.t]).map(|x| x.to_bits()).collect() }
    }
} } }
side!(old, spinsat_old);
side!(new, spinsat);
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let turns: usize = a[2].parse().unwrap();
    let work: f64 = a[3].parse().unwrap(); // clause-steps per turn
    print!("{:32}", a[1].rsplit('/').next().unwrap());
    for m in ["euler", "trapezoid", "rk4", "bs3", "strang"] {
        let (mut o, mut n) = (old::Side::new(&a[1], m), new::Side::new(&a[1], m));
        let k = ((work / o.size() as f64 / if m == "euler" { 1.0 } else { 4.0 }) as usize).max(2);
        o.steps(k); n.steps(k);
        let mut r = vec![]; let mut us = vec![];
        for t in 0..turns {
            let time = |f: &mut dyn FnMut()| { let t = Instant::now(); f(); t.elapsed().as_secs_f64() };
            let (x, y);
            if t % 2 == 0 { x = time(&mut || o.steps(k)); y = time(&mut || n.steps(k)); }
            else { y = time(&mut || n.steps(k)); x = time(&mut || o.steps(k)); }
            r.push(x / y); us.push(y / k as f64 * 1e6);
            assert!(o.bits() == n.bits(), "{m}: the states differ after turn {t}");
        }
        r.sort_by(f64::total_cmp); us.sort_by(f64::total_cmp);
        print!("  {m} {:.2} [{:.2}-{:.2}] {:.1}us", r[turns / 2], r[turns / 4], r[turns * 3 / 4], us[turns / 2]);
    }
    println!();
}
