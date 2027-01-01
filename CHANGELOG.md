# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.5.26](https://github.com/seanbearden/SpinSAT/compare/v0.5.25...v0.5.26) - 2027-01-01

### Other

- record that the Cloud SQL server is gone and how to bring it back

## [0.5.25](https://github.com/seanbearden/SpinSAT/compare/v0.5.24...v0.5.25) - 2026-12-31

### Added

- check SM Sec. IV and VIII.C in Lean
- prove gauge invariance, basin convergence and volume factor of the Euler step in Lean

### Other

- state the planted threshold from Pei's full paper
- say on which side of the Kesten-Stigum threshold a planted family lies
- stop Codecov comments on pull requests

## [0.5.24](https://github.com/seanbearden/SpinSAT/compare/v0.5.23...v0.5.24) - 2026-12-29

### Added

- run many seeds of one formula at once with --seeds

### Other

- the NEON kernel, its tests and its measured speed
- a NEON kernel for 64-bit ARM
- compute eight clauses of any width at once
- advance the memories of several clauses at once in Trapezoid, RK4, BS3 and Strang

## [0.5.23](https://github.com/seanbearden/SpinSAT/compare/v0.5.22...v0.5.23) - 2026-12-28

### Other

- do each block of clauses in fewer instructions, same bits
- read voltages with plain loads where gathers are slow

## [0.5.22](https://github.com/seanbearden/SpinSAT/compare/v0.5.21...v0.5.22) - 2026-12-28

### Other

- name the release the kernel timing is measured against
- sum blocks of clauses at once where no variable repeats

## [0.5.21](https://github.com/seanbearden/SpinSAT/compare/v0.5.20...v0.5.21) - 2026-12-28

### Added

- AVX2 version of the fast kernel, same bits as the other two

### Other

- preprocess 25 to 300 times faster, returning the same formula
- make the finisher's local search 1.4x faster with the same results, and report its cost

## [0.5.20](https://github.com/seanbearden/SpinSAT/compare/v0.5.19...v0.5.20) - 2026-12-28

### Added

- add --fast-kernel (32-bit, 16 clauses at once, off by default) and --max-steps
- add --preset wide for formulas with long clauses

## [0.5.19](https://github.com/seanbearden/SpinSAT/compare/v0.5.18...v0.5.19) - 2026-12-28

### Added

- MaxSAT mode (--maxsat) that runs the dynamics as an anytime optimizer

### Other

- merge main (0.5.18) into the MaxSAT branch
- MaxSAT test write-up, harness and run records
- merge main into the MaxSAT branch

## [0.5.18](https://github.com/seanbearden/SpinSAT/compare/v0.5.17...v0.5.18) - 2026-12-28

### Added

- turn on the SpinSAT lane with --preset planted, a 500 s delay and a quarter share

### Other

- compute derivatives with bit-identical scalar, AVX2 and AVX-512 kernels

## [0.5.17](https://github.com/seanbearden/SpinSAT/compare/v0.5.16...v0.5.17) - 2026-12-28

### Added

- --preset planted for spinsat and --spinsat-delay for spinsat-hybrid
- optional belief-propagation first stage in spinsat-hybrid

### Other

- prove exactly what Proposition 1's reduction gives, and a counterexample to the three-number law

## [0.5.16](https://github.com/seanbearden/SpinSAT/compare/v0.5.15...v0.5.16) - 2026-12-28

### Added

- add near-miss finisher (PAWS from the dynamics' near-solutions), off by default
- merge --spinsat-cap into the symmetry stage and add its measurements
- *(proofs)* machine-checked step-floor trap of the Euler step on a satisfiable formula
- add --spinsat-cap, end-to-end tests and measured results for spinsat-hybrid
- break symmetry with satsuma before Kissat in the hybrid entry
- *(proofs)* weighted core bound, no trap on pure formulas, satisfiable trap search
- prove memory grows without bound on formulas with a small unsatisfiable core
- prove what memory balance rules out for never-solving orbits below the cap
- prove the long-term memory balance identities in Lean
- add Kissat + SpinSAT portfolio (spinsat-hybrid) with a random-formula router

### Fixed

- *(scripts)* move six results to the puzzle that was really run
- *(scripts)* stop losing, mislabelling and overwriting benchmark results
- *(trace)* make files with restarts or memory records readable
- give the finisher's solved attempt its best voltages after merging main
- *(scripts)* count UNKNOWN in PAR-2 and read step counts in perf_compare
- proofs about the input, restarts from the best voltages, no silent defaults

### Other

- Merge pull request #74 from seanbearden/claude/project-thread-m7flkl
- Merge pull request #79 from seanbearden/claude/project-thread-azhiqd
- *(trace)* cover how the solver closes a trace file
- Merge remote-tracking branch 'origin/main' into claude/project-thread-azhiqd
- Merge pull request #75 from seanbearden/claude/unsolved-orbits-1798411527
- Merge pull request #73 from seanbearden/claude/memory-balance-1798410141
- check the code's memory cap on Barthel and q-hidden at n=1000-2000
- verify the capped-memory limit cycle and scan large formulas at large caps
- add periodic-orbit obstruction proof and limit-cycle search
- add machine-checked Lean proofs of the DMM dynamics

## [0.5.15](https://github.com/seanbearden/SpinSAT/compare/v0.5.14...v0.5.15) - 2026-12-27

### Added

- add --dt-min to set the smallest adaptive time step

### Fixed

- stop CaDiCaL at the -t deadline on the CDCL paths
- never report UNSAT that holds only under CDCL assumptions

### Other

- record the --dt-min step-size test (no change to the default)

## [0.5.14](https://github.com/seanbearden/SpinSAT/compare/v0.5.13...v0.5.14) - 2026-12-26

### Other

- *(infra)* import the avatar's alert access made with gcloud
- *(infra)* let the avatar read the VM alerts
- record the restart-wait checks at N = 2000 and on the fixed solver

## [0.5.13](https://github.com/seanbearden/SpinSAT/compare/v0.5.12...v0.5.13) - 2026-12-25

### Fixed

- stop preprocessing passes on expiry and test every interruption boundary
- enforce the BVE pair cap after earlier eliminations change counts
- reject tautological pivots in BVE and self-subsumption
- keep UNKNOWN for a derived empty clause and warn on a wrong clause count
- keep integration invariants in edge cases and test every method
- require a standalone SATLIB end marker
- drop tautologies in preprocessing and report no model past an empty clause
- validate DIMACS input and preserve empty clauses
- bin/ carries the v0.5.12 release build

### Other

- pass the size limits the pipeline uses to the tautology tests
- Merge commit 'refs/pull/59/head' of https://github.com/seanbearden/SpinSAT into claude/project-thread-fnzxmc
- dense and sparse derivatives must agree after CDCL feedback
- plan integrator invariant tests
- add v0.5.12 benchmark results to the dashboard

## [0.5.12](https://github.com/seanbearden/SpinSAT/compare/v0.5.11...v0.5.12) - 2026-12-25

### Other

- update short-term memory linearly in Euler steps

## [0.5.11](https://github.com/seanbearden/SpinSAT/compare/v0.5.10...v0.5.11) - 2026-12-25

### Added

- add v0.5.9 benchmark results to the dashboard

### Fixed

- count faster puzzles from the times, not the rounded ratio
- show competition times on the dashboard and file cloud results under their puzzle

## [0.5.10](https://github.com/seanbearden/SpinSAT/compare/v0.5.9...v0.5.10) - 2026-12-25

### Fixed

- keep the dashboard inside a phone's screen width
- make the dashboard load fast and republish it on every release
- bin/ carries the v0.5.9 release build

## [0.5.9](https://github.com/seanbearden/SpinSAT/compare/v0.5.8...v0.5.9) - 2026-12-25

### Added

- scale default restart patience with the number of variables

### Other

- correct counts in the restart-patience note
- record the restart-patience test at N = 1000 and 1500

## [0.5.8](https://github.com/seanbearden/SpinSAT/compare/v0.5.7...v0.5.8) - 2026-12-24

### Added

- add --rigidity and --stagnation-patience switches, document large-N tests

### Fixed

- regenerate benchmarks/submission with the corrected generator
- plant a real hidden solution in the benchmark generator
- ship a real Linux binary in bin/ (v0.5.7 release build)

### Other

- Merge pull request #33 from seanbearden/claude/project-thread-1btwze
- drop the disproved explanation of the learning rate
- default learning rate 1e-2 below ratio 5 (was 1e-3)
- attach the Linux binary to releases again

## [0.5.7](https://github.com/seanbearden/SpinSAT/compare/v0.5.6...v0.5.7) - 2026-12-23

### Added

- report total integration steps and integration time

### Fixed

- honor the time limit, exit cleanly when memory runs out, size the memory estimate by literals

## [0.5.6](https://github.com/seanbearden/SpinSAT/compare/v0.5.5...v0.5.6) - 2026-12-20

### Fixed

- the avatar dev workflow's credentials step

### Other

- check each model key before the dev run and fall back to Arena

## [0.5.5](https://github.com/seanbearden/SpinSAT/compare/v0.5.4...v0.5.5) - 2026-12-20

### Other

- use Opus 5.5 by default in the avatar's dev workflow, model swappable
- run the avatar's dev workflow on its Arena or Claude key instead of Vertex AI

## [0.5.4](https://github.com/seanbearden/SpinSAT/compare/v0.5.3...v0.5.4) - 2026-12-20

### Added

- add WarmRandom/Cycling2 restart modes and cloud GCS instance pull
- change default integration method from Euler to Strang
- add SER convergence acceleration (--ser flag)
- activity-based clause skipping for voltage derivatives
- add Strang splitting integrator
- add Bogacki-Shampine 3(2) integrator with PI step controller
- analytical x_s update replacing numerical integration
- save per-instance Optuna trial results to Cloud SQL
- Cloud SQL as single source of truth for benchmark results
- Terraform infrastructure for distributed Optuna tuning
- Cloud Monitoring dashboard for benchmark observability
- add import blocks and fix monitoring config to match live infra
- add Terraform for persistent GCP infrastructure
- completion alert via Cloud Monitoring metric push
- GCP alerting, idle VM auto-stop, and completion notifications
- reusable monitoring.py module with custom Cloud Monitoring metrics
- GCS results durability + VM labels for cloud benchmarks
- distributed Optuna tuning on GCP spot VMs with PostgreSQL storage

### Fixed

- add OOM memory guard and fix silent GCS download failure
- correct beads redirect path for crew worktree
- correct URL parsing for benchmarks DB connection on cloud VMs
- per-instance recording on cloud VMs — derive benchmarks DB URL from --db-url
- revert default integration method to Euler
- per-worker sampler seed to avoid duplicate first trials
- remove RetryFailedTrialCallback causing retry loops
- switch to MedianPruner with warmup to reduce aggressive pruning
- report per-instance progress in Optuna trials, not per-batch
- use pre-baked spinsat-optuna VM image instead of stock Debian
- spot VMs now restart on preemption instead of being deleted
- cloud Optuna worker startup — YAML patching and solver path
- extract GBD hash from filename prefix for competition data compatibility
- correct Cloud SQL user import ID format
- cloud Optuna robustness — retry loop, connection limits, idempotent DB setup
- remove extra labels from metric push (hyphen chars invalid)
- correct monitoring.py imports and VM scope for Cloud Monitoring

### Other

- add the avatar's dev workflow (avatar-dev issues become draft PRs)
- point the README at SAT Competition 2027
- add LICENSE file and crates.io links
- update CLAUDE.md and Serena memories with integration methods
- use all CPU cores for parallel instance evaluation in Optuna
- parallelize Optuna trials + fix machine type and timeout
- document hybrid DMM-CaDiCaL UNSAT detection in README
- add Serena memory for hybrid DMM-CaDiCaL UNSAT architecture
- require committing and pushing Serena memories
- commit Serena memories (cloud SQL, Optuna, benchmarking)
- add Serena MCP memory management rules and update data sections
- add competition pipeline PRD, design doc, and SAT 2025 proceedings
- add cloud_test campaign (qhid) and fix cloud_optuna for testing
- move Optuna workers into existing infra/terraform
- acknowledge Claude Code and Gas Town in README

## [0.5.3](https://github.com/seanbearden/SpinSAT/compare/v0.5.2...v0.5.3) - 2026-03-26

### Added

- core Optuna tuning loop with TPE, pruning, multi-seed PAR-2 (ss-3qr)
- add run_solver_with_args() for Optuna arbitrary CLI params (ss-pkl)
- parse ODE and alpha params from solver stderr and record to DB
- add CLI flags for all ODE parameters (--beta, --gamma, --delta, --epsilon, --alpha-initial, --alpha-up-mult, --alpha-down-mult, --alpha-interval)
- campaign YAML parser and validator (scripts/campaign_config.py)
- idempotent benchmarks.db schema migration for Optuna columns
- pass solver args through cloud benchmark path

### Fixed

- emit restart_mode in solver config line for benchmark recording
- solver-args uses single string to avoid argparse flag collision

### Other

- apply alignment/review fixes to design doc (ss-mol-25sb)
- design document for Optuna experiment framework (ss-mol-25sb)
- PRD review findings and human clarifications (ss-mol-25sb)
- draft PRD for Optuna experiment framework (ss-mol-25sb)
- document musl binary rebuild requirement for cloud benchmarks

## [0.5.2](https://github.com/seanbearden/SpinSAT/compare/v0.5.1...v0.5.2) - 2026-03-25

### Added

- cloud worker captures all diagnostic fields from solver stderr
- track solved_by (dmm/cadical/preprocessing) and cdcl_handoffs per result
- dashboard rewrite with Explorer tab, run drill-down, and PAR-2 context
- split competition data into archive DB for size discipline
- benchmark script captures new metadata fields and structured tags
- schema migration — add columns, tables, and backfill data (ss-34v)
- emit peak_xl_max and final_dt diagnostics on stderr

### Fixed

- dashboard gracefully handles pre-migration DB schema
- add server-side VM timeout and broaden cleanup to all spinsat VMs
- auto-save uncommitted implementation work (ss-zvs, gt-pvx safety net)
- SSH poll loop reliability — single call, proper timeouts, max retries

### Other

- update CLAUDE.md benchmarking section with new schema and workflow
- tune restart params — xl_decay=0.5, noise=0.05
- update Serena memories with mixed batch test results (7/10 solved)

## [0.5.1](https://github.com/seanbearden/SpinSAT/compare/v0.5.0...v0.5.1) - 2026-03-23

### Added

- make cycling the default restart mode
- add restart mode A/B comparison script
- adaptive DMM/CaDiCaL time budget with confidence decay
- transfer DMM clause difficulty (x_l) to CaDiCaL via frustrated variable assumptions
- add sparse matrix derivative engine (challenger)
- add warm restart modes — voltage saving, x_l decay, anti-phase

### Fixed

- pass x_l clause difficulty to CaDiCaL in fallback path
- disable semver-checks for pre-1.0 releases
- add conflict limit to CDCL fallback to prevent unbounded solving
- use cross for musl static binary build
- use musl-cross toolchain for static binary build
- add workflow_dispatch to release workflow for manual binary builds
- provide C++ compiler for musl static binary build

### Other

- tune adaptive budget to solve 5/5 on competition UNSAT instance
- add hybrid DMM-CaDiCaL benchmark results to Serena memories
- fix 5 compiler warnings

## [0.5.0](https://github.com/seanbearden/SpinSAT/compare/v0.4.2...v0.5.0) - 2026-03-22

### Added

- add compile-time solution path tracing for dynamics investigation
- DRAT proof logging for UNSAT certificates
- bidirectional DMM-CaDiCaL cooperation with learned clause feedback
- add UNSAT signal detection module with CaDiCaL handoff
- add CaDiCaL CDCL fallback for UNSAT detection
- integrate CaDiCaL CDCL solver via cadical-sys

### Fixed

- use flock to prevent merge race in cloud_worker.sh
- add #[non_exhaustive] to SolveResult enum
- prevent cloud benchmark result loss on SSH disconnect

### Other

- Add research memories: warm-start DMM, diffusion analogy, paper opportunities
- Add --no-restart flag for continuous integration dynamics study
- Fix preprocessing gate: use clause count instead of clause×literal product
- add coverage for bidirectional DMM-CDCL cooperation
- Guard preprocessing against O(n²) blowup on large instances
- Fix index-out-of-bounds crash on clauses wider than 16 literals
- Fix DB persistence across releases
- Add requirements spec for hybrid DMM-CDCL cooperation
- Add 2017/2018 Random Track benchmarks for paper verification
- add conventional commits requirement to CLAUDE.md
- Update CLAUDE.md with preprocessing docs and shared benchmark paths
- Fix BVE variable reconstruction and add comprehensive preprocessing tests
- Implement CNF preprocessing pipeline with 6 techniques

## [0.4.2](https://github.com/seanbearden/SpinSAT/compare/v0.4.1...v0.4.2) - 2026-03-22

### Other

- Fix version detection for cloud benchmarks (Cargo.toml fallback)
- Add --record support to cloud benchmark mode
- Fix SSH timeout on first connect and turbo boost disable on GCP VMs
- Add GCP cloud benchmark pipeline for competition-faithful testing
- Add competition-first benchmarking policy to CLAUDE.md
- Add FORCE_JAVASCRIPT_ACTIONS_TO_NODE24 to all workflows
- Fix Node.js 20 deprecation warning in deploy-pages workflow
- Update CLAUDE.md with benchmark and dashboard management docs
- Fix dashboard URL in badge and README, re-record benchmarks as v0.4.1
- Fix dashboard JS syntax error — duplicate query statement
- Deploy dashboard via GitHub Actions (remove DB from git history)
- Revert dashboard to full benchmarks.db with instance metadata
- Add benchmark results badge linking to dashboard
- Slim dashboard DB: remove instance metadata, fix queries (56MB → 21MB)
- Import Anniversary Track competition data (5,355 instances x 28 solvers)
- Add competition instance downloader and first competition benchmarks
- Fix SQL reserved keyword error in dashboard
- Update docs: dashboard serves DB from Pages, not Releases
- Serve benchmarks.db from GitHub Pages directly (fix CORS)
- Add hybrid strategy benchmark results — no differentiation found
- Fix dashboard: skip HEAD check, fetch DB directly
- Fix dashboard DB loading — use direct download URL instead of API
- Merge binary build into release-plz workflow
- Add release-plz.toml configuration

## [0.4.1](https://github.com/seanbearden/SpinSAT/compare/v0.4.0...v0.4.1) - 2026-03-21

### Other

- Update Serena memories with versioning and benchmarking infrastructure
- Update README and CLAUDE.md with versioning, benchmarking, and dashboard docs
- Add path filters to CI workflow to prevent spurious codecov gaps
- Add GitHub Pages benchmark dashboard and update README
- Add initial CHANGELOG.md for release-plz
# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
