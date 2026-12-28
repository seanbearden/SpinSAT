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
  its variable, as the plain loop does. The wide kernels take the clauses in
  blocks of eight (AVX-512) or four (AVX2). In a block that names no variable
  twice there is no order to keep, because every term goes to a different
  entry of `dv`: the block reads its 24 (or 12) sums, adds the gradient terms,
  then the rigidity terms, and writes them back, all lanes at once. Only a
  block with a repeated variable adds its clauses one after another. Which
  blocks are free is worked out once per formula (`FreeBlocks`) and costs two
  bits per clause.
* **By variable** (`SPINSAT_SUMS=variable`): write every literal's gradient
  term and rigidity term (or -0.0) to a buffer, then walk the variables and add
  up each one's terms in clause order. Different variables do not interact, so
  eight of them are summed side by side.

Both give the same bits. The solver sums by clause, except where all three of
these hold: the kernel is `avx512`, the formula has at most 32,768 literals
(`BY_VARIABLE_MAX_LITERALS`; beyond that the buffer leaves the second-level
cache), and fewer than 65% of the clauses are in free blocks of eight
(`FREE_SHARE_MIN`). The last happens in small formulas and in formulas whose
neighboring clauses share variables. Both limits were set on one machine, with
2 MB of second-level cache per core; neither has been measured on the
competition's Xeon 8368, which has 1.25 MB.

In random 3-SAT eight clauses rarely meet: they name 24 variables out of N, so
the chance that no two agree is about exp(-252/N) (252 pairs of literals in
different clauses). That is 0.36 at 250 variables, 0.60 at 500, 0.78 at 1,000
and 0.97 at 8,000.

## What is checked

`tests/bit_identical.rs` carries a copy of the v0.5.15 loop and compares, bit
for bit, on every kernel the test machine can run and both ways of summing:

* derivatives on random states, including clauses of width 0 to 70, repeated
  variables, unused variables, 3-literal stretches of every length up to 20,
  and blocks of eight clauses with one shared variable at every pair of
  places;
* whole trajectories of thousands of Euler steps under five parameter sets;
* the solver's own `euler_step`;
* state fingerprints recorded from the unchanged v0.5.15 library.

A deliberate change of rounding in any kernel (a fused multiply-add, a
regrouped product, `g + h` added before the running sum) fails these tests.

GitHub's runners decide which kernels CI can run. A machine without AVX-512
tests only `scalar` and `avx2` (and, of the fast kernel, the portable and
AVX2 versions).

## Switches

| Environment variable | Values | Effect |
|----------------------|--------|--------|
| `SPINSAT_KERNEL` | `scalar`, `avx2`, `avx512` | Use this kernel if the CPU supports it (otherwise the best available). With `--fast-kernel` it picks the fast kernel's version the same way (`scalar` = portable). |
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

### Summing free blocks at once (after v0.5.21)

Up to v0.5.21 "by clause" always added one clause after another, and with
AVX-512 every formula above 32,768 literals (about 2,500 variables at ratio
4.3) was summed that way. Adding a free block's terms at once moves no bit and
makes AVX-512 steps 1.3 to 1.5 times faster at 3,000 to 50,000 variables.

Same machine as above. It was noisy that day (old and new whole runs, one
after the other, compared anywhere from 0.5x to 2.3x), so old and new were linked into one program
that takes turns: about a million clause-steps of the solver's Euler step with
one, then the same steps with the other, 100 turns each, comparing the CPU
time turn by turn. The gain is the median over the turns, averaged over two
rounds; the table gives the median file, lowest and highest in brackets. Times
are microseconds per step. Two rounds of one file differ by 1.6% (median; 25%
at worst). At the end of all 144 runs both sides held the same state, bit for
bit. Program, formulas and rows: `tools/free-blocks/`.

| Variables | Formulas | avx512, old to new | Gain | avx2, old to new | Gain |
|-----------|----------|--------------------|------|------------------|------|
| 500 | competition files, 4 | 11.2 to 11.6 | 0.98x (0.97 to 1.04) | 15.8 to 14.8 | 1.08x (1.06 to 1.09) |
| 750 | competition files, 4 | 18.4 to 17.9 | 1.05x (1.04 to 1.07) | 24.8 to 22.8 | 1.08x (1.06 to 1.09) |
| 1,000 | competition files, 4 | 24.0 to 21.7 | 1.11x (1.04 to 1.12) | 33.6 to 30.7 | 1.09x (1.06 to 1.09) |
| 1,500 | competition files, 4 | 38.1 to 32.8 | 1.14x (1.09 to 1.18) | 51.7 to 49.1 | 1.03x (0.96 to 1.09) |
| 2,000 | competition files, 4 | 55.3 to 45.2 | 1.19x (1.17 to 1.22) | 71.6 to 66.6 | 1.07x (1.05 to 1.11) |
| 300 | uniform, 1 | 6.1 to 6.2 | 1.00x | 10.4 to 9.8 | 1.05x |
| 3,000 | uniform, 2 | 115 to 89.5 | 1.33x (1.32 to 1.35) | 119 to 100 | 1.14x (1.09 to 1.19) |
| 5,000 | uniform, 2 | 192 to 123 | 1.48x (1.43 to 1.53) | 217 to 210 | 1.07x (1.05 to 1.09) |
| 8,000 | uniform, 2 | 286 to 197 | 1.46x (1.43 to 1.49) | 406 to 395 | 1.06x (1.05 to 1.08) |
| 20,000 | uniform, 2 | 879 to 636 | 1.35x (1.31 to 1.39) | 1,061 to 990 | 1.08x (1.08 to 1.09) |
| 50,000 | uniform, 2 | 2,484 to 1,714 | 1.46x (1.43 to 1.49) | 2,757 to 2,687 | 1.06x (1.03 to 1.09) |
| 300,000 | uniform, 1 | 51,114 to 41,605 | 1.24x | 72,931 to 47,025 | 1.56x |

* At 300 to 500 variables with AVX-512, and on two formulas built so that
  neighboring clauses share variables, the solver still sums by variable:
  0.98x to 1.01x, no change beyond the noise.
* The `scalar` kernel did not change, and measures 0.99x to 1.00x on four files.
* The cutoff `FREE_SHARE_MIN` was 0.5 in a first round, which made AVX-512
  steps 5% slower at 500 variables. It was raised to 0.65 (about 700
  variables) and checked on 27 formulas not used to pick it: medians 0.98x to
  1.01x from 500 to 750 variables, 1.07x to 1.09x from 800 to 1,000.
* Whole runs of the solver, old and new build in turn, 30 files, two kernels,
  three times: the same steps, integration time, peak `x_l` and final step
  size in all 180 pairs (with the cutoff at 0.5; the two ways of summing
  return the same bits, so the cutoff cannot change them).

The comparisons with the fast kernel below were made before this change. Its
lead over the default AVX-512 kernel at 1,000 to 2,000 variables is now
smaller by the gains in this table.

## What is not done

* **ARM.** A Raspberry Pi or an Apple-silicon Mac runs the `scalar` kernel.
  A NEON kernel (two clauses at once) is possible under the same rule.
* **The other integration methods.** Trapezoid, RK4, BS3 and Strang call the
  same derivative kernel, so they gain too, but their own update loops are
  unchanged and their speed was not measured here.
* **A fast kernel for the other methods, for `--ser`, for
  `--activity-threshold` and for the sparse engine.** The fast kernel below
  covers plain Euler only.

## The fast kernel (`--fast-kernel`, off by default)

Everything above keeps the bits of v0.5.15. The fast kernel (`src/fast.rs`)
does not. It takes the same Euler step with the same formulas, and gives up
the exact rounding for speed:

* **32-bit floats** instead of 64-bit, so one AVX-512 register holds sixteen
  clauses instead of eight values.
* **Clauses regrouped into blocks of sixteen that share no variable.** Then
  one instruction reads sixteen voltages and one adds sixteen terms into
  `dv`, with no two terms of a block landing on the same variable. Clauses of
  one to three literals go into one kind of block, clauses of four to six
  literals (preprocessing's variable elimination makes them) into another.
  Wider clauses, and clauses that name a variable twice, are done one at a
  time.
* **Sums into `dv` in block order**, not in clause order.
* **The state update in the same pass** as the search for the largest
  derivative, and the count of unsatisfied clauses taken from the compare
  masks of the step itself.

So the trajectory of a run differs from the default kernel's from the first
steps on: same formula, same seed, another step count. Nothing recorded with
the default kernel (the paper's step counts, the benchmark database) can be
compared step for step with a run under this switch. That is why it is off
unless asked for, and why `tests/fast_kernel.rs` checks that it is off.

What it keeps:

* **The same bits on every machine.** There is no fused multiply-add, and
  the three versions of the step perform the same operations in the same
  order: AVX-512 (a block of sixteen clauses at once), AVX2 (a block as two
  halves of eight, which is safe because a block's clauses share no
  variable; AVX2 has no scatter instruction, so the sums are written back
  one by one) and portable code for everything else. A test runs the
  portable code against each of the other two for 3,000 steps and compares
  every bit; five errors planted in the AVX2 code were each caught by it.
  The portable code is slower than the default kernel, so the switch is
  only worth setting on a machine with AVX2 or AVX-512.
* **The equations.** One step agrees with the default kernel to single
  precision (tested to a relative 1e-4 on five formulas, three parameter
  sets, seven states each). The `alpha_m` clock, restarts, the finisher and
  the solution check run unchanged: at each of them the 32-bit state is
  written back into the solver's 64-bit state.

It is used only for plain Euler (`-m euler`, the default), without `--ser`,
`--sparse-engine` or `--activity-threshold`. With any of those the solver
says so and runs the default kernel.

`--max-steps <n>` ends a run after `n` integration steps in total, over all
restarts, and prints `s UNKNOWN`. It exists so that two kernels can be
compared at the same amount of work on any machine.

### Measured speed

Same machine as above (Intel Xeon at 2.30 GHz, family 6, model 167, AVX-512,
4 virtual CPUs, one run at a time). Not the competition's machine.

Method: the 20 files of `benchmarks/submission/`, default settings, seed 1.
Each file is run to 20,000 steps and to 120,000 steps (`--max-steps`), and
the speed is the 100,000 steps between them over the CPU time between them,
so start-up and preprocessing cancel; twice per file. Files that are solved
before 120,000 steps use 2,000 and 12,000 steps instead, six times. Each
cell is the median over the runs of the four files of that size, lowest and
highest in brackets. "Portable" is the fast kernel's code for machines
without AVX2 or AVX-512 (when this table was measured there was no AVX2
version yet, and `SPINSAT_KERNEL=avx2` ran the portable code; now
`SPINSAT_KERNEL=scalar` does).

| Variables | Default kernel (avx512) | Fast kernel (avx512) | Fast kernel (portable) | Gain of the fast kernel, per file |
|-----------|-------------------------|----------------------|------------------------|-----------------------------------|
| 500 | 100,636 (92,302 to 123,341) | 171,952 (153,822 to 211,754) | 29,574 (28,534 to 32,128) | 1.8x (1.6 to 1.8) |
| 750 | 67,592 (43,280 to 73,617) | 134,767 (121,104 to 610,799) | 19,432 (16,910 to 20,613) | 2.0x (1.8 to 2.1) |
| 1,000 | 49,884 (47,742 to 51,451) | 99,290 (96,730 to 108,536) | 13,807 (11,750 to 13,908) | 2.0x (1.9 to 2.1) |
| 1,500 | 32,903 (32,179 to 35,116) | 66,409 (64,155 to 70,187) | 9,082 (8,927 to 9,323) | 2.0x (1.9 to 2.2) |
| 2,000 | 25,412 (24,473 to 26,158) | 50,647 (48,641 to 53,235) | 6,782 (6,607 to 6,896) | 2.0x (2.0 to 2.0) |

Over the 20 files the fast kernel takes 1.98 times as many steps per second
as the default kernel (median; 1.61 to 2.16). A single run lies within 1% of
its cell's median (median; within 4% for nine runs in ten). The 610,799 is
one 10,000-step measurement whose time difference was too small to trust;
it does not move a median.

The portable code reaches 0.27 times the default AVX-512 kernel's speed
(0.25 to 0.31), about what the default `scalar` kernel reaches. So without
AVX2 or AVX-512 the switch costs speed and should be left off.

#### With AVX2 only

Most desktop and laptop CPUs have AVX2 and no AVX-512. Measured on the same
machine by setting `SPINSAT_KERNEL=avx2`, which picks the AVX2 version of
both kernels; same method, 2026-12-28, the whole measurement done twice
(`tools/fast-kernel/speed_avx2_run1.jsonl` and `_run2.jsonl`). Steps per CPU
second, median over the four files of a size and both measurements:

| Variables | Default kernel (avx2) | Fast kernel (avx2) | Gain, per file | Fast kernel (avx512) | Fast kernel (portable) |
|-----------|-----------------------|--------------------|----------------|----------------------|------------------------|
| 500 | 68,956 | 155,112 | 2.3x (1.9 to 2.6) | 169,662 | 26,982 |
| 750 | 45,838 | 123,902 | 2.7x (2.6 to 2.8) | 133,354 | 19,416 |
| 1,000 | 33,984 | 92,048 | 2.7x (2.6 to 2.7) | 97,302 | 14,388 |
| 1,500 | 22,624 | 63,460 | 2.8x (2.7 to 3.0) | 67,794 | 9,581 |
| 2,000 | 16,793 | 49,067 | 2.9x (2.6 to 5.9) | 51,104 | 7,183 |

Over the 20 files the AVX2 fast kernel takes 2.7 times as many steps per
second as the default AVX2 kernel (median; 2.72 in the first measurement,
2.73 in the second). It reaches 0.94 of the AVX-512 fast kernel and 1.8
times the default AVX-512 kernel: the default kernel computes in 64-bit
numbers, four to a 256-bit register, and the fast one in 32-bit numbers,
eight to a register, with the blocks and the fused update on top.

Two cautions. The machine was noisier that day than for the table above:
half the runs lie within 1.1% of their file's median, but one in ten is more
than 15% off, and a few differences of two short runs came out absurd (the
5.9 is one such file). The medians agree between the two measurements; the
ranges should not be leaned on. And this is an Intel CPU that also has
AVX-512: the AVX2 code leans on the gather instruction, which is slower on
some AMD CPUs (Zen 2 and Zen 3). It was not run on an AMD machine or on a
CPU without AVX-512.

The default kernel's speeds here are not the ones in the table further up
(49,884 against 47,767 at 1,000 variables): that table divides by the whole
run's CPU time, start-up included, and its 8-second limit cuts preprocessing
short (preprocessing may use a tenth of the limit), so the dynamics there
ran on a slightly different formula. To compare kernels, use `--max-steps`
and a long time limit, as here.

Per clause and step, whole step included: 2.3 ns with the fast kernel and
4.6 ns with the default kernel at 2,000 variables (8,549 clauses after
preprocessing, 50,647 and 25,412 steps per second).

### Limits

* A 32-bit float cannot add an increment smaller than about 6e-8 of its
  value. Long-term memory `x_l` may grow to 10,000 times the number of
  clauses; once a clause's `x_l` is above about 1.7e7, a small step's
  increment is lost for that clause. Runs long enough to get there were not
  tested.
* The solve-rate test below covers planted 3-SAT at 500 and 1,000 variables.
  Uniform formulas, wide clauses and competition instances were not tested.

### Do solve rates hold? Not shown by the test set for it; no sign that they drop

The question: with different rounding, does a run still need the same number
of steps, in distribution? The plan was written down before the kernel
existed, with the margins that would count as "the same". The plan, every
row and the scripts are in `tools/fast-kernel/`.

Formulas: planted 3-SAT from `scripts/gen_benchmarks.py` (ratio 4.3, p0 =
0.08), new seeds. Each formula was run with solver seeds 1, 2 and 3 under
both kernels, with the same cap on steps (`--max-steps`; the caps came from a
pilot of the default kernel alone, on other formulas). Two numbers per arm,
each with a 90% interval from 10,000 resamples of the formulas:

* D, the share solved by the fast kernel minus the share solved by the
  default kernel. Margin fixed in advance: the interval inside -0.10 to +0.10.
* R, the fast kernel's step count over the default kernel's, at the median
  run, or at the 25th percentile where fewer than 60% were solved. Margin: the
  interval inside 0.67 to 1.50.

| Arm | Pairs | Solved, default | Solved, fast | D (90%) | R (90%) | By the rule |
|-----|-------|-----------------|--------------|---------|---------|-------------|
| 500 variables, default settings, cap 250,000 | 300 | 69.3% | 67.0% | -0.023 (-0.067 to +0.020) | 0.76 (0.62 to 1.12) | undecided: R reaches below 0.67 |
| 1,000 variables, default settings, cap 1,000,000 | 300 | 40.0% | 47.0% | +0.070 (+0.020 to +0.120) | 0.95 (0.78 to 1.15) | undecided: D reaches above +0.10 |
| 1,000 variables, `--preset planted`, cap 250,000 | 150 | 58.0% | 57.3% | -0.007 (-0.060 to +0.047) | 0.89 (0.65 to 1.25) | undecided: R reaches below 0.67 |

**So the test did not show that solve rates hold.** Its rule needed the two
arms with default settings to pass, and neither did. No arm failed either:
every miss is on the side of the fast kernel doing better (fewer steps, or
more formulas solved), and every interval includes "no difference" or sits
next to it. All 428 models the fast kernel printed in these arms satisfy
their formula (as do the 137 of the repeat below).

Two things measured afterwards, to read those misses. Their rules were
written down before their runs, but after the table above was known:

* **A repeat at 1,000 variables on 100 other formulas** (300 pairs), because
  the first run there had the fast kernel solving more (47% against 40%).
  The repeat: 45.7% against 45.7%, D = 0.000 (-0.043 to +0.040), R = 1.12
  (0.79 to 1.42), inside both margins. The excess in the first run was
  chance. Over all 600 pairs at this size D = +0.035 (+0.003 to +0.067) and
  R = 1.00 (0.82 to 1.16).
* **A yardstick: the default kernel against itself with other seeds** (seeds
  11 to 13 against seeds 1 to 3, same formulas). At 500 variables this gave
  D = +0.017 (-0.027 to +0.060) and R = 0.82 (0.68 to 1.08): a change of
  seed alone moves R nearly to the edge of the margin. At 1,000
  variables it gave D = +0.080 (+0.030 to +0.130) and R = 0.87 (0.71 to
  1.12): by the same rule the default kernel is "undecided" against itself,
  with the same miss as the fast kernel's first run there. Seeds 1 to 3 of
  the default kernel happened to solve few of those 100 formulas (40%, where
  its other seeds solved 48% and the fast kernel 47%).

What this supports: on planted 3-SAT of 500 and 1,000 variables, the fast
kernel's step counts differ from the default kernel's about as much as
another seed's do, and nothing points to fewer solves. What it does not
support: a claim of equal solve rates with these margins (the intervals of R
are wider than the plan assumed, so 300 pairs could not settle it), or any
claim about other formula families, larger sizes, or longer runs.
