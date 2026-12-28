#!/usr/bin/env python3
"""Copy benchmarks.db to Cloud SQL without touching rows that are already there.

Cloud SQL is the source of truth: Optuna trials are recorded only there, so this
script adds rows and never deletes or overwrites any. Every column that both
databases have is copied.

Usage:
    python3 scripts/migrate_to_cloud_sql.py
"""
import io
import os
import sqlite3
from contextlib import closing

import psycopg2

PROJECT_ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SQLITE_DB = os.path.join(PROJECT_ROOT, "benchmarks.db")
PW_FILE = os.path.join(PROJECT_ROOT, "optuna_studies", ".db-password-spinsat-optuna")

# Order matters: runs before results (foreign key)
TABLES = ("runs", "results", "competition_results", "instance_files", "instances")


def copy_field(value, pg_type):
    """One value in PostgreSQL's COPY text format."""
    if value is None:
        return "\\N"
    if pg_type == "boolean":
        return "true" if value else "false"
    text = str(value)
    for raw, escaped in (("\\", "\\\\"), ("\t", "\\t"), ("\n", "\\n"), ("\r", "\\r")):
        text = text.replace(raw, escaped)
    return text


def shared_columns(scur, pcur, table):
    """(name, PostgreSQL type) of the columns that both databases have."""
    pcur.execute(
        "SELECT column_name, data_type FROM information_schema.columns"
        " WHERE table_schema = current_schema() AND table_name = %s",
        (table,),
    )
    pg_types = dict(pcur.fetchall())
    names = [row[1] for row in scur.execute(f"PRAGMA table_info({table})")]
    dropped = [name for name in names if name not in pg_types]
    if dropped:
        print(f"  {table}: not in Cloud SQL, left out: {', '.join(dropped)}", flush=True)
    return [(name, pg_types[name]) for name in names if name in pg_types]


def add_missing_rows(sqlite_conn, pg_conn, table):
    """Copy one table's rows and return how many were new."""
    scur, pcur = sqlite_conn.cursor(), pg_conn.cursor()
    columns = shared_columns(scur, pcur, table)
    names = ", ".join(name for name, _ in columns)
    not_null = " WHERE hash <> 'None'" if table in ("instance_files", "instances") else ""

    buf = io.StringIO()
    for row in scur.execute(f"SELECT {names} FROM {table}{not_null}"):
        fields = (copy_field(value, pg_type) for value, (_, pg_type) in zip(row, columns))
        buf.write("\t".join(fields) + "\n")
    buf.seek(0)

    pcur.execute(
        f"CREATE TEMP TABLE incoming ON COMMIT DROP AS SELECT {names} FROM {table} LIMIT 0"
    )
    pcur.copy_expert(f"COPY incoming ({names}) FROM STDIN", buf)
    if table == "instance_files":  # it has no key to conflict on
        pcur.execute(
            f"INSERT INTO {table} ({names}) SELECT {names} FROM incoming"
            f" EXCEPT SELECT {names} FROM {table}"
        )
    else:
        pcur.execute(
            f"INSERT INTO {table} ({names}) SELECT {names} FROM incoming ON CONFLICT DO NOTHING"
        )
    added = pcur.rowcount
    pg_conn.commit()
    return added


def main():
    with open(PW_FILE) as handle:
        password = handle.read().strip()
    with (
        closing(sqlite3.connect(SQLITE_DB)) as sqlite_conn,
        closing(
            psycopg2.connect(
                host="34.57.20.164", dbname="spinsat_benchmarks",
                user="benchmarks", password=password,
                options="-c statement_timeout=0",  # no timeout
            )
        ) as pg_conn,
    ):
        print("Copying to Cloud SQL...", flush=True)
        for table in TABLES:
            print(f"  {table}: {add_missing_rows(sqlite_conn, pg_conn, table)} rows added", flush=True)
        print("Done!", flush=True)


if __name__ == "__main__":
    main()
