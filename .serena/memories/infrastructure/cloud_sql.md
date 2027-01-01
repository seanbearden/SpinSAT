# Cloud SQL: no server running (2026-12-31)

The server `spinsat-optuna` was deleted on 2026-12-31. How to make one again, and where the
copy is: `docs/database.md`.

## Databases
1. `optuna` — Optuna study storage (existing)
   - User: `optuna`
2. `spinsat_benchmarks` — benchmark results, competition data, instance metadata
   - User: `benchmarks`
   - Same password as optuna (stored in `optuna_studies/.db-password-spinsat-optuna`)

## spinsat_benchmarks Schema
- `runs` — benchmark sessions (run_id, solver_version, git_commit, tag, timeout, etc.)
- `results` — per-instance results (status, time_s, parameters, peak_xl_max, etc.)
- `competition_results` — 153K rows from SAT 2017/2018 random + anni2022 Anniversary Track
- `instances` — 31K rows GBD metadata (hash, family, track)
- `instance_files` — 36K filename-to-hash mappings
- `family_params` — per-family best parameters from Optuna tuning
- `best_times` — view: best solve time per instance

## Connection
Set `SPINSAT_DB_URL` to the new server's address. There is no default address in the scripts.

## Instance Hash Scheme
- GBD hash extracted from filename prefix: `<32-char-md5>-<name>.cnf`
- `compute_instance_hash()` in benchmark_suite.py handles this automatically
- Competition data and our results use the same GBD hashes — head-to-head queries work

## Connection Budget (100 max)
- Optuna workers: pool_size=2 per worker
- Benchmark workers: pool_size=2 per worker  
- Local dev: 2-4 connections
- Peak ~30 connections with 4+4 concurrent workers
