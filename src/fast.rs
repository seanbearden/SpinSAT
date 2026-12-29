//! The fast Euler step: 32-bit floats, sixteen clauses at a time.
//!
//! **This kernel changes rounding.** `crate::kernel` returns the same bits as
//! the plain loop of v0.5.15; this one does not. It computes the same
//! equations in single precision and adds the terms of each variable in a
//! different order, so a run takes a different trajectory and a different
//! number of steps. It is off unless `SolverConfig::fast_kernel` is set
//! (`--fast-kernel`). What was measured about its solve rates is in
//! `docs/kernels.md`.
//!
//! What makes it fast:
//!
//! * clauses of up to six literals are regrouped into blocks of sixteen
//!   that share no variable, so one instruction can read sixteen voltages and
//!   one can add sixteen terms into `dv` without two of them colliding
//!   (clauses of up to three literals and of four to six go in separate
//!   blocks; anything else is done one clause at a time);
//! * 32-bit numbers, so a 512-bit register holds sixteen clauses, not eight;
//! * the memory update reuses the `C_m` of the derivative pass, and the
//!   count of violated clauses comes out of the same pass.
//!
//! There are three implementations of the step: `step_portable` and, on
//! x86-64, `step_avx2` (a block as two halves of eight clauses) and
//! `step_avx512` (a block at once). They perform the same single-precision
//! operations in the same order and return the same bits, so a run with
//! `--fast-kernel` is the same on every machine. The portable one exists for
//! that, and for testing; it is not fast.
//!
//! State lives here in block order while an attempt runs. `store` writes it
//! back to the solver's 64-bit `DmmState` whenever the solver needs to look.

use crate::dmm::{Derivatives, DmmState, Params};
use crate::formula::Formula;
use crate::kernel::{Kernel, Reads};

/// Clauses per block: the number of 32-bit lanes in a 512-bit register.
const LANES: usize = 16;
/// Marks a lane that holds no clause.
const NONE: u32 = u32::MAX;
/// Open blocks the packer chooses among.
const SLOTS: usize = 32;

/// Blocks of sixteen clauses that share no variable, each clause with up to
/// `k` literals.
#[derive(Debug)]
struct Blocks {
    /// Literal slots per clause.
    k: usize,
    /// Variable of literal slot j of each lane. A missing literal points at
    /// the "false" pad variable, a lane without a clause at the "true" one.
    idx: Vec<Vec<u32>>,
    /// Sign bit of an f32 where the literal is negated, else 0.
    sign: Vec<Vec<u32>>,
    /// Clause of each lane, or `NONE`.
    clause: Vec<u32>,
}

/// Fills `Blocks` greedily, choosing among `SLOTS` open blocks.
struct Packer {
    blocks: Blocks,
    /// `used[x]` has bit s set while variable x is in open block s.
    used: Vec<u32>,
    open: Vec<Vec<u32>>,
    pad_true: u32,
    pad_false: u32,
}

impl Packer {
    fn new(k: usize, n: usize, pad_true: u32, pad_false: u32) -> Packer {
        Packer {
            blocks: Blocks { k, idx: vec![Vec::new(); k], sign: vec![Vec::new(); k], clause: Vec::new() },
            used: vec![0; n],
            open: (0..SLOTS).map(|_| Vec::with_capacity(LANES)).collect(),
            pad_true,
            pad_false,
        }
    }

    /// Put clause `c` (its literals at `starts[c]..starts[c + 1]`, all on
    /// different variables) into the fullest open block it fits in, else an
    /// empty one, else close the fullest block and start again in its place.
    fn add(&mut self, c: usize, starts: &[usize], lits: &[u32]) {
        let l = &lits[starts[c]..starts[c + 1]];
        let taken = l.iter().fold(0u32, |acc, &x| acc | self.used[(x >> 1) as usize]);
        let mut best: Option<usize> = None;
        for (s, block) in self.open.iter().enumerate() {
            if taken >> s & 1 == 0 && best.is_none_or(|b| block.len() > self.open[b].len()) {
                best = Some(s);
            }
        }
        let s = match best {
            Some(s) => s,
            None => {
                let s = (0..SLOTS).max_by_key(|&s| self.open[s].len()).unwrap();
                self.close(s, starts, lits);
                s
            }
        };
        self.open[s].push(c as u32);
        for &x in l {
            self.used[(x >> 1) as usize] |= 1 << s;
        }
        if self.open[s].len() == LANES {
            self.close(s, starts, lits);
        }
    }

    /// Append open block `s` as sixteen lanes and free its variables.
    fn close(&mut self, s: usize, starts: &[usize], lits: &[u32]) {
        if self.open[s].is_empty() {
            return;
        }
        for j in 0..LANES {
            match self.open[s].get(j) {
                Some(&c) => {
                    let l = &lits[starts[c as usize]..starts[c as usize + 1]];
                    for k in 0..self.blocks.k {
                        match l.get(k) {
                            Some(&x) => {
                                self.used[(x >> 1) as usize] &= !(1 << s);
                                self.blocks.idx[k].push(x >> 1);
                                self.blocks.sign[k].push((x & 1) << 31);
                            }
                            None => {
                                self.blocks.idx[k].push(self.pad_false);
                                self.blocks.sign[k].push(0);
                            }
                        }
                    }
                    self.blocks.clause.push(c);
                }
                None => {
                    for k in 0..self.blocks.k {
                        self.blocks.idx[k].push(self.pad_true);
                        self.blocks.sign[k].push(0);
                    }
                    self.blocks.clause.push(NONE);
                }
            }
        }
        self.open[s].clear();
    }

    fn finish(mut self, starts: &[usize], lits: &[u32]) -> Blocks {
        for s in 0..SLOTS {
            self.close(s, starts, lits);
        }
        self.blocks
    }
}

/// Where each clause sits for the fast step. Built once per formula.
///
/// The per-clause arrays of `FastEuler` follow this order: the lanes of the
/// 3-literal blocks, the lanes of the 6-literal blocks, then the clauses done
/// one at a time.
#[derive(Debug)]
pub struct FastLayout {
    /// Variables and clauses of the formula.
    n: usize,
    m: usize,
    /// `n` rounded up to a multiple of 16. Voltage entries `n..n16` stay 0.
    n16: usize,
    /// Clauses of one to three literals on different variables.
    b3: Blocks,
    /// Clauses of four to six literals on different variables.
    b6: Blocks,
    /// Clauses done one at a time: more than six literals, a repeated
    /// variable, or no literal at all.
    wide: Vec<u32>,
    /// Literals of those clauses, `variable << 1 | negated`, and where each
    /// one starts.
    wide_lits: Vec<u32>,
    wide_starts: Vec<u32>,
    /// Length of the per-clause arrays, a multiple of 16.
    mem: usize,
}

impl FastLayout {
    /// Pad variable held at +1: a literal on it is true (value 0).
    fn pad_true(&self) -> usize {
        self.n16
    }

    /// Pad variable held at -1: a literal on it is false (value 1).
    fn pad_false(&self) -> usize {
        self.n16 + 1
    }

    /// Lanes of the 3-literal blocks, and of both kinds of block together.
    fn lanes3(&self) -> usize {
        self.b3.clause.len()
    }

    fn lanes(&self) -> usize {
        self.b3.clause.len() + self.b6.clause.len()
    }

    /// Share of block lanes that hold a clause.
    pub fn fill(&self) -> f64 {
        if self.lanes() == 0 {
            return 1.0;
        }
        self.counts().0 as f64 / self.lanes() as f64
    }

    /// Clauses in blocks and clauses done one at a time.
    pub fn counts(&self) -> (usize, usize) {
        let held = |b: &Blocks| b.clause.iter().filter(|&&c| c != NONE).count();
        (held(&self.b3) + held(&self.b6), self.wide.len())
    }

    pub(crate) fn heap_bytes(&self) -> usize {
        let blocks = |b: &Blocks| (2 * b.k + 1) * b.clause.len();
        4 * (blocks(&self.b3) + blocks(&self.b6) + self.wide.len() + self.wide_lits.len() + self.wide_starts.len())
    }

    /// Pack the formula's clauses. Returns `None` if it has too many
    /// variables or literals for 32-bit indices.
    pub fn build(formula: &Formula) -> Option<FastLayout> {
        let n = formula.num_vars;
        let m = formula.num_clauses();
        if n >= (i32::MAX as usize) - 64 || formula.total_literals() >= (i32::MAX as usize) - 64 || m >= NONE as usize {
            return None;
        }
        let n16 = n.div_ceil(LANES) * LANES;
        let starts = formula.starts();
        let lits = formula.packed();
        let mut p3 = Packer::new(3, n, n16 as u32, n16 as u32 + 1);
        let mut p6 = Packer::new(6, n, n16 as u32, n16 as u32 + 1);
        let (mut wide, mut wide_lits, mut wide_starts) = (Vec::new(), Vec::new(), vec![0u32]);
        for c in 0..m {
            let l = &lits[starts[c]..starts[c + 1]];
            let distinct = (1..l.len()).all(|i| l[..i].iter().all(|&x| x >> 1 != l[i] >> 1));
            match l.len() {
                1..=3 if distinct => p3.add(c, starts, lits),
                4..=6 if distinct => p6.add(c, starts, lits),
                _ => {
                    wide.push(c as u32);
                    wide_lits.extend_from_slice(l);
                    wide_starts.push(wide_lits.len() as u32);
                }
            }
        }
        let (b3, b6) = (p3.finish(starts, lits), p6.finish(starts, lits));
        let mem = (b3.clause.len() + b6.clause.len() + wide.len()).div_ceil(LANES) * LANES;
        Some(FastLayout { n, m, n16, b3, b6, wide, wide_lits, wide_starts, mem })
    }
}

/// What one step reports to the solver.
#[derive(Clone, Copy, Debug)]
pub struct FastStep {
    /// The step size used.
    pub dt: f64,
    /// Clauses with `C_m >= 1/2` in the state the step started from.
    pub unsat: usize,
    /// Largest long-term memory after the step.
    pub peak_xl: f64,
}

/// The single-precision constants of a run.
#[derive(Clone, Copy)]
struct Consts {
    beta: f32,
    gamma: f32,
    delta: f32,
    epsilon: f32,
    zeta: f32,
    dt_min: f32,
    dt_max: f32,
    max_xl: f32,
    rigidity_linear: bool,
}

/// The state of one attempt, in block order and single precision.
pub struct FastEuler<'a> {
    lay: &'a FastLayout,
    p: Consts,
    /// Voltages and their derivatives: `n16` entries, then the two pads.
    v: Vec<f32>,
    dv: Vec<f32>,
    /// Per clause, in lane order and then the wide clauses: `lay.mem` entries.
    xs: Vec<f32>,
    xl: Vec<f32>,
    al: Vec<f32>,
    c: Vec<f32>,
    /// Which implementation steps: `Scalar` is the portable code.
    imp: Kernel,
    /// How the wide implementations read scattered numbers.
    reads: Reads,
}

/// `a` if it is the smaller, else `b`: what `_mm512_min_ps(a, b)` returns.
#[inline(always)]
fn fmin(a: f32, b: f32) -> f32 {
    if a < b {
        a
    } else {
        b
    }
}

/// `a` if it is the larger, else `b`: what `_mm512_max_ps(a, b)` returns.
#[inline(always)]
fn fmax(a: f32, b: f32) -> f32 {
    if a > b {
        a
    } else {
        b
    }
}

/// `x` with its sign flipped where `sign` has the sign bit: `q * x` for q = ±1.
#[inline(always)]
fn flip(x: f32, sign: u32) -> f32 {
    f32::from_bits(x.to_bits() ^ sign)
}

impl<'a> FastEuler<'a> {
    /// Whether the fast step can stand in for the exact one with these
    /// parameters: clause skipping is not implemented in it.
    pub fn supports(params: &Params) -> bool {
        params.activity_threshold == 0.0
    }

    /// Take over `state` (rounded to single precision) for an attempt.
    pub fn new(lay: &'a FastLayout, state: &DmmState, params: &Params) -> FastEuler<'a> {
        Self::with_kernel(lay, state, params, Kernel::best())
    }

    /// As `new`, choosing the implementation: `Kernel::Scalar` is the
    /// portable code. On a machine that cannot run `kernel`, the portable
    /// code is used.
    pub fn with_kernel(lay: &'a FastLayout, state: &DmmState, params: &Params, kernel: Kernel) -> FastEuler<'a> {
        let imp = if Kernel::available().contains(&kernel) { kernel } else { Kernel::Scalar };
        let mut f = FastEuler {
            lay,
            p: Consts {
                beta: params.beta as f32,
                gamma: params.gamma as f32,
                delta: params.delta as f32,
                epsilon: params.epsilon as f32,
                zeta: params.zeta as f32,
                dt_min: params.dt_min as f32,
                dt_max: params.dt_max as f32,
                max_xl: state.max_xl as f32,
                rigidity_linear: params.rigidity_linear,
            },
            v: vec![0.0; lay.n16 + LANES],
            dv: vec![0.0; lay.n16 + LANES],
            xs: vec![0.0; lay.mem],
            xl: vec![1.0; lay.mem],
            al: vec![1.0; lay.mem],
            c: vec![0.0; lay.mem],
            imp,
            reads: Reads::best(imp),
        };
        f.load(state);
        f
    }

    /// Read scattered numbers this way instead of the one timed to be faster.
    /// The results are the same.
    pub fn reading(mut self, reads: Reads) -> Self {
        self.reads = reads;
        self
    }

    /// Name of the implementation in use.
    pub fn name(&self) -> &'static str {
        match self.imp {
            Kernel::Avx512 => "avx512",
            Kernel::Avx2 => "avx2",
            Kernel::Scalar | Kernel::Neon => "portable",
        }
    }

    /// Copy the solver's state in, rounding to single precision.
    pub fn load(&mut self, state: &DmmState) {
        let lay = self.lay;
        assert!(
            state.v.len() == lay.n && state.x_s.len() == lay.m && state.x_l.len() == lay.m && state.alpha_m.len() == lay.m,
            "state does not match the layout"
        );
        for (a, &b) in self.v.iter_mut().zip(&state.v) {
            *a = b as f32;
        }
        self.v[lay.pad_true()] = 1.0;
        self.v[lay.pad_false()] = -1.0;
        for i in 0..lay.mem {
            match lay.clause_at(i) {
                Some(c) => {
                    self.xs[i] = state.x_s[c] as f32;
                    self.xl[i] = state.x_l[c] as f32;
                    self.al[i] = state.alpha_m[c] as f32;
                }
                None => {
                    self.xs[i] = 0.0;
                    self.xl[i] = 1.0;
                    self.al[i] = 1.0;
                }
            }
        }
    }

    /// Write the state back for the solver: voltages, both memories,
    /// `alpha_m`, and the `C_m` of the last derivative pass.
    pub fn store(&self, state: &mut DmmState, derivs: &mut Derivatives) {
        let lay = self.lay;
        assert!(
            state.v.len() == lay.n && state.x_s.len() == lay.m && state.x_l.len() == lay.m && state.alpha_m.len() == lay.m && derivs.c_m.len() == lay.m,
            "state does not match the layout"
        );
        for (a, &b) in state.v.iter_mut().zip(&self.v) {
            *a = b as f64;
        }
        for i in 0..lay.mem {
            if let Some(c) = lay.clause_at(i) {
                state.x_s[c] = self.xs[i] as f64;
                state.x_l[c] = self.xl[i] as f64;
                state.alpha_m[c] = self.al[i] as f64;
                derivs.c_m[c] = self.c[i] as f64;
            }
        }
    }

    /// One Euler step. Advances `state.t`; the arrays of `state` are not
    /// touched (call `store` to bring them up to date), except when the
    /// `alpha_m` clock fires, which runs the solver's own adjustment.
    pub fn step(&mut self, state: &mut DmmState, params: &Params, derivs: &mut Derivatives) -> FastStep {
        let (dt, unsat, peak) = self.raw_step();
        state.t += dt as f64;
        if state.t - state.last_alpha_adjust_t >= params.alpha_interval {
            self.store(state, derivs);
            state.adjust_alpha_m(params);
            self.load(state);
        }
        FastStep { dt: dt as f64, unsat, peak_xl: peak as f64 }
    }

    /// The arithmetic of a step: `(dt, violated clauses, largest x_l)`.
    fn raw_step(&mut self) -> (f32, usize, f32) {
        #[cfg(target_arch = "x86_64")]
        match self.imp {
            // Safety: `imp` names only what the CPU has (see `with_kernel`),
            // and the layout bounds every index (see `FastLayout::build`).
            Kernel::Avx512 => {
                return match self.reads {
                    Reads::Gather => unsafe { self.step_avx512::<true>() },
                    Reads::Loads => unsafe { self.step_avx512::<false>() },
                }
            }
            Kernel::Avx2 => {
                return match self.reads {
                    Reads::Gather => unsafe { self.step_avx2::<true>() },
                    Reads::Loads => unsafe { self.step_avx2::<false>() },
                }
            }
            Kernel::Scalar | Kernel::Neon => {}
        }
        self.step_portable()
    }

    /// The wide clauses, one at a time. Shared by both implementations, so
    /// it runs after the blocks in both. Returns how many are violated.
    fn wide_pass(&mut self) -> usize {
        let lay = self.lay;
        let p = self.p;
        let mut unsat = 0;
        for w in 0..lay.wide.len() {
            let i = lay.lanes() + w;
            let lits = &lay.wide_lits[lay.wide_starts[w] as usize..lay.wide_starts[w + 1] as usize];
            // Both minima start at 1: a missing literal counts as false.
            let (mut mn, mut sec, mut at) = (1.0f32, 1.0f32, 0usize);
            for (k, &x) in lits.iter().enumerate() {
                let l = 0.5 * (1.0 - flip(self.v[(x >> 1) as usize], (x & 1) << 31));
                if l < mn {
                    sec = mn;
                    mn = l;
                    at = k;
                } else if l < sec {
                    sec = l;
                }
            }
            self.c[i] = mn;
            if mn >= 0.5 {
                unsat += 1;
            }
            let (xl, xs) = (self.xl[i], self.xs[i]);
            let fs = xl * xs;
            let cf = if p.rigidity_linear { 1.0 } else { mn };
            let h = (1.0 + p.zeta * xl) * cf * (1.0 - xs) * mn;
            for (k, &x) in lits.iter().enumerate() {
                let g = if k == at { fs * sec + h } else { fs * mn };
                self.dv[(x >> 1) as usize] += flip(g, (x & 1) << 31);
            }
        }
        unsat
    }

    /// The 6-literal blocks, portable version: the running minimum of
    /// `wide_pass`, on clauses whose variables all differ.
    fn six_portable(&mut self) -> usize {
        let lay = self.lay;
        let p = self.p;
        let b = &lay.b6;
        let base = lay.lanes3();
        let mut unsat = 0;
        for j in 0..b.clause.len() {
            let i = base + j;
            let (mut mn, mut sec, mut at) = (1.0f32, 1.0f32, 0usize);
            for k in 0..6 {
                let l = 0.5 * (1.0 - flip(self.v[b.idx[k][j] as usize], b.sign[k][j]));
                if l < mn {
                    sec = mn;
                    mn = l;
                    at = k;
                } else {
                    sec = fmin(l, sec);
                }
            }
            self.c[i] = mn;
            if mn >= 0.5 {
                unsat += 1;
            }
            let (xl, xs) = (self.xl[i], self.xs[i]);
            let fs = xl * xs;
            let cf = if p.rigidity_linear { 1.0 } else { mn };
            let h = (1.0 + p.zeta * xl) * cf * (1.0 - xs) * mn;
            for k in 0..6 {
                let g = if k == at { fs * sec + h } else { fs * mn };
                self.dv[b.idx[k][j] as usize] += flip(g, b.sign[k][j]);
            }
        }
        unsat
    }

    /// Step size from the derivatives, then the clamped update of the
    /// memories and voltages. Portable version.
    fn update_portable(&mut self) -> (f32, f32) {
        let lay = self.lay;
        let p = self.p;
        let mut a = 0.0f32;
        for &d in &self.dv[..lay.n16] {
            a = fmax(a, d.abs());
        }
        let dt = if a > 0.0 { fmax(fmin(p.dt_max, 1.0 / a), p.dt_min) } else { p.dt_max };
        let mut peak = 0.0f32;
        for i in 0..lay.mem {
            let (c, xl, xs) = (self.c[i], self.xl[i], self.xs[i]);
            let nxl = fmin(p.max_xl, fmax(1.0, xl + (self.al[i] * (c - p.delta)) * dt));
            let nxs = fmin(1.0, fmax(0.0, xs + ((p.beta * (xs + p.epsilon)) * (c - p.gamma)) * dt));
            self.xl[i] = nxl;
            self.xs[i] = nxs;
            peak = fmax(peak, nxl);
        }
        for i in 0..lay.n16 {
            self.v[i] = fmin(1.0, fmax(-1.0, self.v[i] + self.dv[i] * dt));
        }
        (dt, peak)
    }

    fn step_portable(&mut self) -> (f32, usize, f32) {
        let lay = self.lay;
        let p = self.p;
        self.dv.fill(0.0);
        let mut unsat = 0usize;
        let b = &lay.b3;
        for i in 0..lay.lanes3() {
            let (i0, i1, i2) = (b.idx[0][i] as usize, b.idx[1][i] as usize, b.idx[2][i] as usize);
            let (s0, s1, s2) = (b.sign[0][i], b.sign[1][i], b.sign[2][i]);
            let l0 = 0.5 * (1.0 - flip(self.v[i0], s0));
            let l1 = 0.5 * (1.0 - flip(self.v[i1], s1));
            let l2 = 0.5 * (1.0 - flip(self.v[i2], s2));
            let (m01, m02, m12) = (fmin(l0, l1), fmin(l0, l2), fmin(l1, l2));
            let c = fmin(m01, l2);
            self.c[i] = c;
            if c >= 0.5 {
                unsat += 1;
            }
            let (xl, xs) = (self.xl[i], self.xs[i]);
            let fs = xl * xs;
            let cf = if p.rigidity_linear { 1.0 } else { c };
            let h = (1.0 + p.zeta * xl) * cf * (1.0 - xs) * c;
            // The rigidity term goes to the first literal that attains the minimum.
            let k0 = l0 == c;
            let k1 = l1 == c && !k0;
            let k2 = !(k0 || k1);
            let g0 = if k0 { fs * m12 + h } else { fs * m12 };
            let g1 = if k1 { fs * m02 + h } else { fs * m02 };
            let g2 = if k2 { fs * m01 + h } else { fs * m01 };
            self.dv[i0] += flip(g0, s0);
            self.dv[i1] += flip(g1, s1);
            self.dv[i2] += flip(g2, s2);
        }
        unsat += self.six_portable();
        unsat += self.wide_pass();
        let (dt, peak) = self.update_portable();
        (dt, unsat, peak)
    }

    /// The step with AVX2: eight clauses at once, so a block of sixteen is
    /// two halves. A block's clauses share no variable, so the halves add
    /// into different entries of `dv` and the sums are those of the other
    /// two implementations. AVX2 has no scatter: the sums are read
    /// together, added, and written back one by one. No fused multiply-add.
    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    unsafe fn step_avx2<const GATHER: bool>(&mut self) -> (f32, usize, f32) {
        use std::arch::x86_64::*;
        const HALF: usize = LANES / 2;
        let lay = self.lay;
        let p = self.p;
        self.dv.fill(0.0);
        let (half, one) = (_mm256_set1_ps(0.5), _mm256_set1_ps(1.0));
        let zeta = _mm256_set1_ps(p.zeta);
        let vp = self.v.as_ptr();
        let dvp = self.dv.as_mut_ptr();
        let mut unsat = 0usize;
        let flipv = |x: __m256, s: __m256i| _mm256_xor_ps(x, _mm256_castsi256_ps(s));
        let literal = |at: *const u32, idx: __m256i, s: __m256i| {
            _mm256_mul_ps(half, _mm256_sub_ps(one, flipv(read8::<GATHER>(vp, idx, at), s)))
        };
        // dv[idx] += g, lane by lane; `at` points at the eight indices.
        let add_into = |at: *const u32, idx: __m256i, g: __m256| {
            let mut sums = [0.0f32; HALF];
            _mm256_storeu_ps(sums.as_mut_ptr(), _mm256_add_ps(read8::<GATHER>(dvp, idx, at), g));
            for (t, &sum) in sums.iter().enumerate() {
                *dvp.add(*at.add(t) as usize) = sum;
            }
        };
        let b = &lay.b3;
        let mut i = 0;
        while i < lay.lanes3() {
            let i0 = _mm256_loadu_si256(b.idx[0].as_ptr().add(i) as *const _);
            let i1 = _mm256_loadu_si256(b.idx[1].as_ptr().add(i) as *const _);
            let i2 = _mm256_loadu_si256(b.idx[2].as_ptr().add(i) as *const _);
            let s0 = _mm256_loadu_si256(b.sign[0].as_ptr().add(i) as *const _);
            let s1 = _mm256_loadu_si256(b.sign[1].as_ptr().add(i) as *const _);
            let s2 = _mm256_loadu_si256(b.sign[2].as_ptr().add(i) as *const _);
            let l0 = literal(b.idx[0].as_ptr().add(i), i0, s0);
            let l1 = literal(b.idx[1].as_ptr().add(i), i1, s1);
            let l2 = literal(b.idx[2].as_ptr().add(i), i2, s2);
            let (m01, m02, m12) = (_mm256_min_ps(l0, l1), _mm256_min_ps(l0, l2), _mm256_min_ps(l1, l2));
            let c = _mm256_min_ps(m01, l2);
            _mm256_storeu_ps(self.c.as_mut_ptr().add(i), c);
            unsat += _mm256_movemask_ps(_mm256_cmp_ps::<_CMP_GE_OQ>(c, half)).count_ones() as usize;
            let xl = _mm256_loadu_ps(self.xl.as_ptr().add(i));
            let xs = _mm256_loadu_ps(self.xs.as_ptr().add(i));
            let fs = _mm256_mul_ps(xl, xs);
            let cf = if p.rigidity_linear { one } else { c };
            let h = _mm256_mul_ps(
                _mm256_mul_ps(_mm256_mul_ps(_mm256_add_ps(one, _mm256_mul_ps(zeta, xl)), cf), _mm256_sub_ps(one, xs)),
                c,
            );
            // The rigidity term goes to the first literal that attains the minimum.
            let k0 = _mm256_cmp_ps::<_CMP_EQ_OQ>(l0, c);
            let k1 = _mm256_andnot_ps(k0, _mm256_cmp_ps::<_CMP_EQ_OQ>(l1, c));
            let k01 = _mm256_or_ps(k0, k1);
            let (b0, b1, b2) = (_mm256_mul_ps(fs, m12), _mm256_mul_ps(fs, m02), _mm256_mul_ps(fs, m01));
            let g0 = _mm256_blendv_ps(b0, _mm256_add_ps(b0, h), k0);
            let g1 = _mm256_blendv_ps(b1, _mm256_add_ps(b1, h), k1);
            let g2 = _mm256_blendv_ps(_mm256_add_ps(b2, h), b2, k01);
            add_into(b.idx[0].as_ptr().add(i), i0, flipv(g0, s0));
            add_into(b.idx[1].as_ptr().add(i), i1, flipv(g1, s1));
            add_into(b.idx[2].as_ptr().add(i), i2, flipv(g2, s2));
            i += HALF;
        }

        // The 6-literal blocks: the running minimum of `six_portable`.
        let b = &lay.b6;
        let base = lay.lanes3();
        let mut j = 0;
        while j < b.clause.len() {
            let mut idx = [_mm256_setzero_si256(); 6];
            let mut sgn = [_mm256_setzero_si256(); 6];
            let (mut mn, mut sec, mut at) = (one, one, _mm256_setzero_si256());
            for k in 0..6 {
                idx[k] = _mm256_loadu_si256(b.idx[k].as_ptr().add(j) as *const _);
                sgn[k] = _mm256_loadu_si256(b.sign[k].as_ptr().add(j) as *const _);
                let l = literal(b.idx[k].as_ptr().add(j), idx[k], sgn[k]);
                let lt = _mm256_cmp_ps::<_CMP_LT_OQ>(l, mn);
                sec = _mm256_blendv_ps(_mm256_min_ps(l, sec), mn, lt);
                at = _mm256_blendv_epi8(at, _mm256_set1_epi32(k as i32), _mm256_castps_si256(lt));
                mn = _mm256_min_ps(l, mn);
            }
            let c = mn;
            _mm256_storeu_ps(self.c.as_mut_ptr().add(base + j), c);
            unsat += _mm256_movemask_ps(_mm256_cmp_ps::<_CMP_GE_OQ>(c, half)).count_ones() as usize;
            let xl = _mm256_loadu_ps(self.xl.as_ptr().add(base + j));
            let xs = _mm256_loadu_ps(self.xs.as_ptr().add(base + j));
            let fs = _mm256_mul_ps(xl, xs);
            let cf = if p.rigidity_linear { one } else { c };
            let h = _mm256_mul_ps(
                _mm256_mul_ps(_mm256_mul_ps(_mm256_add_ps(one, _mm256_mul_ps(zeta, xl)), cf), _mm256_sub_ps(one, xs)),
                c,
            );
            for k in 0..6 {
                let here = _mm256_castsi256_ps(_mm256_cmpeq_epi32(at, _mm256_set1_epi32(k as i32)));
                let plain = _mm256_mul_ps(fs, _mm256_blendv_ps(mn, sec, here));
                let g = _mm256_blendv_ps(plain, _mm256_add_ps(plain, h), here);
                add_into(b.idx[k].as_ptr().add(j), idx[k], flipv(g, sgn[k]));
            }
            j += HALF;
        }
        unsat += self.wide_pass();

        // The largest of eight numbers that are not NaN, whatever the order.
        let largest = |x: __m256| {
            let mut lanes = [0.0f32; HALF];
            _mm256_storeu_ps(lanes.as_mut_ptr(), x);
            lanes.iter().fold(lanes[0], |a, &b| fmax(a, b))
        };
        let magnitude = _mm256_castsi256_ps(_mm256_set1_epi32(0x7fff_ffff));
        let mut mx = _mm256_setzero_ps();
        let mut i = 0;
        while i < lay.n16 {
            mx = _mm256_max_ps(mx, _mm256_and_ps(magnitude, _mm256_loadu_ps(self.dv.as_ptr().add(i))));
            i += HALF;
        }
        let a = largest(mx);
        let dt = if a > 0.0 { fmax(fmin(p.dt_max, 1.0 / a), p.dt_min) } else { p.dt_max };

        let d = _mm256_set1_ps(dt);
        let (zero, neg) = (_mm256_setzero_ps(), _mm256_set1_ps(-1.0));
        let (beta, eps, gam, del, cap) =
            (_mm256_set1_ps(p.beta), _mm256_set1_ps(p.epsilon), _mm256_set1_ps(p.gamma), _mm256_set1_ps(p.delta), _mm256_set1_ps(p.max_xl));
        let mut peak = zero;
        let mut i = 0;
        while i < lay.mem {
            let c = _mm256_loadu_ps(self.c.as_ptr().add(i));
            let xl = _mm256_loadu_ps(self.xl.as_ptr().add(i));
            let xs = _mm256_loadu_ps(self.xs.as_ptr().add(i));
            let al = _mm256_loadu_ps(self.al.as_ptr().add(i));
            let nxl = _mm256_min_ps(cap, _mm256_max_ps(one, _mm256_add_ps(xl, _mm256_mul_ps(_mm256_mul_ps(al, _mm256_sub_ps(c, del)), d))));
            let nxs = _mm256_min_ps(
                one,
                _mm256_max_ps(
                    zero,
                    _mm256_add_ps(xs, _mm256_mul_ps(_mm256_mul_ps(_mm256_mul_ps(beta, _mm256_add_ps(xs, eps)), _mm256_sub_ps(c, gam)), d)),
                ),
            );
            _mm256_storeu_ps(self.xl.as_mut_ptr().add(i), nxl);
            _mm256_storeu_ps(self.xs.as_mut_ptr().add(i), nxs);
            peak = _mm256_max_ps(peak, nxl);
            i += HALF;
        }
        let mut i = 0;
        while i < lay.n16 {
            let v = _mm256_loadu_ps(self.v.as_ptr().add(i));
            let dv = _mm256_loadu_ps(self.dv.as_ptr().add(i));
            _mm256_storeu_ps(self.v.as_mut_ptr().add(i), _mm256_min_ps(one, _mm256_max_ps(neg, _mm256_add_ps(v, _mm256_mul_ps(dv, d)))));
            i += HALF;
        }
        (dt, unsat, largest(peak))
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx512f")]
    unsafe fn step_avx512<const GATHER: bool>(&mut self) -> (f32, usize, f32) {
        use std::arch::x86_64::*;
        let lay = self.lay;
        let p = self.p;
        self.dv.fill(0.0);
        let (half, one) = (_mm512_set1_ps(0.5), _mm512_set1_ps(1.0));
        let zeta = _mm512_set1_ps(p.zeta);
        let vp = self.v.as_ptr();
        let dvp = self.dv.as_mut_ptr();
        let mut unsat = 0usize;
        let flipv = |x: __m512, s: __m512i| _mm512_castsi512_ps(_mm512_xor_si512(_mm512_castps_si512(x), s));
        let mut i = 0;
        let b = &lay.b3;
        while i < lay.lanes3() {
            let i0 = _mm512_loadu_si512(b.idx[0].as_ptr().add(i) as *const _);
            let i1 = _mm512_loadu_si512(b.idx[1].as_ptr().add(i) as *const _);
            let i2 = _mm512_loadu_si512(b.idx[2].as_ptr().add(i) as *const _);
            let s0 = _mm512_loadu_si512(b.sign[0].as_ptr().add(i) as *const _);
            let s1 = _mm512_loadu_si512(b.sign[1].as_ptr().add(i) as *const _);
            let s2 = _mm512_loadu_si512(b.sign[2].as_ptr().add(i) as *const _);
            let l0 = _mm512_mul_ps(half, _mm512_sub_ps(one, flipv(read16::<GATHER>(vp, i0, b.idx[0].as_ptr().add(i)), s0)));
            let l1 = _mm512_mul_ps(half, _mm512_sub_ps(one, flipv(read16::<GATHER>(vp, i1, b.idx[1].as_ptr().add(i)), s1)));
            let l2 = _mm512_mul_ps(half, _mm512_sub_ps(one, flipv(read16::<GATHER>(vp, i2, b.idx[2].as_ptr().add(i)), s2)));
            let (m01, m02, m12) = (_mm512_min_ps(l0, l1), _mm512_min_ps(l0, l2), _mm512_min_ps(l1, l2));
            let c = _mm512_min_ps(m01, l2);
            _mm512_storeu_ps(self.c.as_mut_ptr().add(i), c);
            unsat += _mm512_cmp_ps_mask::<_CMP_GE_OQ>(c, half).count_ones() as usize;
            let xl = _mm512_loadu_ps(self.xl.as_ptr().add(i));
            let xs = _mm512_loadu_ps(self.xs.as_ptr().add(i));
            let fs = _mm512_mul_ps(xl, xs);
            let cf = if p.rigidity_linear { one } else { c };
            let h = _mm512_mul_ps(
                _mm512_mul_ps(_mm512_mul_ps(_mm512_add_ps(one, _mm512_mul_ps(zeta, xl)), cf), _mm512_sub_ps(one, xs)),
                c,
            );
            let k0 = _mm512_cmp_ps_mask::<_CMP_EQ_OQ>(l0, c);
            let k1 = _mm512_cmp_ps_mask::<_CMP_EQ_OQ>(l1, c) & !k0;
            let k2 = !(k0 | k1);
            let (b0, b1, b2) = (_mm512_mul_ps(fs, m12), _mm512_mul_ps(fs, m02), _mm512_mul_ps(fs, m01));
            let g0 = _mm512_mask_add_ps(b0, k0, b0, h);
            let g1 = _mm512_mask_add_ps(b1, k1, b1, h);
            let g2 = _mm512_mask_add_ps(b2, k2, b2, h);
            // A block's clauses share no variable, so the sixteen sums of each
            // scatter go to sixteen different places (the pads apart, which
            // nothing reads).
            _mm512_i32scatter_ps::<4>(dvp, i0, _mm512_add_ps(read16::<GATHER>(dvp, i0, b.idx[0].as_ptr().add(i)), flipv(g0, s0)));
            _mm512_i32scatter_ps::<4>(dvp, i1, _mm512_add_ps(read16::<GATHER>(dvp, i1, b.idx[1].as_ptr().add(i)), flipv(g1, s1)));
            _mm512_i32scatter_ps::<4>(dvp, i2, _mm512_add_ps(read16::<GATHER>(dvp, i2, b.idx[2].as_ptr().add(i)), flipv(g2, s2)));
            i += LANES;
        }

        // The 6-literal blocks: the running minimum of `six_portable`.
        let b = &lay.b6;
        let base = lay.lanes3();
        let mut j = 0;
        while j < b.clause.len() {
            let mut idx = [_mm512_setzero_si512(); 6];
            let mut sgn = [_mm512_setzero_si512(); 6];
            let (mut mn, mut sec, mut at) = (one, one, _mm512_setzero_si512());
            for k in 0..6 {
                idx[k] = _mm512_loadu_si512(b.idx[k].as_ptr().add(j) as *const _);
                sgn[k] = _mm512_loadu_si512(b.sign[k].as_ptr().add(j) as *const _);
                let l = _mm512_mul_ps(half, _mm512_sub_ps(one, flipv(read16::<GATHER>(vp, idx[k], b.idx[k].as_ptr().add(j)), sgn[k])));
                let lt = _mm512_cmp_ps_mask::<_CMP_LT_OQ>(l, mn);
                sec = _mm512_mask_blend_ps(lt, _mm512_min_ps(l, sec), mn);
                at = _mm512_mask_blend_epi32(lt, at, _mm512_set1_epi32(k as i32));
                mn = _mm512_min_ps(l, mn);
            }
            let c = mn;
            _mm512_storeu_ps(self.c.as_mut_ptr().add(base + j), c);
            unsat += _mm512_cmp_ps_mask::<_CMP_GE_OQ>(c, half).count_ones() as usize;
            let xl = _mm512_loadu_ps(self.xl.as_ptr().add(base + j));
            let xs = _mm512_loadu_ps(self.xs.as_ptr().add(base + j));
            let fs = _mm512_mul_ps(xl, xs);
            let cf = if p.rigidity_linear { one } else { c };
            let h = _mm512_mul_ps(
                _mm512_mul_ps(_mm512_mul_ps(_mm512_add_ps(one, _mm512_mul_ps(zeta, xl)), cf), _mm512_sub_ps(one, xs)),
                c,
            );
            for k in 0..6 {
                let here = _mm512_cmpeq_epi32_mask(at, _mm512_set1_epi32(k as i32));
                let plain = _mm512_mul_ps(fs, _mm512_mask_blend_ps(here, mn, sec));
                let g = _mm512_mask_add_ps(plain, here, plain, h);
                _mm512_i32scatter_ps::<4>(dvp, idx[k], _mm512_add_ps(read16::<GATHER>(dvp, idx[k], b.idx[k].as_ptr().add(j)), flipv(g, sgn[k])));
            }
            j += LANES;
        }
        unsat += self.wide_pass();

        let mut mx = _mm512_setzero_ps();
        let mut i = 0;
        while i < lay.n16 {
            mx = _mm512_max_ps(mx, _mm512_abs_ps(_mm512_loadu_ps(self.dv.as_ptr().add(i))));
            i += LANES;
        }
        let a = _mm512_reduce_max_ps(mx);
        let dt = if a > 0.0 { fmax(fmin(p.dt_max, 1.0 / a), p.dt_min) } else { p.dt_max };

        let d = _mm512_set1_ps(dt);
        let (zero, neg) = (_mm512_setzero_ps(), _mm512_set1_ps(-1.0));
        let (beta, eps, gam, del, cap) =
            (_mm512_set1_ps(p.beta), _mm512_set1_ps(p.epsilon), _mm512_set1_ps(p.gamma), _mm512_set1_ps(p.delta), _mm512_set1_ps(p.max_xl));
        let mut peak = zero;
        let mut i = 0;
        while i < lay.mem {
            let c = _mm512_loadu_ps(self.c.as_ptr().add(i));
            let xl = _mm512_loadu_ps(self.xl.as_ptr().add(i));
            let xs = _mm512_loadu_ps(self.xs.as_ptr().add(i));
            let al = _mm512_loadu_ps(self.al.as_ptr().add(i));
            let nxl = _mm512_min_ps(cap, _mm512_max_ps(one, _mm512_add_ps(xl, _mm512_mul_ps(_mm512_mul_ps(al, _mm512_sub_ps(c, del)), d))));
            let nxs = _mm512_min_ps(
                one,
                _mm512_max_ps(
                    zero,
                    _mm512_add_ps(xs, _mm512_mul_ps(_mm512_mul_ps(_mm512_mul_ps(beta, _mm512_add_ps(xs, eps)), _mm512_sub_ps(c, gam)), d)),
                ),
            );
            _mm512_storeu_ps(self.xl.as_mut_ptr().add(i), nxl);
            _mm512_storeu_ps(self.xs.as_mut_ptr().add(i), nxs);
            peak = _mm512_max_ps(peak, nxl);
            i += LANES;
        }
        let mut i = 0;
        while i < lay.n16 {
            let v = _mm512_loadu_ps(self.v.as_ptr().add(i));
            let dv = _mm512_loadu_ps(self.dv.as_ptr().add(i));
            _mm512_storeu_ps(self.v.as_mut_ptr().add(i), _mm512_min_ps(one, _mm512_max_ps(neg, _mm512_add_ps(v, _mm512_mul_ps(dv, d)))));
            i += LANES;
        }
        (dt, unsat, _mm512_reduce_max_ps(peak))
    }
}

impl FastLayout {
    /// The clause behind entry `i` of the per-clause arrays, if any.
    #[inline]
    fn clause_at(&self, i: usize) -> Option<usize> {
        let c = if i < self.lanes3() {
            self.b3.clause[i]
        } else if i < self.lanes() {
            self.b6.clause[i - self.lanes3()]
        } else {
            return self.wide.get(i - self.lanes()).map(|&c| c as usize);
        };
        (c != NONE).then_some(c as usize)
    }
}

/// `base[at[k]]` for eight lanes; `idx` holds the same eight indices.
#[cfg(target_arch = "x86_64")]
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn read8<const GATHER: bool>(
    base: *const f32,
    idx: std::arch::x86_64::__m256i,
    at: *const u32,
) -> std::arch::x86_64::__m256 {
    use std::arch::x86_64::*;
    if GATHER {
        return _mm256_i32gather_ps::<4>(base, idx);
    }
    // Volatile only so that the compiler keeps eight loads: written plainly,
    // it recognizes the pattern and emits the gather this branch avoids.
    let x = |k: usize| std::ptr::read_volatile(base.add(*at.add(k) as usize));
    _mm256_setr_ps(x(0), x(1), x(2), x(3), x(4), x(5), x(6), x(7))
}

/// The same for sixteen lanes.
#[cfg(target_arch = "x86_64")]
#[inline]
#[target_feature(enable = "avx512f")]
unsafe fn read16<const GATHER: bool>(
    base: *const f32,
    idx: std::arch::x86_64::__m512i,
    at: *const u32,
) -> std::arch::x86_64::__m512 {
    use std::arch::x86_64::*;
    if GATHER {
        return _mm512_i32gather_ps::<4>(idx, base);
    }
    let lo = _mm512_castps_pd(_mm512_castps256_ps512(read8::<false>(base, _mm256_setzero_si256(), at)));
    let hi = _mm256_castps_pd(read8::<false>(base, _mm256_setzero_si256(), at.add(8)));
    _mm512_castpd_ps(_mm512_insertf64x4::<1>(lo, hi))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn formula(n: usize, clauses: Vec<Vec<i32>>) -> Formula {
        Formula::new(n, clauses)
    }

    #[test]
    fn every_clause_is_placed_once_and_blocks_share_no_variable() {
        // Widths 0 to 7, a repeated variable, and enough 3-literal clauses
        // on few variables that blocks must be closed early.
        let mut clauses = vec![
            vec![],
            vec![1],
            vec![1, -2],
            vec![1, 2, 3, 4],
            vec![1, -1, 2],
            vec![5, 6, 7, 8, 9],
            vec![-10, 11, -12, 13, -14, 15],
            vec![1, 2, 3, 4, 5, 6, 7],
            vec![1, 2, 3, 4, -4],
        ];
        let mut z = 12345u64;
        for i in 0..500 {
            let width = if i % 5 == 0 { 4 + i % 3 } else { 3 };
            let mut c = Vec::new();
            while c.len() < width {
                z = z.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                let x = (z >> 33) as i32 % 40 + 1;
                if !c.iter().any(|&y: &i32| y.abs() == x) {
                    c.push(if z >> 62 & 1 == 1 { x } else { -x });
                }
            }
            clauses.push(c);
        }
        let f = formula(40, clauses);
        let lay = FastLayout::build(&f).unwrap();
        let mut seen = vec![0u32; f.num_clauses()];
        for (blocks, widths) in [(&lay.b3, 1..=3), (&lay.b6, 4..=6)] {
            assert_eq!(blocks.clause.len() % LANES, 0);
            for b in 0..blocks.clause.len() / LANES {
                let mut vars = std::collections::HashSet::new();
                for j in 0..LANES {
                    let i = b * LANES + j;
                    if blocks.clause[i] == NONE {
                        assert!((0..blocks.k).all(|k| blocks.idx[k][i] as usize == lay.pad_true()));
                        continue;
                    }
                    let c = blocks.clause[i] as usize;
                    seen[c] += 1;
                    let lits = f.clause(c);
                    assert!(widths.contains(&lits.len()), "clause of width {} in the wrong blocks", lits.len());
                    for k in 0..blocks.k {
                        match lits.get(k) {
                            Some(&(var, pol)) => {
                                assert_eq!(blocks.idx[k][i] as usize, var);
                                assert_eq!(blocks.sign[k][i] != 0, pol < 0.0);
                                assert!(vars.insert(var), "variable {var} twice in block {b}");
                            }
                            None => assert_eq!(blocks.idx[k][i] as usize, lay.pad_false()),
                        }
                    }
                }
            }
        }
        for &c in &lay.wide {
            seen[c as usize] += 1;
        }
        assert!(seen.iter().all(|&s| s == 1), "a clause is missing or placed twice");
        assert_eq!(lay.wide, vec![0, 4, 7, 8]);
        assert_eq!(lay.mem % LANES, 0);
        assert!(lay.fill() > 0.0 && lay.fill() <= 1.0);
        // Every entry of the per-clause arrays maps to its clause, each once.
        let mut again = vec![0u32; f.num_clauses()];
        for i in 0..lay.mem {
            if let Some(c) = lay.clause_at(i) {
                again[c] += 1;
            }
        }
        assert!(again.iter().all(|&s| s == 1));
    }

    #[test]
    fn load_then_store_returns_the_state_rounded_to_f32() {
        let f = formula(5, vec![vec![1, 2, 3], vec![-1, 4], vec![2, 3, 4, 5], vec![-5]]);
        let p = Params::default();
        let mut state = DmmState::new(&f, 3, &p);
        for (i, x) in state.x_s.iter_mut().enumerate() {
            *x = 0.1 * i as f64 + 0.05;
        }
        for (i, x) in state.x_l.iter_mut().enumerate() {
            *x = 1.0 + 7.3 * i as f64;
        }
        for (i, x) in state.alpha_m.iter_mut().enumerate() {
            *x = 1.0 + 0.7 * i as f64;
        }
        let lay = FastLayout::build(&f).unwrap();
        let fast = FastEuler::with_kernel(&lay, &state, &p, Kernel::Scalar);
        let mut back = state.clone();
        back.v.fill(9.0);
        back.x_s.fill(9.0);
        back.x_l.fill(9.0);
        back.alpha_m.fill(9.0);
        let mut d = Derivatives::new(5, 4);
        fast.store(&mut back, &mut d);
        let r = |x: &Vec<f64>| x.iter().map(|&y| y as f32 as f64).collect::<Vec<_>>();
        assert_eq!(back.v, r(&state.v));
        assert_eq!(back.x_s, r(&state.x_s));
        assert_eq!(back.x_l, r(&state.x_l));
        assert_eq!(back.alpha_m, r(&state.alpha_m));
    }
}
