#!/usr/bin/env python3
"""Build the small database the public dashboard loads.

The release asset `benchmarks.db` carries metadata for every known competition
instance (~27 MB). The dashboard only needs the instances SpinSAT was actually
run on, so this copies the database, repairs results filed under a file name
instead of a puzzle hash or under the wrong puzzle, adds the official competition
times, drops the rest, and adds a `site_info` table saying which release and
commit it was built from.

Usage:
    python3 scripts/build_dashboard_db.py benchmarks.db docs/dashboard/benchmarks.db \
        --release v0.5.9 --commit "$GITHUB_SHA"
"""

from __future__ import annotations

import argparse
import csv
import hashlib
import json
import re
import shutil
import sqlite3
from contextlib import closing
from datetime import datetime, timezone
from pathlib import Path

from correct_results import correct_results

# Metadata tables, and the column holding the instance hash.
INSTANCE_TABLES = {
    "instances": "hash",
    "instance_files": "hash",
    "instance_tracks": "hash",
    "instance_year_track": "hash",
    "instance_features": "instance_hash",
    "competition_best": "instance_hash",
    "competition_results": "instance_hash",
}
# Paths on the benchmark machines; the dashboard never reads them.
DROPPED_TABLES = ("instance_local",)
COMPETITION_TIMES = (
    Path(__file__).parent.parent / "docs" / "dashboard-data" / "random_track_best.csv"
)
COMPETITION_TIMEOUT_S = 5000
# Benchmark runs kept in the repository: {"run": {column: value}, "results": [...]}.
RUNS_DIR = COMPETITION_TIMES.parent / "runs"


def repair_hashes(conn: sqlite3.Connection) -> int:
    """Give cloud results their puzzle's GBD hash back.

    Runs recorded without the puzzle file at hand stored SHA-256 of the file
    name. The run's own command line lists those names, and each starts with
    the GBD hash, so the mapping is exact. The first cloud runs did not store a
    command line and used plain names; those are matched against the known file
    names, unless two puzzles share one.
    """
    fixed = 0
    commands = conn.execute("SELECT run_id, cli_command FROM runs WHERE cli_command IS NOT NULL")
    for run_id, command in commands.fetchall():
        for gbd_hash, rest in re.findall(r"([0-9a-f]{32})(-[^\s/]+\.cnf(?:\.xz)?)(?=\s|$)", command):
            name_hash = hashlib.sha256((gbd_hash + rest).encode()).hexdigest()
            fixed += conn.execute(
                "UPDATE results SET instance_hash = ? WHERE run_id = ? AND instance_hash = ?",
                (gbd_hash, run_id, name_hash),
            ).rowcount
    puzzles: dict[str, set[str]] = {}
    for gbd_hash, name in conn.execute("SELECT hash, value FROM instance_files"):
        name = (name or "").removesuffix(".xz")
        puzzles.setdefault(hashlib.sha256(name.encode()).hexdigest(), set()).add(gbd_hash)
    unknown = conn.execute(
        "SELECT DISTINCT instance_hash FROM results WHERE length(instance_hash) = 64"
    )
    for (name_hash,) in unknown.fetchall():
        if len(puzzles.get(name_hash, ())) == 1:
            fixed += conn.execute(
                "UPDATE results SET instance_hash = ? WHERE instance_hash = ?",
                (*puzzles[name_hash], name_hash),
            ).rowcount
    return fixed


def insert(conn: sqlite3.Connection, table: str, row: dict[str, object]) -> None:
    columns = ", ".join(row)
    marks = ", ".join("?" * len(row))
    conn.execute(f"INSERT INTO {table} ({columns}) VALUES ({marks})", tuple(row.values()))


def add_runs(conn: sqlite3.Connection) -> int:
    """Add the runs in RUNS_DIR that the release database does not have."""
    added = 0
    for path in sorted(RUNS_DIR.glob("*.json")):
        data = json.loads(path.read_text())
        run_id = data["run"]["run_id"]
        if conn.execute("SELECT 1 FROM runs WHERE run_id = ?", (run_id,)).fetchone():
            continue
        insert(conn, "runs", data["run"])
        for result in data["results"]:
            insert(conn, "results", {"run_id": run_id, **result})
        added += 1
    return added


def add_competition_times(conn: sqlite3.Connection) -> None:
    """Fill in official times for puzzles the database has none for."""
    with COMPETITION_TIMES.open(newline="") as handle:
        rows = [
            (r["instance_hash"], r["best_solver"], float(r["best_time_s"]), r["competition"])
            for r in csv.DictReader(handle)
        ]
    conn.executemany(
        "INSERT OR IGNORE INTO competition_best"
        " (instance_hash, best_solver, best_time_s, competition, timeout_s)"
        f" VALUES (?, ?, ?, ?, {COMPETITION_TIMEOUT_S})",
        rows,
    )


def build(source: Path, target: Path, release: str, commit: str) -> None:
    """Write the reduced copy of `source` to `target`."""
    if source.resolve() == target.resolve():
        raise ValueError("source and target must be different files")
    shutil.copyfile(source, target)
    with closing(sqlite3.connect(target)) as conn:
        tables = {r[0] for r in conn.execute("SELECT name FROM sqlite_master WHERE type = 'table'")}
        missing = {"runs", "results"} - tables
        if missing:
            raise ValueError(f"{source} has no {', '.join(sorted(missing))} table")
        if not conn.execute("SELECT EXISTS (SELECT 1 FROM results)").fetchone()[0]:
            raise ValueError(f"{source} has no results")
        print(f"{add_runs(conn)} runs added from {RUNS_DIR.name}/")
        print(f"{correct_results(conn)} results moved to the right puzzle")
        fixed = repair_hashes(conn) if "instance_files" in tables else 0
        if "competition_best" in tables:
            add_competition_times(conn)
        print(f"{fixed} results matched back to their puzzle")
        for table in DROPPED_TABLES:
            conn.execute(f"DROP TABLE IF EXISTS {table}")
        for table, column in INSTANCE_TABLES.items():
            if table in tables:
                conn.execute(
                    f"DELETE FROM {table} WHERE {column} NOT IN (SELECT instance_hash FROM results)"
                )
        conn.execute("DROP TABLE IF EXISTS site_info")
        conn.execute("CREATE TABLE site_info (release TEXT, git_commit TEXT, built_at TEXT)")
        conn.execute(
            "INSERT INTO site_info VALUES (?, ?, ?)",
            (release, commit, datetime.now(timezone.utc).strftime("%Y-%m-%d")),
        )
        conn.commit()
        conn.execute("VACUUM")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("source", type=Path)
    parser.add_argument("target", type=Path)
    parser.add_argument("--release", required=True, help="latest release tag, e.g. v0.5.9")
    parser.add_argument("--commit", default="")
    args = parser.parse_args()
    build(args.source, args.target, args.release, args.commit)
    print(f"{args.source.stat().st_size:,} -> {args.target.stat().st_size:,} bytes")


if __name__ == "__main__":
    main()
