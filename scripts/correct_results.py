#!/usr/bin/env python3
"""Move results that were filed under the wrong puzzle.

The 2017 and 2018 random tracks each have puzzles named fla-barthel-400-1..5 and
fla-komb-400-1..5, and they are different puzzles. The first runs kept one file
per name, so some 2018 puzzles were timed and stored under the 2017 hash. The
rows to move are in docs/dashboard-data/corrections.csv. The measured values are
kept; only the puzzle hash changes. Running this twice changes nothing more.

Usage:
    python3 scripts/correct_results.py benchmarks.db
"""

from __future__ import annotations

import argparse
import csv
import sqlite3
from contextlib import closing
from pathlib import Path

CORRECTIONS = Path(__file__).parent.parent / "docs" / "dashboard-data" / "corrections.csv"


def correct_results(conn: sqlite3.Connection) -> int:
    """Move the listed rows that are still in the wrong place; return how many."""
    moved = 0
    with CORRECTIONS.open(newline="") as handle:
        for row in csv.DictReader(handle):
            moved += conn.execute(
                "UPDATE results SET instance_hash = ?"
                " WHERE run_id = ? AND instance_hash = ? AND abs(time_s - ?) < 1e-6",
                (
                    row["correct_hash"],
                    row["run_id"],
                    row["recorded_hash"],
                    float(row["time_s"]),
                ),
            ).rowcount
    return moved


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("database", type=Path)
    path = parser.parse_args().database
    if not path.is_file():
        parser.error(f"{path} does not exist")
    with closing(sqlite3.connect(path)) as conn, conn:
        print(f"{correct_results(conn)} results moved to the right puzzle")


if __name__ == "__main__":
    main()
