//! Two clauses at a time with the vector instructions that every 64-bit ARM
//! CPU has (NEON). The same arithmetic as `x86::lean8` and `x86::padded8`,
//! where the shortcuts are explained; same bits.

use super::{Block8, Consts, Io, PADDED_WIDTH_MAX, Padded, Plan, Row, Span, clause_any};
use std::arch::aarch64::*;

const MINUS: u64 = 1 << 63;

/// Sign bits, or whole lanes, for two clauses, by their two bits.
static SIGNS: [[u64; 2]; 4] = [[0, 0], [MINUS, 0], [0, MINUS], [MINUS, MINUS]];
static LANES: [[u64; 2]; 4] = [[0, 0], [!0, 0], [0, !0], [!0, !0]];

/// The entry of `table` for clauses `k0` and `k0 + 1`, given a bit per clause.
#[inline(always)]
unsafe fn of_pair(table: &'static [[u64; 2]; 4], bits: u8, k0: usize) -> uint64x2_t {
    vld1q_u64(table[(bits >> k0 & 3) as usize].as_ptr())
}

/// The entries of `base` at byte offsets `at[k0]` and `at[k0 + 1]`.
#[inline(always)]
unsafe fn read(base: *const f64, at: &[u32; 8], k0: usize) -> float64x2_t {
    let one = |k: usize| vld1_f64(base.byte_add(*at.get_unchecked(k) as usize));
    vcombine_f64(one(k0), one(k0 + 1))
}

#[inline(always)]
unsafe fn write(base: *mut f64, at: &[u32; 8], k0: usize, x: float64x2_t) {
    vst1q_lane_f64::<0>(base.byte_add(*at.get_unchecked(k0) as usize), x);
    vst1q_lane_f64::<1>(base.byte_add(*at.get_unchecked(k0 + 1) as usize), x);
}

/// `x` with the sign bits `s` flipped.
#[inline(always)]
unsafe fn flip(x: float64x2_t, s: uint64x2_t) -> float64x2_t {
    vreinterpretq_f64_u64(veorq_u64(vreinterpretq_u64_f64(x), s))
}

/// `x` in the lanes of `k`, +0.0 in the others.
#[inline(always)]
unsafe fn only(k: uint64x2_t, x: float64x2_t) -> float64x2_t {
    vreinterpretq_f64_u64(vandq_u64(k, vreinterpretq_u64_f64(x)))
}

/// Every clause, for voltages within [-1, 1] and no clause skipping.
///
/// Safety: see `compute_derivatives_using`.
pub(super) unsafe fn lean(formula: &crate::formula::Formula, p: &Consts, io: &mut Io) {
    let plan: &Plan = formula.plan();
    let mut threes = formula.blocks8().iter();
    let mut others = plan.padded.iter();
    for span in &plan.spans {
        match *span {
            Span::Three { start, blocks } => {
                for i in 0..blocks {
                    let b = threes.next().expect("a block for every eight clauses");
                    for k0 in [0, 2, 4, 6] {
                        three(start + 8 * i + k0, k0, b, p, io);
                    }
                }
            }
            Span::Padded { start } => {
                let b = others.next().expect("an entry for every padded block");
                let rows = &plan.rows[b.first..b.first + b.width];
                for k0 in [0, 2, 4, 6] {
                    padded(start + k0, k0, b, rows, p, io);
                }
            }
            Span::Single { start, len } => {
                for m in start..start + len {
                    clause_any::<false>(m, p, io);
                }
            }
        }
    }
}

/// Writes C_m and the rates of both memories of clauses `m` and `m + 1`.
/// Returns the gradient term of a literal that is not its clause's minimum,
/// that of one that is, and the rigidity term, all before the literal's sign.
#[inline(always)]
unsafe fn memories(
    m: usize,
    mn: float64x2_t,
    sec: float64x2_t,
    p: &Consts,
    io: &mut Io,
) -> (float64x2_t, float64x2_t, float64x2_t) {
    let all = |x: f64| vdupq_n_f64(x);
    let xs = vld1q_f64(io.x_s.as_ptr().add(m));
    let xl = vld1q_f64(io.x_l.as_ptr().add(m));
    let am = vld1q_f64(io.alpha_m.as_ptr().add(m));
    vst1q_f64(io.c_m.as_mut_ptr().add(m), mn);
    let dxs = vmulq_f64(vmulq_f64(all(p.beta), vaddq_f64(xs, all(p.epsilon))), vsubq_f64(mn, all(p.gamma)));
    vst1q_f64(io.dx_s.as_mut_ptr().add(m), dxs);
    vst1q_f64(io.dx_l.as_mut_ptr().add(m), vmulq_f64(am, vsubq_f64(mn, all(p.delta))));

    let fs = vmulq_f64(xl, xs);
    let memory = vaddq_f64(all(1.0), vmulq_f64(all(p.zeta), xl));
    let memory = if p.rigidity_linear { memory } else { vmulq_f64(memory, mn) };
    let h = vmulq_f64(vmulq_f64(memory, vsubq_f64(all(1.0), xs)), mn);
    (vmulq_f64(fs, mn), vmulq_f64(fs, sec), h)
}

/// Clauses `k0` and `k0 + 1` of a block of 3-literal clauses; `m` is the first.
#[inline(always)]
unsafe fn three(m: usize, k0: usize, b: &Block8, p: &Consts, io: &mut Io) {
    let v = io.v.as_ptr();
    let half = vdupq_n_f64(0.5);
    let s = [0, 1, 2].map(|i| of_pair(&SIGNS, b.neg[i], k0));
    // 0.5 - (0.5 q) v, rounded once.
    let l = |i: usize| vfmsq_f64(half, flip(half, s[i]), read(v, &b.at[i], k0));
    let (l0, l1, l2) = (l(0), l(1), l(2));

    let lt1 = vcltq_f64(l1, l0);
    let mn = vminq_f64(l1, l0);
    let sec = vmaxq_f64(l1, l0);
    let k2 = vcltq_f64(l2, mn);
    let sec = vmaxq_f64(vminq_f64(l2, sec), mn);
    let mn = vminq_f64(l2, mn);
    let k1 = vbicq_u64(lt1, k2);
    let k0_wins = vceqzq_u64(vorrq_u64(lt1, k2));

    let (by_mn, by_sec, h) = memories(m, mn, sec, p, io);
    let k = [k0_wins, k1, k2];
    let g = |i: usize| flip(vbslq_f64(k[i], by_sec, by_mn), s[i]);
    let r = |i: usize| only(k[i], flip(h, s[i]));

    let dv = io.dv.as_mut_ptr();
    if b.free_half[k0 / 4] {
        for i in 0..3 {
            let d = vaddq_f64(vaddq_f64(read(dv, &b.at[i], k0), g(i)), r(i));
            write(dv, &b.at[i], k0, d);
        }
    } else {
        // One clause after the other; its own three variables differ.
        for i in 0..3 {
            let at = dv.byte_add(b.at[i][k0] as usize);
            *at = *at + vgetq_lane_f64::<0>(g(i)) + vgetq_lane_f64::<0>(r(i));
        }
        for i in 0..3 {
            let at = dv.byte_add(b.at[i][k0 + 1] as usize);
            *at = *at + vgetq_lane_f64::<1>(g(i)) + vgetq_lane_f64::<1>(r(i));
        }
    }
}

/// Clauses `k0` and `k0 + 1` of a padded block; `m` is the first.
#[inline(always)]
unsafe fn padded(m: usize, k0: usize, b: &Padded, rows: &[Row], p: &Consts, io: &mut Io) {
    let v = io.v.as_ptr();
    let one = vdupq_n_f64(1.0);
    let half = vdupq_n_f64(0.5);
    let nothing = vdupq_n_f64(-0.0);

    // wins[i]: literal i is the smallest so far. Not filled first, which would
    // cost as much as the search; `rows` has at most `PADDED_WIDTH_MAX` entries.
    let mut wins = std::mem::MaybeUninit::<[uint64x2_t; PADDED_WIDTH_MAX]>::uninit();
    let wins = wins.as_mut_ptr() as *mut uint64x2_t;
    *wins = vdupq_n_u64(!0);
    let mut mn = one;
    let mut sec = one;
    for (i, row) in rows.iter().enumerate() {
        let l = vfmsq_f64(half, flip(half, of_pair(&SIGNS, row.neg, k0)), read(v, &row.at, k0));
        let l = vbslq_f64(of_pair(&LANES, row.has, k0), l, one);
        if i > 0 {
            *wins.add(i) = vcltq_f64(l, mn);
            sec = vmaxq_f64(vminq_f64(l, sec), mn);
        }
        mn = vminq_f64(l, mn);
    }
    // Filled by the loop above. Leave each clause's lane only with the last
    // winner, its minimum.
    let wins = std::slice::from_raw_parts_mut(wins, rows.len());
    let mut later = vdupq_n_u64(0);
    for w in wins.iter_mut().rev() {
        *w = vbicq_u64(*w, later);
        later = vorrq_u64(later, *w);
    }

    let (by_mn, by_sec, h) = memories(m, mn, sec, p, io);
    let dv = io.dv.as_mut_ptr();
    let term = |row: &Row, k: uint64x2_t| {
        let g = flip(vbslq_f64(k, by_sec, by_mn), of_pair(&SIGNS, row.neg, k0));
        vbslq_f64(of_pair(&LANES, row.has, k0), g, nothing)
    };
    if b.free_half[k0 / 4] {
        for (row, &k) in rows.iter().zip(wins.iter()) {
            let d = vaddq_f64(read(dv, &row.at, k0), term(row, k));
            let d = vaddq_f64(d, only(k, flip(h, of_pair(&SIGNS, row.neg, k0))));
            write(dv, &row.at, k0, d);
        }
    } else {
        let mut terms = std::mem::MaybeUninit::<[[f64; 2]; PADDED_WIDTH_MAX]>::uninit();
        let g = terms.as_mut_ptr() as *mut [f64; 2];
        let mut last = h;
        let mut at = vdupq_n_u64(0);
        for (i, (row, &k)) in rows.iter().zip(wins.iter()).enumerate() {
            vst1q_f64(g.add(i) as *mut f64, term(row, k));
            last = vbslq_f64(k, flip(h, of_pair(&SIGNS, row.neg, k0)), last);
            at = vbslq_u64(k, vmovl_u32(vld1_u32(row.at.as_ptr().add(k0))), at);
        }
        let h = [vgetq_lane_f64::<0>(last), vgetq_lane_f64::<1>(last)];
        let at = [vgetq_lane_u64::<0>(at), vgetq_lane_u64::<1>(at)];
        for k in 0..2 {
            for (i, row) in rows.iter().enumerate() {
                *dv.byte_add(row.at[k0 + k] as usize) += (*g.add(i))[k];
            }
            *dv.byte_add(at[k] as usize) += h[k];
        }
    }
}

/// The smaller of `a` and `b`; `b` where they do not compare, as in
/// `clause_constraint`.
#[inline(always)]
unsafe fn smaller(a: float64x2_t, b: float64x2_t) -> float64x2_t {
    vbslq_f64(vcltq_f64(a, b), a, b)
}

/// C_m of the eight clauses of a block of 3-literal clauses.
///
/// Safety: the block's offsets are inside `v`.
pub(super) unsafe fn constraints(b: &Block8, v: &[f64], c_m: &mut [f64; 8]) {
    for k0 in [0, 2, 4, 6] {
        let mut min = vdupq_n_f64(2.0);
        for i in 0..3 {
            let x = flip(read(v.as_ptr(), &b.at[i], k0), of_pair(&SIGNS, b.neg[i], k0));
            min = smaller(vsubq_f64(vdupq_n_f64(1.0), x), min);
        }
        vst1q_f64(c_m.as_mut_ptr().add(k0), vmulq_f64(vdupq_n_f64(0.5), min));
    }
}

/// C_m of the eight clauses of a padded block.
///
/// Safety: the rows' offsets are inside `v`.
pub(super) unsafe fn padded_constraints(rows: &[Row], v: &[f64], c_m: &mut [f64; 8]) {
    for k0 in [0, 2, 4, 6] {
        let mut min = vdupq_n_f64(2.0);
        for row in rows {
            let x = flip(read(v.as_ptr(), &row.at, k0), of_pair(&SIGNS, row.neg, k0));
            let with = smaller(vsubq_f64(vdupq_n_f64(1.0), x), min);
            // A place without a literal leaves the minimum as it is.
            min = vbslq_f64(of_pair(&LANES, row.has, k0), with, min);
        }
        vst1q_f64(c_m.as_mut_ptr().add(k0), vmulq_f64(vdupq_n_f64(0.5), min));
    }
}
