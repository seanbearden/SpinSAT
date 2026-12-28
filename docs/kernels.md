# The derivative kernels

A solve spends over 90% of its time computing the right-hand side of the
equations of motion (`compute_derivatives`). `src/kernel.rs` holds three
versions of that computation and picks one when the solver starts:

| Kernel | Needs | Clauses at once |
|--------|-------|-----------------|
| `scalar` | nothing (any CPU, any architecture) | 1 |
| `avx2` | x86-64 with AVX2 | 4 |
| `avx512` | x86-64 with AVX-512F | 8 |

The solver prints the one it uses: `c Kernel: avx512 (sums by variable)`.

## Every kernel returns the same bits

The paper's measurements and the recorded benchmarks count integration steps.
A faster kernel that changed rounding would change trajectories, and with them
step counts and solve rates. So the rule for this file is: **the same
floating-point operations as the plain loop of v0.5.15, in the same order.**

Why that still leaves room to be faster:

1. **Clauses are independent.** `C_m`, `dx_s`, `dx_l` and a clause's terms
   depend only on that clause's three voltages and two memories. Doing eight
   clauses in one instruction performs the same eight operations.
2. **No fused multiply-add, no reassociation.** `a * b + c` stays a rounded
   multiply followed by a rounded add.
3. **Polarity is a sign flip.** `q * x` with `q = ±1` is exact, and equals
   flipping the sign bit of `x` when `q = -1`. The kernels store each literal
   as `variable << 1 | negated` and flip bits instead of multiplying.
4. **The rigidity term goes to every literal, as itself or as -0.0.** Only the
   literal that attains the minimum gets a rigidity term. Adding `-0.0` to the
   others is exact for every `x`, including `x = +0.0` and `x = -0.0`, so the
   "which literal" branch becomes a select.
5. **Sums into `dv` keep their order.** This is the only place where order
   matters: `dv[n]` is a sum over the clauses that hold variable `n`, and
   floating-point addition is not associative. Each variable's terms are added
   in clause order, starting from `+0.0`, in every kernel.

A formula is stored as one flat list of literals. Stretches of consecutive
clauses that have exactly three literals on three different variables are
recorded as "runs"; the wide kernels work on those. Any other clause (other
width, or a repeated variable) goes through the general one-clause code.

### Two ways to form the sums

* **By clause** (`SPINSAT_SUMS=clause`): walk the clauses and add each term to
  its variable, as the plain loop does. The clause arithmetic is vectorized,
  the additions into `dv` are done one clause after another.
* **By variable** (`SPINSAT_SUMS=variable`): write every literal's gradient
  term and rigidity term (or -0.0) to a buffer, then walk the variables and add
  up each one's terms in clause order. Different variables do not interact, so
  eight of them are summed side by side.

Both give the same bits. By variable is faster only with the AVX-512 kernel
and only while its buffer (16 bytes per literal) stays in the second-level
cache, so it is used with `avx512` on formulas of up to 32,768 literals
(`BY_VARIABLE_MAX_LITERALS`). The limit was set from one machine with 2 MB of
second-level cache per core, where the gain disappeared between 100,000 and
150,000 literals, and scaled down for the 1.25 MB of the competition's Xeon
8368. It has not been measured on that machine.

## What is checked

`tests/bit_identical.rs` carries a copy of the v0.5.15 loop and compares, bit
for bit, on every kernel the test machine can run and both ways of summing:

* derivatives on random states, including clauses of width 0 to 70, repeated
  variables, unused variables and 3-literal stretches of every length up to 20;
* whole trajectories of thousands of Euler steps under five parameter sets;
* the solver's own `euler_step`;
* state fingerprints recorded from the unchanged v0.5.15 library.

A deliberate change of rounding in any kernel (a fused multiply-add, a
regrouped product, `g + h` added before the running sum) fails these tests.

GitHub's runners decide which kernels CI can run. A machine without AVX-512
tests only `scalar` and `avx2`.

## Switches

| Environment variable | Values | Effect |
|----------------------|--------|--------|
| `SPINSAT_KERNEL` | `scalar`, `avx2`, `avx512` | Use this kernel if the CPU supports it (otherwise the best available). |
| `SPINSAT_SUMS` | `clause`, `variable` | Force the way sums are formed. |

Neither changes any result. They exist for timing and for checking one kernel
against another.

## Measured speed

Machine: a cloud container with an Intel Xeon at 2.30 GHz (family 6, model
167, AVX-512), 4 virtual CPUs, one run at a time, Rust 1.100.1, release build.
This is not the competition's machine; seconds measured here say nothing about
its 5,000-second limit.

Method: the 20 files of `benchmarks/submission/` (planted 3-SAT, ratio 4.3),
default settings, seed 1, 8-second limit, every run twice. Old is v0.5.15;
the three new columns are the same new binary with `SPINSAT_KERNEL` set.
Speed is integration steps per second of CPU time over the whole run,
start-up and preprocessing included. Each cell is the median of 8 runs (4
files, 2 runs each) with the lowest and highest in brackets.

| Variables | v0.5.15 | scalar | avx2 | avx512 | Gain (scalar, avx2, avx512) |
|-----------|---------|--------|------|--------|------------------------------|
| 500 | 17,922 (16,005 to 18,779) | 27,912 (24,855 to 29,401) | 63,906 (49,021 to 67,467) | 87,309 (59,819 to 100,189) | 1.6x, 3.5x, 4.9x |
| 750 | 11,176 (10,827 to 11,382) | 17,237 (16,846 to 17,721) | 41,975 (38,076 to 45,730) | 58,459 (53,189 to 65,729) | 1.5x, 3.7x, 5.2x |
| 1,000 | 8,087 (7,960 to 8,380) | 12,223 (11,795 to 12,601) | 33,462 (32,546 to 34,419) | 47,767 (45,368 to 49,616) | 1.5x, 4.1x, 5.9x |
| 1,500 | 5,085 (4,917 to 5,148) | 7,400 (7,244 to 7,661) | 20,875 (20,568 to 21,343) | 30,528 (28,094 to 31,243) | 1.5x, 4.1x, 6.0x |
| 2,000 | 3,739 (3,677 to 3,789) | 5,355 (5,290 to 5,469) | 16,446 (16,234 to 16,535) | 25,781 (24,948 to 26,612) | 1.4x, 4.4x, 6.9x |

Over all 40 pairs of runs the gain is 5.9x with AVX-512 (lowest 3.6x, on a
0.3-second run where start-up counts; highest 7.1x), 4.1x with AVX2 (3.0x to
4.5x) and 1.5x with the scalar kernel (1.4x to 1.6x). Two runs of the same
file and kernel differ by about 1% (median; 7% at most).

Same results, checked on these files as well as in the tests:

* 10 of the 40 old runs solved within 8 seconds. The new binary, under each
  of the three kernels, printed the same model, step count, integration time,
  peak `x_l` and final step size in all 10.
* On every one of the 20 files, 100,000 Euler steps from the same start left
  the whole state (voltages, both memories, `alpha_m`, time) identical in every
  bit between the v0.5.15 library and each kernel with each way of summing.
* With `-m rk4`, `-m trapezoid`, `-m bs3`, `-m strang --activity-threshold
  0.01`, `--no-preprocess`, `--rigidity paper -z 0.003` and `--no-restart`,
  old and new printed the same model and step count on one file.

Time per clause in the derivative alone (3,187 clauses): 24 ns in v0.5.15,
16 ns scalar, 6.2 ns AVX2, 4.3 ns AVX-512. The clamped state update and the
maximum searches are vectorized too (5.3 to 1.6 microseconds per step at that
size).

On large formulas the gain is smaller, because memory traffic dominates: at
1.5 million variables (6.3 million clauses) the derivative takes 35 ns per
clause with AVX-512 and 51 ns with the scalar kernel. v0.5.15 was not timed at
that size.

## What is not done

* **ARM.** A Raspberry Pi or an Apple-silicon Mac runs the `scalar` kernel.
  A NEON kernel (two clauses at once) is possible under the same rule.
* **The other integration methods.** Trapezoid, RK4, BS3 and Strang call the
  same derivative kernel, so they gain too, but their own update loops are
  unchanged and their speed was not measured here.
* **Single precision and reordered clauses.** A research port of these
  dynamics (32-bit floats, 16 clauses per instruction, fused multiply-add,
  clauses regrouped so that the sums can be vectorized) takes about 2 ns per
  clause, against about 4 ns here. It does not reproduce this solver's
  trajectories: its step counts match only in distribution. Anything of that
  kind belongs behind a switch, with solve rates shown to hold.
