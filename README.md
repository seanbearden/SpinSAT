# SpinSAT

[![CI](https://github.com/seanbearden/SpinSAT/actions/workflows/ci.yml/badge.svg)](https://github.com/seanbearden/SpinSAT/actions/workflows/ci.yml)
[![codecov](https://codecov.io/github/seanbearden/spinsat/graph/badge.svg?token=So3fiyZXx8)](https://codecov.io/github/seanbearden/spinsat)
[![Benchmark Results](https://img.shields.io/badge/benchmark-results-blue)](https://seanbearden.github.io/SpinSAT/)

A dynamic SAT solver based on digital memcomputing machines (DMMs), written in Rust.

## Introduction

SpinSAT solves Boolean satisfiability (SAT) problems by mapping them onto a system of coupled ordinary differential equations (ODEs). Instead of discrete search (DPLL/CDCL), it uses continuous-time dynamics where Boolean variables become voltages and memory variables guide the system toward satisfying assignments.

The approach is based on the research paper:
> S.R.B. Bearden, Y.R. Pei, M. Di Ventra. "Efficient Solution of Boolean Satisfiability Problems with Digital MemComputing." *Scientific Reports* 10, 19741 (2020).
> https://doi.org/10.1038/s41598-020-76666-2

Key results from the paper:
- **Power-law scaling** of integration steps for hard planted-solution 3-SAT instances (CDC class), compared to exponential scaling for WalkSAT and SID
- **No chaotic dynamics** — the system avoids exponential energy growth, unlike previous dynamical approaches
- **Collective variable updates** — long-range order enables the system to explore the solution space efficiently
- Successfully solved all tested competition instances from the 2017 and 2018 SAT Competition Random Tracks within the 5000-second timeout

## SAT Competition

SpinSAT was not entered in the 2026 competition. It now targets the **Experimental Track** of the International SAT Competition 2027; until the 2027 rules are posted, it follows the [2026 rules](https://satcompetition.github.io/2026/). This track is designed for solvers using unconventional techniques not yet supported by certificate generation — a natural fit for a physics-inspired ODE solver.

- **Track**: Experimental (no UNSAT proof certificates required)
- **Timeout**: 5000 seconds per instance
- **Environment**: Ubuntu 24.04, Intel Xeon Platinum 8368, 32 GB RAM, single-threaded
- **Solver type**: Hybrid DMM-CaDiCaL (ODE solver for SAT + CDCL fallback for UNSAT detection)

### Deadlines
The 2027 deadlines will be posted at [satcompetition.github.io](https://satcompetition.github.io/). In 2026, solvers and benchmarks were due in late April and the system description in mid-May.

## How It Works

### DMM Solver (SAT)
1. **Parse** a SAT instance in DIMACS CNF format into a polarity matrix `Q`
2. **Preprocess** with a 6-technique CNF simplification pipeline (unit propagation, pure literal elimination, subsumption, self-subsuming resolution, BVE, failed literal probing)
3. **Initialize** continuous voltages `v_n ∈ [-1, 1]` and memory variables `x_{s,m}`, `x_{l,m}`
4. **Integrate** the DMM equations of motion using forward-Euler, RK4, or Trapezoid with adaptive time step
5. **Check** if all clause constraints `C_m < 1/2` — if so, threshold voltages to obtain a Boolean assignment
6. **Restart** with cycling or cold restart strategies when the solver stagnates

### Hybrid DMM-CaDiCaL (UNSAT Detection)
SpinSAT includes a bidirectional integration with CaDiCaL, a state-of-the-art CDCL solver, for UNSAT detection:

1. **Signal detection** — monitors DMM integration for stagnation patterns (unsat count plateaus, memory saturation) that suggest the instance may be unsatisfiable
2. **Mid-solve handoff** — when stagnation is detected, DMM's best voltages seed CaDiCaL's phase hints and frustrated variables (highest x_l) become CaDiCaL assumptions
3. **Bounded CDCL attempt** — CaDiCaL runs with a conflict budget; if it proves UNSAT, we're done; if inconclusive, its learned information feeds back to DMM
4. **Final fallback** — after DMM timeout, CaDiCaL gets all remaining time with DMM-informed phase hints

This hybrid approach means SpinSAT can solve SAT instances via ODE integration (its strength) while detecting UNSAT instances via CaDiCaL — without paying overhead on satisfiable instances.

## Building

Requires Rust toolchain (1.75+):

```bash
cargo build --release
```

For the competition, a pre-compiled static Linux binary is included for environments without Rust.

## Usage

```bash
./target/release/spinsat <instance.cnf>
```

Output follows the SAT competition standard format:
```
s SATISFIABLE
v 1 -2 3 -4 5 0
```

To measure how often a formula is solved, run many seeds at once on one core. Each seed takes exactly the steps it takes alone, and gets one CSV line ([details](docs/many-seeds.md)):

```bash
./target/release/spinsat <instance.cnf> --seeds 1-64 --max-steps 200000
```

## Benchmark Results

Results tracked in a SQLite database (`benchmarks.db`) with full reproducibility metadata. Run official benchmarks with:

```bash
# Initialize the benchmark database (one-time setup)
python3 scripts/init_benchmarks_db.py

# Run an official recorded benchmark
python3 scripts/benchmark_suite.py --suite large --record --tag v0.4.0

# Compare results across versions
python3 scripts/compare_results.py --by-size
```

### Data Explorer

- [**Dashboard**](https://seanbearden.github.io/SpinSAT/) — interactive benchmark visualization (PAR-2 trends, version comparison, SQL explorer)
- Download `benchmarks.db` from [Releases](https://github.com/seanbearden/SpinSAT/releases/latest) for local analysis with any SQLite client

### SpinSAT vs Kissat 4.0.4 (planted 3-SAT, ratio 4.3)

| Suite | Vars | SpinSAT Solved | SpinSAT PAR-2 | Kissat PAR-2 |
|-------|------|---------------|---------------|--------------|
| Small | 100-250 | 40/40 | 2.4 | 1.3 |
| Medium | 250-500 | 40/40 | 60 | 11 |
| Large | 500-2000 | 26/26 | 429 | 64 |

### Progress Across Phases

| Phase | Large PAR-2 | Solved | Key Change |
|-------|-------------|--------|------------|
| Phase 1 (baseline) | 2113 | 24/26 | Core Euler solver |
| Phase 3 (heuristics) | 608 | 26/26 | Restarts + per-clause α_m |
| Phase 4 (optimized) | 429 | 26/26 | Auto-zeta + single-pass derivatives |

## Competition Submission TODO

- [ ] Register at organizers@satcompetition.org
- [ ] Submit 20 benchmark instances
  - [ ] Verify no instance solvable by MiniSat in under 60s (competition requirement)
  - [ ] Verify all solvable by SpinSAT within 1 hour
- [ ] Final solver code submission
- [ ] System description document, 1-2 pages, IEEE Proceedings style PDF
- [ ] Test solver in competition Docker image (`registry.gitlab.com/sosy-lab/benchmarking/competition-scripts/user:latest`)
- [x] Make the repository public

## Versioning & Releases

Versioning is fully automated via [release-plz](https://release-plz.dev/). No conventional commits required.

- Push to `main` → Release PR auto-created with version bump + CHANGELOG
- Merge the Release PR → git tag + GitHub Release + crates.io publish
- Pre-compiled static Linux binary (`x86_64-unknown-linux-musl`) attached to every release

```bash
# Install from crates.io
cargo install spinsat

# Or download the binary from GitHub Releases
gh release download --pattern 'spinsat' --repo seanbearden/SpinSAT
```

## Development Tools

| Tool | Version | Purpose |
|------|---------|---------|
| Rust (rustc) | 1.94.0 | Solver implementation language |
| release-plz | latest | Automated versioning, CHANGELOG, crates.io publish |
| CaDiCaL | 2.1.3 | CDCL solver for hybrid UNSAT detection (linked via FFI) |
| Kissat | 4.0.4 | CDCL baseline solver for comparison |
| MiniSat | 2.2.1 | Benchmark difficulty validation |
| gratchk | (MLton build) | Competition-grade SAT certificate verifier |
| check_sat | (custom C) | Fast local solution verifier |
| gtimeout | (coreutils) | macOS timeout command |

## Development Process

SpinSAT is developed with [Claude Code](https://claude.ai/code) (Anthropic's AI coding agent) and [Gas Town](https://github.com/steveyegge/gastown), a multi-agent workspace manager. Gas Town coordinates persistent crew agents and transient polecat workers across rigs, using automated issue tracking, merge queues, and inter-agent communication to maintain development velocity.

## References

- [Main paper (open access)](https://www.nature.com/articles/s41598-020-76666-2)
- [Supplementary materials](https://doi.org/10.1038/s41598-020-76666-2) (linked from main paper)
- [SAT Competition 2026](https://satcompetition.github.io/2026/)
