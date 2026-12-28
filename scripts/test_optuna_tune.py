"""Tests for the tuning scripts. Skipped where optuna is not installed.

Run with: python3 -m unittest discover scripts
Set SPINSAT_TEST_DB_URL to an empty scratch PostgreSQL database to also test what
is written to Cloud SQL.
"""
import contextlib
import io
import os
import sqlite3
import sys
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

sys.path.insert(0, str(Path(__file__).parent))

try:
    import optuna

    import optuna_tune
except ImportError as error:
    raise unittest.SkipTest(f"{error.name} is not installed") from error

import init_benchmarks_db
from cloud_optuna import CloudOptuna, CloudOptunaError

optuna.logging.set_verbosity(optuna.logging.ERROR)
DB_URL = os.environ.get("SPINSAT_TEST_DB_URL")
RESULT = {"status": "SATISFIABLE", "time_s": 1.0, "zeta": 0.02}


def run_main(folder, n_trials, objective):
    """Run optuna_tune.main on a tiny campaign with a stand-in objective."""
    (folder / "a.cnf").write_text("p cnf 1 1\n1 0\n")
    campaign = folder / "c.yaml"
    campaign.write_text(f"""
study_name: s
objective: {{seeds: [1, 2], timeout_s: 5}}
instances: {{patterns: ["{folder}/a.cnf"]}}
search_space: {{beta: {{type: float, low: 1, high: 2}}}}
budget: {{n_trials: {n_trials}}}
storage: {{path: "{folder}/s.db"}}
""")
    with (
        mock.patch.object(optuna_tune, "make_objective", return_value=objective),
        mock.patch.object(optuna_tune, "print_report"),
        mock.patch.object(sys, "argv", ["x", "--campaign", str(campaign)]),
        contextlib.redirect_stderr(io.StringIO()),
    ):
        optuna_tune.main()
    return optuna.load_study(study_name="s", storage=f"sqlite:///{folder}/s.db")


class StudyTest(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.dir = Path(folder.name)

    def test_a_first_trial_that_is_pruned_does_not_stop_the_study(self):
        def objective(trial):
            if trial.number == 0:
                raise optuna.TrialPruned()
            return 1.0

        study = run_main(self.dir, 3, objective)
        self.assertEqual(len(study.trials), 3)

    def test_the_budget_is_for_all_workers_together(self):
        def objective(trial):
            if trial.number == 0:  # another worker finishes two trials meanwhile
                other = optuna.load_study(study_name="s", storage=f"sqlite:///{self.dir}/s.db")
                other.optimize(lambda t: 2.0, n_trials=2)
            return 1.0

        study = run_main(self.dir, 4, objective)
        self.assertEqual(len(study.trials), 4)


class WorkerCampaignTest(unittest.TestCase):
    def cloud(self, instances):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        path = Path(folder.name) / "c.yaml"
        path.write_text("objective: {timeout_s: 60}\nbudget: {n_trials: 9}\ninstances: {patterns: ['x/*.cnf'], max_instances: 2}\n")
        config = SimpleNamespace(resolved_instances=instances, timeout_s=7, n_trials=3)
        return CloudOptuna(str(path), config)

    def test_workers_get_this_campaign_s_puzzles_and_overrides(self):
        campaign, names = self.cloud(["x/a.cnf", "y/b[1].cnf"]).worker_campaign()
        self.assertEqual(names, ["a.cnf", "b[1].cnf"])
        self.assertEqual(
            campaign["instances"],
            {"patterns": ["/opt/spinsat/instances/a.cnf", "/opt/spinsat/instances/b[[]1].cnf"]},
        )
        self.assertEqual((campaign["objective"]["timeout_s"], campaign["budget"]["n_trials"]), (7, 3))

    def test_two_puzzles_with_one_name_are_refused(self):
        with self.assertRaises(CloudOptunaError):
            self.cloud(["2017/a.cnf", "2018/a.cnf"]).worker_campaign()


@unittest.skipUnless(DB_URL, "SPINSAT_TEST_DB_URL is not set")
class PostgresTest(unittest.TestCase):
    def setUp(self):
        import psycopg2

        from init_benchmarks_pg import SCHEMA_SQL

        self.conn = psycopg2.connect(DB_URL)
        self.addCleanup(self.conn.close)
        self.cur = self.conn.cursor()
        self.cur.execute("DROP SCHEMA public CASCADE; CREATE SCHEMA public;" + SCHEMA_SQL)
        self.conn.commit()

    def rows(self, sql):
        self.cur.execute(sql)
        return self.cur.fetchall()

    def test_every_seed_is_recorded(self):
        import psycopg2

        with tempfile.NamedTemporaryFile("w", suffix=".cnf") as cnf:
            cnf.write("p cnf 1 1\n1 0\n")
            cnf.flush()
            with mock.patch.object(optuna_tune, "_get_benchmarks_db_conn", lambda: psycopg2.connect(DB_URL)):
                optuna_tune._record_trial_results(
                    "s", 4, {"beta": 2.0, "epsilon": 0.1, "restart_mode": "cold", "preprocess": False},
                    [(cnf.name, 42, RESULT), (cnf.name, 137, {**RESULT, "time_s": 9.0})],
                    SimpleNamespace(timeout_s=60),
                )
        self.assertEqual(
            self.rows("SELECT seed, time_s, epsilon, zeta, restart_mode, preprocess_enabled FROM results ORDER BY seed"),
            [(42, 1.0, 0.1, 0.02, "cold", False), (137, 9.0, 0.1, 0.02, "cold", False)],
        )
        self.assertIn("-s 137", self.rows("SELECT cli_command FROM runs WHERE run_id LIKE '%seed137'")[0][0])

    def test_copying_the_local_database_keeps_what_only_cloud_sql_has(self):
        import migrate_to_cloud_sql

        self.cur.execute(
            "INSERT INTO runs (run_id, solver_version, timestamp, timeout_s) VALUES ('optuna', '1', now(), 60);"
            "INSERT INTO results (run_id, instance_hash, status) VALUES ('optuna', 'x', 'TIMEOUT')"
        )
        self.conn.commit()
        local = sqlite3.connect(":memory:")
        self.addCleanup(local.close)
        local.executescript(init_benchmarks_db.SCHEMA + """
            CREATE TABLE instances (hash TEXT, family TEXT, isohash TEXT);
            CREATE TABLE instance_files (hash TEXT, value TEXT);
            INSERT INTO instances VALUES ('h', 'f', 'i');
            INSERT INTO instance_files VALUES ('h', 'a.cnf');
            INSERT INTO runs (run_id, solver_version, git_commit, git_dirty, timestamp, timeout_s,
                              cli_command, restart_strategy)
                VALUES ('r', '2', 'c', 1, '2026-01-01T00:00:00', 60, 'back\\slash	tab', 'Warm');
            INSERT INTO results (run_id, instance_hash, status, time_s, solved_by)
                VALUES ('r', 'h', 'SATISFIABLE', 1.5, 'dmm');
        """)
        with contextlib.redirect_stdout(io.StringIO()):
            added = [migrate_to_cloud_sql.add_missing_rows(local, self.conn, t) for t in migrate_to_cloud_sql.TABLES]
            again = [migrate_to_cloud_sql.add_missing_rows(local, self.conn, t) for t in migrate_to_cloud_sql.TABLES]
        self.assertEqual(added, [1, 1, 0, 1, 1])
        self.assertEqual(again, [0] * 5)
        self.assertEqual(
            self.rows("SELECT run_id, git_dirty, cli_command, restart_strategy, solved_by"
                      " FROM runs JOIN results USING (run_id) ORDER BY 1"),
            [("optuna", False, None, None, None), ("r", True, "back\\slash\ttab", "Warm", "dmm")],
        )


if __name__ == "__main__":
    unittest.main()
