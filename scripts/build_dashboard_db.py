#!/usr/bin/env python3
"""Build the small database the public dashboard loads.

The release asset `benchmarks.db` carries metadata for every known competition
instance (~27 MB). The dashboard only needs the instances SpinSAT was actually
run on, so this copies the database, drops the rest, and adds a `site_info`
table saying which release and commit the page was built from.

Usage:
    python3 scripts/build_dashboard_db.py benchmarks.db docs/dashboard/benchmarks.db \
        --release v0.5.9 --commit "$GITHUB_SHA"
"""

from __future__ import annotations

import argparse
import shutil
import sqlite3
from contextlib import closing
from datetime import datetime, timezone
from pathlib import Path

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
