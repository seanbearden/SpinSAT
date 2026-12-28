//! One file, both versions of the solver's Euler step, in turns of a few
//! milliseconds from the same start. Prints the CPU time per step of each and the
//! median over turns of old/new, and checks that both end in the same state.
//! duel <file.cnf> <turns> [clause-steps per turn]
macro_rules! side {
    ($name:ident, $c:ident) => {
        mod $name {
            use $c::{dmm::*, formula::Formula, integrator::euler_step, fast::{FastEuler, FastLayout}, parser, preprocess};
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
                /// Alternative to `turn` for the fast kernel: its own state, kept by the caller.
                pub fn layout(&self) -> &'static FastLayout { Box::leak(Box::new(FastLayout::build(&self.f).unwrap())) }
                pub fn fast(&self, lay: &'static FastLayout) -> FastEuler<'static> { FastEuler::new(lay, &self.s, &self.p) }
                pub fn fast_turn(&mut self, f: &mut FastEuler<'static>, steps: usize) -> f64 {
                    let t = crate::cpu();
                    for _ in 0..steps { f.step(&mut self.s, &self.p, &mut self.d); }
                    (crate::cpu() - t) / steps as f64
                }
                pub fn store(&mut self, f: &FastEuler<'static>) { f.store(&mut self.s, &mut self.d); }
                pub fn bits(&self) -> Vec<u64> {
                    let s = &self.s;
                    s.v.iter().chain(&s.x_s).chain(&s.x_l).chain(&s.alpha_m).chain([&s.t]).map(|x| x.to_bits()).collect()
                }
            }
        }
    };
}
side!(old2, spinsat_old2);
side!(old, spinsat_old);
side!(new, spinsat);
fn cpu() -> f64 {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut t) };
    t.tv_sec as f64 + t.tv_nsec as f64 * 1e-9
}
/// The new version alone gets cache-line-aligned buffers, as its program does.
struct Switch;
static NEW: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
unsafe impl std::alloc::GlobalAlloc for Switch {
    unsafe fn alloc(&self, l: std::alloc::Layout) -> *mut u8 {
        if NEW.load(std::sync::atomic::Ordering::Relaxed) { spinsat::aligned::CacheAligned.alloc(l) } else { std::alloc::System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: std::alloc::Layout) { std::alloc::System.dealloc(p, l) } // free() either way
}
#[global_allocator]
static ALLOCATOR: Switch = Switch;
fn aligned<T>(f: impl FnOnce() -> T) -> T {
    NEW.store(true, std::sync::atomic::Ordering::Relaxed);
    let x = f();
    NEW.store(false, std::sync::atomic::Ordering::Relaxed);
    x
}
fn q(v: &mut [f64], p: f64) -> f64 { v.sort_by(|a, b| a.total_cmp(b)); v[((v.len() - 1) as f64 * p) as usize] }
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let turns: usize = a[2].parse().unwrap();
    let work: f64 = a.get(3).map_or(1e6, |s| s.parse().unwrap());
    let fast = std::env::var("FAST").is_ok();
    let (mut p, mut o, mut n) = (old2::Side::new(&a[1]), old::Side::new(&a[1]), aligned(|| new::Side::new(&a[1])));
    let (lp, lo, ln) = (p.layout(), o.layout(), aligned(|| n.layout()));
    let (mut fp, mut fo, mut fn_) = (p.fast(lp), o.fast(lo), aligned(|| n.fast(ln)));
    let m = n.f.num_clauses();
    let steps = ((work / m as f64) as usize).max(1);
    let mut t = [vec![], vec![], vec![]];
    for i in 0..=turns {
        let mut x = [0.0; 3];
        for k in 0..3 {
            let side = (i + k) % 3;
            x[side] = match (side, fast) {
                (0, false) => p.turn(steps), (1, false) => o.turn(steps), (_, false) => aligned(|| n.turn(steps)),
                (0, true) => p.fast_turn(&mut fp, steps), (1, true) => o.fast_turn(&mut fo, steps), (_, true) => aligned(|| n.fast_turn(&mut fn_, steps)),
            };
        }
        if i > 0 { for k in 0..3 { t[k].push(x[k]); } }
    }
    if fast { p.store(&fp); o.store(&fo); n.store(&fn_); }
    assert_eq!(o.bits(), n.bits(), "states differ"); assert_eq!(p.bits(), n.bits(), "states differ");
    let mut vs_before: Vec<f64> = (0..turns).map(|i| t[0][i] / t[2][i]).collect();
    let mut vs_main: Vec<f64> = (0..turns).map(|i| t[1][i] / t[2][i]).collect();
    let k = spinsat::kernel::Kernel::best();
    println!("{{\"file\":\"{}\",\"kernel\":\"{}\",\"fast\":{fast},\"reads\":\"{:?}\",\"vars\":{},\"clauses\":{m},\"steps\":{},\"before95_us\":{:.3},\"main_us\":{:.3},\"new_us\":{:.3},\"vs_before95\":{:.4},\"vs_main\":{:.4},\"same_state\":true}}",
        a[1].rsplit('/').next().unwrap(), k.name(), spinsat::kernel::Reads::best(k), n.f.num_vars, steps * (turns + 1),
        q(&mut t[0], 0.5) * 1e6, q(&mut t[1], 0.5) * 1e6, q(&mut t[2], 0.5) * 1e6, q(&mut vs_before, 0.5), q(&mut vs_main, 0.5));
}
